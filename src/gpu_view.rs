//! GPU windowing for grey slices via wgpu (`eframe::egui_wgpu`).
//!
//! Raw `f32` values (after rescale slope/intercept and any VOI LUT table) are
//! uploaded once per slice as an `R32Float` texture and cached across viewports.
//! Each viewport slot has its own uniform buffer and 256×1 `Rgba8Unorm` CLUT
//! texture so multiple viewports in a comparison layout (`1×2`, `2×2`, `3×3`)
//! render simultaneously in a single frame with zero CPU re-windowing.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{PaintCallbackInfo, Rect, Shape};
use eframe::egui_wgpu::{self, wgpu};

use crate::frame::{Frame, Pixels};
use crate::imaging::clut::ColorLookupTable;
use crate::imaging::Window;
use crate::loader::SliceKey;
use crate::volume::{MprPlaneGeometry, SlabMode, Volume3D};

const MAX_CACHED_TEXTURES: usize = 24;
const MAX_CACHED_VOLUMES: usize = 4;

#[derive(Clone, Copy, Debug)]
pub struct GpuInfo {
    pub max_texture: u32,
    pub max_texture_3d: u32,
}

const SHADER: &str = r#"
struct Uniforms {
    low: f32,
    inv_span: f32,
    high: f32,
    invert: u32,
    width: u32,
    height: u32,
    use_clut: u32,
    bilinear: u32,
    rect_min: vec2<f32>,
    rect_size: vec2<f32>,
    uv_origin: vec2<f32>,
    uv_u: vec2<f32>,
    uv_v: vec2<f32>,
    _pad1: vec2<f32>,
}

@group(0) @binding(0) var t_slice: texture_2d<f32>;
@group(0) @binding(1) var<uniform> u: Uniforms;
@group(0) @binding(2) var t_clut: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    // Full-screen triangle covering the viewport clip rect.
    let x = f32(i32(idx & 1u) * 4 - 1);
    let y = f32(i32(idx & 2u) * 2 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn sample_windowed(coord: vec2<i32>) -> vec4<f32> {
    let cx = clamp(coord.x, 0, i32(u.width) - 1);
    let cy = clamp(coord.y, 0, i32(u.height) - 1);
    let v = textureLoad(t_slice, vec2<i32>(cx, cy), 0).r;

    var g: f32;
    if u.inv_span <= 0.0 {
        g = select(0.0, 1.0, v >= u.high);
    } else {
        g = clamp((v - u.low) * u.inv_span, 0.0, 1.0);
    }
    if u.invert != 0u {
        g = 1.0 - g;
    }
    if u.use_clut != 0u {
        let idx = clamp(i32(g * 255.0 + 0.5), 0, 255);
        let c = textureLoad(t_clut, vec2<i32>(idx, 0), 0);
        return vec4<f32>(c.rgb, 1.0);
    }
    return vec4<f32>(g, g, g, 1.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let rel = (frag.xy - u.rect_min) / u.rect_size;
    if rel.x < 0.0 || rel.x >= 1.0 || rel.y < 0.0 || rel.y >= 1.0 {
        discard;
    }
    let tc = u.uv_origin + rel.x * u.uv_u + rel.y * u.uv_v;
    if tc.x < 0.0 || tc.x >= 1.0 || tc.y < 0.0 || tc.y >= 1.0 {
        discard;
    }
    if u.bilinear != 0u {
        let p = tc * vec2<f32>(f32(u.width), f32(u.height)) - vec2<f32>(0.5, 0.5);
        let p0 = vec2<i32>(floor(p));
        let f = fract(p);
        let c00 = sample_windowed(p0);
        let c10 = sample_windowed(p0 + vec2<i32>(1, 0));
        let c01 = sample_windowed(p0 + vec2<i32>(0, 1));
        let c11 = sample_windowed(p0 + vec2<i32>(1, 1));
        return mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
    }
    let x = clamp(i32(tc.x * f32(u.width)), 0, i32(u.width) - 1);
    let y = clamp(i32(tc.y * f32(u.height)), 0, i32(u.height) - 1);
    return sample_windowed(vec2<i32>(x, y));
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct Uniforms {
    low: f32,
    inv_span: f32,
    high: f32,
    invert: u32,
    width: u32,
    height: u32,
    use_clut: u32,
    bilinear: u32,
    rect_min: [f32; 2],
    rect_size: [f32; 2],
    uv_origin: [f32; 2],
    uv_u: [f32; 2],
    uv_v: [f32; 2],
    _pad1: [f32; 2],
}

fn uniform_bytes<T>(u: &T) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts((u as *const T).cast::<u8>(), std::mem::size_of::<T>())
    }
}

const SHADER_3D: &str = r#"
struct Uniforms3D {
    low: f32,
    inv_span: f32,
    high: f32,
    invert: u32,
    width: u32,
    height: u32,
    use_clut: u32,
    vol_w: u32,
    vol_h: u32,
    vol_d: u32,
    slab_mode: u32,
    slab_steps: u32,
    voxel_scale: f32,
    voxel_offset: f32,
    bg_value: f32,
    _pad0: u32,
    rect_min: vec2<f32>,
    rect_size: vec2<f32>,
    uv_origin: vec2<f32>,
    uv_u: vec2<f32>,
    uv_v: vec2<f32>,
    _pad1: vec2<f32>,
    vox_origin: vec4<f32>,
    vox_u_step: vec4<f32>,
    vox_v_step: vec4<f32>,
    vox_slab_start: vec4<f32>,
    vox_slab_delta: vec4<f32>,
}

@group(0) @binding(0) var t_vol: texture_3d<i32>;
@group(0) @binding(1) var<uniform> u: Uniforms3D;
@group(0) @binding(2) var t_clut: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let x = f32(i32(idx & 1u) * 4 - 1);
    let y = f32(i32(idx & 2u) * 2 - 1);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn load_vox(x: i32, y: i32, z: i32) -> f32 {
    let q = textureLoad(t_vol, vec3<i32>(x, y, z), 0).r;
    return f32(q) * u.voxel_scale + u.voxel_offset;
}

fn sample_trilinear_3d(vox: vec3<f32>) -> vec2<f32> {
    if vox.x < 0.0 || vox.y < 0.0 || vox.z < 0.0
        || vox.x > f32(u.vol_w - 1u)
        || vox.y > f32(u.vol_h - 1u)
        || vox.z > f32(u.vol_d - 1u)
    {
        return vec2<f32>(u.bg_value, 0.0);
    }
    let x0 = i32(floor(vox.x));
    let y0 = i32(floor(vox.y));
    let z0 = i32(floor(vox.z));
    let x1 = min(x0 + 1, i32(u.vol_w) - 1);
    let y1 = min(y0 + 1, i32(u.vol_h) - 1);
    let z1 = min(z0 + 1, i32(u.vol_d) - 1);

    let tx = vox.x - f32(x0);
    let ty = vox.y - f32(y0);
    let tz = vox.z - f32(z0);

    let c000 = load_vox(x0, y0, z0);
    let c100 = load_vox(x1, y0, z0);
    let c010 = load_vox(x0, y1, z0);
    let c110 = load_vox(x1, y1, z0);
    let c001 = load_vox(x0, y0, z1);
    let c101 = load_vox(x1, y0, z1);
    let c011 = load_vox(x0, y1, z1);
    let c111 = load_vox(x1, y1, z1);

    let c00 = mix(c000, c100, tx);
    let c10 = mix(c010, c110, tx);
    let c01 = mix(c001, c101, tx);
    let c11 = mix(c011, c111, tx);
    let c0 = mix(c00, c10, ty);
    let c1 = mix(c01, c11, ty);
    return vec2<f32>(mix(c0, c1, tz), 1.0);
}

fn load_vox_perm_checked(axis: i32, ka: i32, ku: i32, kv: i32) -> vec2<f32> {
    var x: i32;
    var y: i32;
    var z: i32;
    if axis == 0 {
        x = ka;
        y = ku;
        z = kv;
    } else if axis == 1 {
        x = ku;
        y = ka;
        z = kv;
    } else {
        x = ku;
        y = kv;
        z = ka;
    }
    if x < 0 || y < 0 || z < 0 || x >= i32(u.vol_w) || y >= i32(u.vol_h) || z >= i32(u.vol_d) {
        return vec2<f32>(0.0, 0.0);
    }
    return vec2<f32>(load_vox(x, y, z), 1.0);
}

fn keys65_seg_ext(q0: f32, q1: f32, q2: f32, q3: f32, best: f32, is_min: bool) -> f32 {
    let c25 = -0.09140625 * q0 + 0.87421875 * q1 + 0.24765625 * q2 - 0.03046875 * q3;
    let c50 = -0.08125 * (q0 + q3) + 0.58125 * (q1 + q2);
    let c75 = -0.03046875 * q0 + 0.24765625 * q1 + 0.87421875 * q2 - 0.09140625 * q3;
    if is_min {
        let lo_mid = min(q1, q2);
        let allow_lo = lo_mid - 0.20 * max(min(q0, q3) - lo_mid, 0.0);
        return min(best, max(min(c25, min(c50, c75)), allow_lo));
    }
    let hi_mid = max(q1, q2);
    let allow_hi = hi_mid + 0.20 * max(hi_mid - max(q0, q3), 0.0);
    return max(best, min(max(c25, max(c50, c75)), allow_hi));
}

fn refine_corner_3d(
    axis: i32,
    kp: i32,
    k_first: i32,
    k_last: i32,
    iu: i32,
    iv: i32,
    su: f32,
    sv: f32,
    cur: f32,
    is_min: bool,
) -> f32 {
    if k_last - k_first < 3 {
        return cur;
    }
    var q: array<f32, 5>;
    var ok: array<bool, 5>;
    q[2] = cur;
    ok[2] = true;
    for (var qi: i32 = 0; qi < 5; qi = qi + 1) {
        if qi == 2 {
            continue;
        }
        let kk = kp + (qi - 2);
        if kk >= k_first && kk <= k_last {
            let fk = f32(kk);
            let s = load_vox_perm_checked(
                axis,
                kk,
                iu + i32(floor(fk * su + 0.5)),
                iv + i32(floor(fk * sv + 0.5)),
            );
            q[qi] = s.x;
            ok[qi] = s.y > 0.5;
        } else {
            q[qi] = 0.0;
            ok[qi] = false;
        }
    }
    var out = cur;
    if ok[0] && ok[1] && ok[2] && ok[3] {
        out = keys65_seg_ext(q[0], q[1], q[2], q[3], out, is_min);
    }
    if ok[1] && ok[2] && ok[3] && ok[4] {
        out = keys65_seg_ext(q[1], q[2], q[3], q[4], out, is_min);
    }
    return out;
}

// Project-before-interpolate (4-corner Global Shear-Warp + 1D Keys-0.65 peak recovery) MIP / MinIP.
// Standard ray-marching evaluates trilinear interpolation BEFORE taking max/min, which
// averages thin curved rib cortices (or airways) with adjacent lung/marrow across shifted
// voxel columns and axial slices and produces severe concentric contour rings.
// Sweeping integer planes along the dominant voxel axis on 4 globally-anchored sheared
// lattice rays, recovering sub-voxel Gaussian peaks per corner ray, and bilinearly blending
// AFTER max/min eliminates all concentric rings across isotropic, anisotropic, orthogonal,
// and arbitrary oblique slabs.
fn sample_slab_shear_warp(p_start: vec3<f32>, p_end: vec3<f32>, is_min: bool) -> f32 {
    let diff = p_end - p_start;
    let ad = abs(diff);
    var axis: i32 = 2;
    var pa_a: f32 = p_start.z;
    var pb_a: f32 = p_end.z;
    var pa_u: f32 = p_start.x;
    var pb_u: f32 = p_end.x;
    var pa_v: f32 = p_start.y;
    var pb_v: f32 = p_end.y;
    var dim_a: i32 = i32(u.vol_d);
    if ad.x >= ad.y && ad.x >= ad.z {
        axis = 0;
        pa_a = p_start.x;
        pb_a = p_end.x;
        pa_u = p_start.y;
        pb_u = p_end.y;
        pa_v = p_start.z;
        pb_v = p_end.z;
        dim_a = i32(u.vol_w);
    } else if ad.y >= ad.z {
        axis = 1;
        pa_a = p_start.y;
        pb_a = p_end.y;
        pa_u = p_start.x;
        pb_u = p_end.x;
        pa_v = p_start.z;
        pb_v = p_end.z;
        dim_a = i32(u.vol_h);
    }

    if abs(pb_a - pa_a) < 1e-5 {
        return sample_trilinear_3d(0.5 * (p_start + p_end)).x;
    }

    if pa_a > pb_a {
        let ta_tmp = pa_a; pa_a = pb_a; pb_a = ta_tmp;
        let tu_tmp = pa_u; pa_u = pb_u; pb_u = tu_tmp;
        let tv_tmp = pa_v; pa_v = pb_v; pb_v = tv_tmp;
    }

    let da = pb_a - pa_a;
    let su = (pb_u - pa_u) / da;
    let sv = (pb_v - pa_v) / da;

    let a_lo = max(pa_a, 0.0);
    let a_hi = min(pb_a, f32(dim_a - 1));
    if a_hi < a_lo {
        return u.bg_value;
    }

    // Sub-voxel ultra-thin slab: blend smoothly into trilinear endpoints.
    if a_hi - a_lo < 0.75 {
        let s0 = sample_trilinear_3d(p_start);
        let sm = sample_trilinear_3d(0.5 * (p_start + p_end));
        let s1 = sample_trilinear_3d(p_end);
        var best: f32 = select(-1e30, 1e30, is_min);
        var any_hit: bool = false;
        if s0.y > 0.5 {
            best = s0.x;
            any_hit = true;
        }
        if sm.y > 0.5 {
            best = select(select(max(best, sm.x), min(best, sm.x), is_min), sm.x, !any_hit);
            any_hit = true;
        }
        if s1.y > 0.5 {
            best = select(select(max(best, s1.x), min(best, s1.x), is_min), s1.x, !any_hit);
            any_hit = true;
        }
        return select(u.bg_value, best, any_hit);
    }

    let u_zero = pa_u - pa_a * su;
    let v_zero = pa_v - pa_a * sv;
    let u0 = i32(floor(u_zero));
    let v0 = i32(floor(v_zero));
    let tu = u_zero - f32(u0);
    let tv = v_zero - f32(v0);

    let k_first = i32(ceil(a_lo));
    let k_last = i32(floor(a_hi));

    let init_val = select(-1e30, 1e30, is_min);
    var m00: f32 = init_val;
    var m10: f32 = init_val;
    var m01: f32 = init_val;
    var m11: f32 = init_val;
    var bk00: i32 = k_first;
    var bk10: i32 = k_first;
    var bk01: i32 = k_first;
    var bk11: i32 = k_first;
    var h00: bool = false;
    var h10: bool = false;
    var h01: bool = false;
    var h11: bool = false;

    for (var k: i32 = k_first; k <= k_last; k = k + 1) {
        let fk = f32(k);
        let uu0 = u0 + i32(floor(fk * su + 0.5));
        let vv0 = v0 + i32(floor(fk * sv + 0.5));

        let c00 = load_vox_perm_checked(axis, k, uu0, vv0);
        if c00.y > 0.5 {
            if !h00 || select(c00.x > m00, c00.x < m00, is_min) {
                m00 = c00.x;
                bk00 = k;
                h00 = true;
            }
        }
        let c10 = load_vox_perm_checked(axis, k, uu0 + 1, vv0);
        if c10.y > 0.5 {
            if !h10 || select(c10.x > m10, c10.x < m10, is_min) {
                m10 = c10.x;
                bk10 = k;
                h10 = true;
            }
        }
        let c01 = load_vox_perm_checked(axis, k, uu0, vv0 + 1);
        if c01.y > 0.5 {
            if !h01 || select(c01.x > m01, c01.x < m01, is_min) {
                m01 = c01.x;
                bk01 = k;
                h01 = true;
            }
        }
        let c11 = load_vox_perm_checked(axis, k, uu0 + 1, vv0 + 1);
        if c11.y > 0.5 {
            if !h11 || select(c11.x > m11, c11.x < m11, is_min) {
                m11 = c11.x;
                bk11 = k;
                h11 = true;
            }
        }
    }

    if h00 { m00 = refine_corner_3d(axis, bk00, k_first, k_last, u0,     v0,     su, sv, m00, is_min); }
    if h10 { m10 = refine_corner_3d(axis, bk10, k_first, k_last, u0 + 1, v0,     su, sv, m10, is_min); }
    if h01 { m01 = refine_corner_3d(axis, bk01, k_first, k_last, u0,     v0 + 1, su, sv, m01, is_min); }
    if h11 { m11 = refine_corner_3d(axis, bk11, k_first, k_last, u0 + 1, v0 + 1, su, sv, m11, is_min); }

    // Linearly interpolated slab endpoints at a_lo and a_hi keep thin->thick transitions continuous.
    for (var ei: i32 = 0; ei < 2; ei = ei + 1) {
        let a_end = select(a_lo, a_hi, ei == 1);
        let ka0 = i32(floor(a_end));
        let ka1 = min(ka0 + 1, dim_a - 1);
        let ta = a_end - f32(ka0);
        let uu0_0 = u0 + i32(floor(f32(ka0) * su + 0.5));
        let vv0_0 = v0 + i32(floor(f32(ka0) * sv + 0.5));
        let uu0_1 = u0 + i32(floor(f32(ka1) * su + 0.5));
        let vv0_1 = v0 + i32(floor(f32(ka1) * sv + 0.5));

        let e00_0 = load_vox_perm_checked(axis, ka0, uu0_0, vv0_0);
        let e00_1 = load_vox_perm_checked(axis, ka1, uu0_1, vv0_1);
        if e00_0.y > 0.5 && e00_1.y > 0.5 {
            let ce = mix(e00_0.x, e00_1.x, ta);
            m00 = select(select(max(m00, ce), min(m00, ce), is_min), ce, !h00);
            h00 = true;
        }
        let e10_0 = load_vox_perm_checked(axis, ka0, uu0_0 + 1, vv0_0);
        let e10_1 = load_vox_perm_checked(axis, ka1, uu0_1 + 1, vv0_1);
        if e10_0.y > 0.5 && e10_1.y > 0.5 {
            let ce = mix(e10_0.x, e10_1.x, ta);
            m10 = select(select(max(m10, ce), min(m10, ce), is_min), ce, !h10);
            h10 = true;
        }
        let e01_0 = load_vox_perm_checked(axis, ka0, uu0_0, vv0_0 + 1);
        let e01_1 = load_vox_perm_checked(axis, ka1, uu0_1, vv0_1 + 1);
        if e01_0.y > 0.5 && e01_1.y > 0.5 {
            let ce = mix(e01_0.x, e01_1.x, ta);
            m01 = select(select(max(m01, ce), min(m01, ce), is_min), ce, !h01);
            h01 = true;
        }
        let e11_0 = load_vox_perm_checked(axis, ka0, uu0_0 + 1, vv0_0 + 1);
        let e11_1 = load_vox_perm_checked(axis, ka1, uu0_1 + 1, vv0_1 + 1);
        if e11_0.y > 0.5 && e11_1.y > 0.5 {
            let ce = mix(e11_0.x, e11_1.x, ta);
            m11 = select(select(max(m11, ce), min(m11, ce), is_min), ce, !h11);
            h11 = true;
        }
    }

    let w00 = select(0.0, (1.0 - tu) * (1.0 - tv), h00);
    let w10 = select(0.0, tu * (1.0 - tv), h10);
    let w01 = select(0.0, (1.0 - tu) * tv, h01);
    let w11 = select(0.0, tu * tv, h11);
    let wsum = w00 + w10 + w01 + w11;
    if wsum <= 1e-6 {
        return u.bg_value;
    }
    return (select(0.0, m00, h00) * w00
        + select(0.0, m10, h10) * w10
        + select(0.0, m01, h01) * w01
        + select(0.0, m11, h11) * w11) / wsum;
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let rel = (frag.xy - u.rect_min) / u.rect_size;
    if rel.x < 0.0 || rel.x >= 1.0 || rel.y < 0.0 || rel.y >= 1.0 {
        discard;
    }
    let tc = u.uv_origin + rel.x * u.uv_u + rel.y * u.uv_v;
    if tc.x < 0.0 || tc.x >= 1.0 || tc.y < 0.0 || tc.y >= 1.0 {
        discard;
    }

    let px = tc.x * f32(u.width) - 0.5;
    let py = tc.y * f32(u.height) - 0.5;
    let base_vox = u.vox_origin.xyz + px * u.vox_u_step.xyz + py * u.vox_v_step.xyz;

    var v: f32 = u.bg_value;
    if u.slab_mode == 0u || u.slab_steps <= 1u {
        v = sample_trilinear_3d(base_vox).x;
    } else {
        let p0 = base_vox + u.vox_slab_start.xyz;
        let d = u.vox_slab_delta.xyz;
        let p1 = p0 + f32(u.slab_steps) * d;
        if u.slab_mode == 1u {
            v = sample_slab_shear_warp(p0, p1, false);
        } else if u.slab_mode == 2u {
            v = sample_slab_shear_warp(p0, p1, true);
        } else {
            let jitter = fract(52.9829189 * fract(dot(frag.xy, vec2<f32>(0.06711056, 0.00583715))));
            var sum: f32 = 0.0;
            var cnt: f32 = 0.0;
            for (var i: u32 = 0u; i < u.slab_steps; i = i + 1u) {
                let t = f32(i) + jitter;
                let s = sample_trilinear_3d(p0 + t * d);
                if s.y > 0.5 {
                    sum = sum + s.x;
                    cnt = cnt + 1.0;
                }
            }
            if cnt > 0.0 { v = sum / cnt; }
        }
    }

    var g: f32;
    if u.inv_span <= 0.0 {
        g = select(0.0, 1.0, v >= u.high);
    } else {
        g = clamp((v - u.low) * u.inv_span, 0.0, 1.0);
    }
    if u.invert != 0u {
        g = 1.0 - g;
    }
    if u.use_clut != 0u {
        let idx = clamp(i32(g * 255.0 + 0.5), 0, 255);
        let c = textureLoad(t_clut, vec2<i32>(idx, 0), 0);
        return vec4<f32>(c.rgb, 1.0);
    }
    return vec4<f32>(g, g, g, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct Uniforms3D {
    low: f32,
    inv_span: f32,
    high: f32,
    invert: u32,
    width: u32,
    height: u32,
    use_clut: u32,
    vol_w: u32,
    vol_h: u32,
    vol_d: u32,
    slab_mode: u32,
    slab_steps: u32,
    voxel_scale: f32,
    voxel_offset: f32,
    bg_value: f32,
    _pad0: u32,
    rect_min: [f32; 2],
    rect_size: [f32; 2],
    uv_origin: [f32; 2],
    uv_u: [f32; 2],
    uv_v: [f32; 2],
    _pad1: [f32; 2],
    vox_origin: [f32; 4],
    vox_u_step: [f32; 4],
    vox_v_step: [f32; 4],
    vox_slab_start: [f32; 4],
    vox_slab_delta: [f32; 4],
}

const VR_SHADER: &str = r#"
struct UniformsVr {
    low: f32,
    inv_span: f32,
    high: f32,
    invert: u32,
    use_clut: u32,
    vr_mip: u32,
    vol_w: u32,
    vol_h: u32,
    vol_d: u32,
    vr_shading: u32,
    voxel_scale: f32,
    voxel_offset: f32,
    rect_min: vec2<f32>,
    rect_size: vec2<f32>,
    half_ext: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    cam_fwd: vec4<f32>,
    zoom: f32,
    ambient: f32,
    diffuse: f32,
    specular: f32,
    clip_min: vec4<f32>,
    clip_max: vec4<f32>,
    bg_color: vec4<f32>,
}

@group(0) @binding(0) var vol_tex: texture_3d<i32>;
@group(0) @binding(1) var<uniform> u: UniformsVr;
@group(0) @binding(2) var clut_tex: texture_2d<f32>;
// Scissors keep/cut map (1 = keep), coarser than the volume; 1x1x1 when unused.
@group(0) @binding(3) var mask_tex: texture_3d<f32>;

fn kept(uvw: vec3<f32>) -> bool {
    let d = vec3<i32>(textureDimensions(mask_tex));
    let c = clamp(vec3<i32>(uvw * vec3<f32>(d)), vec3<i32>(0), d - vec3<i32>(1));
    return textureLoad(mask_tex, c, 0).r > 0.5;
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var out: VsOut;
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    return out;
}

fn load_voxel(ix: i32, iy: i32, iz: i32) -> f32 {
    let cx = clamp(ix, 0, i32(u.vol_w) - 1);
    let cy = clamp(iy, 0, i32(u.vol_h) - 1);
    let cz = clamp(iz, 0, i32(u.vol_d) - 1);
    let q = textureLoad(vol_tex, vec3<i32>(cx, cy, cz), 0).r;
    return f32(q) * u.voxel_scale + u.voxel_offset;
}

fn sample_bilinear_z(fx: f32, fy: f32, z: i32) -> f32 {
    let x0 = i32(floor(fx));
    let y0 = i32(floor(fy));
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let c00 = load_voxel(x0, y0, z);
    let c10 = load_voxel(x0 + 1, y0, z);
    let c01 = load_voxel(x0, y0 + 1, z);
    let c11 = load_voxel(x0 + 1, y0 + 1, z);
    return mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
}

fn sample_trilinear(uvw: vec3<f32>) -> f32 {
    let fx = uvw.x * f32(u.vol_w) - 0.5;
    let fy = uvw.y * f32(u.vol_h) - 0.5;
    let fz = uvw.z * f32(u.vol_d) - 0.5;
    let z0 = i32(floor(fz));
    let tz = fz - f32(z0);
    let c0 = sample_bilinear_z(fx, fy, z0);
    let c1 = sample_bilinear_z(fx, fy, z0 + 1);
    return mix(c0, c1, tz);
}

// Overshoot-clamped Catmull-Rom cubic interpolation along the slice axis (Z).
// Eliminates slice-boundary staircasing and corduroy stripes on anisotropic chest/abdomen/pelvis
// CTs while passing through exact cortical HU peaks on thin ribs and scapula.
fn sample_cubic_z(uvw: vec3<f32>) -> f32 {
    let fx = uvw.x * f32(u.vol_w) - 0.5;
    let fy = uvw.y * f32(u.vol_h) - 0.5;
    let fz = uvw.z * f32(u.vol_d) - 0.5;
    let z0 = i32(floor(fz));
    let t = fz - f32(z0);
    let p0 = sample_bilinear_z(fx, fy, z0 - 1);
    let p1 = sample_bilinear_z(fx, fy, z0);
    let p2 = sample_bilinear_z(fx, fy, z0 + 1);
    let p3 = sample_bilinear_z(fx, fy, z0 + 2);
    let t2 = t * t;
    let t3 = t2 * t;
    let v = 0.5 * (
        (2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3
    );
    let lo_mid = min(p1, p2);
    let hi_mid = max(p1, p2);
    let allow_hi = hi_mid + 0.25 * max(hi_mid - max(p0, p3), 0.0);
    let allow_lo = lo_mid - 0.20 * max(min(p0, p3) - lo_mid, 0.0);
    return clamp(v, allow_lo, allow_hi);
}

fn sample_vol(uvw: vec3<f32>, aniso_z: bool) -> f32 {
    if (aniso_z) {
        return sample_cubic_z(uvw);
    }
    return sample_trilinear(uvw);
}

fn intersect_box(ro: vec3<f32>, rd: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>) -> vec2<f32> {
    let inv_rd = 1.0 / select(rd, vec3<f32>(1e-6), abs(rd) < vec3<f32>(1e-6));
    let t0 = (bmin - ro) * inv_rd;
    let t1 = (bmax - ro) * inv_rd;
    let tmin = max(max(min(t0.x, t1.x), min(t0.y, t1.y)), min(t0.z, t1.z));
    let tmax = min(min(max(t0.x, t1.x), max(t0.y, t1.y)), max(t0.z, t1.z));
    return vec2<f32>(tmin, tmax);
}

fn sample_gradient(uvw: vec3<f32>, aniso_z: bool) -> vec3<f32> {
    let dims = vec3<f32>(f32(u.vol_w), f32(u.vol_h), f32(u.vol_d));
    let two_ext = max(2.0 * u.half_ext.xyz, vec3<f32>(1e-5));
    let phys_step = max(two_ext / max(dims, vec3<f32>(1.0)), vec3<f32>(1e-5));
    let min_step = min(phys_step.x, min(phys_step.y, phys_step.z));
    // Compact 0.65-voxel kernel stays inside a single cortical wall of thin 1.5 mm ribs and
    // scapula (instead of straddling both cortices) and gently matches physical spacing on
    // thicker-slice chest/abdomen CTs so curved bones shade without slice-boundary stripes.
    let h_vox = vec3<f32>(
        select(0.65, clamp(phys_step.z / phys_step.x * 0.45, 0.65, 1.5), aniso_z),
        select(0.65, clamp(phys_step.z / phys_step.y * 0.45, 0.65, 1.5), aniso_z),
        0.65
    );
    let h = h_vox / max(dims, vec3<f32>(1.0));
    let gx = sample_vol(uvw + vec3<f32>(h.x, 0.0, 0.0), aniso_z)
           - sample_vol(uvw - vec3<f32>(h.x, 0.0, 0.0), aniso_z);
    let gy = sample_vol(uvw + vec3<f32>(0.0, h.y, 0.0), aniso_z)
           - sample_vol(uvw - vec3<f32>(0.0, h.y, 0.0), aniso_z);
    let gz = sample_vol(uvw + vec3<f32>(0.0, 0.0, h.z), aniso_z)
           - sample_vol(uvw - vec3<f32>(0.0, 0.0, h.z), aniso_z);
    // Normalize back to the standard 2-voxel physical derivative scale.
    let h_phys = max(h * two_ext, vec3<f32>(1e-5));
    return vec3<f32>(gx, gy, gz) * (min_step / h_phys);
}

fn sample_tf(t_in: f32) -> vec4<f32> {
    var t = clamp(t_in, 0.0, 1.0);
    if (u.invert != 0u) {
        t = 1.0 - t;
    }
    let fidx = t * 255.0;
    let i0 = i32(floor(fidx));
    let i1 = min(i0 + 1, 255);
    let frac = fidx - f32(i0);
    let c0 = textureLoad(clut_tex, vec2<i32>(i0, 0), 0);
    let c1 = textureLoad(clut_tex, vec2<i32>(i1, 0), 0);
    return mix(c0, c1, frac);
}

fn map_mip_color(t_in: f32) -> vec3<f32> {
    var t = clamp(t_in, 0.0, 1.0);
    if (u.invert != 0u) {
        t = 1.0 - t;
    }
    if (u.use_clut != 0u) {
        let idx = i32(round(t * 255.0));
        return textureLoad(clut_tex, vec2<i32>(idx, 0), 0).rgb;
    }
    return vec3<f32>(t, t, t);
}

fn load_vr_voxel_perm_kept(
    axis: i32,
    ka: i32,
    ku: i32,
    kv: i32,
    dims: vec3<f32>,
    cmin: vec3<f32>,
    cmax: vec3<f32>,
) -> vec2<f32> {
    var x: i32;
    var y: i32;
    var z: i32;
    if (axis == 0) {
        x = ka;
        y = ku;
        z = kv;
    } else if (axis == 1) {
        x = ku;
        y = ka;
        z = kv;
    } else {
        x = ku;
        y = kv;
        z = ka;
    }
    if (x < 0 || y < 0 || z < 0 || x >= i32(u.vol_w) || y >= i32(u.vol_h) || z >= i32(u.vol_d)) {
        return vec2<f32>(0.0, 0.0);
    }
    let uvw = (vec3<f32>(f32(x), f32(y), f32(z)) + vec3<f32>(0.5)) / dims;
    if (uvw.x < cmin.x || uvw.y < cmin.y || uvw.z < cmin.z
        || uvw.x > cmax.x || uvw.y > cmax.y || uvw.z > cmax.z)
    {
        return vec2<f32>(0.0, 0.0);
    }
    if (!kept(uvw)) {
        return vec2<f32>(0.0, 0.0);
    }
    let q = textureLoad(vol_tex, vec3<i32>(x, y, z), 0).r;
    return vec2<f32>(f32(q) * u.voxel_scale + u.voxel_offset, 1.0);
}

fn keys65_seg_max(q0: f32, q1: f32, q2: f32, q3: f32, best: f32) -> f32 {
    let c25 = -0.09140625 * q0 + 0.87421875 * q1 + 0.24765625 * q2 - 0.03046875 * q3;
    let c50 = -0.08125 * (q0 + q3) + 0.58125 * (q1 + q2);
    let c75 = -0.03046875 * q0 + 0.24765625 * q1 + 0.87421875 * q2 - 0.09140625 * q3;
    let hi_mid = max(q1, q2);
    let allow_hi = hi_mid + 0.20 * max(hi_mid - max(q0, q3), 0.0);
    return max(best, min(max(c25, max(c50, c75)), allow_hi));
}

fn refine_vr_corner(
    axis: i32,
    kp: i32,
    k_first: i32,
    k_last: i32,
    iu: i32,
    iv: i32,
    su: f32,
    sv: f32,
    cur: f32,
    dims: vec3<f32>,
    cmin: vec3<f32>,
    cmax: vec3<f32>,
) -> f32 {
    if (k_last - k_first < 3) {
        return cur;
    }
    var q: array<f32, 5>;
    var ok: array<bool, 5>;
    q[2] = cur;
    ok[2] = true;
    for (var qi: i32 = 0; qi < 5; qi = qi + 1) {
        if (qi == 2) {
            continue;
        }
        let kk = kp + (qi - 2);
        if (kk >= k_first && kk <= k_last) {
            let fk = f32(kk);
            let s = load_vr_voxel_perm_kept(
                axis,
                kk,
                iu + i32(floor(fk * su + 0.5)),
                iv + i32(floor(fk * sv + 0.5)),
                dims,
                cmin,
                cmax,
            );
            q[qi] = s.x;
            ok[qi] = s.y > 0.5;
        } else {
            q[qi] = 0.0;
            ok[qi] = false;
        }
    }
    var out = cur;
    if (ok[0] && ok[1] && ok[2] && ok[3]) {
        out = keys65_seg_max(q[0], q[1], q[2], q[3], out);
    }
    if (ok[1] && ok[2] && ok[3] && ok[4]) {
        out = keys65_seg_max(q[1], q[2], q[3], q[4], out);
    }
    return out;
}

// Single-pass 4-corner Global Shear-Warp 3D MIP + 1D Keys-0.65 peak recovery.
// Eliminates concentric contour banding on curved ribs, scapula, and thin vessels at all
// viewing angles and slice thicknesses while respecting 3D crop planes and sculpt masks.
fn sample_vr_mip_shear_warp(
    p_start: vec3<f32>,
    p_end: vec3<f32>,
    dims: vec3<f32>,
    cmin: vec3<f32>,
    cmax: vec3<f32>,
) -> f32 {
    let diff = p_end - p_start;
    let ad = abs(diff);
    var axis: i32 = 2;
    var pa_a: f32 = p_start.z;
    var pb_a: f32 = p_end.z;
    var pa_u: f32 = p_start.x;
    var pb_u: f32 = p_end.x;
    var pa_v: f32 = p_start.y;
    var pb_v: f32 = p_end.y;
    var dim_a: i32 = i32(u.vol_d);
    if (ad.x >= ad.y && ad.x >= ad.z) {
        axis = 0;
        pa_a = p_start.x;
        pb_a = p_end.x;
        pa_u = p_start.y;
        pb_u = p_end.y;
        pa_v = p_start.z;
        pb_v = p_end.z;
        dim_a = i32(u.vol_w);
    } else if (ad.y >= ad.z) {
        axis = 1;
        pa_a = p_start.y;
        pb_a = p_end.y;
        pa_u = p_start.x;
        pb_u = p_end.x;
        pa_v = p_start.z;
        pb_v = p_end.z;
        dim_a = i32(u.vol_h);
    }

    if (abs(pb_a - pa_a) < 1e-5) {
        return -1e9;
    }
    if (pa_a > pb_a) {
        let ta_tmp = pa_a; pa_a = pb_a; pb_a = ta_tmp;
        let tu_tmp = pa_u; pa_u = pb_u; pb_u = tu_tmp;
        let tv_tmp = pa_v; pa_v = pb_v; pb_v = tv_tmp;
    }

    let da = pb_a - pa_a;
    let su = (pb_u - pa_u) / da;
    let sv = (pb_v - pa_v) / da;

    let a_lo = max(pa_a, 0.0);
    let a_hi = min(pb_a, f32(dim_a - 1));
    if (a_hi < a_lo) {
        return -1e9;
    }

    let u_zero = pa_u - pa_a * su;
    let v_zero = pa_v - pa_a * sv;
    let u0 = i32(floor(u_zero));
    let v0 = i32(floor(v_zero));
    let tu = u_zero - f32(u0);
    let tv = v_zero - f32(v0);

    let k_first = i32(ceil(a_lo));
    let k_last = i32(floor(a_hi));

    var m00: f32 = -1e30;
    var m10: f32 = -1e30;
    var m01: f32 = -1e30;
    var m11: f32 = -1e30;
    var bk00: i32 = k_first;
    var bk10: i32 = k_first;
    var bk01: i32 = k_first;
    var bk11: i32 = k_first;
    var h00: bool = false;
    var h10: bool = false;
    var h01: bool = false;
    var h11: bool = false;

    for (var k: i32 = k_first; k <= k_last; k = k + 1) {
        let fk = f32(k);
        let uu0 = u0 + i32(floor(fk * su + 0.5));
        let vv0 = v0 + i32(floor(fk * sv + 0.5));

        let c00 = load_vr_voxel_perm_kept(axis, k, uu0, vv0, dims, cmin, cmax);
        if (c00.y > 0.5) {
            if (!h00 || c00.x > m00) {
                m00 = c00.x;
                bk00 = k;
                h00 = true;
            }
        }
        let c10 = load_vr_voxel_perm_kept(axis, k, uu0 + 1, vv0, dims, cmin, cmax);
        if (c10.y > 0.5) {
            if (!h10 || c10.x > m10) {
                m10 = c10.x;
                bk10 = k;
                h10 = true;
            }
        }
        let c01 = load_vr_voxel_perm_kept(axis, k, uu0, vv0 + 1, dims, cmin, cmax);
        if (c01.y > 0.5) {
            if (!h01 || c01.x > m01) {
                m01 = c01.x;
                bk01 = k;
                h01 = true;
            }
        }
        let c11 = load_vr_voxel_perm_kept(axis, k, uu0 + 1, vv0 + 1, dims, cmin, cmax);
        if (c11.y > 0.5) {
            if (!h11 || c11.x > m11) {
                m11 = c11.x;
                bk11 = k;
                h11 = true;
            }
        }
    }

    if (h00) { m00 = refine_vr_corner(axis, bk00, k_first, k_last, u0,     v0,     su, sv, m00, dims, cmin, cmax); }
    if (h10) { m10 = refine_vr_corner(axis, bk10, k_first, k_last, u0 + 1, v0,     su, sv, m10, dims, cmin, cmax); }
    if (h01) { m01 = refine_vr_corner(axis, bk01, k_first, k_last, u0,     v0 + 1, su, sv, m01, dims, cmin, cmax); }
    if (h11) { m11 = refine_vr_corner(axis, bk11, k_first, k_last, u0 + 1, v0 + 1, su, sv, m11, dims, cmin, cmax); }

    for (var ei: i32 = 0; ei < 2; ei = ei + 1) {
        let a_end = select(a_lo, a_hi, ei == 1);
        let ka0 = i32(floor(a_end));
        let ka1 = min(ka0 + 1, dim_a - 1);
        let ta = a_end - f32(ka0);
        let uu0_0 = u0 + i32(floor(f32(ka0) * su + 0.5));
        let vv0_0 = v0 + i32(floor(f32(ka0) * sv + 0.5));
        let uu0_1 = u0 + i32(floor(f32(ka1) * su + 0.5));
        let vv0_1 = v0 + i32(floor(f32(ka1) * sv + 0.5));

        let e00_0 = load_vr_voxel_perm_kept(axis, ka0, uu0_0, vv0_0, dims, cmin, cmax);
        let e00_1 = load_vr_voxel_perm_kept(axis, ka1, uu0_1, vv0_1, dims, cmin, cmax);
        if (e00_0.y > 0.5 && e00_1.y > 0.5) {
            let ce = mix(e00_0.x, e00_1.x, ta);
            m00 = select(max(m00, ce), ce, !h00);
            h00 = true;
        }
        let e10_0 = load_vr_voxel_perm_kept(axis, ka0, uu0_0 + 1, vv0_0, dims, cmin, cmax);
        let e10_1 = load_vr_voxel_perm_kept(axis, ka1, uu0_1 + 1, vv0_1, dims, cmin, cmax);
        if (e10_0.y > 0.5 && e10_1.y > 0.5) {
            let ce = mix(e10_0.x, e10_1.x, ta);
            m10 = select(max(m10, ce), ce, !h10);
            h10 = true;
        }
        let e01_0 = load_vr_voxel_perm_kept(axis, ka0, uu0_0, vv0_0 + 1, dims, cmin, cmax);
        let e01_1 = load_vr_voxel_perm_kept(axis, ka1, uu0_1, vv0_1 + 1, dims, cmin, cmax);
        if (e01_0.y > 0.5 && e01_1.y > 0.5) {
            let ce = mix(e01_0.x, e01_1.x, ta);
            m01 = select(max(m01, ce), ce, !h01);
            h01 = true;
        }
        let e11_0 = load_vr_voxel_perm_kept(axis, ka0, uu0_0 + 1, vv0_0 + 1, dims, cmin, cmax);
        let e11_1 = load_vr_voxel_perm_kept(axis, ka1, uu0_1 + 1, vv0_1 + 1, dims, cmin, cmax);
        if (e11_0.y > 0.5 && e11_1.y > 0.5) {
            let ce = mix(e11_0.x, e11_1.x, ta);
            m11 = select(max(m11, ce), ce, !h11);
            h11 = true;
        }
    }

    let w00 = select(0.0, (1.0 - tu) * (1.0 - tv), h00);
    let w10 = select(0.0, tu * (1.0 - tv), h10);
    let w01 = select(0.0, (1.0 - tu) * tv, h01);
    let w11 = select(0.0, tu * tv, h11);
    let wsum = w00 + w10 + w01 + w11;
    if (wsum <= 1e-6) {
        return -1e9;
    }
    return (select(0.0, m00, h00) * w00
        + select(0.0, m10, h10) * w10
        + select(0.0, m01, h01) * w01
        + select(0.0, m11, h11) * w11) / wsum;
}

@fragment
fn fs_main(@builtin(position) frag_pos: vec4<f32>) -> @location(0) vec4<f32> {
    let ndc = (frag_pos.xy - u.rect_min) / u.rect_size;
    if (ndc.x < 0.0 || ndc.x > 1.0 || ndc.y < 0.0 || ndc.y > 1.0) {
        discard;
    }
    let aspect = u.rect_size.x / max(u.rect_size.y, 1.0);
    let sx = (ndc.x * 2.0 - 1.0) * aspect / max(u.zoom, 0.1);
    let sy = -(ndc.y * 2.0 - 1.0) / max(u.zoom, 0.1);

    // Orthographic ray-casting from camera plane at distance 1.5
    let ro = u.cam_right.xyz * (sx * 0.65) + u.cam_up.xyz * (sy * 0.65) - u.cam_fwd.xyz * 1.5;
    let rd = normalize(u.cam_fwd.xyz);

    let ext = u.half_ext.xyz;
    let cmin = clamp(u.clip_min.xyz, vec3<f32>(0.0), vec3<f32>(0.99));
    let cmax = clamp(u.clip_max.xyz, cmin + vec3<f32>(0.01), vec3<f32>(1.0));
    let bmin = mix(-ext, ext, cmin);
    let bmax = mix(-ext, ext, cmax);
    let hit = intersect_box(ro, rd, bmin, bmax);
    let t_start = max(hit.x, 0.0);
    let t_end = hit.y;
    if (t_end <= t_start) {
        return vec4<f32>(u.bg_color.rgb, 1.0);
    }

    let inv_two_ext = 1.0 / max(2.0 * ext, vec3<f32>(1e-5));
    let dims = vec3<f32>(f32(u.vol_w), f32(u.vol_h), f32(u.vol_d));
    let phys_step = max(2.0 * ext / max(dims, vec3<f32>(1.0)), vec3<f32>(1e-5));
    let aniso_z = phys_step.z > max(phys_step.x, phys_step.y) * 1.25;
    // Dense sub-voxel step size (~0.35 voxel, up to 1536 steps for large chest/abdomen/TAP CTs)
    // + Interleaved Gradient Noise jitter eliminates concentric wood-grain rings on torso bones
    // while keeping sutures and fractures crisp (offscreen-cached so idle GPU stays 0%).
    let vox_per_unit = max(length(rd * inv_two_ext * dims), 1.0);
    let target_dt = 0.35 / vox_per_unit;
    let steps = clamp(i32(ceil((t_end - t_start) / target_dt)), 160, 1536);
    let dt = (t_end - t_start) / f32(steps);
    let jitter = fract(52.9829189 * fract(dot(frag_pos.xy, vec2<f32>(0.06711056, 0.00583715))));

    if (u.vr_mip != 0u) {
        let p_start_v = ((ro + rd * t_start) + ext) * inv_two_ext * dims - vec3<f32>(0.5);
        let p_end_v = ((ro + rd * t_end) + ext) * inv_two_ext * dims - vec3<f32>(0.5);
        let max_v = sample_vr_mip_shear_warp(p_start_v, p_end_v, dims, cmin, cmax);
        let norm = clamp((max_v - u.low) * u.inv_span, 0.0, 1.0);
        let col = map_mip_color(norm);
        return vec4<f32>(col, 1.0);
    }

    var accum_rgb = vec3<f32>(0.0);
    var accum_a = 0.0;
    let density = dt * 48.0;
    let view_dir = -rd;
    let key_light = normalize(u.cam_right.xyz * 0.28 + u.cam_up.xyz * 0.42 + view_dir * 0.86);
    let cin_sample = u32(round(max(u.bg_color.w, 0.0)));
    let cinematic = cin_sample > 0u;
    var rng_state: u32 = (u32(frag_pos.x) * 1973u) ^ (u32(frag_pos.y) * 9277u) ^ (cin_sample * 26699u) ^ 0x9e3779b9u;
    // PCG step matching IsiX 6.1.5 VolumeMetalRenderer::uniformSample
    var ray_jitter = jitter;
    if (cinematic) {
        rng_state = rng_state * 747796405u + 2891336453u;
        let w0 = ((rng_state >> ((rng_state >> 28u) + 4u)) ^ rng_state) * 277803737u;
        ray_jitter = f32(((w0 >> 22u) ^ w0) >> 8u) * (1.0 / 16777216.0);
    }
    var prev_t = t_start;
    var prev_tf_a = 0.0;
    for (var i = 0; i < steps; i = i + 1) {
        let t = t_start + (f32(i) + ray_jitter) * dt;
        let p = ro + rd * t;
        let uvw = (p + ext) * inv_two_ext;
        if (!kept(uvw)) {
            prev_t = t;
            prev_tf_a = 0.0;
            continue;
        }
        let val = sample_vol(uvw, aniso_z);
        let norm = clamp((val - u.low) * u.inv_span, 0.0, 1.0);
        let tf = sample_tf(norm);
        let a = 1.0 - pow(max(1.0 - tf.a, 0.0), density);
        if (tf.a > 0.004 && a > 0.0004) {
            // Refine the surface-crossing position on first entry into opaque bone/tissue
            // so thin curved ribs and scapula evaluate normals on their outer cortical wall.
            var shade_p = p;
            var shade_uvw = uvw;
            if (prev_tf_a < 0.04 && tf.a > 0.08 && i > 0) {
                var lo_t = prev_t;
                var hi_t = t;
                let target_a = min(tf.a * 0.5, 0.14);
                for (var b = 0; b < 3; b = b + 1) {
                    let mid_t = 0.5 * (lo_t + hi_t);
                    let mid_uvw = (ro + rd * mid_t + ext) * inv_two_ext;
                    let mid_v = sample_vol(mid_uvw, aniso_z);
                    let mid_a = sample_tf(clamp((mid_v - u.low) * u.inv_span, 0.0, 1.0)).a;
                    if (mid_a >= target_a) {
                        hi_t = mid_t;
                    } else {
                        lo_t = mid_t;
                    }
                }
                shade_p = ro + rd * hi_t;
                shade_uvw = (shade_p + ext) * inv_two_ext;
            }
            var sample_rgb = tf.rgb;
            if (cinematic) {
                // Single-scattering extended area light source above & left of camera (IsiX 6.1.5).
                rng_state = rng_state * 747796405u + 2891336453u;
                let w1 = ((rng_state >> ((rng_state >> 28u) + 4u)) ^ rng_state) * 277803737u;
                let u1 = f32(((w1 >> 22u) ^ w1) >> 8u) * (1.0 / 16777216.0);
                rng_state = rng_state * 747796405u + 2891336453u;
                let w2 = ((rng_state >> ((rng_state >> 28u) + 4u)) ^ rng_state) * 277803737u;
                let u2 = f32(((w2 >> 22u) ^ w2) >> 8u) * (1.0 / 16777216.0);
                let angle = 6.2831853 * u1;
                let rad = 0.32 * sqrt(u2);
                let light = normalize(
                    view_dir + (-0.65 + rad * cos(angle)) * u.cam_right.xyz
                    + (0.85 + rad * sin(angle)) * u.cam_up.xyz
                );
                let g = sample_gradient(shade_uvw, aniso_z);
                let g_len = length(g);
                var diff_c = 0.0;
                var spec_c = 0.0;
                if (g_len > 8.0) {
                    var n = -g / g_len;
                    if (dot(n, view_dir) < 0.0) {
                        n = -n;
                    }
                    diff_c = max(dot(n, light), 0.0);
                    let half_vec = normalize(light + view_dir);
                    spec_c = pow(max(dot(n, half_vec), 0.0), 32.0) * smoothstep(20.0, 140.0, g_len);
                }
                var vis = 1.0;
                let shadow_dt = 1.9 / vox_per_unit;
                let shadow_dens = shadow_dt * 42.0;
                for (var si = 1; si <= 32; si = si + 1) {
                    let sp = shade_p + light * (f32(si) * shadow_dt);
                    let suvw = (sp + ext) * inv_two_ext;
                    if (any(suvw < cmin) || any(suvw > cmax)) {
                        break;
                    }
                    if (!kept(suvw)) {
                        continue;
                    }
                    let sv = sample_trilinear(suvw);
                    let sa = sample_tf(clamp((sv - u.low) * u.inv_span, 0.0, 1.0)).a;
                    if (sa > 0.005) {
                        vis = vis * pow(max(1.0 - sa, 0.0), shadow_dens);
                        if (vis < 0.005) {
                            break;
                        }
                    }
                }
                let illum = 0.18 + vis * (0.25 + 0.85 * diff_c);
                sample_rgb = clamp(tf.rgb * illum + vec3<f32>(u.specular * 0.45 * vis * spec_c), vec3<f32>(0.0), vec3<f32>(1.0));
            } else if (u.vr_shading != 0u && tf.a > 0.025) {
                let g = sample_gradient(shade_uvw, aniso_z);
                let g_len = length(g);
                if (g_len > 8.0) {
                    var n = -g / g_len;
                    if (dot(n, view_dir) < 0.0) {
                        n = -n;
                    }
                    let diff_key = max(dot(n, key_light), 0.0);
                    let diff_head = max(dot(n, view_dir), 0.0);
                    var diff = diff_key * 0.72 + diff_head * 0.28;
                    // 1-tap directional crevice occlusion (VTK/Slicer-style suture & fracture depth)
                    var ao = 1.0;
                    if (tf.a > 0.12) {
                        let ao_step = key_light * (2.75 / vox_per_unit) * inv_two_ext;
                        let v_occ = sample_vol(clamp(shade_uvw + ao_step, vec3<f32>(0.0), vec3<f32>(1.0)), aniso_z);
                        let occ_a = sample_tf(clamp((v_occ - u.low) * u.inv_span, 0.0, 1.0)).a;
                        ao = 1.0 - 0.50 * occ_a;
                        diff = diff * ao;
                    }
                    let half_vec = normalize(key_light + view_dir);
                    let spec = pow(max(dot(n, half_vec), 0.0), 32.0) * ao;
                    let lit = tf.rgb * (u.ambient * (0.65 + 0.35 * ao) + u.diffuse * diff) + vec3<f32>(u.specular * spec);
                    let grad_w = smoothstep(20.0, 140.0, g_len);
                    sample_rgb = mix(tf.rgb, clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), grad_w);
                }
            }
            accum_rgb = accum_rgb + (1.0 - accum_a) * sample_rgb * a;
            accum_a = accum_a + (1.0 - accum_a) * a;
            if (accum_a >= 0.985) {
                break;
            }
        }
        prev_t = t;
        prev_tf_a = tf.a;
    }
    let final_rgb = accum_rgb + (1.0 - accum_a) * u.bg_color.rgb;
    let out_a = select(1.0, 1.0 / f32(cin_sample), cinematic);
    return vec4<f32>(final_rgb, out_a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct UniformsVr {
    low: f32,
    inv_span: f32,
    high: f32,
    invert: u32,
    use_clut: u32,
    vr_mip: u32,
    vol_w: u32,
    vol_h: u32,
    vol_d: u32,
    vr_shading: u32,
    voxel_scale: f32,
    voxel_offset: f32,
    rect_min: [f32; 2],
    rect_size: [f32; 2],
    half_ext: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    cam_fwd: [f32; 4],
    zoom: f32,
    ambient: f32,
    diffuse: f32,
    specular: f32,
    clip_min: [f32; 4],
    clip_max: [f32; 4],
    bg_color: [f32; 4],
}

struct UploadedSlice {
    key: SliceKey,
    view: wgpu::TextureView,
}

struct UploadedVolume {
    gpu_id: u64,
    view: wgpu::TextureView,
}

struct ViewportGpuSlot {
    uniform_buf: wgpu::Buffer,
    clut_tex: wgpu::Texture,
    clut_view: wgpu::TextureView,
    bind_group: Option<wgpu::BindGroup>,
    bound_slice: Option<SliceKey>,
    uploaded_clut: Option<ColorLookupTable>,
}

struct ViewportGpu3DSlot {
    uniform_buf: wgpu::Buffer,
    clut_tex: wgpu::Texture,
    clut_view: wgpu::TextureView,
    bind_group: Option<wgpu::BindGroup>,
    bound_volume: Option<u64>,
    uploaded_clut: Option<ColorLookupTable>,
    uploaded_vr_lut_hash: Option<u64>,
    uploaded_vr_mode: Option<bool>,
    /// The scissors map on the GPU and which version it holds (0 = none).
    mask: Option<(wgpu::Texture, wgpu::TextureView)>,
    uploaded_mask: Option<u64>,
    /// Offscreen cached VR render target so idle/hover frames blit in 1 quad with 0 ray-marching.
    vr_cache: Option<(wgpu::Texture, wgpu::TextureView, u32, u32)>,
    vr_cache_key: Option<u64>,
    vr_blit_buf: Option<wgpu::Buffer>,
    vr_blit_bg: Option<wgpu::BindGroup>,
}

const SHADER_VR_BLIT: &str = r#"
struct BlitUniforms {
    rect_min: vec2<f32>,
    rect_size: vec2<f32>,
}

@group(0) @binding(0) var t_vr: texture_2d<f32>;
@group(0) @binding(1) var s_vr: sampler;
@group(0) @binding(2) var<uniform> u: BlitUniforms;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    return vec4<f32>(pos[idx], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) frag_pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = (frag_pos.xy - u.rect_min) / u.rect_size;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        discard;
    }
    let rgb = textureSample(t_vr, s_vr, uv).rgb;
    return vec4<f32>(rgb, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct BlitUniforms {
    rect_min: [f32; 2],
    rect_size: [f32; 2],
}

fn upload_clut_if_changed(
    queue: &wgpu::Queue,
    clut_tex: &wgpu::Texture,
    uploaded_clut: &mut Option<ColorLookupTable>,
    clut: Option<&ColorLookupTable>,
) {
    if let Some(clut) = clut
        && uploaded_clut.as_ref() != Some(clut)
    {
        let mut rgba = [0u8; 256 * 4];
        for i in 0..256 {
            rgba[i * 4] = clut.red[i];
            rgba[i * 4 + 1] = clut.green[i];
            rgba[i * 4 + 2] = clut.blue[i];
            rgba[i * 4 + 3] = 255;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: clut_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256 * 4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 256,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        *uploaded_clut = Some(clut.clone());
    }
}

fn create_clut_texture(device: &wgpu::Device) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rdicom-slice-clut"),
        size: wgpu::Extent3d {
            width: 256,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

struct Resources {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    pipeline_3d: wgpu::RenderPipeline,
    layout_3d: wgpu::BindGroupLayout,
    layout_vr: wgpu::BindGroupLayout,
    pipeline_vr: wgpu::RenderPipeline,
    pipeline_vr_cinematic: wgpu::RenderPipeline,
    layout_vr_blit: wgpu::BindGroupLayout,
    pipeline_vr_blit: wgpu::RenderPipeline,
    vr_blit_sampler: wgpu::Sampler,
    slices: Vec<UploadedSlice>,
    volumes: Vec<UploadedVolume>,
    slots: HashMap<usize, ViewportGpuSlot>,
    slots_3d: HashMap<usize, ViewportGpu3DSlot>,
    slots_vr: HashMap<usize, ViewportGpu3DSlot>,
}

impl Resources {
    fn get_or_upload_slice(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: SliceKey,
        width: u32,
        height: u32,
        pixels: &[f32],
    ) {
        if let Some(pos) = self.slices.iter().position(|s| s.key == key) {
            let entry = self.slices.remove(pos);
            self.slices.push(entry);
            return;
        }

        while self.slices.len() >= MAX_CACHED_TEXTURES {
            let evicted = self.slices.remove(0);
            for slot in self.slots.values_mut() {
                if slot.bound_slice == Some(evicted.key) {
                    slot.bind_group = None;
                    slot.bound_slice = None;
                }
            }
        }

        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rdicom-slice-r32f"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bytes: &[u8] =
            unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), pixels.len() * 4) };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            size,
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.slices.push(UploadedSlice { key, view });
    }

    fn get_or_upload_volume(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vol: &Volume3D,
    ) {
        if let Some(pos) = self.volumes.iter().position(|v| v.gpu_id == vol.gpu_id) {
            let entry = self.volumes.remove(pos);
            self.volumes.push(entry);
            return;
        }

        while self.volumes.len() >= MAX_CACHED_VOLUMES {
            let evicted = self.volumes.remove(0);
            for slot in self.slots_3d.values_mut().chain(self.slots_vr.values_mut()) {
                if slot.bound_volume == Some(evicted.gpu_id) {
                    slot.bind_group = None;
                    slot.bound_volume = None;
                }
            }
        }

        let size = wgpu::Extent3d {
            width: vol.width as u32,
            height: vol.height as u32,
            depth_or_array_layers: vol.depth as u32,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rdicom-volume-r16s"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::R16Sint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(vol.voxels.as_ptr().cast::<u8>(), vol.voxels.len() * 2)
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(vol.width as u32 * 2),
                rows_per_image: Some(vol.height as u32),
            },
            size,
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.volumes.push(UploadedVolume {
            gpu_id: vol.gpu_id,
            view,
        });
    }
}

/// Installs the wgpu slice shader pipeline at startup and returns GPU limits.
pub fn install(cc: &eframe::CreationContext<'_>) -> Option<GpuInfo> {
    let rs = cc.wgpu_render_state.as_ref()?;
    let device = &rs.device;

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rdicom-slice"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });

    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("rdicom-slice-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rdicom-slice-pl"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("rdicom-slice-rp"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(rs.target_format.into())],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    let shader_3d = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rdicom-volume-mpr"),
        source: wgpu::ShaderSource::Wgsl(SHADER_3D.into()),
    });

    let layout_3d = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("rdicom-volume-mpr-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Sint,
                    view_dimension: wgpu::TextureViewDimension::D3,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    });

    let pipeline_layout_3d = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rdicom-volume-mpr-pl"),
        bind_group_layouts: &[Some(&layout_3d)],
        immediate_size: 0,
    });

    let pipeline_3d = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("rdicom-volume-mpr-rp"),
        layout: Some(&pipeline_layout_3d),
        vertex: wgpu::VertexState {
            module: &shader_3d,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader_3d,
            entry_point: Some("fs_main"),
            targets: &[Some(rs.target_format.into())],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    let shader_vr = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rdicom-volume-vr"),
        source: wgpu::ShaderSource::Wgsl(VR_SHADER.into()),
    });
    // As the MPR layout, plus the scissors map.
    let tex_entry = |binding: u32, sample_type: wgpu::TextureSampleType, dim: wgpu::TextureViewDimension| {
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type, view_dimension: dim, multisampled: false },
            count: None,
        }
    };
    let layout_vr = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("rdicom-volume-vr-bgl"),
        entries: &[
            tex_entry(0, wgpu::TextureSampleType::Sint, wgpu::TextureViewDimension::D3),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            tex_entry(2, wgpu::TextureSampleType::Float { filterable: false }, wgpu::TextureViewDimension::D2),
            tex_entry(3, wgpu::TextureSampleType::Float { filterable: false }, wgpu::TextureViewDimension::D3),
        ],
    });
    let pipeline_layout_vr = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rdicom-volume-vr-pl"),
        bind_group_layouts: &[Some(&layout_vr)],
        immediate_size: 0,
    });
    let pipeline_vr = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("rdicom-volume-vr-rp"),
        layout: Some(&pipeline_layout_vr),
        vertex: wgpu::VertexState {
            module: &shader_vr,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader_vr,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let pipeline_vr_cinematic = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("rdicom-volume-vr-cinematic-rp"),
        layout: Some(&pipeline_layout_vr),
        vertex: wgpu::VertexState {
            module: &shader_vr,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader_vr,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    let shader_vr_blit = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rdicom-vr-blit-shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER_VR_BLIT.into()),
    });
    let layout_vr_blit = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("rdicom-vr-blit-layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pl_vr_blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rdicom-vr-blit-pl-layout"),
        bind_group_layouts: &[Some(&layout_vr_blit)],
        immediate_size: 0,
    });
    let pipeline_vr_blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("rdicom-vr-blit-pipeline"),
        layout: Some(&pl_vr_blit_layout),
        vertex: wgpu::VertexState {
            module: &shader_vr_blit,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader_vr_blit,
            entry_point: Some("fs_main"),
            targets: &[Some(rs.target_format.into())],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let vr_blit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("rdicom-vr-blit-sampler"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let limits = device.limits();
    let max_texture = limits.max_texture_dimension_2d;
    let max_texture_3d = limits.max_texture_dimension_3d;

    rs.renderer
        .write()
        .callback_resources
        .insert(Resources {
            pipeline,
            layout,
            pipeline_3d,
            layout_3d,
            layout_vr,
            pipeline_vr,
            pipeline_vr_cinematic,
            layout_vr_blit,
            pipeline_vr_blit,
            vr_blit_sampler,
            slices: Vec::with_capacity(MAX_CACHED_TEXTURES),
            volumes: Vec::with_capacity(MAX_CACHED_VOLUMES),
            slots: HashMap::new(),
            slots_3d: HashMap::new(),
            slots_vr: HashMap::new(),
        });
    Some(GpuInfo {
        max_texture,
        max_texture_3d,
    })
}

/// UV mapping from screen quad `[0,1]^2` into normalized slice texel coordinates `[0,1]^2`.
#[derive(Clone, Copy, Debug)]
pub struct QuadUvMapping {
    pub origin: [f32; 2],
    pub u: [f32; 2],
    pub v: [f32; 2],
}

impl Default for QuadUvMapping {
    fn default() -> Self {
        Self {
            origin: [0.0, 0.0],
            u: [1.0, 0.0],
            v: [0.0, 1.0],
        }
    }
}

impl QuadUvMapping {
    /// Computes the UV mapping for an in-plane clockwise rotation (degrees) and screen X/Y flip.
    ///
    /// Matches `ImagePlaneCoordinates::corrected_orientation` and `PixelTransform::from_view`:
    /// clockwise rotation is applied first, then screen-space horizontal/vertical flips (equivalently
    /// flipping first and reversing rotation when exactly one flip is active).
    pub fn from_orientation(rotation_degrees: f32, x_flipped: bool, y_flipped: bool) -> Self {
        let rad = (rotation_degrees as f64) * std::f64::consts::PI / 180.0;
        let c = rad.cos() as f32;
        let s = rad.sin() as f32;

        let sx = if x_flipped { -1.0f32 } else { 1.0f32 };
        let sy = if y_flipped { -1.0f32 } else { 1.0f32 };

        let u = [sx * c, -sx * s];
        let v = [sy * s, sy * c];
        let origin = [
            0.5 - 0.5 * (u[0] + v[0]),
            0.5 - 0.5 * (u[1] + v[1]),
        ];
        Self { origin, u, v }
    }
}

pub struct ImageCallback {
    pub viewport_id: usize,
    pub frame: Arc<Frame>,
    pub key: SliceKey,
    pub image_rect_px: Rect,
    pub window: Window,
    pub invert: bool,
    pub clut: Option<ColorLookupTable>,
    pub uv_map: QuadUvMapping,
    pub bilinear: bool,
}

impl ImageCallback {
    pub fn into_shape(self, clip_rect: Rect) -> Shape {
        Shape::Callback(egui_wgpu::Callback::new_paint_callback(clip_rect, self))
    }
}

impl egui_wgpu::CallbackTrait for ImageCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Pixels::Gray(ref pixels) = self.frame.pixels else {
            return Vec::new();
        };
        let Some(res) = resources.get_mut::<Resources>() else {
            return Vec::new();
        };

        res.get_or_upload_slice(
            device,
            queue,
            self.key,
            self.frame.width,
            self.frame.height,
            pixels,
        );

        let slot = res.slots.entry(self.viewport_id).or_insert_with(|| {
            let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rdicom-slice-uniform"),
                size: std::mem::size_of::<Uniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let (clut_tex, clut_view) = create_clut_texture(device);
            ViewportGpuSlot {
                uniform_buf,
                clut_tex,
                clut_view,
                bind_group: None,
                bound_slice: None,
                uploaded_clut: None,
            }
        });

        upload_clut_if_changed(
            queue,
            &slot.clut_tex,
            &mut slot.uploaded_clut,
            self.clut.as_ref(),
        );

        if (slot.bound_slice != Some(self.key) || slot.bind_group.is_none())
            && let Some(uploaded) = res.slices.iter().find(|s| s.key == self.key) {
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("rdicom-slice-bg"),
                    layout: &res.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&uploaded.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: slot.uniform_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&slot.clut_view),
                        },
                    ],
                });
                slot.bind_group = Some(bg);
                slot.bound_slice = Some(self.key);
            }

        let low = self.window.low();
        let high = self.window.high();
        let span = high - low;
        let u = Uniforms {
            low,
            inv_span: if span > 0.0 { 1.0 / span } else { 0.0 },
            high,
            invert: u32::from(self.invert),
            width: self.frame.width,
            height: self.frame.height,
            use_clut: u32::from(self.clut.is_some()),
            bilinear: u32::from(self.bilinear),
            rect_min: [self.image_rect_px.min.x, self.image_rect_px.min.y],
            rect_size: [
                self.image_rect_px.width().max(1.0),
                self.image_rect_px.height().max(1.0),
            ],
            uv_origin: self.uv_map.origin,
            uv_u: self.uv_map.u,
            uv_v: self.uv_map.v,
            _pad1: [0.0, 0.0],
        };
        queue.write_buffer(&slot.uniform_buf, 0, uniform_bytes(&u));
        Vec::new()
    }

    fn paint(
        &self,
        _info: PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        let Some(res) = resources.get::<Resources>() else {
            return;
        };
        let Some(slot) = res.slots.get(&self.viewport_id) else {
            return;
        };
        let Some(bg) = &slot.bind_group else {
            return;
        };
        render_pass.set_pipeline(&res.pipeline);
        render_pass.set_bind_group(0, bg, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

/// GPU 3D-texture MPR reslicing & windowing callback.
pub struct VolumeMprCallback {
    pub viewport_id: usize,
    pub volume: Arc<Volume3D>,
    pub geom: MprPlaneGeometry,
    pub image_rect_px: Rect,
    pub window: Window,
    pub invert: bool,
    pub clut: Option<ColorLookupTable>,
    pub uv_map: QuadUvMapping,
}

impl VolumeMprCallback {
    pub fn into_shape(self, clip_rect: Rect) -> Shape {
        Shape::Callback(egui_wgpu::Callback::new_paint_callback(clip_rect, self))
    }
}

impl egui_wgpu::CallbackTrait for VolumeMprCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = resources.get_mut::<Resources>() else {
            return Vec::new();
        };

        res.get_or_upload_volume(device, queue, &self.volume);

        let slot = res.slots_3d.entry(self.viewport_id).or_insert_with(|| {
            let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rdicom-volume-mpr-uniform"),
                size: std::mem::size_of::<Uniforms3D>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let (clut_tex, clut_view) = create_clut_texture(device);
            ViewportGpu3DSlot {
                uniform_buf,
                clut_tex,
                clut_view,
                bind_group: None,
                bound_volume: None,
                uploaded_clut: None,
                uploaded_vr_lut_hash: None,
                uploaded_vr_mode: None,
                mask: None,
                uploaded_mask: None,
                vr_cache: None,
                vr_cache_key: None,
                vr_blit_buf: None,
                vr_blit_bg: None,
            }
        });

        upload_clut_if_changed(
            queue,
            &slot.clut_tex,
            &mut slot.uploaded_clut,
            self.clut.as_ref(),
        );

        if (slot.bound_volume != Some(self.volume.gpu_id) || slot.bind_group.is_none())
            && let Some(uploaded) = res.volumes.iter().find(|v| v.gpu_id == self.volume.gpu_id)
        {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rdicom-volume-mpr-bg"),
                layout: &res.layout_3d,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&uploaded.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: slot.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&slot.clut_view),
                    },
                ],
            });
            slot.bind_group = Some(bg);
            slot.bound_volume = Some(self.volume.gpu_id);
        }

        let low = self.window.low();
        let high = self.window.high();
        let span = high - low;
        let slab_mode = match self.geom.slab_mode {
            SlabMode::Thin => 0u32,
            SlabMode::Mip => 1u32,
            SlabMode::MinIp => 2u32,
            SlabMode::Mean => 3u32,
        };
        let u = Uniforms3D {
            low,
            inv_span: if span > 0.0 { 1.0 / span } else { 0.0 },
            high,
            invert: u32::from(self.invert),
            width: self.geom.width,
            height: self.geom.height,
            use_clut: u32::from(self.clut.is_some()),
            vol_w: self.volume.width as u32,
            vol_h: self.volume.height as u32,
            vol_d: self.volume.depth as u32,
            slab_mode,
            slab_steps: self.geom.slab_steps,
            voxel_scale: self.volume.voxel_scale,
            voxel_offset: self.volume.voxel_offset,
            bg_value: self.volume.background_value(),
            _pad0: 0,
            rect_min: [self.image_rect_px.min.x, self.image_rect_px.min.y],
            rect_size: [
                self.image_rect_px.width().max(1.0),
                self.image_rect_px.height().max(1.0),
            ],
            uv_origin: self.uv_map.origin,
            uv_u: self.uv_map.u,
            uv_v: self.uv_map.v,
            _pad1: [0.0, 0.0],
            vox_origin: [
                self.geom.vox_origin[0],
                self.geom.vox_origin[1],
                self.geom.vox_origin[2],
                0.0,
            ],
            vox_u_step: [
                self.geom.vox_u_step[0],
                self.geom.vox_u_step[1],
                self.geom.vox_u_step[2],
                0.0,
            ],
            vox_v_step: [
                self.geom.vox_v_step[0],
                self.geom.vox_v_step[1],
                self.geom.vox_v_step[2],
                0.0,
            ],
            vox_slab_start: [
                self.geom.vox_slab_start[0],
                self.geom.vox_slab_start[1],
                self.geom.vox_slab_start[2],
                0.0,
            ],
            vox_slab_delta: [
                self.geom.vox_slab_delta[0],
                self.geom.vox_slab_delta[1],
                self.geom.vox_slab_delta[2],
                0.0,
            ],
        };
        queue.write_buffer(&slot.uniform_buf, 0, uniform_bytes(&u));
        Vec::new()
    }

    fn paint(
        &self,
        _info: PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        let Some(res) = resources.get::<Resources>() else {
            return;
        };
        let Some(slot) = res.slots_3d.get(&self.viewport_id) else {
            return;
        };
        let Some(bg) = &slot.bind_group else {
            return;
        };
        render_pass.set_pipeline(&res.pipeline_3d);
        render_pass.set_bind_group(0, bg, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

/// GPU 3D Volume Rendering / MIP ray-caster callback.
pub struct VolumeVrCallback {
    pub viewport_id: usize,
    pub volume: Arc<crate::volume::Volume3D>,
    pub rect_px: Rect,
    pub window: Window,
    pub invert: bool,
    pub clut: Option<ColorLookupTable>,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub vr_mip: bool,
    pub vr_tf_lut: [u8; 256 * 4],
    pub vr_shading: bool,
    pub vr_cinematic_sample: u32,
    pub vr_ambient: f32,
    pub vr_diffuse: f32,
    pub vr_specular: f32,
    pub vr_clip_min: [f32; 3],
    pub vr_clip_max: [f32; 3],
    pub vr_bg_color: [f32; 3],
    pub rotation_deg: f32,
    pub x_flipped: bool,
    pub y_flipped: bool,
    /// Scissors keep/cut map, when the user has cut something away.
    pub sculpt: Option<Arc<crate::sculpt::SculptMask>>,
}

impl VolumeVrCallback {
    pub fn into_shape(self, clip_rect: Rect) -> Shape {
        Shape::Callback(egui_wgpu::Callback::new_paint_callback(clip_rect, self))
    }
}

impl egui_wgpu::CallbackTrait for VolumeVrCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = resources.get_mut::<Resources>() else {
            return Vec::new();
        };

        res.get_or_upload_volume(device, queue, &self.volume);

        let slot = res.slots_vr.entry(self.viewport_id).or_insert_with(|| {
            let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rdicom-volume-vr-uniform"),
                size: std::mem::size_of::<UniformsVr>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let (clut_tex, clut_view) = create_clut_texture(device);
            ViewportGpu3DSlot {
                uniform_buf,
                clut_tex,
                clut_view,
                bind_group: None,
                bound_volume: None,
                uploaded_clut: None,
                uploaded_vr_lut_hash: None,
                uploaded_vr_mode: None,
                mask: None,
                uploaded_mask: None,
                vr_cache: None,
                vr_cache_key: None,
                vr_blit_buf: None,
                vr_blit_bg: None,
            }
        });

        if self.vr_mip {
            if slot.uploaded_vr_mode != Some(true) {
                slot.uploaded_clut = None;
                slot.uploaded_vr_lut_hash = None;
                slot.uploaded_vr_mode = Some(true);
            }
            upload_clut_if_changed(
                queue,
                &slot.clut_tex,
                &mut slot.uploaded_clut,
                self.clut.as_ref(),
            );
        } else {
            let h = crate::imaging::vr_presets::lut_hash(&self.vr_tf_lut);
            if slot.uploaded_vr_mode != Some(false) || slot.uploaded_vr_lut_hash != Some(h) {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &slot.clut_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &self.vr_tf_lut,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256 * 4),
                        rows_per_image: Some(1),
                    },
                    wgpu::Extent3d {
                        width: 256,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
                slot.uploaded_vr_lut_hash = Some(h);
                slot.uploaded_vr_mode = Some(false);
            }
        }

        // Scissors map: the cut map for this volume, or a single "keep" cell.
        let mask = self.sculpt.as_ref().filter(|m| m.volume_id == self.volume.gpu_id);
        let mask_version = mask.map_or(0, |m| m.version);
        if slot.uploaded_mask != Some(mask_version) || slot.mask.is_none() {
            let (dims, data): ([usize; 3], &[u8]) = match mask {
                Some(m) => (m.dims, &m.data),
                None => ([1, 1, 1], &[255u8]),
            };
            let size = wgpu::Extent3d {
                width: dims[0] as u32,
                height: dims[1] as u32,
                depth_or_array_layers: dims[2] as u32,
            };
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("rdicom-vr-sculpt-mask"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(dims[0] as u32),
                    rows_per_image: Some(dims[1] as u32),
                },
                size,
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            slot.mask = Some((tex, view));
            slot.uploaded_mask = Some(mask_version);
            slot.bind_group = None;
        }

        if (slot.bound_volume != Some(self.volume.gpu_id) || slot.bind_group.is_none())
            && let Some(uploaded) = res.volumes.iter().find(|v| v.gpu_id == self.volume.gpu_id)
            && let Some((_, mask_view)) = &slot.mask
        {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rdicom-volume-vr-bg"),
                layout: &res.layout_vr,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&uploaded.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: slot.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&slot.clut_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(mask_view),
                    },
                ],
            });
            slot.bind_group = Some(bg);
            slot.bound_volume = Some(self.volume.gpu_id);
        }

        let cam = crate::sculpt::vr_camera(
            &self.volume,
            self.yaw,
            self.pitch,
            self.rotation_deg,
            self.x_flipped,
            self.y_flipped,
        );
        let half_ext = [cam.half_ext[0], cam.half_ext[1], cam.half_ext[2], 0.0];
        let (right, up, fwd) = (cam.right, cam.up, cam.fwd);

        // Offscreen VR render target capped at 1440px max side (sharp sutures & fractures, 0% idle GPU).
        let raw_w = self.rect_px.width().max(1.0);
        let raw_h = self.rect_px.height().max(1.0);
        let max_side = 1440.0f32;
        let scale = if raw_w > max_side || raw_h > max_side {
            max_side / raw_w.max(raw_h)
        } else {
            1.0
        };
        let cache_w = ((raw_w * scale).round() as u32).clamp(64, 1440);
        let cache_h = ((raw_h * scale).round() as u32).clamp(64, 1440);

        let blit_buf = slot.vr_blit_buf.get_or_insert_with(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rdicom-vr-blit-uniforms"),
                size: std::mem::size_of::<BlitUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let blit_u = BlitUniforms {
            rect_min: [self.rect_px.min.x, self.rect_px.min.y],
            rect_size: [raw_w, raw_h],
        };
        queue.write_buffer(blit_buf, 0, uniform_bytes(&blit_u));

        let need_new_tex = match &slot.vr_cache {
            Some((_, _, w, h)) => *w != cache_w || *h != cache_h,
            None => true,
        };
        if need_new_tex {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("rdicom-vr-cache-2d"),
                size: wgpu::Extent3d {
                    width: cache_w,
                    height: cache_h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            let blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rdicom-vr-blit-bg"),
                layout: &res.layout_vr_blit,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&res.vr_blit_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: blit_buf.as_entire_binding(),
                    },
                ],
            });
            slot.vr_cache = Some((tex, view, cache_w, cache_h));
            slot.vr_blit_bg = Some(blit_bg);
            slot.vr_cache_key = None;
        }

        let low = self.window.low();
        let high = self.window.high();
        let span = high - low;
        let u = UniformsVr {
            low,
            inv_span: if span > 0.0 { 1.0 / span } else { 0.0 },
            high,
            invert: u32::from(self.invert),
            use_clut: u32::from(self.clut.is_some()),
            vr_mip: u32::from(self.vr_mip),
            vol_w: self.volume.width as u32,
            vol_h: self.volume.height as u32,
            vol_d: self.volume.depth as u32,
            vr_shading: u32::from(self.vr_shading),
            voxel_scale: self.volume.voxel_scale,
            voxel_offset: self.volume.voxel_offset,
            rect_min: [0.0, 0.0],
            rect_size: [cache_w as f32, cache_h as f32],
            half_ext,
            cam_right: [right[0], right[1], right[2], 0.0],
            cam_up: [up[0], up[1], up[2], 0.0],
            cam_fwd: [fwd[0], fwd[1], fwd[2], 0.0],
            zoom: self.zoom,
            ambient: self.vr_ambient,
            diffuse: self.vr_diffuse,
            specular: self.vr_specular,
            clip_min: [self.vr_clip_min[0], self.vr_clip_min[1], self.vr_clip_min[2], 0.0],
            clip_max: [self.vr_clip_max[0], self.vr_clip_max[1], self.vr_clip_max[2], 0.0],
            bg_color: [
                self.vr_bg_color[0],
                self.vr_bg_color[1],
                self.vr_bg_color[2],
                if self.vr_mip {
                    0.0
                } else {
                    self.vr_cinematic_sample as f32
                },
            ],
        };

        // Hash all scene parameters; if unchanged, skip ray-marching completely (0% idle GPU).
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.volume.gpu_id.hash(&mut hasher);
        uniform_bytes(&u).hash(&mut hasher);
        slot.uploaded_vr_lut_hash.hash(&mut hasher);
        slot.uploaded_mask.hash(&mut hasher);
        if let Some(c) = &self.clut {
            c.red.hash(&mut hasher);
            c.green.hash(&mut hasher);
            c.blue.hash(&mut hasher);
        }
        let scene_key = hasher.finish();

        if slot.vr_cache_key == Some(scene_key) {
            return Vec::new();
        }

        queue.write_buffer(&slot.uniform_buf, 0, uniform_bytes(&u));
        let (Some(bg), Some((_, cache_view, _, _))) = (&slot.bind_group, &slot.vr_cache) else {
            return Vec::new();
        };
        let blend_progressive = !self.vr_mip && self.vr_cinematic_sample > 1 && slot.vr_cache_key.is_some();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rdicom-vr-offscreen-encoder"),
        });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rdicom-vr-offscreen-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: cache_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if blend_progressive {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(if blend_progressive {
                &res.pipeline_vr_cinematic
            } else {
                &res.pipeline_vr
            });
            rpass.set_bind_group(0, bg, &[]);
            rpass.draw(0..3, 0..1);
        }
        slot.vr_cache_key = Some(scene_key);
        vec![encoder.finish()]
    }

    fn paint(
        &self,
        _info: PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        let Some(res) = resources.get::<Resources>() else {
            return;
        };
        let Some(slot) = res.slots_vr.get(&self.viewport_id) else {
            return;
        };
        let Some(blit_bg) = &slot.vr_blit_bg else {
            return;
        };
        render_pass.set_pipeline(&res.pipeline_vr_blit);
        render_pass.set_bind_group(0, blit_bg, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

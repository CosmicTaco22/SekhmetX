//! 3D sculpting ("scissors") for volume rendering: a coarse keep/cut map over the
//! volume, edited by drawing a loop on the 3D view and cutting everything inside
//! (or outside) it through the whole depth. The renderer skips cut cells.
//!
//! IsiX does this in its VTK-based 3D window (scissors on `VRView`), which cannot be
//! translated; this is a rebuild for the wgpu ray-caster in `src/gpu_view.rs`.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use rayon::prelude::*;

use crate::volume::Volume3D;

/// The 3D view's camera, in the ray-caster's box space (the volume spans
/// `-half_ext..half_ext`, scaled so the longest side is 1).
#[derive(Debug, Clone, Copy)]
pub struct VrCamera {
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub fwd: [f32; 3],
    pub half_ext: [f32; 3],
    /// The patient's left, superior (head) and anterior directions in the same
    /// space, for the orientation cube.
    pub left: [f32; 3],
    pub sup: [f32; 3],
    pub ant: [f32; 3],
}

fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-5);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The orbit camera of the 3D view: yaw 0, pitch 0 looks from the front (anterior)
/// with the head up and the patient's left on the right; then the view's in-plane
/// rotation and flips. Shared by the renderer and the scissors so a loop drawn on
/// screen cuts exactly what it covers.
pub fn vr_camera(vol: &Volume3D, yaw: f32, pitch: f32, rotation_deg: f32, x_flipped: bool, y_flipped: bool) -> VrCamera {
    let phys_x = (vol.width as f32 * vol.spacing[0] as f32).max(1.0);
    let phys_y = (vol.height as f32 * vol.spacing[1] as f32).max(1.0);
    let phys_z = (vol.depth as f32 * vol.spacing[2] as f32).max(1.0);
    let max_dim = phys_x.max(phys_y).max(phys_z);
    let half_ext = [0.5 * phys_x / max_dim, 0.5 * phys_y / max_dim, 0.5 * phys_z / max_dim];
    // Patient left, superior and anterior expressed along the volume's axes.
    let v_left = norm3([vol.row_dir[0] as f32, vol.col_dir[0] as f32, vol.slice_dir[0] as f32]);
    let v_sup = norm3([vol.row_dir[2] as f32, vol.col_dir[2] as f32, vol.slice_dir[2] as f32]);
    let v_ant = norm3(cross3(v_left, v_sup));
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let cam_dir: [f32; 3] =
        std::array::from_fn(|k| v_ant[k] * cy * cp + v_left[k] * sy * cp + v_sup[k] * sp);
    let fwd = norm3([-cam_dir[0], -cam_dir[1], -cam_dir[2]]);
    let right0 = norm3(cross3(fwd, v_sup));
    let up0 = norm3(cross3(right0, fwd));
    let (sr, cr) = rotation_deg.to_radians().sin_cos();
    let r_rot: [f32; 3] = std::array::from_fn(|k| right0[k] * cr + up0[k] * sr);
    let u_rot: [f32; 3] = std::array::from_fn(|k| -right0[k] * sr + up0[k] * cr);
    let right = if x_flipped { r_rot.map(|v| -v) } else { r_rot };
    let up = if y_flipped { u_rot.map(|v| -v) } else { u_rot };
    VrCamera { right, up, fwd, half_ext, left: v_left, sup: v_sup, ant: v_ant }
}

impl VrCamera {
    /// Where box-space point `p` lands in the view, 0..1 across and down (the
    /// ray-caster's mapping inverted: `ro = right·sx·0.65 + up·sy·0.65`).
    pub fn project(&self, p: [f32; 3], zoom: f32, aspect: f32) -> [f32; 2] {
        let sx = dot3(p, self.right) / 0.65;
        let sy = dot3(p, self.up) / 0.65;
        let zoom = zoom.max(0.1);
        [(sx * zoom / aspect.max(1e-3) + 1.0) * 0.5, (1.0 - sy * zoom) * 0.5]
    }
}

/// Which side of the drawn loop is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutSide {
    Inside,
    Outside,
}

static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

/// Keep (255) or cut (0) for each cell of a grid laid over the volume, up to 256
/// cells per side (2× finer per axis / 8× more cells than 128³ for sharper cut
/// edges on large volumes). `version` changes with every edit so the GPU copy is
/// refreshed.
#[derive(Debug, Clone)]
pub struct SculptMask {
    pub dims: [usize; 3],
    pub data: Vec<u8>,
    pub version: u64,
    /// The volume it was made for (`Volume3D::gpu_id`).
    pub volume_id: u64,
}

impl SculptMask {
    pub fn new(vol: &Volume3D) -> Self {
        let dims = [vol.width.clamp(1, 256), vol.height.clamp(1, 256), vol.depth.clamp(1, 256)];
        Self {
            dims,
            data: vec![255; dims[0] * dims[1] * dims[2]],
            version: NEXT_VERSION.fetch_add(1, Ordering::Relaxed),
            volume_id: vol.gpu_id,
        }
    }

    /// Cells removed so far.
    pub fn cut_count(&self) -> usize {
        self.data.iter().filter(|&&v| v == 0).count()
    }

    /// Cuts every cell whose centre falls inside (or outside) `lasso`, a closed loop
    /// in view coordinates (0..1 across and down), as seen through `cam` at `zoom`
    /// in a view `aspect` (width / height) wide. Returns how many cells were cut.
    pub fn cut(&mut self, cam: &VrCamera, zoom: f32, aspect: f32, lasso: &[[f32; 2]], side: CutSide) -> usize {
        if lasso.len() < 3 {
            return 0;
        }
        // Rasterise the loop once (even-odd rule) so each cell is one lookup.
        const GRID: usize = 512;
        let mut inside = vec![false; GRID * GRID];
        for gy in 0..GRID {
            let y = (gy as f32 + 0.5) / GRID as f32;
            let mut xs: Vec<f32> = Vec::new();
            for i in 0..lasso.len() {
                let a = lasso[i];
                let b = lasso[(i + 1) % lasso.len()];
                if (a[1] <= y) != (b[1] <= y) {
                    xs.push(a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
                }
            }
            xs.sort_by(|p, q| p.total_cmp(q));
            for pair in xs.chunks(2) {
                if let [x0, x1] = pair {
                    let g0 = ((x0 * GRID as f32).ceil().max(0.0) as usize).min(GRID);
                    let g1 = ((x1 * GRID as f32).floor().max(0.0) as usize).min(GRID);
                    for gx in g0..g1 {
                        inside[gy * GRID + gx] = true;
                    }
                }
            }
        }
        let [mw, mh, md] = self.dims;
        let ext = cam.half_ext;
        let cut_total = AtomicUsize::new(0);
        let plane_len = mw * mh;
        self.data
            .par_chunks_mut(plane_len)
            .enumerate()
            .for_each(|(z, slice)| {
                let uz = (z as f32 + 0.5) / md as f32;
                let pz = (uz * 2.0 - 1.0) * ext[2];
                let mut local_cut = 0usize;
                for y in 0..mh {
                    let uy = (y as f32 + 0.5) / mh as f32;
                    let py = (uy * 2.0 - 1.0) * ext[1];
                    let row = &mut slice[y * mw..(y + 1) * mw];
                    for (x, cell) in row.iter_mut().enumerate() {
                        if *cell == 0 {
                            continue;
                        }
                        let ux = (x as f32 + 0.5) / mw as f32;
                        let p = [(ux * 2.0 - 1.0) * ext[0], py, pz];
                        let [vx, vy] = cam.project(p, zoom, aspect);
                        let hit = (0.0..1.0).contains(&vx)
                            && (0.0..1.0).contains(&vy)
                            && inside[(vy * GRID as f32) as usize * GRID + (vx * GRID as f32) as usize];
                        let remove = match side {
                            CutSide::Inside => hit,
                            CutSide::Outside => !hit,
                        };
                        if remove {
                            *cell = 0;
                            local_cut += 1;
                        }
                    }
                }
                if local_cut > 0 {
                    cut_total.fetch_add(local_cut, Ordering::Relaxed);
                }
            });
        let cut = cut_total.load(Ordering::Relaxed);
        if cut > 0 {
            self.version = NEXT_VERSION.fetch_add(1, Ordering::Relaxed);
        }
        cut
    }

    /// Keeps only the largest 3D connected component above `threshold_hu` (dilated by 2 cells so
    /// bone edges and thin walls stay intact), automatically stripping floating CT tables,
    /// headrests, and cables — inspired by 3D Slicer's *Segment Editor → Keep Largest Island*.
    /// Returns the number of newly cut cells.
    pub fn keep_largest_island(&mut self, vol: &Volume3D, threshold_hu: f32) -> usize {
        let [mw, mh, md] = self.dims;
        let total = mw * mh * md;
        if total == 0 {
            return 0;
        }
        let mut solid = vec![false; total];
        for z in 0..md {
            let vz = ((z as f64 + 0.5) / md as f64 * vol.depth as f64)
                .floor()
                .clamp(0.0, vol.depth.saturating_sub(1) as f64) as usize;
            for y in 0..mh {
                let vy = ((y as f64 + 0.5) / mh as f64 * vol.height as f64)
                    .floor()
                    .clamp(0.0, vol.height.saturating_sub(1) as f64) as usize;
                let base_m = (z * mh + y) * mw;
                let base_v = (vz * vol.height + vy) * vol.width;
                for x in 0..mw {
                    if self.data[base_m + x] == 0 {
                        continue;
                    }
                    let vx = ((x as f64 + 0.5) / mw as f64 * vol.width as f64)
                        .floor()
                        .clamp(0.0, vol.width.saturating_sub(1) as f64) as usize;
                    if vol.voxel_at(base_v + vx) >= threshold_hu {
                        solid[base_m + x] = true;
                    }
                }
            }
        }

        // 6-connected BFS to find the largest connected solid component
        let mut comp_id = vec![0u32; total];
        let mut cur_id = 0u32;
        let mut best_id = 0u32;
        let mut best_count = 0usize;
        let mut queue = std::collections::VecDeque::new();
        let stride_y = mw;
        let stride_z = mw * mh;

        for start in 0..total {
            if !solid[start] || comp_id[start] != 0 {
                continue;
            }
            cur_id += 1;
            comp_id[start] = cur_id;
            queue.push_back(start);
            let mut count = 0usize;
            while let Some(idx) = queue.pop_front() {
                count += 1;
                let z = idx / stride_z;
                let rem = idx % stride_z;
                let y = rem / stride_y;
                let x = rem % stride_y;
                if x > 0 {
                    let n = idx - 1;
                    if solid[n] && comp_id[n] == 0 {
                        comp_id[n] = cur_id;
                        queue.push_back(n);
                    }
                }
                if x + 1 < mw {
                    let n = idx + 1;
                    if solid[n] && comp_id[n] == 0 {
                        comp_id[n] = cur_id;
                        queue.push_back(n);
                    }
                }
                if y > 0 {
                    let n = idx - stride_y;
                    if solid[n] && comp_id[n] == 0 {
                        comp_id[n] = cur_id;
                        queue.push_back(n);
                    }
                }
                if y + 1 < mh {
                    let n = idx + stride_y;
                    if solid[n] && comp_id[n] == 0 {
                        comp_id[n] = cur_id;
                        queue.push_back(n);
                    }
                }
                if z > 0 {
                    let n = idx - stride_z;
                    if solid[n] && comp_id[n] == 0 {
                        comp_id[n] = cur_id;
                        queue.push_back(n);
                    }
                }
                if z + 1 < md {
                    let n = idx + stride_z;
                    if solid[n] && comp_id[n] == 0 {
                        comp_id[n] = cur_id;
                        queue.push_back(n);
                    }
                }
            }
            if count > best_count {
                best_count = count;
                best_id = cur_id;
            }
        }
        if best_id == 0 {
            return 0;
        }

        // Dilate the largest component by 2 cells so bone surfaces & adjacent soft tissue aren't clipped.
        let mut keep = vec![false; total];
        for (i, &c) in comp_id.iter().enumerate() {
            if c == best_id {
                keep[i] = true;
            }
        }
        for _ in 0..2 {
            let prev = keep.clone();
            for z in 0..md {
                for y in 0..mh {
                    let row = (z * mh + y) * mw;
                    for x in 0..mw {
                        let i = row + x;
                        if prev[i] {
                            if x > 0 { keep[i - 1] = true; }
                            if x + 1 < mw { keep[i + 1] = true; }
                            if y > 0 { keep[i - stride_y] = true; }
                            if y + 1 < mh { keep[i + stride_y] = true; }
                            if z > 0 { keep[i - stride_z] = true; }
                            if z + 1 < md { keep[i + stride_z] = true; }
                        }
                    }
                }
            }
        }

        let mut cut = 0usize;
        for (cell, &k) in self.data.iter_mut().zip(keep.iter()) {
            if !k && *cell != 0 {
                *cell = 0;
                cut += 1;
            }
        }
        if cut > 0 {
            self.version = NEXT_VERSION.fetch_add(1, Ordering::Relaxed);
        }
        cut
    }
}

/// Parameters for CPU 3D ray picking matching the GPU `VR_SHADER` ray-caster.
pub struct VrPickParams<'a> {
    pub window: crate::imaging::Window,
    pub invert: bool,
    pub vr_mip: bool,
    pub tf_lut: &'a [u8; 256 * 4],
    pub clip_min: [f32; 3],
    pub clip_max: [f32; 3],
    pub sculpt: Option<&'a SculptMask>,
}

/// Casts an orthographic ray from normalized viewport coordinates `ndc = [0..1, 0..1]`
/// through `vol` matching `VR_SHADER`, returning `(patient_lps_mm, sample_hu)` for the
/// clicked visible surface (3D VR) or peak intensity point (3D MIP).
pub fn pick_3d_surface(
    vol: &Volume3D,
    cam: &VrCamera,
    ndc: [f32; 2],
    aspect: f32,
    zoom: f32,
    params: &VrPickParams<'_>,
) -> Option<([f64; 3], f32)> {
    let sx = (ndc[0] * 2.0 - 1.0) * aspect / zoom.max(0.1);
    let sy = -(ndc[1] * 2.0 - 1.0) / zoom.max(0.1);
    let ro: [f32; 3] = std::array::from_fn(|k| {
        cam.right[k] * (sx * 0.65) + cam.up[k] * (sy * 0.65) - cam.fwd[k] * 1.5
    });
    let rd = norm3(cam.fwd);

    let ext = cam.half_ext;
    let mut tmin = f32::NEG_INFINITY;
    let mut tmax = f32::INFINITY;
    for k in 0..3 {
        let cmin = params.clip_min[k].clamp(0.0, 0.99);
        let cmax = params.clip_max[k].clamp(cmin + 0.01, 1.0);
        let bmin = -ext[k] + (2.0 * ext[k]) * cmin;
        let bmax = -ext[k] + (2.0 * ext[k]) * cmax;
        let d = if rd[k].abs() < 1e-6 { 1e-6 } else { rd[k] };
        let t0 = (bmin - ro[k]) / d;
        let t1 = (bmax - ro[k]) / d;
        tmin = tmin.max(t0.min(t1));
        tmax = tmax.min(t0.max(t1));
    }
    let t_start = tmin.max(0.0);
    let t_end = tmax;
    if t_end <= t_start {
        return None;
    }

    let steps = 512usize;
    let dt = (t_end - t_start) / steps as f32;
    let low = params.window.low();
    let span = params.window.high() - low;
    let inv_span = if span > 0.0 { 1.0 / span } else { 0.0 };
    let dims = [vol.width as f64, vol.height as f64, vol.depth as f64];

    let kept = |uvw: [f32; 3]| -> bool {
        let Some(mask) = params.sculpt.filter(|m| m.volume_id == vol.gpu_id) else {
            return true;
        };
        let [mw, mh, md] = mask.dims;
        let mx = ((uvw[0] * mw as f32).floor() as isize).clamp(0, mw.saturating_sub(1) as isize) as usize;
        let my = ((uvw[1] * mh as f32).floor() as isize).clamp(0, mh.saturating_sub(1) as isize) as usize;
        let mz = ((uvw[2] * md as f32).floor() as isize).clamp(0, md.saturating_sub(1) as isize) as usize;
        mask.data.get((mz * mh + my) * mw + mx).copied().unwrap_or(255) > 127
    };

    if params.vr_mip {
        let mut best_v = f32::NEG_INFINITY;
        let mut best_lps = None;
        for i in 0..steps {
            let t = t_start + (i as f32 + 0.5) * dt;
            let uvw = std::array::from_fn(|k| ((ro[k] + rd[k] * t) + ext[k]) / (2.0 * ext[k]).max(1e-5));
            if !kept(uvw) {
                continue;
            }
            let vox = [
                uvw[0] as f64 * dims[0] - 0.5,
                uvw[1] as f64 * dims[1] - 0.5,
                uvw[2] as f64 * dims[2] - 0.5,
            ];
            let lps = vol.voxel_to_lps(vox);
            if let Some(val) = vol.sample_lps(lps)
                && val > best_v
            {
                best_v = val;
                best_lps = Some((lps, val));
            }
        }
        return best_lps;
    }

    let density = dt * 48.0;
    let mut accum_a = 0.0f32;
    let mut fallback: Option<([f64; 3], f32, f32)> = None;
    for i in 0..steps {
        let t = t_start + (i as f32 + 0.5) * dt;
        let uvw = std::array::from_fn(|k| ((ro[k] + rd[k] * t) + ext[k]) / (2.0 * ext[k]).max(1e-5));
        if !kept(uvw) {
            continue;
        }
        let vox = [
            uvw[0] as f64 * dims[0] - 0.5,
            uvw[1] as f64 * dims[1] - 0.5,
            uvw[2] as f64 * dims[2] - 0.5,
        ];
        let lps = vol.voxel_to_lps(vox);
        let Some(val) = vol.sample_lps(lps) else {
            continue;
        };
        let mut norm = ((val - low) * inv_span).clamp(0.0, 1.0);
        if params.invert {
            norm = 1.0 - norm;
        }
        let idx = (norm * 255.0).round().clamp(0.0, 255.0) as usize;
        let tf_a = params.tf_lut[idx * 4 + 3] as f32 / 255.0;
        if tf_a <= 0.005 {
            continue;
        }
        let a = 1.0 - (1.0 - tf_a).max(0.0).powf(density);
        accum_a += (1.0 - accum_a) * a;
        if fallback.is_none_or(|(_, _, prev_a)| tf_a > prev_a) {
            fallback = Some((lps, val, tf_a));
        }
        if accum_a >= 0.25 {
            return Some((lps, val));
        }
    }
    fallback.map(|(lps, val, _)| (lps, val))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_largest_island_strips_floating_table_and_preserves_main_body() {
        let (w, h, d) = (16, 16, 16);
        let mut vox = vec![-1000i16; w * h * d];
        // Main body: 6x6x6 cube at x=2..8, y=2..8, z=2..8 (216 voxels)
        for z in 2..8 {
            for y in 2..8 {
                for x in 2..8 {
                    vox[(z * h + y) * w + x] = 400;
                }
            }
        }
        // Disconnected CT headrest slab at y=14, x=11..15, z=11..15 (16 voxels)
        for z in 11..15 {
            for x in 11..15 {
                vox[(z * h + 14) * w + x] = 350;
            }
        }
        let vol = Volume3D {
            gpu_id: 1,
            width: w,
            height: h,
            depth: d,
            voxels: vox,
            voxel_scale: 1.0,
            voxel_offset: 0.0,
            origin_lps: [0.0, 0.0, 0.0],
            row_dir: [1.0, 0.0, 0.0],
            col_dir: [0.0, 1.0, 0.0],
            slice_dir: [0.0, 0.0, 1.0],
            spacing: [1.0, 1.0, 1.0],
            center_lps: [7.5, 7.5, 7.5],
            foreground_centroid_lps: [7.5, 7.5, 7.5],
            native_orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            stored_window: None,
            full_window: crate::imaging::Window::new(0.0, 1500.0),
            bits_window: None,
            inverts: false,
            slope: 1.0,
            frame_of_reference_uid: None,
            value_unit: "HU",
            suv_factor: None,
            foreground_threshold: -200.0,
            foreground_points: Vec::new(),
            foreground_cell_mm: 4.0,
            geometry_verified: true,
            uncalibrated: false,
        };
        let mut mask = SculptMask::new(&vol);
        let cut = mask.keep_largest_island(&vol, 100.0);
        assert!(cut > 0, "should cut background and table cells");
        // Center of main body kept
        assert_eq!(mask.data[(5 * h + 5) * w + 5], 255);
        // Far floating headrest slab cut away
        assert_eq!(mask.data[(13 * h + 14) * w + 13], 0);
    }

    #[test]
    fn pick_3d_surface_hits_dense_object_in_center() {
        let (w, h, d) = (16usize, 16usize, 16usize);
        let mut voxels = vec![-1000i16; w * h * d];
        // Dense bone sphere at center (8, 8, 8) radius 3
        for z in 5..=11 {
            for y in 5..=11 {
                for x in 5..=11 {
                    voxels[(z * h + y) * w + x] = 800;
                }
            }
        }
        let vol = Volume3D {
            gpu_id: 2,
            width: w,
            height: h,
            depth: d,
            voxels,
            voxel_scale: 1.0,
            voxel_offset: 0.0,
            bits_window: None,
            origin_lps: [0.0, 0.0, 0.0],
            row_dir: [1.0, 0.0, 0.0],
            col_dir: [0.0, 1.0, 0.0],
            slice_dir: [0.0, 0.0, 1.0],
            spacing: [1.0, 1.0, 1.0],
            center_lps: [7.5, 7.5, 7.5],
            foreground_centroid_lps: [7.5, 7.5, 7.5],
            native_orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            stored_window: None,
            full_window: crate::imaging::Window::new(0.0, 1500.0),
            inverts: false,
            slope: 1.0,
            frame_of_reference_uid: None,
            value_unit: "HU",
            suv_factor: None,
            foreground_threshold: -200.0,
            foreground_points: Vec::new(),
            foreground_cell_mm: 4.0,
            geometry_verified: true,
            uncalibrated: false,
        };
        let cam = vr_camera(&vol, 0.0, 0.0, 0.0, false, false);
        let tf = crate::imaging::vr_presets::build_lut_from_stops(
            &crate::imaging::vr_presets::VrPreset::Bone.default_stops(),
            None,
        );
        let hit = pick_3d_surface(
            &vol,
            &cam,
            [0.5, 0.5],
            1.0,
            1.0,
            &VrPickParams {
                window: crate::imaging::vr_presets::VrPreset::Bone.default_window(),
                invert: false,
                vr_mip: false,
                tf_lut: &tf,
                clip_min: [0.0; 3],
                clip_max: [1.0; 3],
                sculpt: None,
            },
        );
        let (lps, val) = hit.expect("center ray must hit central bone block");
        assert!(val > 300.0, "expected bone HU, got {val}");
        assert!((lps[0] - 8.0).abs() < 4.0 && (lps[2] - 8.0).abs() < 4.0, "unexpected hit {lps:?}");
    }
}

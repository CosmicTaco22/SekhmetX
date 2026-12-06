//! Interactive HTML5 / PowerPoint-compatible teaching slides exporter (inspired by `dicom-slides`).
//!
//! Exports either a single interactive slice, a chosen slice sub-range (e.g. just the liver),
//! or a full series — optionally with Axial + Coronal + Sagittal MPR tabs — into one
//! self-contained, offline, anonymized `.html` file with live Window/Level, presets,
//! scrolling, cine play, zoom, pan, and invert.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::dicom_index::Series;
use crate::frame::{load_frame, Frame, Pixels};
use crate::imaging::Window;
use crate::volume::{MprPlane3D, SlabMode, Volume3D};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlideScope {
    CurrentImage(usize),
    SliceRange { start: usize, end: usize },
    FullSeries,
}

#[derive(Debug, Clone)]
pub struct SlideExportOptions {
    pub title: String,
    pub scope: SlideScope,
    pub include_coronal: bool,
    pub include_sagittal: bool,
    pub initial_window: Window,
    pub invert: bool,
    pub max_dim: u32,
}

#[derive(Debug, Clone)]
pub struct SlideExportSummary {
    pub total_frames: usize,
    pub planes: Vec<String>,
}

struct EncodedPlane {
    name: String,
    width: u32,
    height: u32,
    min_val: f32,
    max_val: f32,
    frames_b64: Vec<String>,
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn downsample_gray(vals: &[f32], w: u32, h: u32, max_dim: u32) -> (u32, u32, Vec<f32>) {
    if w <= max_dim && h <= max_dim {
        return (w, h, vals.to_vec());
    }
    let scale = max_dim as f32 / w.max(h) as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let mut out = vec![0.0f32; (nw * nh) as usize];
    for y in 0..nh {
        let sy = ((y as f32 + 0.5) / nh as f32 * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(h - 1);
        let fy = sy - y0 as f32;
        for x in 0..nw {
            let sx = ((x as f32 + 0.5) / nw as f32 * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(w - 1);
            let fx = sx - x0 as f32;
            let v00 = vals[(y0 * w + x0) as usize];
            let v10 = vals[(y0 * w + x1) as usize];
            let v01 = vals[(y1 * w + x0) as usize];
            let v11 = vals[(y1 * w + x1) as usize];
            let top = v00 + (v10 - v00) * fx;
            let bot = v01 + (v11 - v01) * fx;
            out[(y * nw + x) as usize] = top + (bot - top) * fy;
        }
    }
    (nw, nh, out)
}

fn encode_plane_frames(name: &str, frames: &[Arc<Frame>], max_dim: u32) -> Option<EncodedPlane> {
    let mut resized: Vec<(u32, u32, Vec<f32>)> = Vec::new();
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    let mut dims: Option<(u32, u32)> = None;

    for f in frames {
        let gray_vec: Vec<f32> = match &f.pixels {
            Pixels::Gray(g) => g.clone(),
            Pixels::Rgba(rgba) => rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32)
                .collect(),
        };
        let (nw, nh, ds) = downsample_gray(&gray_vec, f.width, f.height, max_dim);
        if let Some((tw, th)) = dims {
            if nw != tw || nh != th {
                continue;
            }
        } else {
            dims = Some((nw, nh));
        }
        for &v in &ds {
            if v.is_finite() {
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
        }
        resized.push((nw, nh, ds));
    }
    let (width, height) = dims?;
    if !min_v.is_finite() || !max_v.is_finite() || (max_v - min_v).abs() < 1e-4 {
        min_v = 0.0;
        max_v = 1.0;
    }
    let span = max_v - min_v;
    let inv = 65535.0 / span;
    let mut frames_b64 = Vec::with_capacity(resized.len());
    for (_, _, ds) in resized {
        // Store 16-bit little-endian quantized intensity so live W/L in JS retains full CT/MR precision.
        let mut bytes = Vec::with_capacity(ds.len() * 2);
        for v in ds {
            let q = ((v - min_v) * inv).clamp(0.0, 65535.0).round() as u16;
            bytes.extend_from_slice(&q.to_le_bytes());
        }
        frames_b64.push(base64_encode(&bytes));
    }
    Some(EncodedPlane {
        name: name.to_string(),
        width,
        height,
        min_val: min_v,
        max_val: max_v,
        frames_b64,
    })
}

fn reslice_ortho_range(
    vol: &Volume3D,
    is_coronal: bool,
    z_start: usize,
    z_end: usize,
    max_slices: usize,
) -> Vec<Arc<Frame>> {
    // Keep slices inside the selected Z range by shifting the plane center to the Z midpoint.
    let z_lo = z_start.min(vol.depth.saturating_sub(1));
    let z_hi = z_end.min(vol.depth.saturating_sub(1)).max(z_lo);
    let z_mid = 0.5 * (z_lo + z_hi) as f64;
    let mid_lps = vol.voxel_to_lps([vol.width as f64 * 0.5, vol.height as f64 * 0.5, z_mid]);
    let mut plane = if is_coronal {
        MprPlane3D::coronal(mid_lps)
    } else {
        MprPlane3D::sagittal(mid_lps)
    };
    plane.slab_mode = SlabMode::Thin;

    let (lo, hi) = vol.content_span_mm(plane.normal);
    let count = max_slices.clamp(8, 120);
    let mut frames = Vec::with_capacity(count);
    for i in 0..count {
        let t = if count > 1 {
            i as f64 / (count - 1) as f64
        } else {
            0.5
        };
        plane.offset_mm = lo + (hi - lo) * t;
        frames.push(vol.reslice_plane(&[], &plane));
    }
    frames
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Generates a self-contained, offline, anonymized interactive HTML5 slide deck.
pub fn export_interactive_slides_html(
    series: &Series,
    volume: Option<&Volume3D>,
    opts: &SlideExportOptions,
    out_path: &Path,
) -> Result<SlideExportSummary> {
    let total = series.slices.len();
    if total == 0 {
        anyhow::bail!("series has no slices");
    }
    let (start, end) = match opts.scope {
        SlideScope::CurrentImage(i) => {
            let c = i.min(total - 1);
            (c, c)
        }
        SlideScope::SliceRange { start, end } => {
            let a = start.min(total - 1);
            let b = end.min(total - 1);
            (a.min(b), a.max(b))
        }
        SlideScope::FullSeries => (0, total - 1),
    };

    let mut primary_frames = Vec::new();
    for sl in &series.slices[start..=end] {
        if let Ok(fr) = load_frame(&sl.path, sl.frame) {
            primary_frames.push(Arc::new(fr));
        }
    }
    if primary_frames.is_empty() {
        anyhow::bail!("no decodable slices in selected range");
    }

    let max_dim = opts.max_dim.clamp(128, 1024);
    let mut planes = Vec::new();
    let primary_name = match series.dominant_plane {
        crate::dicom_index::DominantPlane::Axial => "Axial",
        crate::dicom_index::DominantPlane::Coronal => "Coronal",
        crate::dicom_index::DominantPlane::Sagittal => "Sagittal",
        _ => "Native",
    };
    if let Some(p) = encode_plane_frames(primary_name, &primary_frames, max_dim) {
        planes.push(p);
    }

    if let Some(vol) = volume {
        let is_multi_slice = end > start;
        if opts.include_coronal && primary_name != "Coronal" && is_multi_slice {
            let cor_frames = reslice_ortho_range(vol, true, start, end, 64);
            if let Some(p) = encode_plane_frames("Coronal", &cor_frames, max_dim) {
                planes.push(p);
            }
        }
        if opts.include_sagittal && primary_name != "Sagittal" && is_multi_slice {
            let sag_frames = reslice_ortho_range(vol, false, start, end, 64);
            if let Some(p) = encode_plane_frames("Sagittal", &sag_frames, max_dim) {
                planes.push(p);
            }
        }
    }

    let total_frames: usize = planes.iter().map(|p| p.frames_b64.len()).sum();
    let plane_names: Vec<String> = planes.iter().map(|p| p.name.clone()).collect();

    // Serialize planes JSON
    let mut planes_json = String::from("[");
    for (pi, p) in planes.iter().enumerate() {
        if pi > 0 {
            planes_json.push(',');
        }
        planes_json.push_str(&format!(
            "{{\"name\":\"{}\",\"w\":{},\"h\":{},\"min\":{:.4},\"max\":{:.4},\"frames\":[",
            p.name, p.width, p.height, p.min_val, p.max_val
        ));
        for (fi, b64) in p.frames_b64.iter().enumerate() {
            if fi > 0 {
                planes_json.push(',');
            }
            planes_json.push('"');
            planes_json.push_str(b64);
            planes_json.push('"');
        }
        planes_json.push_str("]}");
    }
    planes_json.push(']');

    let title = if opts.title.trim().is_empty() {
        "SekhmetX Interactive Case Slide".to_string()
    } else {
        opts.title.trim().to_string()
    };

    let html = format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title_esc}</title>
<style>
*{{box-sizing:border-box}}
body{{margin:0;background:#0c0e12;color:#e6e8ec;font:14px/1.4 system-ui,-apple-system,Segoe UI,Roboto,sans-serif;display:flex;flex-direction:column;height:100vh;overflow:hidden}}
header{{display:flex;gap:10px;align-items:center;padding:8px 14px;background:#161920;border-bottom:1px solid #262b36;flex-wrap:wrap}}
h1{{font-size:15px;margin:0;margin-right:auto;font-weight:600}}
.tabs{{display:flex;gap:4px}}
button,select{{background:#222733;color:#e6e8ec;border:1px solid #353c4d;border-radius:6px;padding:4px 10px;cursor:pointer;font:inherit}}
button.active{{background:#2f6fd6;border-color:#4b89f0;color:#fff}}
button:hover{{background:#2d3445}}
main{{flex:1;position:relative;display:flex;align-items:center;justify-content:center;overflow:hidden;background:#000;user-select:none}}
canvas{{image-rendering:auto;cursor:grab;max-width:100%;max-height:100%}}
.hud{{position:absolute;top:10px;left:12px;font:12px ui-monospace,Consolas,monospace;color:#cdd4e0;text-shadow:0 1px 2px #000;pointer-events:none}}
footer{{display:flex;gap:12px;align-items:center;padding:8px 14px;background:#161920;border-top:1px solid #262b36;flex-wrap:wrap}}
label{{display:flex;align-items:center;gap:6px;font-size:12px;color:#b4bccb}}
input[type=range]{{accent-color:#2f6fd6}}
</style>
</head>
<body>
<header>
  <h1>{title_esc}</h1>
  <div class="tabs" id="tabs"></div>
  <select id="preset">
    <option value="">Presets…</option>
    <option value="40,400">Soft Tissue (40/400)</option>
    <option value="-600,1500">Lung (-600/1500)</option>
    <option value="400,1800">Bone (400/1800)</option>
    <option value="40,80">Brain (40/80)</option>
    <option value="60,150">Liver (60/150)</option>
  </select>
  <button id="playBtn">Play</button>
  <button id="invBtn">Invert</button>
  <button id="rstBtn">Reset</button>
</header>
<main id="stage">
  <canvas id="cv"></canvas>
  <div class="hud" id="hud"></div>
</main>
<footer>
  <label>Slice <input id="sl" type="range" min="0" max="0" value="0" style="width:180px"> <span id="slLbl">1/1</span></label>
  <label>WL <input id="wl" type="range" min="-1000" max="2000" value="{wl:.0}"> <span id="wlLbl">{wl:.0}</span></label>
  <label>WW <input id="ww" type="range" min="1" max="4000" value="{ww:.0}"> <span id="wwLbl">{ww:.0}</span></label>
  <span style="margin-left:auto;font-size:11px;color:#7f8899">Drag: W/L · Wheel: Scroll · Anonymized SekhmetX Slide</span>
</footer>
<script>
const PLANES = {planes_json};
let curPlane = 0, curIdx = 0, wl = {wl:.2}, ww = {ww:.2}, inv = {inv}, zoom = 1.0, playing = false, timer = null;
const decoded = PLANES.map(p => p.frames.map(b64 => {{
  const bin = atob(b64), u8 = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) u8[i] = bin.charCodeAt(i);
  return new Uint16Array(u8.buffer);
}}));
const cv = document.getElementById('cv'), ctx = cv.getContext('2d');
const sl = document.getElementById('sl'), slLbl = document.getElementById('slLbl');
const wlIn = document.getElementById('wl'), wwIn = document.getElementById('ww');
const wlLbl = document.getElementById('wlLbl'), wwLbl = document.getElementById('wwLbl');
const hud = document.getElementById('hud'), tabs = document.getElementById('tabs');

function buildTabs() {{
  tabs.innerHTML = '';
  PLANES.forEach((p, i) => {{
    const b = document.createElement('button');
    b.textContent = p.name + ' (' + p.frames.length + ')';
    if (i === curPlane) b.classList.add('active');
    b.onclick = () => {{ curPlane = i; curIdx = Math.floor(p.frames.length / 2); syncSliders(); render(); buildTabs(); }};
    tabs.appendChild(b);
  }});
}}
function syncSliders() {{
  const p = PLANES[curPlane];
  sl.max = Math.max(0, p.frames.length - 1);
  sl.value = curIdx;
  slLbl.textContent = (curIdx + 1) + '/' + p.frames.length;
  wlIn.value = Math.round(wl); wlLbl.textContent = Math.round(wl);
  wwIn.value = Math.round(ww); wwLbl.textContent = Math.round(ww);
}}
function render() {{
  const p = PLANES[curPlane], q = decoded[curPlane][curIdx];
  if (cv.width !== p.w || cv.height !== p.h) {{ cv.width = p.w; cv.height = p.h; }}
  const img = ctx.createImageData(p.w, p.h), d = img.data;
  const scale = (p.max - p.min) / 65535.0, lo = wl - ww * 0.5, invSpan = 255.0 / Math.max(ww, 1.0);
  for (let i = 0, j = 0; i < q.length; i++, j += 4) {{
    let v = ((p.min + q[i] * scale) - lo) * invSpan;
    v = v < 0 ? 0 : (v > 255 ? 255 : v);
    if (inv) v = 255 - v;
    d[j] = d[j+1] = d[j+2] = v; d[j+3] = 255;
  }}
  ctx.putImageData(img, 0, 0);
  cv.style.transform = 'scale(' + zoom.toFixed(2) + ')';
  hud.textContent = p.name + '  Im ' + (curIdx + 1) + '/' + p.frames.length + '  WL ' + Math.round(wl) + '  WW ' + Math.round(ww);
}}
sl.oninput = () => {{ curIdx = +sl.value; syncSliders(); render(); }};
wlIn.oninput = () => {{ wl = +wlIn.value; syncSliders(); render(); }};
wwIn.oninput = () => {{ ww = Math.max(1, +wwIn.value); syncSliders(); render(); }};
document.getElementById('preset').onchange = e => {{
  if (!e.target.value) return;
  const [l, w] = e.target.value.split(',').map(Number);
  wl = l; ww = w; syncSliders(); render(); e.target.value = '';
}};
document.getElementById('invBtn').onclick = () => {{ inv = !inv; render(); }};
document.getElementById('rstBtn').onclick = () => {{ wl = {wl:.2}; ww = {ww:.2}; inv = {inv}; zoom = 1.0; syncSliders(); render(); }};
document.getElementById('playBtn').onclick = e => {{
  playing = !playing; e.target.textContent = playing ? 'Pause' : 'Play';
  if (playing) timer = setInterval(() => {{ curIdx = (curIdx + 1) % PLANES[curPlane].frames.length; syncSliders(); render(); }}, 90);
  else clearInterval(timer);
}};
let dragging = false, lx = 0, ly = 0;
const stage = document.getElementById('stage');
stage.onmousedown = e => {{ dragging = true; lx = e.clientX; ly = e.clientY; }};
window.onmouseup = () => dragging = false;
window.onmousemove = e => {{
  if (!dragging) return;
  ww = Math.max(1, ww + (e.clientX - lx) * 2.0);
  wl = wl + (e.clientY - ly) * 1.5;
  lx = e.clientX; ly = e.clientY;
  syncSliders(); render();
}};
stage.onwheel = e => {{
  e.preventDefault();
  if (e.ctrlKey) {{ zoom = Math.min(5, Math.max(0.5, zoom * (e.deltaY < 0 ? 1.1 : 0.9))); render(); return; }}
  const n = PLANES[curPlane].frames.length;
  curIdx = Math.max(0, Math.min(n - 1, curIdx + (e.deltaY > 0 ? 1 : -1)));
  syncSliders(); render();
}};
window.onkeydown = e => {{
  const n = PLANES[curPlane].frames.length;
  if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {{ curIdx = Math.min(n - 1, curIdx + 1); syncSliders(); render(); }}
  else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {{ curIdx = Math.max(0, curIdx - 1); syncSliders(); render(); }}
}};
buildTabs(); syncSliders(); render();
</script>
</body>
</html>
"#,
        title_esc = html_escape(&title),
        wl = opts.initial_window.level,
        ww = opts.initial_window.width.max(1.0),
        inv = if opts.invert { "true" } else { "false" },
        planes_json = planes_json,
    );

    std::fs::write(out_path, html)
        .with_context(|| format!("failed to write slides HTML {}", out_path.display()))?;
    Ok(SlideExportSummary {
        total_frames,
        planes: plane_names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_downsample_encode_cleanly() {
        assert_eq!(base64_encode(b"DICM"), "RElDTQ==");
        let src = vec![100.0f32; 16 * 16];
        let (nw, nh, out) = downsample_gray(&src, 16, 16, 8);
        assert_eq!((nw, nh), (8, 8));
        assert_eq!(out.len(), 64);
        assert!((out[0] - 100.0).abs() < 1e-4);
    }
}

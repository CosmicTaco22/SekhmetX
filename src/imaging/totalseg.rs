//! TotalSegmentator integration & Anatomy Study Mode overlay (`totalseg`).
//!
//! Inspired by `ThalesMMS/TotalSegmentator-OsiriX-Horos-Plugin`:
//! - Detects or provisions an isolated Python venv with `TotalSegmentator`.
//! - Exports the active CT/MR series to a temp directory, runs `TotalSegmentator`,
//!   and loads the resulting `.nii` / `.nii.gz` anatomical label masks back into
//!   SekhmetX with per-organ visibility toggles, volumes (cm³), and cursor hover
//!   structure identification ("Study Mode").

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

use crate::dicom_index::Series;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotalSegTask {
    Total,
    TotalMr,
    Body,
    LungVessels,
    CoronaryArteries,
    LiverVessels,
    VertebraeBody,
}

impl TotalSegTask {
    pub const ALL: [Self; 7] = [
        Self::Total,
        Self::TotalMr,
        Self::Body,
        Self::LungVessels,
        Self::CoronaryArteries,
        Self::LiverVessels,
        Self::VertebraeBody,
    ];

    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::Total => "total",
            Self::TotalMr => "total_mr",
            Self::Body => "body",
            Self::LungVessels => "lung_vessels",
            Self::CoronaryArteries => "coronary_arteries",
            Self::LiverVessels => "liver_vessels",
            Self::VertebraeBody => "vertebrae_body",
        }
    }

    pub const fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Total, false) => "CT Whole Body (117 structures)",
            (Self::Total, true) => "TC Cuerpo Completo (117 estructuras)",
            (Self::TotalMr, false) => "MR Whole Body (50+ structures)",
            (Self::TotalMr, true) => "RM Cuerpo Completo (50+ estructuras)",
            (Self::Body, false) => "Body Contour",
            (Self::Body, true) => "Contorno Corporal",
            (Self::LungVessels, false) => "Lung Vessels & Airways",
            (Self::LungVessels, true) => "Vasos Pulmonares y Vía Aérea",
            (Self::CoronaryArteries, false) => "Coronary Arteries",
            (Self::CoronaryArteries, true) => "Arterias Coronarias",
            (Self::LiverVessels, false) => "Liver Vessels",
            (Self::LiverVessels, true) => "Vasos Hepáticos",
            (Self::VertebraeBody, false) => "Vertebral Bodies",
            (Self::VertebraeBody, true) => "Cuerpos Vertebrales",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AnatomyStructure {
    pub id: u16,
    pub name: String,
    pub color: [u8; 3],
    pub visible: bool,
    pub volume_cm3: f64,
}

#[derive(Debug, Clone)]
pub struct AnatomyOverlay {
    pub series_key: (usize, usize),
    pub width: usize,
    pub height: usize,
    pub depth: usize,
    /// Optional 3×4 affine mapping DICOM patient LPS (mm) → NIfTI voxel `(i, j, k)`.
    /// Enables exact pixel-for-pixel alignment on 2D, Axial/Coronal/Sagittal MPR, and Oblique MPR.
    pub lps_to_ijk: Option<[[f64; 4]; 3]>,
    /// Label ID per voxel (`0` = background), indexed `(z * height + y) * width + x`.
    pub labels: Vec<u16>,
    pub structures: Vec<AnatomyStructure>,
}

/// Inverts a 3×4 affine `[A | t]` into `[A^-1 | -A^-1 * t]`.
pub fn invert_3x4_affine(m: [[f64; 4]; 3]) -> Option<[[f64; 4]; 3]> {
    let a = m[0][0];
    let b = m[0][1];
    let c = m[0][2];
    let d = m[1][0];
    let e = m[1][1];
    let f = m[1][2];
    let g = m[2][0];
    let h = m[2][1];
    let i = m[2][2];

    let c00 = e * i - f * h;
    let c01 = -(d * i - f * g);
    let c02 = d * h - e * g;
    let c10 = -(b * i - c * h);
    let c11 = a * i - c * g;
    let c12 = -(a * h - b * g);
    let c20 = b * f - c * e;
    let c21 = -(a * f - c * d);
    let c22 = a * e - b * d;

    let det = a * c00 + b * c01 + c * c02;
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let r = [
        [c00 * inv, c10 * inv, c20 * inv],
        [c01 * inv, c11 * inv, c21 * inv],
        [c02 * inv, c12 * inv, c22 * inv],
    ];
    let tx = m[0][3];
    let ty = m[1][3];
    let tz = m[2][3];
    Some([
        [r[0][0], r[0][1], r[0][2], -(r[0][0] * tx + r[0][1] * ty + r[0][2] * tz)],
        [r[1][0], r[1][1], r[1][2], -(r[1][0] * tx + r[1][1] * ty + r[1][2] * tz)],
        [r[2][0], r[2][1], r[2][2], -(r[2][0] * tx + r[2][1] * ty + r[2][2] * tz)],
    ])
}

fn apply_3x4(m: &[[f64; 4]; 3], p: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

impl AnatomyOverlay {
    /// Looks up the visible structure name and volume at voxel `(x, y, z)`.
    pub fn structure_at(&self, x: usize, y: usize, z: usize) -> Option<&AnatomyStructure> {
        if x >= self.width || y >= self.height || z >= self.depth {
            return None;
        }
        let id = self.labels[(z * self.height + y) * self.width + x];
        if id == 0 {
            return None;
        }
        self.structures.iter().find(|s| s.id == id && s.visible)
    }

    /// Looks up the visible structure at image pixel `(px_x, px_y)` of any 2D or 3D MPR `frame`.
    pub fn structure_at_frame(
        &self,
        frame: &crate::frame::Frame,
        px_x: f32,
        px_y: f32,
        fallback_z: usize,
    ) -> Option<&AnatomyStructure> {
        if let Some(m) = self.lps_to_ijk
            && let Some(lps) = frame.patient_coords_at(px_x as f64, px_y as f64)
        {
            let ijk = apply_3x4(&m, lps);
            let ix = ijk[0].round() as isize;
            let iy = ijk[1].round() as isize;
            let iz = ijk[2].round() as isize;
            if ix >= 0 && iy >= 0 && iz >= 0 {
                return self.structure_at(ix as usize, iy as usize, iz as usize);
            }
            return None;
        }
        if px_x < 0.0 || px_y < 0.0 {
            return None;
        }
        let sx = ((px_x / frame.width.max(1) as f32) * self.width as f32).floor() as usize;
        let sy = ((px_y / frame.height.max(1) as f32) * self.height as f32).floor() as usize;
        self.structure_at(sx, sy, fallback_z)
    }

    /// Renders an RGBA overlay aligned to any 2D or 3D MPR `frame` (Axial, Coronal, Sagittal, or Oblique).
    pub fn render_frame_rgba(
        &self,
        frame: &crate::frame::Frame,
        fallback_z: usize,
        opacity: f32,
    ) -> (usize, usize, Vec<u8>) {
        if let (Some(m), Some(origin), Some((rs, cs))) =
            (self.lps_to_ijk, frame.origin, frame.spacing)
            && frame.is_3d_plane
        {
            let ow = (frame.width as usize).clamp(1, 512);
            let oh = (frame.height as usize).clamp(1, 512);
            let mut rgba = vec![0u8; ow * oh * 4];
            let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
            let max_id = self.structures.iter().map(|s| s.id as usize).max().unwrap_or(0);
            let mut lut: Vec<Option<[u8; 3]>> = vec![None; max_id + 1];
            for s in &self.structures {
                if s.visible {
                    lut[s.id as usize] = Some(s.color);
                }
            }
            let sx = frame.width as f64 / ow as f64;
            let sy = frame.height as f64 / oh as f64;
            let o = frame.orientation;
            let base = apply_3x4(&m, origin);
            let du_lps = [o[0] * cs * sx, o[1] * cs * sx, o[2] * cs * sx];
            let dv_lps = [o[3] * rs * sy, o[4] * rs * sy, o[5] * rs * sy];
            let du = [
                m[0][0] * du_lps[0] + m[0][1] * du_lps[1] + m[0][2] * du_lps[2],
                m[1][0] * du_lps[0] + m[1][1] * du_lps[1] + m[1][2] * du_lps[2],
                m[2][0] * du_lps[0] + m[2][1] * du_lps[1] + m[2][2] * du_lps[2],
            ];
            let dv = [
                m[0][0] * dv_lps[0] + m[0][1] * dv_lps[1] + m[0][2] * dv_lps[2],
                m[1][0] * dv_lps[0] + m[1][1] * dv_lps[1] + m[1][2] * dv_lps[2],
                m[2][0] * dv_lps[0] + m[2][1] * dv_lps[1] + m[2][2] * dv_lps[2],
            ];
            let (nw, nh, nd) = (self.width as isize, self.height as isize, self.depth as isize);
            let stride_y = self.width;
            let stride_z = self.width * self.height;
            for y in 0..oh {
                let yf = y as f64;
                let ry0 = base[0] + yf * dv[0];
                let ry1 = base[1] + yf * dv[1];
                let ry2 = base[2] + yf * dv[2];
                let row_off = y * ow;
                for x in 0..ow {
                    let xf = x as f64;
                    let ix = (ry0 + xf * du[0]).round() as isize;
                    let iy = (ry1 + xf * du[1]).round() as isize;
                    let iz = (ry2 + xf * du[2]).round() as isize;
                    if ix >= 0 && ix < nw && iy >= 0 && iy < nh && iz >= 0 && iz < nd {
                        let id =
                            self.labels[iz as usize * stride_z + iy as usize * stride_y + ix as usize]
                                as usize;
                        if id > 0
                            && let Some(Some([r, g, b])) = lut.get(id)
                        {
                            let o4 = (row_off + x) * 4;
                            rgba[o4] = *r;
                            rgba[o4 + 1] = *g;
                            rgba[o4 + 2] = *b;
                            rgba[o4 + 3] = alpha;
                        }
                    }
                }
            }
            return (ow, oh, rgba);
        }
        (self.width, self.height, self.render_slice_rgba(fallback_z, opacity))
    }

    /// Renders an RGBA overlay image for slice `z` at `opacity` (0..=1).
    pub fn render_slice_rgba(&self, z: usize, opacity: f32) -> Vec<u8> {
        let mut rgba = vec![0u8; self.width * self.height * 4];
        if z >= self.depth {
            return rgba;
        }
        let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        let max_id = self.structures.iter().map(|s| s.id as usize).max().unwrap_or(0);
        let mut lut: Vec<Option<[u8; 3]>> = vec![None; max_id + 1];
        for s in &self.structures {
            if s.visible {
                lut[s.id as usize] = Some(s.color);
            }
        }
        let base = z * self.height * self.width;
        for i in 0..(self.width * self.height) {
            let id = self.labels[base + i] as usize;
            if id > 0
                && let Some(Some([r, g, b])) = lut.get(id)
            {
                let o = i * 4;
                rgba[o] = *r;
                rgba[o + 1] = *g;
                rgba[o + 2] = *b;
                rgba[o + 3] = alpha;
            }
        }
        rgba
    }
}

/// Deterministic, visually distinct anatomical color palette.
pub fn palette_color(id: u16) -> [u8; 3] {
    const PALETTE: [[u8; 3]; 16] = [
        [235, 87, 87],
        [47, 128, 237],
        [39, 174, 96],
        [242, 201, 76],
        [155, 81, 224],
        [86, 204, 242],
        [242, 153, 74],
        [235, 110, 180],
        [111, 207, 151],
        [187, 107, 217],
        [255, 140, 105],
        [64, 224, 208],
        [173, 255, 47],
        [255, 215, 0],
        [135, 206, 250],
        [255, 105, 180],
    ];
    PALETTE[(id.saturating_sub(1) as usize) % PALETTE.len()]
}

pub(crate) fn totalseg_venv_dir() -> PathBuf {
    crate::crash_log::app_data_dir().join("totalseg-venv")
}

#[cfg(windows)]
pub(crate) fn configure_bg_command(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn configure_bg_command(_cmd: &mut std::process::Command) {}

/// Finds an installed `TotalSegmentator` CLI binary (in SekhmetX's managed venv or on `PATH`)
/// using pure filesystem checks (never spawns subprocesses).
pub fn find_totalseg_executable() -> Option<PathBuf> {
    let venv = totalseg_venv_dir();
    let names: &[&str] = if cfg!(windows) {
        &["TotalSegmentator.exe", "TotalSegmentator"]
    } else {
        &["TotalSegmentator"]
    };
    let venv_bin = if cfg!(windows) {
        venv.join("Scripts")
    } else {
        venv.join("bin")
    };
    for name in names {
        let p = venv_bin.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in names {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum GpuVendor {
    Nvidia(String),
    AppleSilicon,
    AmdRocmLinux(String),
    AmdRocmWindows { name: String, arch_url: &'static str },
    IntelArcXpu(String),
}

/// Detects the best supported AI accelerator GPU in priority order:
/// NVIDIA CUDA > Apple Silicon Metal > AMD ROCm (Linux / Windows RX 7000 & 9000) > Intel Arc XPU (Alchemist & Battlemage).
/// Must only be called from a background thread.
fn detect_ai_gpu() -> Option<GpuVendor> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Some(GpuVendor::AppleSilicon);
    }
    if cfg!(target_os = "macos") {
        return None;
    }

    // 1. NVIDIA (always checked first so systems with RTX + integrated AMD/Intel iGPU pick NVIDIA)
    {
        let mut cmd = std::process::Command::new("nvidia-smi");
        configure_bg_command(&mut cmd);
        if let Ok(out) = cmd
            .args(["--query-gpu=name", "--format=csv,noheader"])
            .output()
            && out.status.success()
        {
            let name = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() {
                return Some(GpuVendor::Nvidia(name));
            }
        }
    }

    // 2. Linux AMD ROCm (stable official PyTorch wheels)
    #[cfg(target_os = "linux")]
    {
        if std::path::Path::new("/dev/kfd").exists() {
            let mut cmd = std::process::Command::new("rocm-smi");
            let name = cmd
                .arg("--showproductname")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .find(|l| l.contains("Card series") || l.contains("Radeon") || l.contains("Instinct"))
                        .map(|l| l.trim().to_string())
                })
                .unwrap_or_else(|| "AMD ROCm GPU".to_string());
            return Some(GpuVendor::AmdRocmLinux(name));
        }
        // Linux Intel Arc (Alchemist / Battlemage) via lspci
        if let Ok(out) = std::process::Command::new("lspci").output()
            && out.status.success()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = text.lines().find(|l| {
                let lo = l.to_ascii_lowercase();
                (lo.contains("vga") || lo.contains("display"))
                    && lo.contains("intel")
                    && (lo.contains("arc") || lo.contains("battlemage"))
            }) {
                return Some(GpuVendor::IntelArcXpu(line.trim().to_string()));
            }
        }
    }

    // 3. Windows discrete AMD RX 7000/9000 (ROCm preview) or Intel Arc (Alchemist / Battlemage XPU)
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("powershell");
        configure_bg_command(&mut cmd);
        if let Ok(out) = cmd
            .args([
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name) -join \"`n\"",
            ])
            .output()
            && out.status.success()
        {
            let names: Vec<String> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            for name in &names {
                let lo = name.to_ascii_lowercase();
                if lo.contains("radeon") && (lo.contains("rx 9") || lo.contains("w9")) {
                    return Some(GpuVendor::AmdRocmWindows {
                        name: name.clone(),
                        arch_url: "https://rocm.nightlies.amd.com/v2/gfx120X-all/",
                    });
                }
                if lo.contains("radeon") && (lo.contains("rx 7") || lo.contains("w7")) {
                    return Some(GpuVendor::AmdRocmWindows {
                        name: name.clone(),
                        arch_url: "https://rocm.nightlies.amd.com/v2/gfx110X-all/",
                    });
                }
            }
            for name in &names {
                let lo = name.to_ascii_lowercase();
                if lo.contains("intel") && (lo.contains("arc") || lo.contains("battlemage")) {
                    return Some(GpuVendor::IntelArcXpu(name.clone()));
                }
            }
        }
    }

    None
}

/// Runs `cmd` with unbuffered stdout/stderr, streaming lines live to `on_progress`
/// (splitting on both `\n` and `\r` so pip / tqdm progress bars appear in real time).
pub(crate) fn run_command_streaming(
    mut cmd: std::process::Command,
    label: &str,
    on_progress: &mut dyn FnMut(&str),
) -> Result<()> {
    use std::process::Stdio;

    configure_bg_command(&mut cmd);
    cmd.env("PYTHONUNBUFFERED", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to launch {label}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let mut recent: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    let (tx, rx) = std::sync::mpsc::channel::<String>();

    let pump = |mut reader: Box<dyn Read + Send>, tx: std::sync::mpsc::Sender<String>| {
        let mut buf = [0u8; 512];
        let mut line = Vec::<u8>::new();
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b == b'\n' || b == b'\r' {
                    if !line.is_empty() {
                        let s = String::from_utf8_lossy(&line).trim().to_string();
                        if !s.is_empty() {
                            let _ = tx.send(s);
                        }
                        line.clear();
                    }
                } else if line.len() < 400 {
                    line.push(b);
                }
            }
        }
        if !line.is_empty() {
            let s = String::from_utf8_lossy(&line).trim().to_string();
            if !s.is_empty() {
                let _ = tx.send(s);
            }
        }
    };

    std::thread::scope(|s| {
        if let Some(out) = stdout {
            let tx1 = tx.clone();
            s.spawn(move || pump(Box::new(out), tx1));
        }
        if let Some(err) = stderr {
            let tx2 = tx.clone();
            s.spawn(move || pump(Box::new(err), tx2));
        }
        drop(tx);
        while let Ok(msg) = rx.recv() {
            on_progress(&msg);
            if recent.len() >= 8 {
                recent.pop_front();
            }
            recent.push_back(msg);
        }
    });

    let status = child.wait().with_context(|| format!("failed waiting for {label}"))?;
    if !status.success() {
        let tail = recent.into_iter().collect::<Vec<_>>().join(" | ");
        return Err(anyhow!("{label} failed: {tail}"));
    }
    Ok(())
}

/// Parses `"Python 3.13.14"` into `(3, 13)`.
fn parse_python_minor(version_output: &str) -> Option<(u32, u32)> {
    let tok = version_output
        .split_whitespace()
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    let mut parts = tok.split('.');
    let maj = parts.next()?.parse::<u32>().ok()?;
    let min = parts.next()?.parse::<u32>().ok()?;
    Some((maj, min))
}

fn is_pytorch_compatible_python(ver: (u32, u32)) -> bool {
    ver.0 == 3 && (10..=13).contains(&ver.1)
}

fn probe_python_version(program: &str, args: &[&str]) -> Option<(u32, u32)> {
    let mut cmd = std::process::Command::new(program);
    configure_bg_command(&mut cmd);
    let out = cmd.args(args).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = format!(
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    parse_python_minor(&text)
}

/// Finds a PyTorch-compatible Python interpreter (3.10–3.13) so cutting-edge Python 3.14/3.15
/// installations on PATH don't break `pip install torch`.
pub(crate) fn find_compatible_python() -> Result<(String, Vec<String>, (u32, u32))> {
    let candidates: Vec<(&str, Vec<&str>)> = if cfg!(windows) {
        vec![
            ("py", vec!["-3.12"]),
            ("py", vec!["-3.13"]),
            ("py", vec!["-3.11"]),
            ("py", vec!["-3.10"]),
            ("python", vec![]),
        ]
    } else {
        vec![
            ("python3.12", vec![]),
            ("python3.13", vec![]),
            ("python3.11", vec![]),
            ("python3.10", vec![]),
            ("python3", vec![]),
        ]
    };
    let mut found_incompatible: Option<(u32, u32)> = None;
    for (prog, args) in candidates {
        if let Some(ver) = probe_python_version(prog, &args) {
            if is_pytorch_compatible_python(ver) {
                return Ok((
                    prog.to_string(),
                    args.into_iter().map(String::from).collect(),
                    ver,
                ));
            }
            found_incompatible = Some(ver);
        }
    }
    if let Some((maj, min)) = found_incompatible {
        Err(anyhow!(
            "Found Python {maj}.{min}, which is not yet supported by PyTorch/TotalSegmentator — please install Python 3.12 or 3.13"
        ))
    } else {
        Err(anyhow!(
            "Python 3.10–3.13 not found on PATH — install Python 3.12 or 3.13 first"
        ))
    }
}

/// Creates an isolated Python venv in `<app_data>/totalseg-venv` and installs `TotalSegmentator`,
/// automatically choosing a PyTorch-compatible Python (3.10–3.13), rebuilding any incompatible venv,
/// and installing PyTorch with CUDA 12.8 (RTX 30/40/50-series) when an NVIDIA GPU is detected.
pub fn install_totalseg_environment(
    prefer_gpu: bool,
    mut on_progress: impl FnMut(&str),
) -> Result<PathBuf> {
    let venv = totalseg_venv_dir();
    let venv_py = if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    };
    let (py_prog, py_args, (py_maj, py_min)) = find_compatible_python()?;

    // If an existing venv was created with an incompatible Python (e.g. 3.15), recreate it seamlessly.
    let need_create_venv = if venv_py.is_file() {
        match probe_python_version(&venv_py.to_string_lossy(), &[]) {
            Some(ver) if is_pytorch_compatible_python(ver) => false,
            other => {
                on_progress(&format!(
                    "Replacing incompatible venv ({other:?}) with Python {py_maj}.{py_min}…"
                ));
                let _ = std::fs::remove_dir_all(&venv);
                true
            }
        }
    } else {
        if venv.exists() {
            let _ = std::fs::remove_dir_all(&venv);
        }
        true
    };

    if need_create_venv {
        on_progress(&format!(
            "Creating isolated Python {py_maj}.{py_min} environment (totalseg-venv)…"
        ));
        let mut cmd = std::process::Command::new(&py_prog);
        cmd.args(&py_args);
        cmd.args(["-m", "venv", &venv.to_string_lossy()]);
        run_command_streaming(cmd, "python -m venv", &mut on_progress)?;
    }

    if prefer_gpu
        && let Some(gpu) = detect_ai_gpu()
    {
        let mut gpu_ok = false;
        match gpu {
            GpuVendor::Nvidia(name) => {
                on_progress(&format!(
                    "NVIDIA GPU detected ({name}) — installing PyTorch with CUDA…"
                ));
                for (tag, url) in [
                    ("CUDA 12.8", "https://download.pytorch.org/whl/cu128"),
                    ("CUDA 12.6", "https://download.pytorch.org/whl/cu126"),
                    ("CUDA 12.4", "https://download.pytorch.org/whl/cu124"),
                ] {
                    on_progress(&format!("Trying PyTorch {tag} wheels…"));
                    let mut cuda_cmd = std::process::Command::new(&venv_py);
                    cuda_cmd.args([
                        "-m",
                        "pip",
                        "install",
                        "--disable-pip-version-check",
                        "--upgrade",
                        "--index-url",
                        url,
                        "torch",
                        "torchvision",
                    ]);
                    if run_command_streaming(
                        cuda_cmd,
                        &format!("pip install torch ({tag})"),
                        &mut on_progress,
                    )
                    .is_ok()
                    {
                        gpu_ok = true;
                        break;
                    }
                }
            }
            GpuVendor::AppleSilicon => {
                on_progress("Apple Silicon detected — PyTorch will use Metal (MPS) acceleration.");
                gpu_ok = true;
            }
            GpuVendor::AmdRocmLinux(name) => {
                on_progress(&format!(
                    "AMD ROCm GPU detected ({name}) — installing PyTorch with ROCm…"
                ));
                for (tag, url) in [
                    ("ROCm 6.3", "https://download.pytorch.org/whl/rocm6.3"),
                    ("ROCm 6.2", "https://download.pytorch.org/whl/rocm6.2"),
                ] {
                    on_progress(&format!("Trying PyTorch {tag} wheels…"));
                    let mut rocm_cmd = std::process::Command::new(&venv_py);
                    rocm_cmd.args([
                        "-m",
                        "pip",
                        "install",
                        "--disable-pip-version-check",
                        "--upgrade",
                        "--index-url",
                        url,
                        "torch",
                        "torchvision",
                    ]);
                    if run_command_streaming(
                        rocm_cmd,
                        &format!("pip install torch ({tag})"),
                        &mut on_progress,
                    )
                    .is_ok()
                    {
                        gpu_ok = true;
                        break;
                    }
                }
            }
            GpuVendor::AmdRocmWindows { name, arch_url } => {
                on_progress(&format!(
                    "AMD Radeon GPU detected ({name}) — trying Windows ROCm preview PyTorch wheels…"
                ));
                let mut rocm_cmd = std::process::Command::new(&venv_py);
                rocm_cmd.args([
                    "-m",
                    "pip",
                    "install",
                    "--disable-pip-version-check",
                    "--pre",
                    "--upgrade",
                    "--index-url",
                    arch_url,
                    "torch",
                    "torchvision",
                ]);
                if run_command_streaming(rocm_cmd, "pip install torch (AMD ROCm)", &mut on_progress)
                    .is_ok()
                {
                    gpu_ok = true;
                }
            }
            GpuVendor::IntelArcXpu(name) => {
                on_progress(&format!(
                    "Intel Arc GPU detected ({name}) — installing PyTorch with Intel XPU…"
                ));
                let mut xpu_cmd = std::process::Command::new(&venv_py);
                xpu_cmd.args([
                    "-m",
                    "pip",
                    "install",
                    "--disable-pip-version-check",
                    "--upgrade",
                    "--index-url",
                    "https://download.pytorch.org/whl/xpu",
                    "torch",
                    "torchvision",
                ]);
                if run_command_streaming(xpu_cmd, "pip install torch (Intel XPU)", &mut on_progress)
                    .is_ok()
                {
                    gpu_ok = true;
                }
            }
        }
        if !gpu_ok {
            on_progress("GPU PyTorch wheels unavailable for this system — continuing with CPU PyTorch…");
        }
    }

    on_progress("Installing TotalSegmentator & dependencies…");
    let mut cmd = std::process::Command::new(&venv_py);
    cmd.args([
        "-m",
        "pip",
        "install",
        "--disable-pip-version-check",
        "--upgrade",
        "--upgrade-strategy",
        "only-if-needed",
        "TotalSegmentator",
    ]);
    run_command_streaming(cmd, "pip install TotalSegmentator", &mut on_progress)?;
    find_totalseg_executable()
        .ok_or_else(|| anyhow!("TotalSegmentator installed but executable not found"))
}

struct NiftiVolume {
    nx: usize,
    ny: usize,
    nz: usize,
    pixdim: [f64; 3],
    lps_to_ijk: Option<[[f64; 4]; 3]>,
    labels: Vec<u16>,
}

/// Parses NIfTI-1 `sform` (`srow_x/y/z`) or `qform` (quaternion) into an inverse
/// affine mapping DICOM patient LPS (mm) → NIfTI `(i, j, k)`.
fn parse_nifti_lps_to_ijk(bytes: &[u8], dx: f64, dy: f64, dz: f64) -> Option<[[f64; 4]; 3]> {
    let f32_at = |off: usize| -> f64 {
        f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap_or([0; 4])) as f64
    };
    let qform_code = i16::from_le_bytes(bytes[252..254].try_into().ok()?);
    let sform_code = i16::from_le_bytes(bytes[254..256].try_into().ok()?);

    // NIfTI stores RAS (Right, Anterior, Superior); DICOM uses LPS (-R, -A, +S).
    if sform_code > 0 {
        let sx = [f32_at(280), f32_at(284), f32_at(288), f32_at(292)];
        let sy = [f32_at(296), f32_at(300), f32_at(304), f32_at(308)];
        let sz = [f32_at(312), f32_at(316), f32_at(320), f32_at(324)];
        let ijk_to_lps = [
            [-sx[0], -sx[1], -sx[2], -sx[3]],
            [-sy[0], -sy[1], -sy[2], -sy[3]],
            [sz[0], sz[1], sz[2], sz[3]],
        ];
        if let Some(inv) = invert_3x4_affine(ijk_to_lps) {
            return Some(inv);
        }
    }
    if qform_code > 0 {
        let qfac = if f32_at(76) < 0.0 { -1.0 } else { 1.0 };
        let b = f32_at(256);
        let c = f32_at(260);
        let d = f32_at(264);
        let a = (1.0 - (b * b + c * c + d * d)).max(0.0).sqrt();
        let r00 = a * a + b * b - c * c - d * d;
        let r01 = 2.0 * (b * c - a * d);
        let r02 = 2.0 * (b * d + a * c);
        let r10 = 2.0 * (b * c + a * d);
        let r11 = a * a + c * c - b * b - d * d;
        let r12 = 2.0 * (c * d - a * b);
        let r20 = 2.0 * (b * d - a * c);
        let r21 = 2.0 * (c * d + a * b);
        let r22 = a * a + d * d - b * b - c * c;
        let qx = f32_at(268);
        let qy = f32_at(272);
        let qz = f32_at(276);
        let dz_q = dz * qfac;
        let ijk_to_lps = [
            [-r00 * dx, -r01 * dy, -r02 * dz_q, -qx],
            [-r10 * dx, -r11 * dy, -r12 * dz_q, -qy],
            [r20 * dx, r21 * dy, r22 * dz_q, qz],
        ];
        return invert_3x4_affine(ijk_to_lps);
    }
    None
}

/// Parses a NIfTI-1 (`.nii` or `.nii.gz`) integer label volume.
fn load_nifti_labels(path: &Path) -> Result<NiftiVolume> {
    let raw_bytes = std::fs::read(path)
        .with_context(|| format!("failed to read NIfTI {}", path.display()))?;
    let bytes = if raw_bytes.len() >= 2 && raw_bytes[0] == 0x1f && raw_bytes[1] == 0x8b {
        let mut dec = GzDecoder::new(&raw_bytes[..]);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)
            .context("failed to gunzip .nii.gz")?;
        out
    } else {
        raw_bytes
    };
    if bytes.len() < 348 {
        return Err(anyhow!("file too small to be NIfTI-1 (< 348 bytes)"));
    }
    let hdr_size = i32::from_le_bytes(bytes[0..4].try_into()?);
    if hdr_size != 348 {
        return Err(anyhow!("unsupported NIfTI header size {hdr_size} (expected 348 LE)"));
    }
    let nx = i16::from_le_bytes(bytes[42..44].try_into()?).max(1) as usize;
    let ny = i16::from_le_bytes(bytes[44..46].try_into()?).max(1) as usize;
    let nz = i16::from_le_bytes(bytes[46..48].try_into()?).max(1) as usize;
    let datatype = i16::from_le_bytes(bytes[70..72].try_into()?);
    let dx = f32::from_le_bytes(bytes[80..84].try_into()?).abs().max(0.01) as f64;
    let dy = f32::from_le_bytes(bytes[84..88].try_into()?).abs().max(0.01) as f64;
    let dz = f32::from_le_bytes(bytes[88..92].try_into()?).abs().max(0.01) as f64;
    let vox_offset = f32::from_le_bytes(bytes[108..112].try_into()?).max(348.0) as usize;

    let count = nx * ny * nz;
    let data = bytes
        .get(vox_offset..)
        .ok_or_else(|| anyhow!("NIfTI voxel offset {vox_offset} past end of file"))?;
    let mut labels = Vec::with_capacity(count);
    match datatype {
        2 => {
            // DT_UINT8
            for i in 0..count {
                labels.push(*data.get(i).unwrap_or(&0) as u16);
            }
        }
        4 => {
            // DT_INT16
            for i in 0..count {
                let b = data.get(i * 2..i * 2 + 2).unwrap_or(&[0, 0]);
                labels.push(i16::from_le_bytes([b[0], b[1]]).max(0) as u16);
            }
        }
        512 => {
            // DT_UINT16
            for i in 0..count {
                let b = data.get(i * 2..i * 2 + 2).unwrap_or(&[0, 0]);
                labels.push(u16::from_le_bytes([b[0], b[1]]));
            }
        }
        8 => {
            // DT_INT32
            for i in 0..count {
                let b = data.get(i * 4..i * 4 + 4).unwrap_or(&[0, 0, 0, 0]);
                labels.push(i32::from_le_bytes([b[0], b[1], b[2], b[3]]).clamp(0, u16::MAX as i32) as u16);
            }
        }
        16 => {
            // DT_FLOAT32
            for i in 0..count {
                let b = data.get(i * 4..i * 4 + 4).unwrap_or(&[0, 0, 0, 0]);
                labels.push(f32::from_le_bytes([b[0], b[1], b[2], b[3]]).round().clamp(0.0, u16::MAX as f32) as u16);
            }
        }
        other => return Err(anyhow!("unsupported NIfTI datatype code {other}")),
    }
    let lps_to_ijk = parse_nifti_lps_to_ijk(&bytes, dx, dy, dz);
    Ok(NiftiVolume {
        nx,
        ny,
        nz,
        pixdim: [dx, dy, dz],
        lps_to_ijk,
        labels,
    })
}

/// Parses a 3D Slicer `.nrrd` (`NRRD0004`/`NRRD0005`, raw or gzip) integer labelmap.
fn load_nrrd_labels(path: &Path) -> Result<NiftiVolume> {
    let raw = std::fs::read(path)
        .with_context(|| format!("failed to read NRRD {}", path.display()))?;
    // NRRD header ends at the first blank line (`\n\n` or `\r\n\r\n`).
    let (hdr_end, data_start) = if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
        (pos, pos + 2)
    } else if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        (pos, pos + 4)
    } else {
        return Err(anyhow!("invalid NRRD file: missing blank line after header"));
    };
    let header_str = std::str::from_utf8(&raw[..hdr_end]).context("NRRD header is not UTF-8")?;
    let mut sizes = [0usize; 3];
    let mut pixdim = [1.0f64; 3];
    let mut dtype = String::new();
    let mut encoding = String::from("raw");
    let mut big_endian = false;

    for line in header_str.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("NRRD") {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "type" => dtype = val.to_ascii_lowercase(),
            "encoding" => encoding = val.to_ascii_lowercase(),
            "endian" => big_endian = val.eq_ignore_ascii_case("big"),
            "sizes" => {
                let nums: Vec<usize> = val
                    .split_whitespace()
                    .filter_map(|s| s.parse::<usize>().ok())
                    .collect();
                if nums.len() >= 3 {
                    sizes = [nums[0], nums[1], nums[2]];
                }
            }
            "spacings" => {
                let nums: Vec<f64> = val
                    .split_whitespace()
                    .filter_map(|s| s.parse::<f64>().ok())
                    .collect();
                for i in 0..3.min(nums.len()) {
                    if nums[i].is_finite() && nums[i] > 0.0 {
                        pixdim[i] = nums[i];
                    }
                }
            }
            "space directions" => {
                let mut axis = 0usize;
                for part in val.split(')') {
                    if axis >= 3 {
                        break;
                    }
                    if let Some((_, inner)) = part.split_once('(') {
                        let comps: Vec<f64> = inner
                            .split(',')
                            .filter_map(|s| s.trim().parse::<f64>().ok())
                            .collect();
                        if comps.len() == 3 {
                            let len = (comps[0] * comps[0] + comps[1] * comps[1] + comps[2] * comps[2]).sqrt();
                            if len > 1e-6 {
                                pixdim[axis] = len;
                            }
                            axis += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let [nx, ny, nz] = sizes;
    if nx == 0 || ny == 0 || nz == 0 {
        return Err(anyhow!("NRRD missing 3D sizes field"));
    }
    let payload = if encoding == "gzip" || encoding == "gz" {
        let mut dec = GzDecoder::new(&raw[data_start..]);
        let mut out = Vec::new();
        dec.read_to_end(&mut out).context("failed to gunzip NRRD payload")?;
        out
    } else if encoding == "raw" {
        raw[data_start..].to_vec()
    } else {
        return Err(anyhow!("unsupported NRRD encoding `{encoding}` (expected raw or gzip)"));
    };

    let count = nx * ny * nz;
    let mut labels = Vec::with_capacity(count);
    match dtype.as_str() {
        "uint8" | "unsigned char" | "uchar" | "int8" | "signed char" => {
            for i in 0..count {
                labels.push(*payload.get(i).unwrap_or(&0) as u16);
            }
        }
        "uint16" | "unsigned short" | "ushort" => {
            for i in 0..count {
                let b = payload.get(i * 2..i * 2 + 2).unwrap_or(&[0, 0]);
                let v = if big_endian {
                    u16::from_be_bytes([b[0], b[1]])
                } else {
                    u16::from_le_bytes([b[0], b[1]])
                };
                labels.push(v);
            }
        }
        "int16" | "short" | "signed short" => {
            for i in 0..count {
                let b = payload.get(i * 2..i * 2 + 2).unwrap_or(&[0, 0]);
                let v = if big_endian {
                    i16::from_be_bytes([b[0], b[1]])
                } else {
                    i16::from_le_bytes([b[0], b[1]])
                };
                labels.push(v.max(0) as u16);
            }
        }
        "int32" | "int" | "uint32" | "unsigned int" => {
            for i in 0..count {
                let b = payload.get(i * 4..i * 4 + 4).unwrap_or(&[0, 0, 0, 0]);
                let v = if big_endian {
                    i32::from_be_bytes([b[0], b[1], b[2], b[3]])
                } else {
                    i32::from_le_bytes([b[0], b[1], b[2], b[3]])
                };
                labels.push(v.clamp(0, u16::MAX as i32) as u16);
            }
        }
        "float" => {
            for i in 0..count {
                let b = payload.get(i * 4..i * 4 + 4).unwrap_or(&[0, 0, 0, 0]);
                let v = if big_endian {
                    f32::from_be_bytes([b[0], b[1], b[2], b[3]])
                } else {
                    f32::from_le_bytes([b[0], b[1], b[2], b[3]])
                };
                labels.push(v.round().clamp(0.0, u16::MAX as f32) as u16);
            }
        }
        other => return Err(anyhow!("unsupported NRRD type `{other}`")),
    }
    Ok(NiftiVolume {
        nx,
        ny,
        nz,
        pixdim,
        lps_to_ijk: None,
        labels,
    })
}

/// Exports an `AnatomyOverlay` as a standard NIfTI-1 (`.nii.gz`) uint16 labelmap
/// compatible with 3D Slicer, TotalSegmentator, ITK-SNAP, and MONAI.
pub fn export_anatomy_nifti_gz(
    ov: &AnatomyOverlay,
    spacing_mm: [f64; 3],
    out_path: &Path,
) -> Result<()> {
    let mut hdr = vec![0u8; 352];
    hdr[0..4].copy_from_slice(&348_i32.to_le_bytes());
    hdr[40..42].copy_from_slice(&3_i16.to_le_bytes());
    hdr[42..44].copy_from_slice(&(ov.width as i16).to_le_bytes());
    hdr[44..46].copy_from_slice(&(ov.height as i16).to_le_bytes());
    hdr[46..48].copy_from_slice(&(ov.depth as i16).to_le_bytes());
    hdr[70..72].copy_from_slice(&512_i16.to_le_bytes()); // DT_UINT16
    hdr[72..74].copy_from_slice(&16_i16.to_le_bytes()); // bitpix
    hdr[80..84].copy_from_slice(&(spacing_mm[0] as f32).to_le_bytes());
    hdr[84..88].copy_from_slice(&(spacing_mm[1] as f32).to_le_bytes());
    hdr[88..92].copy_from_slice(&(spacing_mm[2] as f32).to_le_bytes());
    hdr[108..112].copy_from_slice(&352.0_f32.to_le_bytes()); // vox_offset
    hdr[112..116].copy_from_slice(&1.0_f32.to_le_bytes()); // scl_slope
    hdr[344..348].copy_from_slice(b"n+1\0");

    let mut vox = Vec::with_capacity(ov.labels.len() * 2);
    for &id in &ov.labels {
        vox.extend_from_slice(&id.to_le_bytes());
    }
    let file = std::fs::File::create(out_path)
        .with_context(|| format!("failed to create {}", out_path.display()))?;
    let mut gz = GzEncoder::new(file, Compression::fast());
    gz.write_all(&hdr)?;
    gz.write_all(&vox)?;
    gz.finish()?;
    Ok(())
}

/// Exports an `AnatomyOverlay` as a standard 3D Slicer `.nrrd` (`NRRD0004`, gzip, uint16) labelmap.
pub fn export_anatomy_nrrd(
    ov: &AnatomyOverlay,
    spacing_mm: [f64; 3],
    out_path: &Path,
) -> Result<()> {
    let header = format!(
        "NRRD0004\n\
         # Created by SekhmetX (3D Slicer-compatible NRRD labelmap)\n\
         type: uint16\n\
         dimension: 3\n\
         space: left-posterior-superior\n\
         sizes: {} {} {}\n\
         space directions: ({:.6},0,0) (0,{:.6},0) (0,0,{:.6})\n\
         kinds: domain domain domain\n\
         endian: little\n\
         encoding: gzip\n\n",
        ov.width, ov.height, ov.depth, spacing_mm[0], spacing_mm[1], spacing_mm[2]
    );
    let mut vox = Vec::with_capacity(ov.labels.len() * 2);
    for &id in &ov.labels {
        vox.extend_from_slice(&id.to_le_bytes());
    }
    let mut gz_buf = Vec::new();
    {
        let mut gz = GzEncoder::new(&mut gz_buf, Compression::fast());
        gz.write_all(&vox)?;
        gz.finish()?;
    }
    let mut file = std::fs::File::create(out_path)
        .with_context(|| format!("failed to create {}", out_path.display()))?;
    file.write_all(header.as_bytes())?;
    file.write_all(&gz_buf)?;
    Ok(())
}

/// Loads either a single multilabel `.nii` / `.nii.gz` / `.nrrd` file OR a TotalSegmentator
/// output folder containing one `.nii.gz` per organ (`liver.nii.gz`, `spleen.nii.gz`, …).
pub fn load_anatomy_overlay(path: &Path, series_key: (usize, usize)) -> Result<AnatomyOverlay> {
    load_anatomy_overlay_with_namer(path, series_key, totalseg_class_name)
}

/// Loads a segmentation mask (folder or multilabel NIfTI/NRRD) using a custom label-ID namer
/// (used by SynthSeg, BraTS, autoPET, MedSAM2, and custom local AI models).
pub(crate) fn load_anatomy_overlay_with_namer(
    path: &Path,
    series_key: (usize, usize),
    namer: impl Fn(u16) -> String,
) -> Result<AnatomyOverlay> {
    if path.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(path)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let s = p.to_string_lossy().to_ascii_lowercase();
                s.ends_with(".nii") || s.ends_with(".nii.gz")
            })
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(anyhow!("no .nii or .nii.gz segmentation files found in {}", path.display()));
        }
        let first = load_nifti_labels(&files[0])?;
        let (nx, ny, nz) = (first.nx, first.ny, first.nz);
        let voxel_cm3 = (first.pixdim[0] * first.pixdim[1] * first.pixdim[2]) / 1000.0;
        let mut combined = vec![0u16; nx * ny * nz];
        let mut structures = Vec::new();
        for (idx, fpath) in files.iter().enumerate() {
            let vol = if idx == 0 {
                NiftiVolume {
                    nx,
                    ny,
                    nz,
                    pixdim: first.pixdim,
                    lps_to_ijk: first.lps_to_ijk,
                    labels: first.labels.clone(),
                }
            } else {
                match load_nifti_labels(fpath) {
                    Ok(v) if v.nx == nx && v.ny == ny && v.nz == nz => v,
                    _ => continue,
                }
            };
            let id = (idx + 1) as u16;
            let mut count = 0usize;
            for (dst, &src) in combined.iter_mut().zip(vol.labels.iter()) {
                if src > 0 {
                    *dst = id;
                    count += 1;
                }
            }
            if count > 0 {
                let raw_name = fpath
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("structure");
                let clean = raw_name
                    .strip_suffix(".nii.gz")
                    .or_else(|| raw_name.strip_suffix(".nii"))
                    .unwrap_or(raw_name)
                    .replace('_', " ");
                structures.push(AnatomyStructure {
                    id,
                    name: clean,
                    color: palette_color(id),
                    visible: true,
                    volume_cm3: count as f64 * voxel_cm3,
                });
            }
        }
        return Ok(AnatomyOverlay {
            series_key,
            width: nx,
            height: ny,
            depth: nz,
            lps_to_ijk: first.lps_to_ijk,
            labels: combined,
            structures,
        });
    }

    // Single multilabel NIfTI or NRRD file
    let lower = path.to_string_lossy().to_ascii_lowercase();
    let vol = if lower.ends_with(".nrrd") {
        load_nrrd_labels(path)?
    } else {
        load_nifti_labels(path)?
    };
    let voxel_cm3 = (vol.pixdim[0] * vol.pixdim[1] * vol.pixdim[2]) / 1000.0;
    let mut counts = std::collections::BTreeMap::<u16, usize>::new();
    for &id in &vol.labels {
        if id > 0 {
            *counts.entry(id).or_insert(0) += 1;
        }
    }
    let structures = counts
        .into_iter()
        .map(|(id, count)| AnatomyStructure {
            id,
            name: namer(id),
            color: palette_color(id),
            visible: true,
            volume_cm3: count as f64 * voxel_cm3,
        })
        .collect();
    Ok(AnatomyOverlay {
        series_key,
        width: vol.nx,
        height: vol.ny,
        depth: vol.nz,
        lps_to_ijk: vol.lps_to_ijk,
        labels: vol.labels,
        structures,
    })
}

/// Runs `TotalSegmentator` on the active series in a temporary workspace,
/// streaming live progress lines to `on_progress`, and loads the resulting mask.
pub fn run_totalseg_on_series(
    series: &Series,
    series_key: (usize, usize),
    task: TotalSegTask,
    fast: bool,
    use_gpu: bool,
    mut on_progress: impl FnMut(&str),
) -> Result<AnatomyOverlay> {
    let exe = find_totalseg_executable().ok_or_else(|| {
        anyhow!("TotalSegmentator not installed — click 'Install Environment' first")
    })?;
    let work = tempfile::TempDir::new()?;
    let in_dir = work.path().join("dicom_in");
    let out_dir = work.path().join("seg_out");
    std::fs::create_dir_all(&in_dir)?;
    std::fs::create_dir_all(&out_dir)?;

    on_progress("Preparing DICOM series for TotalSegmentator…");
    let mut copied = 0usize;
    let mut seen = std::collections::HashSet::new();
    for (i, sl) in series.slices.iter().enumerate() {
        if sl.path.is_file() && seen.insert(sl.path.clone()) {
            std::fs::copy(&sl.path, in_dir.join(format!("im_{i:05}.dcm")))?;
            copied += 1;
        }
    }
    if copied == 0 {
        return Err(anyhow!("active series has no on-disk DICOM files to segment"));
    }

    // Probe which PyTorch accelerator is actually active inside the venv so we never crash
    // passing `--device gpu` on a CPU-only install (supports CUDA, AMD ROCm HIP, Apple MPS, Intel XPU, CPU).
    let device: &'static str = if !use_gpu {
        "cpu"
    } else {
        let venv = totalseg_venv_dir();
        let venv_py = if cfg!(windows) {
            venv.join("Scripts").join("python.exe")
        } else {
            venv.join("bin").join("python")
        };
        let detected = if venv_py.is_file() {
            let mut pcmd = std::process::Command::new(&venv_py);
            configure_bg_command(&mut pcmd);
            pcmd.args([
                "-c",
                "import torch; print('gpu' if torch.cuda.is_available() else ('mps' if getattr(getattr(torch,'backends',None),'mps',None) and torch.backends.mps.is_available() else ('xpu' if hasattr(torch,'xpu') and torch.xpu.is_available() else 'cpu')))",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        } else {
            None
        };
        match detected.as_deref() {
            Some("gpu") => "gpu",
            Some("mps") => "mps",
            Some("xpu") => "xpu",
            Some("cpu") => "cpu",
            _ if cfg!(target_os = "macos") => "mps",
            _ => "gpu",
        }
    };
    on_progress(&format!(
        "Running TotalSegmentator ({copied} slices · task {} · device {device})…",
        task.cli_name()
    ));

    let run_with_dev = |dev: &str, cb: &mut dyn FnMut(&str)| -> Result<()> {
        let mut cmd = std::process::Command::new(&exe);
        cmd.args([
            "-i",
            &in_dir.to_string_lossy(),
            "-o",
            &out_dir.to_string_lossy(),
            "--task",
            task.cli_name(),
            "--device",
            dev,
        ]);
        if fast && matches!(task, TotalSegTask::Total | TotalSegTask::TotalMr) {
            cmd.arg("--fast");
        }
        run_command_streaming(cmd, "TotalSegmentator", cb)
    };

    if let Err(err) = run_with_dev(device, &mut on_progress) {
        if device == "xpu" {
            on_progress("TotalSegmentator CLI did not accept Intel XPU directly — retrying on CPU…");
            run_with_dev("cpu", &mut on_progress)?;
        } else {
            return Err(err);
        }
    }
    on_progress("Loading anatomical segmentation masks…");
    load_anatomy_overlay(&out_dir, series_key)
}

fn totalseg_class_name(id: u16) -> String {
    match id {
        1 => "Spleen",
        2 => "Kidney Right",
        3 => "Kidney Left",
        4 => "Gallbladder",
        5 => "Liver",
        6 => "Stomach",
        7 => "Pancreas",
        8 => "Adrenal Gland Right",
        9 => "Adrenal Gland Left",
        10 => "Lung Upper Lobe Left",
        11 => "Lung Lower Lobe Left",
        12 => "Lung Upper Lobe Right",
        13 => "Lung Middle Lobe Right",
        14 => "Lung Lower Lobe Right",
        15 => "Esophagus",
        16 => "Trachea",
        17 => "Thyroid Gland",
        18 => "Small Bowel",
        19 => "Duodenum",
        20 => "Colon",
        21 => "Urinary Bladder",
        22 => "Prostate",
        51 => "Heart",
        52 => "Aorta",
        53 => "Inferior Vena Cava",
        54 => "Portal & Splenic Vein",
        55 => "Pulmonary Artery",
        90 => "Brain",
        _ => return format!("Structure #{id}"),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn nifti_gz_label_volume_parses_and_computes_cm3() {
        let mut hdr = vec![0u8; 352];
        hdr[0..4].copy_from_slice(&348_i32.to_le_bytes());
        hdr[40..42].copy_from_slice(&3_i16.to_le_bytes()); // ndim = 3
        hdr[42..44].copy_from_slice(&4_i16.to_le_bytes()); // nx = 4
        hdr[44..46].copy_from_slice(&4_i16.to_le_bytes()); // ny = 4
        hdr[46..48].copy_from_slice(&2_i16.to_le_bytes()); // nz = 2
        hdr[70..72].copy_from_slice(&2_i16.to_le_bytes()); // DT_UINT8
        hdr[80..84].copy_from_slice(&2.0_f32.to_le_bytes()); // dx = 2mm
        hdr[84..88].copy_from_slice(&2.0_f32.to_le_bytes()); // dy = 2mm
        hdr[88..92].copy_from_slice(&5.0_f32.to_le_bytes()); // dz = 5mm (20 mm³/voxel)
        hdr[108..112].copy_from_slice(&352.0_f32.to_le_bytes());

        let mut vox = vec![0u8; 4 * 4 * 2];
        // 10 voxels of label 5 (Liver) -> 200 mm³ = 0.2 cm³
        for v in vox.iter_mut().take(10) {
            *v = 5;
        }
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("seg.nii.gz");
        let file = std::fs::File::create(&path).unwrap();
        let mut gz = GzEncoder::new(file, Compression::default());
        gz.write_all(&hdr).unwrap();
        gz.write_all(&vox).unwrap();
        gz.finish().unwrap();

        let ov = load_anatomy_overlay(&path, (0, 0)).unwrap();
        assert_eq!(ov.structures.len(), 1);
        assert_eq!(ov.structures[0].name, "Liver");
        assert!((ov.structures[0].volume_cm3 - 0.2).abs() < 1e-6);
        assert_eq!(ov.structure_at(0, 0, 0).unwrap().name, "Liver");
        assert!(ov.structure_at(3, 3, 1).is_none());

        // Round-trip export/import for both NIfTI-1 (.nii.gz) and 3D Slicer NRRD (.nrrd)
        let nii_out = dir.path().join("roundtrip.nii.gz");
        export_anatomy_nifti_gz(&ov, [2.0, 2.0, 5.0], &nii_out).unwrap();
        let ov_nii = load_anatomy_overlay(&nii_out, (0, 0)).unwrap();
        assert_eq!(ov_nii.width, 4);
        assert!((ov_nii.structures[0].volume_cm3 - 0.2).abs() < 1e-5);

        let nrrd_out = dir.path().join("roundtrip.nrrd");
        export_anatomy_nrrd(&ov, [2.0, 2.0, 5.0], &nrrd_out).unwrap();
        let ov_nrrd = load_anatomy_overlay(&nrrd_out, (0, 0)).unwrap();
        assert_eq!(ov_nrrd.width, 4);
        assert_eq!(ov_nrrd.depth, 2);
        assert!((ov_nrrd.structures[0].volume_cm3 - 0.2).abs() < 1e-5);
        assert_eq!(ov_nrrd.structure_at(0, 0, 0).unwrap().name, "Liver");
    }
}

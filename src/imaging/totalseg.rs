//! TotalSegmentator integration & Anatomy Study Mode overlay (`totalseg`).
//!
//! Inspired by `ThalesMMS/TotalSegmentator-OsiriX-Horos-Plugin`:
//! - Detects or provisions an isolated Python venv with `TotalSegmentator`.
//! - Exports the active CT/MR series to a temp directory, runs `TotalSegmentator`,
//!   and loads the resulting `.nii` / `.nii.gz` anatomical label masks back into
//!   SekhmetX with per-organ visibility toggles, volumes (cm³), and cursor hover
//!   structure identification ("Study Mode").

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use flate2::read::GzDecoder;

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
    /// Label ID per voxel (`0` = background), indexed `(z * height + y) * width + x`.
    pub labels: Vec<u16>,
    pub structures: Vec<AnatomyStructure>,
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

fn totalseg_venv_dir() -> PathBuf {
    crate::crash_log::app_data_dir().join("totalseg-venv")
}

#[cfg(windows)]
fn configure_bg_command(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn configure_bg_command(_cmd: &mut std::process::Command) {}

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

/// Creates an isolated Python venv in `<app_data>/totalseg-venv` and installs `TotalSegmentator`.
pub fn install_totalseg_environment() -> Result<PathBuf> {
    let venv = totalseg_venv_dir();
    let python = if cfg!(windows) { "python" } else { "python3" };
    if !venv.exists() {
        let mut cmd = std::process::Command::new(python);
        configure_bg_command(&mut cmd);
        let out = cmd
            .args(["-m", "venv", &venv.to_string_lossy()])
            .output()
            .context("Python not found on PATH — install Python 3.10+ first")?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(anyhow!("python -m venv failed: {}", err.trim()));
        }
    }
    let pip = if cfg!(windows) {
        venv.join("Scripts").join("pip.exe")
    } else {
        venv.join("bin").join("pip")
    };
    let mut cmd = std::process::Command::new(&pip);
    configure_bg_command(&mut cmd);
    let out = cmd
        .args(["install", "--upgrade", "TotalSegmentator"])
        .output()
        .context("failed to run pip install TotalSegmentator")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: String = err
            .lines()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(anyhow!("pip install TotalSegmentator failed: {tail}"));
    }
    find_totalseg_executable()
        .ok_or_else(|| anyhow!("TotalSegmentator installed but executable not found"))
}

struct NiftiVolume {
    nx: usize,
    ny: usize,
    nz: usize,
    pixdim: [f64; 3],
    labels: Vec<u16>,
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
    Ok(NiftiVolume {
        nx,
        ny,
        nz,
        pixdim: [dx, dy, dz],
        labels,
    })
}

/// Loads either a single multilabel `.nii` / `.nii.gz` file OR a TotalSegmentator
/// output folder containing one `.nii.gz` per organ (`liver.nii.gz`, `spleen.nii.gz`, …).
pub fn load_anatomy_overlay(path: &Path, series_key: (usize, usize)) -> Result<AnatomyOverlay> {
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
            labels: combined,
            structures,
        });
    }

    // Single multilabel NIfTI file
    let vol = load_nifti_labels(path)?;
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
            name: totalseg_class_name(id),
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
        labels: vol.labels,
        structures,
    })
}

/// Runs `TotalSegmentator` on the active series in a temporary workspace and loads the result.
pub fn run_totalseg_on_series(
    series: &Series,
    series_key: (usize, usize),
    task: TotalSegTask,
    fast: bool,
    use_gpu: bool,
) -> Result<AnatomyOverlay> {
    let exe = find_totalseg_executable().ok_or_else(|| {
        anyhow!("TotalSegmentator not installed — click 'Install Environment' first")
    })?;
    let work = tempfile::TempDir::new()?;
    let in_dir = work.path().join("dicom_in");
    let out_dir = work.path().join("seg_out");
    std::fs::create_dir_all(&in_dir)?;
    std::fs::create_dir_all(&out_dir)?;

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

    let mut cmd = std::process::Command::new(&exe);
    configure_bg_command(&mut cmd);
    cmd.args([
        "-i",
        &in_dir.to_string_lossy(),
        "-o",
        &out_dir.to_string_lossy(),
        "--task",
        task.cli_name(),
        "--device",
        if use_gpu { "gpu" } else { "cpu" },
    ]);
    if fast && matches!(task, TotalSegTask::Total | TotalSegTask::TotalMr) {
        cmd.arg("--fast");
    }
    let output = cmd
        .output()
        .with_context(|| format!("failed to execute {}", exe.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
        return Err(anyhow!("TotalSegmentator failed: {tail}"));
    }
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
    }
}

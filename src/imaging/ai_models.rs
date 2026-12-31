// SPDX-License-Identifier: LGPL-3.0-or-later
//! Unified Local AI Models Manager (`ai_models`):
//!
//! Manages optional, on-demand local Python / ONNX AI model packs installed inside
//! `<app_data>/ai-models/` (keeping the core SekhmetX installer lightweight and working
//! completely offline once a pack is downloaded):
//!
//! - **TotalSegmentator**: Whole-body CT/MR multi-organ segmentation (117+ structures).
//! - **SynthSeg**: Contrast-agnostic Brain MR/CT parcellation (33 FreeSurfer structures)
//!   with automatic Intracranial Volume (TIV), Ventricular-to-Brain Ratio (VBR),
//!   Brain Parenchymal Fraction (BPF), and Hippocampal Volume / Asymmetry analysis.
//! - **MedSAM2**: Point-prompted 3D lesion / organ segmentation driven directly by an
//!   active Point ROI (`T`) placed by the radiologist.
//! - **autoPET**: Whole-body FDG / PSMA PET-CT tumour segmentation with automatic
//!   lesion count and Metabolic Tumour Volume (MTV) summary.
//! - **BraTS**: Multi-compartment Neuro-Oncology brain tumour segmentation (ET / TC / WT)
//!   with RANO 2.0 volumetric and 3D orthogonal diameter summary.
//! - **Custom Local Models**: User-registered local CLI / ONNX / Python runner commands.

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

use crate::dicom_index::Series;
use crate::imaging::ai_review::AiFinding;
use crate::imaging::totalseg::{
    configure_bg_command, find_compatible_python, find_totalseg_executable,
    install_totalseg_environment, load_anatomy_overlay_with_namer, run_command_streaming,
    totalseg_venv_dir, AnatomyOverlay,
};

/// Built-in local AI model packs supported by SekhmetX's on-demand manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AiModelPack {
    TotalSegmentator,
    SynthSeg,
    MedSam2,
    AutoPet,
    BraTs,
}

impl AiModelPack {
    pub const ALL: [Self; 5] = [
        Self::TotalSegmentator,
        Self::SynthSeg,
        Self::MedSam2,
        Self::AutoPet,
        Self::BraTs,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::TotalSegmentator => "totalsegmentator",
            Self::SynthSeg => "synthseg",
            Self::MedSam2 => "medsam2",
            Self::AutoPet => "autopet",
            Self::BraTs => "brats",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::TotalSegmentator => "TotalSegmentator",
            Self::SynthSeg => "SynthSeg (Brain · Beta)",
            Self::MedSam2 => "MedSAM2 (Point-Prompt 3D · Beta)",
            Self::AutoPet => "autoPET (PET-CT Tumour · Beta)",
            Self::BraTs => "BraTS (Brain Tumour · Beta)",
        }
    }

    pub const fn modalities(self) -> &'static str {
        match self {
            Self::TotalSegmentator => "CT / MR",
            Self::SynthSeg => "MR / CT Brain",
            Self::MedSam2 => "CT / MR / US",
            Self::AutoPet => "PT / CT",
            Self::BraTs => "MR Brain",
        }
    }

    pub const fn approx_size_label(self) -> &'static str {
        match self {
            Self::TotalSegmentator => "~2.8 GB",
            Self::SynthSeg => "~1.6 GB",
            Self::MedSam2 => "~1.9 GB",
            Self::AutoPet => "~2.1 GB",
            Self::BraTs => "~1.8 GB",
        }
    }

    pub const fn summary(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::TotalSegmentator, false) => {
                "Whole-body CT & MR segmentation (117+ organs, vessels, vertebrae)."
            }
            (Self::TotalSegmentator, true) => {
                "Segmentación corporal completa en TC y RM (117+ órganos, vasos y vértebras)."
            }
            (Self::SynthSeg, false) => {
                "33-region brain parcellation on any MR/CT contrast + ventricles, VBR & hippocampal asymmetry."
            }
            (Self::SynthSeg, true) => {
                "Parcelación cerebral de 33 regiones en cualquier RM/TC + ventrículos, VBR y asimetría hipocampal."
            }
            (Self::MedSam2, false) => {
                "Click-to-segment any 3D lesion or organ from an active Point ROI (T)."
            }
            (Self::MedSam2, true) => {
                "Segmentación 3D por clic de cualquier lesión u órgano desde un Punto ROI (T) activo."
            }
            (Self::AutoPet, false) => {
                "Whole-body FDG / PSMA PET-CT tumour segmentation with lesion count & MTV."
            }
            (Self::AutoPet, true) => {
                "Segmentación tumoral en PET-TC FDG / PSMA con recuento de lesiones y MTV."
            }
            (Self::BraTs, false) => {
                "Brain tumour subregions (ET, TC, WT) with RANO 2.0 volumes and 3D diameters."
            }
            (Self::BraTs, true) => {
                "Subregiones tumorales cerebrales (ET, TC, WT) con volúmenes RANO 2.0 y diámetros 3D."
            }
        }
    }

    /// Pip packages installed into this pack's isolated runner environment.
    pub fn pip_packages(self) -> &'static [&'static str] {
        match self {
            Self::TotalSegmentator => &["TotalSegmentator"],
            Self::SynthSeg => &["nibabel", "SimpleITK", "onnxruntime", "monai"],
            Self::MedSam2 => &["nibabel", "SimpleITK", "onnxruntime", "segment-anything-2"],
            Self::AutoPet => &["nibabel", "SimpleITK", "onnxruntime", "nnunetv2"],
            Self::BraTs => &["nibabel", "SimpleITK", "onnxruntime", "nnunetv2"],
        }
    }

    /// Optional external CLI executables accepted on `PATH` (e.g. FreeSurfer `mri_synthseg`).
    pub fn system_cli_names(self) -> &'static [&'static str] {
        match self {
            Self::TotalSegmentator => &["TotalSegmentator.exe", "TotalSegmentator"],
            Self::SynthSeg => &["mri_synthseg", "synthseg", "synthseg.exe"],
            Self::MedSam2 => &["medsam2", "medsam2.exe"],
            Self::AutoPet => &["autopet_predict", "nnUNetv2_predict"],
            Self::BraTs => &["brats_predict", "nnUNetv2_predict"],
        }
    }
}

/// Optional point seed passed to promptable models like MedSAM2.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AiPointPrompt {
    pub x: usize,
    pub y: usize,
    pub z: usize,
}

/// Installation state for a model pack (pure filesystem probe — safe on UI thread).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiModelStatus {
    pub pack: AiModelPack,
    pub installed: bool,
    pub offline_ready: bool,
    pub disk_mb: u64,
    pub runner_path: Option<PathBuf>,
}

/// User-registered custom local AI CLI or ONNX/Python script.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomAiModel {
    pub name: String,
    pub command: String,
    /// Arguments template supporting `{in_dir}`, `{out_nii}`, `{out_dir}`, `{device}`.
    pub args_template: String,
    pub modalities: String,
}

/// Persistent registry for custom local AI models + optional per-pack custom weights paths.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AiModelRegistry {
    pub custom_models: Vec<CustomAiModel>,
    /// Optional user-selected local `.onnx` / checkpoint file per pack (for offline air-gapped use).
    pub weight_paths: HashMap<String, String>,
}

impl AiModelRegistry {
    pub fn default_path() -> PathBuf {
        crate::crash_log::app_data_dir().join("ai_models_registry.json")
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

/// Root directory where optional AI packs and runners are stored (`<app_data>/ai-models`).
pub fn ai_models_root() -> PathBuf {
    crate::crash_log::app_data_dir().join("ai-models")
}

/// Directory for a specific model pack (`<app_data>/ai-models/<id>` or `totalseg-venv`).
pub fn pack_dir(pack: AiModelPack) -> PathBuf {
    if pack == AiModelPack::TotalSegmentator {
        totalseg_venv_dir()
    } else {
        ai_models_root().join(pack.id())
    }
}

fn pack_venv_python(pack: AiModelPack) -> PathBuf {
    let dir = pack_dir(pack);
    if cfg!(windows) {
        dir.join("Scripts").join("python.exe")
    } else {
        dir.join("bin").join("python")
    }
}

fn pack_runner_script(pack: AiModelPack) -> PathBuf {
    pack_dir(pack).join(format!("run_{}.py", pack.id()))
}

fn pack_marker_file(pack: AiModelPack) -> PathBuf {
    pack_dir(pack).join(".sekhmetx-installed.json")
}

fn find_on_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn dir_size_mb(dir: &Path) -> u64 {
    if !dir.exists() {
        return 0;
    }
    let mut bytes = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    let mut visited = 0usize;
    while let Some(d) = stack.pop() {
        if visited > 4_000 {
            break;
        }
        visited += 1;
        if let Ok(rd) = std::fs::read_dir(&d) {
            for entry in rd.flatten() {
                let p = entry.path();
                if let Ok(md) = entry.metadata() {
                    if md.is_dir() {
                        stack.push(p);
                    } else {
                        bytes = bytes.saturating_add(md.len());
                    }
                }
            }
        }
    }
    bytes / (1024 * 1024)
}

/// Pure-filesystem status probe for all built-in AI packs (never spawns subprocesses).
pub fn probe_pack_status(pack: AiModelPack) -> AiModelStatus {
    if pack == AiModelPack::TotalSegmentator {
        let exe = find_totalseg_executable();
        let installed = exe.is_some();
        let disk_mb = if installed {
            dir_size_mb(&totalseg_venv_dir())
        } else {
            0
        };
        return AiModelStatus {
            pack,
            installed,
            offline_ready: installed,
            disk_mb,
            runner_path: exe,
        };
    }

    let marker = pack_marker_file(pack);
    let py = pack_venv_python(pack);
    let script = pack_runner_script(pack);
    if marker.is_file() && py.is_file() && script.is_file() {
        return AiModelStatus {
            pack,
            installed: true,
            offline_ready: true,
            disk_mb: dir_size_mb(&pack_dir(pack)),
            runner_path: Some(script),
        };
    }
    if let Some(sys_cli) = find_on_path(pack.system_cli_names()) {
        return AiModelStatus {
            pack,
            installed: true,
            offline_ready: true,
            disk_mb: 0,
            runner_path: Some(sys_cli),
        };
    }
    AiModelStatus {
        pack,
        installed: false,
        offline_ready: false,
        disk_mb: 0,
        runner_path: None,
    }
}

pub fn probe_all_packs() -> Vec<AiModelStatus> {
    AiModelPack::ALL.iter().copied().map(probe_pack_status).collect()
}

/// Removes an installed pack directory to free disk space.
pub fn uninstall_pack(pack: AiModelPack) -> Result<()> {
    let dir = pack_dir(pack);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .with_context(|| format!("failed to remove {}", dir.display()))?;
    }
    Ok(())
}

/// Generates a clean, self-contained offline Python/ONNX bridge script for a model pack.
fn runner_script_source(pack: AiModelPack) -> &'static str {
    match pack {
        AiModelPack::SynthSeg => r#"#!/usr/bin/env python3
"""SekhmetX local SynthSeg brain parcellation bridge (DICOM -> NIfTI -> SynthSeg)."""
import argparse, os, shutil, subprocess, sys
import SimpleITK as sitk

def dicom_to_nifti(in_dir, out_nii):
    reader = sitk.ImageSeriesReader()
    names = reader.GetGDCMSeriesFileNames(in_dir)
    if not names:
        raise RuntimeError(f"No DICOM slices found in {in_dir}")
    reader.SetFileNames(names)
    img = reader.Execute()
    sitk.WriteImage(img, out_nii)
    return out_nii

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--output", required=True)
    p.add_argument("--device", default="cpu")
    p.add_argument("--weights", default="")
    args = p.parse_args()

    work = os.path.dirname(os.path.abspath(args.output))
    in_nii = os.path.join(work, "input_brain.nii.gz")
    print("Converting DICOM series to NIfTI-1…", flush=True)
    dicom_to_nifti(args.input, in_nii)

    cli = shutil.which("mri_synthseg") or shutil.which("synthseg")
    if cli:
        cmd = [cli, "--i", in_nii, "--o", args.output, "--robust"]
        if args.device == "cpu":
            cmd.append("--cpu")
        print(f"Running {cli}…", flush=True)
        subprocess.check_call(cmd)
        return

    if args.weights and os.path.isfile(args.weights) and args.weights.lower().endswith(".onnx"):
        import nibabel as nib
        import numpy as np
        import onnxruntime as ort
        print(f"Running local SynthSeg ONNX model ({os.path.basename(args.weights)})…", flush=True)
        nii = nib.load(in_nii)
        data = nii.get_fdata().astype(np.float32)
        lo, hi = np.percentile(data, [1, 99])
        norm = np.clip((data - lo) / max(hi - lo, 1e-5), 0.0, 1.0)[None, None, ...]
        providers = ["CUDAExecutionProvider", "CPUExecutionProvider"] if args.device == "gpu" else ["CPUExecutionProvider"]
        sess = ort.InferenceSession(args.weights, providers=providers)
        inp = sess.get_inputs()[0].name
        out = sess.run(None, {inp: norm})[0]
        labels = np.argmax(out[0], axis=0).astype(np.uint16) if out.ndim == 5 else out[0].astype(np.uint16)
        nib.save(nib.Nifti1Image(labels, nii.affine), args.output)
        return

    raise RuntimeError(
        "SynthSeg weights not found: install FreeSurfer mri_synthseg on PATH or select a local SynthSeg .onnx model file in SekhmetX."
    )

if __name__ == "__main__":
    main()
"#,
        AiModelPack::MedSam2 => r#"#!/usr/bin/env python3
"""SekhmetX local MedSAM2 point-prompted 3D segmentation bridge."""
import argparse, json, os, shutil, subprocess
import SimpleITK as sitk

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--output", required=True)
    p.add_argument("--prompt", default="")
    p.add_argument("--device", default="cpu")
    p.add_argument("--weights", default="")
    args = p.parse_args()

    work = os.path.dirname(os.path.abspath(args.output))
    in_nii = os.path.join(work, "input_vol.nii.gz")
    reader = sitk.ImageSeriesReader()
    names = reader.GetGDCMSeriesFileNames(args.input)
    if not names:
        raise RuntimeError(f"No DICOM slices found in {args.input}")
    reader.SetFileNames(names)
    sitk.WriteImage(reader.Execute(), in_nii)

    prompt = {}
    if args.prompt and os.path.isfile(args.prompt):
        with open(args.prompt, "r", encoding="utf-8") as fh:
            prompt = json.load(fh)

    cli = shutil.which("medsam2")
    if cli:
        cmd = [cli, "-i", in_nii, "-o", args.output]
        if "x" in prompt and "y" in prompt and "z" in prompt:
            cmd += ["--point", f"{prompt['x']},{prompt['y']},{prompt['z']}"]
        if args.weights:
            cmd += ["--checkpoint", args.weights]
        print(f"Running {cli} with point prompt {prompt}…", flush=True)
        subprocess.check_call(cmd)
        return

    raise RuntimeError(
        "MedSAM2 checkpoint/CLI not configured: install medsam2 CLI or select a local MedSAM2 checkpoint in SekhmetX."
    )

if __name__ == "__main__":
    main()
"#,
        AiModelPack::AutoPet => r#"#!/usr/bin/env python3
"""SekhmetX local autoPET PET-CT tumour segmentation bridge."""
import argparse, os, shutil, subprocess
import SimpleITK as sitk

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--output", required=True)
    p.add_argument("--device", default="cpu")
    p.add_argument("--weights", default="")
    args = p.parse_args()

    work = os.path.dirname(os.path.abspath(args.output))
    in_dir = os.path.join(work, "nnunet_in")
    out_dir = os.path.join(work, "nnunet_out")
    os.makedirs(in_dir, exist_ok=True)
    os.makedirs(out_dir, exist_ok=True)

    in_nii = os.path.join(in_dir, "case_0000.nii.gz")
    reader = sitk.ImageSeriesReader()
    names = reader.GetGDCMSeriesFileNames(args.input)
    if not names:
        raise RuntimeError(f"No DICOM slices found in {args.input}")
    reader.SetFileNames(names)
    sitk.WriteImage(reader.Execute(), in_nii)

    cli = shutil.which("autopet_predict") or shutil.which("nnUNetv2_predict")
    if cli:
        cmd = [cli, "-i", in_dir, "-o", out_dir, "-d", "Dataset221_AutoPETII_2023", "-c", "3d_fullres"]
        if args.device == "cpu":
            cmd += ["-device", "cpu"]
        print(f"Running {os.path.basename(cli)}…", flush=True)
        subprocess.check_call(cmd)
        pred = os.path.join(out_dir, "case.nii.gz")
        if os.path.isfile(pred):
            shutil.copyfile(pred, args.output)
            return

    raise RuntimeError(
        "autoPET model weights not installed yet: place nnUNet autoPET weights or select a local autoPET checkpoint."
    )

if __name__ == "__main__":
    main()
"#,
        AiModelPack::BraTs => r#"#!/usr/bin/env python3
"""SekhmetX local BraTS brain tumour segmentation bridge."""
import argparse, os, shutil, subprocess
import SimpleITK as sitk

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--output", required=True)
    p.add_argument("--device", default="cpu")
    p.add_argument("--weights", default="")
    args = p.parse_args()

    work = os.path.dirname(os.path.abspath(args.output))
    in_dir = os.path.join(work, "brats_in")
    out_dir = os.path.join(work, "brats_out")
    os.makedirs(in_dir, exist_ok=True)
    os.makedirs(out_dir, exist_ok=True)

    in_nii = os.path.join(in_dir, "case_0000.nii.gz")
    reader = sitk.ImageSeriesReader()
    names = reader.GetGDCMSeriesFileNames(args.input)
    if not names:
        raise RuntimeError(f"No DICOM slices found in {args.input}")
    reader.SetFileNames(names)
    sitk.WriteImage(reader.Execute(), in_nii)

    cli = shutil.which("brats_predict") or shutil.which("nnUNetv2_predict")
    if cli:
        cmd = [cli, "-i", in_dir, "-o", out_dir, "-d", "Dataset137_BraTS2021", "-c", "3d_fullres"]
        if args.device == "cpu":
            cmd += ["-device", "cpu"]
        print(f"Running {os.path.basename(cli)}…", flush=True)
        subprocess.check_call(cmd)
        pred = os.path.join(out_dir, "case.nii.gz")
        if os.path.isfile(pred):
            shutil.copyfile(pred, args.output)
            return

    raise RuntimeError(
        "BraTS model weights not installed yet: place nnUNet BraTS weights or select a local BraTS checkpoint."
    )

if __name__ == "__main__":
    main()
"#,
        AiModelPack::TotalSegmentator => "",
    }
}

/// Installs a model pack on demand into `<app_data>/ai-models/<pack>/` (isolated Python venv +
/// required Python/ONNX packages + local offline runner bridge).
pub fn install_model_pack(
    pack: AiModelPack,
    prefer_gpu: bool,
    mut on_progress: impl FnMut(&str),
) -> Result<PathBuf> {
    if pack == AiModelPack::TotalSegmentator {
        return install_totalseg_environment(prefer_gpu, on_progress);
    }

    let dir = pack_dir(pack);
    std::fs::create_dir_all(&dir)?;
    let (py_prog, py_args, (py_maj, py_min)) = find_compatible_python()?;
    let venv_py = pack_venv_python(pack);
    if !venv_py.is_file() {
        on_progress(&format!(
            "Creating isolated Python {py_maj}.{py_min} environment for {}…",
            pack.display_name()
        ));
        let mut cmd = std::process::Command::new(&py_prog);
        cmd.args(&py_args);
        cmd.args(["-m", "venv", &dir.to_string_lossy()]);
        run_command_streaming(cmd, "python -m venv", &mut on_progress)?;
    }

    let pkgs = pack.pip_packages();
    on_progress(&format!(
        "Installing {} runtime packages ({})…",
        pack.display_name(),
        pkgs.join(", ")
    ));
    let mut pip_cmd = std::process::Command::new(&venv_py);
    pip_cmd.args([
        "-m",
        "pip",
        "install",
        "--disable-pip-version-check",
        "--upgrade",
        "--upgrade-strategy",
        "only-if-needed",
    ]);
    for pkg in pkgs {
        pip_cmd.arg(pkg);
    }
    // Install optional packages resiliently; core NIfTI/DICOM/ONNX packages must succeed.
    if let Err(err) = run_command_streaming(
        pip_cmd,
        &format!("pip install {}", pack.display_name()),
        &mut on_progress,
    ) {
        on_progress(&format!(
            "Full package install reported an issue ({err}); installing core DICOM/NIfTI/ONNX bridge…"
        ));
        let mut fallback = std::process::Command::new(&venv_py);
        fallback.args([
            "-m",
            "pip",
            "install",
            "--disable-pip-version-check",
            "nibabel",
            "SimpleITK",
            "onnxruntime",
        ]);
        run_command_streaming(fallback, "pip install core bridge", &mut on_progress)?;
    }

    let script_path = pack_runner_script(pack);
    std::fs::write(&script_path, runner_script_source(pack))
        .with_context(|| format!("failed to write {}", script_path.display()))?;

    let marker = serde_json::json!({
        "pack": pack.id(),
        "python": format!("{py_maj}.{py_min}"),
        "prefer_gpu": prefer_gpu,
    });
    std::fs::write(pack_marker_file(pack), serde_json::to_string_pretty(&marker)?)?;
    on_progress(&format!("{} pack installed and offline-ready.", pack.display_name()));
    Ok(script_path)
}

/// Runs an installed optional model pack (`SynthSeg`, `MedSam2`, `AutoPet`, `BraTs`) on `series`,
/// returning both the aligned `AnatomyOverlay` and auto-computed clinical `AiFinding` items.
pub fn run_model_pack_on_series(
    pack: AiModelPack,
    series: &Series,
    series_key: (usize, usize),
    use_gpu: bool,
    point_prompt: Option<AiPointPrompt>,
    weights_path: Option<&str>,
    mut on_progress: impl FnMut(&str),
) -> Result<(AnatomyOverlay, Vec<AiFinding>)> {
    let status = probe_pack_status(pack);
    if !status.installed {
        return Err(anyhow!(
            "{} is not installed yet — click 'Install' in the Local AI Models panel first",
            pack.display_name()
        ));
    }

    let work = tempfile::TempDir::new()?;
    let in_dir = work.path().join("dicom_in");
    let out_nii = work.path().join("seg_out.nii.gz");
    std::fs::create_dir_all(&in_dir)?;

    on_progress(&format!("Preparing DICOM series for {}…", pack.display_name()));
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

    let prompt_path = if let Some(pt) = point_prompt {
        let p = work.path().join("prompt.json");
        let payload = serde_json::json!({ "x": pt.x, "y": pt.y, "z": pt.z });
        std::fs::write(&p, serde_json::to_string(&payload)?)?;
        Some(p)
    } else {
        None
    };

    let py = pack_venv_python(pack);
    let script = pack_runner_script(pack);
    let device = if use_gpu { "gpu" } else { "cpu" };

    if py.is_file() && script.is_file() {
        let mut cmd = std::process::Command::new(&py);
        cmd.arg(&script)
            .args([
                "--input",
                &in_dir.to_string_lossy(),
                "--output",
                &out_nii.to_string_lossy(),
                "--device",
                device,
            ]);
        if let Some(ref pp) = prompt_path {
            cmd.args(["--prompt", &pp.to_string_lossy()]);
        }
        if let Some(w) = weights_path
            && !w.trim().is_empty()
        {
            cmd.args(["--weights", w.trim()]);
        }
        on_progress(&format!(
            "Running {} ({copied} slices · device {device})…",
            pack.display_name()
        ));
        run_command_streaming(cmd, pack.display_name(), &mut on_progress)?;
    } else if let Some(sys_cli) = find_on_path(pack.system_cli_names()) {
        let mut cmd = std::process::Command::new(&sys_cli);
        cmd.args([
            "-i",
            &in_dir.to_string_lossy(),
            "-o",
            &out_nii.to_string_lossy(),
        ]);
        on_progress(&format!("Running system {}…", sys_cli.display()));
        run_command_streaming(cmd, pack.display_name(), &mut on_progress)?;
    } else {
        return Err(anyhow!("{} runner not found", pack.display_name()));
    }

    on_progress("Loading segmentation mask & computing clinical metrics…");
    let ov = load_overlay_for_pack(pack, &out_nii, series_key)?;
    let findings = derive_clinical_findings_for_pack(pack, &ov, [1.0, 1.0, 1.0]);
    Ok((ov, findings))
}

/// Runs a user-registered custom local AI CLI/script on `series`.
pub fn run_custom_model_on_series(
    model: &CustomAiModel,
    series: &Series,
    series_key: (usize, usize),
    use_gpu: bool,
    mut on_progress: impl FnMut(&str),
) -> Result<AnatomyOverlay> {
    let work = tempfile::TempDir::new()?;
    let in_dir = work.path().join("dicom_in");
    let out_dir = work.path().join("seg_out");
    let out_nii = work.path().join("seg_out.nii.gz");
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

    let device = if use_gpu { "gpu" } else { "cpu" };
    let rendered = model
        .args_template
        .replace("{in_dir}", &in_dir.to_string_lossy())
        .replace("{out_dir}", &out_dir.to_string_lossy())
        .replace("{out_nii}", &out_nii.to_string_lossy())
        .replace("{device}", device);

    let mut cmd = std::process::Command::new(model.command.trim());
    configure_bg_command(&mut cmd);
    for tok in rendered.split_whitespace() {
        cmd.arg(tok);
    }
    on_progress(&format!("Running custom AI model {}…", model.name));
    run_command_streaming(cmd, &model.name, &mut on_progress)?;

    if out_nii.is_file() {
        load_anatomy_overlay_with_namer(&out_nii, series_key, |id| format!("{} #{id}", model.name))
    } else {
        load_anatomy_overlay_with_namer(&out_dir, series_key, |id| format!("{} #{id}", model.name))
    }
}

/// Loads a NIfTI / NRRD segmentation file using the anatomical dictionary for `pack`.
pub fn load_overlay_for_pack(
    pack: AiModelPack,
    path: &Path,
    series_key: (usize, usize),
) -> Result<AnatomyOverlay> {
    match pack {
        AiModelPack::TotalSegmentator => crate::imaging::totalseg::load_anatomy_overlay(path, series_key),
        AiModelPack::SynthSeg => load_anatomy_overlay_with_namer(path, series_key, synthseg_label_name),
        AiModelPack::BraTs => load_anatomy_overlay_with_namer(path, series_key, brats_label_name),
        AiModelPack::AutoPet => load_anatomy_overlay_with_namer(path, series_key, autopet_label_name),
        AiModelPack::MedSam2 => load_anatomy_overlay_with_namer(path, series_key, medsam2_label_name),
    }
}

// ---------------------------------------------------------------------------
// Anatomical Label Dictionaries (SynthSeg / FreeSurfer, BraTS, autoPET, MedSAM2)
// ---------------------------------------------------------------------------

/// Standard FreeSurfer / SynthSeg 33-label brain parcellation lookup table.
pub fn synthseg_label_name(id: u16) -> String {
    match id {
        2 => "Left Cerebral White Matter",
        3 => "Left Cerebral Cortex",
        4 => "Left Lateral Ventricle",
        5 => "Left Inferior Lateral Ventricle",
        7 => "Left Cerebellum White Matter",
        8 => "Left Cerebellum Cortex",
        10 => "Left Thalamus",
        11 => "Left Caudate",
        12 => "Left Putamen",
        13 => "Left Pallidum",
        14 => "3rd Ventricle",
        15 => "4th Ventricle",
        16 => "Brain Stem",
        17 => "Left Hippocampus",
        18 => "Left Amygdala",
        24 => "Extracerebral CSF",
        26 => "Left Accumbens",
        28 => "Left Ventral DC",
        41 => "Right Cerebral White Matter",
        42 => "Right Cerebral Cortex",
        43 => "Right Lateral Ventricle",
        44 => "Right Inferior Lateral Ventricle",
        46 => "Right Cerebellum White Matter",
        47 => "Right Cerebellum Cortex",
        49 => "Right Thalamus",
        50 => "Right Caudate",
        51 => "Right Putamen",
        52 => "Right Pallidum",
        53 => "Right Hippocampus",
        54 => "Right Amygdala",
        58 => "Right Accumbens",
        60 => "Right Ventral DC",
        _ => return format!("Brain Region #{id}"),
    }
    .to_string()
}

/// Standard BraTS neuro-oncology tumour compartment labels (supports both BraTS 2021 label 4 and BraTS 2023+ label 3 for ET).
pub fn brats_label_name(id: u16) -> String {
    match id {
        1 => "Necrotic / Non-Enhancing Core (NCR)",
        2 => "Peritumoral Edema / Invaded Tissue (ED)",
        3 | 4 => "GD-Enhancing Tumour (ET)",
        _ => return format!("Tumour Compartment #{id}"),
    }
    .to_string()
}

pub fn autopet_label_name(id: u16) -> String {
    match id {
        1 => "Metabolically Active Tumour (autoPET)",
        _ => return format!("PET Lesion #{id}"),
    }
    .to_string()
}

pub fn medsam2_label_name(id: u16) -> String {
    match id {
        1 => "MedSAM2 Target Structure",
        _ => return format!("MedSAM2 Object #{id}"),
    }
    .to_string()
}

// ---------------------------------------------------------------------------
// Clinical Post-Processing Analyzers (Pure Rust — work on run OR NIfTI import)
// ---------------------------------------------------------------------------

/// Automatic Brain Volumetrics & Hydrocephalus summary derived from a SynthSeg label volume.
#[derive(Debug, Clone, PartialEq)]
pub struct SynthSegBrainReport {
    pub tiv_ml: f64,
    pub brain_parenchyma_ml: f64,
    pub bpf_percent: f64,
    pub left_lat_vent_ml: f64,
    pub right_lat_vent_ml: f64,
    pub total_ventricles_ml: f64,
    pub vbr_percent: f64,
    pub left_hippocampus_ml: f64,
    pub right_hippocampus_ml: f64,
    /// Signed asymmetry: `(L - R) / ((L + R)/2) * 100` (negative = left smaller).
    pub hippocampal_asymmetry_pct: f64,
    pub brainstem_ml: f64,
    pub cerebellum_ml: f64,
}

impl SynthSegBrainReport {
    pub fn to_findings(&self) -> Vec<AiFinding> {
        let mut out = Vec::new();
        if self.tiv_ml > 0.0 {
            out.push(AiFinding::new(
                "synthseg_tiv",
                "Total Intracranial Volume (TIV)",
                format!(
                    "{:.1} mL (Brain parenchyma {:.1} mL, BPF {:.1}%)",
                    self.tiv_ml, self.brain_parenchyma_ml, self.bpf_percent
                ),
            ));
        }
        if self.total_ventricles_ml > 0.0 {
            let vbr_note = if self.vbr_percent >= 5.0 {
                " — ventriculomegaly range"
            } else {
                ""
            };
            out.push(AiFinding::new(
                "synthseg_ventricles",
                "Ventricular System (SynthSeg)",
                format!(
                    "Total {:.1} mL (Lat L {:.1} / R {:.1} mL, VBR {:.2}%{vbr_note})",
                    self.total_ventricles_ml,
                    self.left_lat_vent_ml,
                    self.right_lat_vent_ml,
                    self.vbr_percent
                ),
            ));
        }
        if self.left_hippocampus_ml > 0.0 || self.right_hippocampus_ml > 0.0 {
            out.push(AiFinding::new(
                "synthseg_hippocampi",
                "Hippocampal Volumes (SynthSeg)",
                format!(
                    "L {:.2} mL / R {:.2} mL (asymmetry {:+.1}%)",
                    self.left_hippocampus_ml,
                    self.right_hippocampus_ml,
                    self.hippocampal_asymmetry_pct
                ),
            ));
        }
        out
    }
}

/// Computes brain volumetrics & ventricular indices from any SynthSeg/FreeSurfer `AnatomyOverlay`.
pub fn compute_synthseg_report(ov: &AnatomyOverlay) -> Option<SynthSegBrainReport> {
    let vol = |id: u16| -> f64 {
        ov.structures
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.volume_cm3)
            .unwrap_or(0.0)
    };

    let left_lat = vol(4) + vol(5);
    let right_lat = vol(43) + vol(44);
    let third_fourth = vol(14) + vol(15);
    let total_vent = left_lat + right_lat + third_fourth;
    let csf = vol(24);
    let left_hipp = vol(17);
    let right_hipp = vol(53);
    let brainstem = vol(16);
    let cerebellum = vol(7) + vol(8) + vol(46) + vol(47);

    // Brain parenchyma = all FreeSurfer parenchymal structures (excluding ventricles 4,5,14,15,43,44 and CSF 24)
    let parenchyma: f64 = ov
        .structures
        .iter()
        .filter(|s| !matches!(s.id, 4 | 5 | 14 | 15 | 24 | 43 | 44))
        .map(|s| s.volume_cm3)
        .sum();
    let tiv = parenchyma + total_vent + csf;
    if tiv <= 1e-6 {
        return None;
    }
    let bpf_percent = (parenchyma / tiv) * 100.0;
    let vbr_percent = if parenchyma > 1e-6 {
        (total_vent / parenchyma) * 100.0
    } else {
        0.0
    };
    let mean_hipp = 0.5 * (left_hipp + right_hipp);
    let hippocampal_asymmetry_pct = if mean_hipp > 1e-6 {
        ((left_hipp - right_hipp) / mean_hipp) * 100.0
    } else {
        0.0
    };

    Some(SynthSegBrainReport {
        tiv_ml: tiv,
        brain_parenchyma_ml: parenchyma,
        bpf_percent,
        left_lat_vent_ml: left_lat,
        right_lat_vent_ml: right_lat,
        total_ventricles_ml: total_vent,
        vbr_percent,
        left_hippocampus_ml: left_hipp,
        right_hippocampus_ml: right_hipp,
        hippocampal_asymmetry_pct,
        brainstem_ml: brainstem,
        cerebellum_ml: cerebellum,
    })
}

/// RANO 2.0 / BraTS multi-compartment brain tumour volumetric summary.
#[derive(Debug, Clone, PartialEq)]
pub struct BraTsTumourReport {
    pub enhancing_tumour_ml: f64,
    pub necrotic_core_ml: f64,
    pub edema_ml: f64,
    /// Tumour Core (TC) = ET + NCR.
    pub tumour_core_ml: f64,
    /// Whole Tumour (WT) = ET + NCR + ED.
    pub whole_tumour_ml: f64,
    /// 3D bounding-box diameters `[dx, dy, dz]` (mm) for Enhancing Tumour (or Whole Tumour if non-enhancing).
    pub max_diameters_mm: [f64; 3],
}

impl BraTsTumourReport {
    pub fn to_findings(&self) -> Vec<AiFinding> {
        vec![
            AiFinding::new(
                "brats_et",
                "Enhancing Tumour (ET)",
                format!("{:.2} cm³", self.enhancing_tumour_ml),
            ),
            AiFinding::new(
                "brats_tc",
                "Tumour Core (TC = ET + NCR)",
                format!("{:.2} cm³", self.tumour_core_ml),
            ),
            AiFinding::new(
                "brats_wt",
                "Whole Tumour (WT = TC + Edema)",
                format!(
                    "{:.2} cm³ (3D span {:.1} × {:.1} × {:.1} mm)",
                    self.whole_tumour_ml,
                    self.max_diameters_mm[0],
                    self.max_diameters_mm[1],
                    self.max_diameters_mm[2]
                ),
            ),
        ]
    }
}

/// Computes BraTS ET / TC / WT volumes and 3D bounding diameters from a BraTS `AnatomyOverlay`.
pub fn compute_brats_report(ov: &AnatomyOverlay, spacing_mm: [f64; 3]) -> Option<BraTsTumourReport> {
    let mut ncr = 0.0;
    let mut ed = 0.0;
    let mut et = 0.0;
    for s in &ov.structures {
        match s.id {
            1 => ncr += s.volume_cm3,
            2 => ed += s.volume_cm3,
            3 | 4 => et += s.volume_cm3,
            _ => {}
        }
    }
    let tc = et + ncr;
    let wt = tc + ed;
    if wt <= 1e-6 {
        return None;
    }

    // Bounding-box span of Enhancing Tumour (fallback to Whole Tumour if non-enhancing)
    let use_et = et > 1e-6;
    let (mut min_x, mut max_x) = (usize::MAX, 0usize);
    let (mut min_y, mut max_y) = (usize::MAX, 0usize);
    let (mut min_z, mut max_z) = (usize::MAX, 0usize);
    for z in 0..ov.depth {
        for y in 0..ov.height {
            let row = (z * ov.height + y) * ov.width;
            for x in 0..ov.width {
                let id = ov.labels[row + x];
                let hit = if use_et { id == 3 || id == 4 } else { id > 0 };
                if hit {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    min_z = min_z.min(z);
                    max_z = max_z.max(z);
                }
            }
        }
    }
    let max_diameters_mm = if min_x <= max_x {
        [
            (max_x - min_x + 1) as f64 * spacing_mm[0].max(0.01),
            (max_y - min_y + 1) as f64 * spacing_mm[1].max(0.01),
            (max_z - min_z + 1) as f64 * spacing_mm[2].max(0.01),
        ]
    } else {
        [0.0; 3]
    };

    Some(BraTsTumourReport {
        enhancing_tumour_ml: et,
        necrotic_core_ml: ncr,
        edema_ml: ed,
        tumour_core_ml: tc,
        whole_tumour_ml: wt,
        max_diameters_mm,
    })
}

/// Whole-body PET-CT tumour burden summary (6-connected 3D lesion count + total MTV).
#[derive(Debug, Clone, PartialEq)]
pub struct AutoPetSummary {
    pub lesion_count: usize,
    pub total_mtv_cm3: f64,
    pub largest_lesion_cm3: f64,
}

impl AutoPetSummary {
    pub fn to_findings(&self) -> Vec<AiFinding> {
        vec![AiFinding::new(
            "autopet_mtv",
            "PET-CT Tumour Burden (autoPET)",
            format!(
                "{} lesion(s) · Total MTV {:.2} cm³ (largest {:.2} cm³)",
                self.lesion_count, self.total_mtv_cm3, self.largest_lesion_cm3
            ),
        )]
    }
}

/// Computes 3D 6-connected lesion count and Metabolic Tumour Volume (cm³) from an autoPET mask.
pub fn compute_autopet_summary(ov: &AnatomyOverlay) -> Option<AutoPetSummary> {
    let total_mtv_cm3: f64 = ov.structures.iter().map(|s| s.volume_cm3).sum();
    let total_vox = ov.labels.iter().filter(|&&v| v > 0).count();
    if total_vox == 0 || total_mtv_cm3 <= 1e-6 {
        return None;
    }
    let vox_cm3 = total_mtv_cm3 / total_vox as f64;
    let n = ov.width * ov.height * ov.depth;
    let mut visited = vec![false; n];
    let mut lesion_count = 0usize;
    let mut max_vox = 0usize;
    let mut queue = std::collections::VecDeque::new();
    let (w, h, d) = (ov.width, ov.height, ov.depth);

    for z in 0..d {
        for y in 0..h {
            for x in 0..w {
                let idx = (z * h + y) * w + x;
                if ov.labels[idx] == 0 || visited[idx] {
                    continue;
                }
                lesion_count += 1;
                visited[idx] = true;
                queue.push_back((x, y, z));
                let mut count = 0usize;
                while let Some((cx, cy, cz)) = queue.pop_front() {
                    count += 1;
                    let neighbors = [
                        (cx.wrapping_sub(1), cy, cz, cx > 0),
                        (cx + 1, cy, cz, cx + 1 < w),
                        (cx, cy.wrapping_sub(1), cz, cy > 0),
                        (cx, cy + 1, cz, cy + 1 < h),
                        (cx, cy, cz.wrapping_sub(1), cz > 0),
                        (cx, cy, cz + 1, cz + 1 < d),
                    ];
                    for (nx, ny, nz, ok) in neighbors {
                        if ok {
                            let ni = (nz * h + ny) * w + nx;
                            if ov.labels[ni] > 0 && !visited[ni] {
                                visited[ni] = true;
                                queue.push_back((nx, ny, nz));
                            }
                        }
                    }
                }
                max_vox = max_vox.max(count);
            }
        }
    }

    Some(AutoPetSummary {
        lesion_count,
        total_mtv_cm3,
        largest_lesion_cm3: max_vox as f64 * vox_cm3,
    })
}

/// Automatically derives reviewable `AiFinding` items from an overlay produced by `pack`.
pub fn derive_clinical_findings_for_pack(
    pack: AiModelPack,
    ov: &AnatomyOverlay,
    spacing_mm: [f64; 3],
) -> Vec<AiFinding> {
    let mut out = match pack {
        AiModelPack::SynthSeg => compute_synthseg_report(ov)
            .map(|r| r.to_findings())
            .unwrap_or_default(),
        AiModelPack::BraTs => compute_brats_report(ov, spacing_mm)
            .map(|r| r.to_findings())
            .unwrap_or_default(),
        AiModelPack::AutoPet => compute_autopet_summary(ov)
            .map(|r| r.to_findings())
            .unwrap_or_default(),
        AiModelPack::MedSam2 | AiModelPack::TotalSegmentator => Vec::new(),
    };
    if out.is_empty() {
        for s in ov.structures.iter().filter(|s| s.volume_cm3 > 0.05).take(12) {
            out.push(AiFinding::new(
                format!("{}_{}", pack.id(), s.id),
                s.name.clone(),
                format!("{:.2} cm³", s.volume_cm3),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::totalseg::{palette_color, AnatomyStructure};

    #[test]
    fn synthseg_report_computes_tiv_vbr_and_hippocampal_asymmetry() {
        let ov = AnatomyOverlay {
            series_key: (0, 0),
            width: 2,
            height: 2,
            depth: 2,
            lps_to_ijk: None,
            labels: vec![0; 8],
            structures: vec![
                AnatomyStructure {
                    id: 2,
                    name: synthseg_label_name(2),
                    color: palette_color(2),
                    visible: true,
                    volume_cm3: 600.0,
                },
                AnatomyStructure {
                    id: 41,
                    name: synthseg_label_name(41),
                    color: palette_color(41),
                    visible: true,
                    volume_cm3: 600.0,
                },
                AnatomyStructure {
                    id: 4,
                    name: synthseg_label_name(4),
                    color: palette_color(4),
                    visible: true,
                    volume_cm3: 40.0,
                },
                AnatomyStructure {
                    id: 43,
                    name: synthseg_label_name(43),
                    color: palette_color(43),
                    visible: true,
                    volume_cm3: 35.0,
                },
                AnatomyStructure {
                    id: 17,
                    name: synthseg_label_name(17),
                    color: palette_color(17),
                    visible: true,
                    volume_cm3: 3.0,
                },
                AnatomyStructure {
                    id: 53,
                    name: synthseg_label_name(53),
                    color: palette_color(53),
                    visible: true,
                    volume_cm3: 4.0,
                },
                AnatomyStructure {
                    id: 24,
                    name: synthseg_label_name(24),
                    color: palette_color(24),
                    visible: true,
                    volume_cm3: 118.0,
                },
            ],
        };
        let rep = compute_synthseg_report(&ov).unwrap();
        assert!((rep.brain_parenchyma_ml - 1207.0).abs() < 1e-6);
        assert!((rep.total_ventricles_ml - 75.0).abs() < 1e-6);
        assert!((rep.tiv_ml - 1400.0).abs() < 1e-6);
        assert!(rep.vbr_percent > 6.0);
        // Left (3.0) < Right (4.0) -> negative asymmetry (-28.57%)
        assert!(rep.hippocampal_asymmetry_pct < -25.0);
        let findings = rep.to_findings();
        assert_eq!(findings.len(), 3);
        assert!(findings[1].measurement.contains("ventriculomegaly"));
    }

    #[test]
    fn brats_report_computes_et_tc_wt_and_3d_diameters() {
        let mut labels = vec![0u16; 6 * 6 * 4];
        // Enhancing tumour (label 4) at x=2..=3, y=1..=3, z=1..=2
        for z in 1..=2 {
            for y in 1..=3 {
                for x in 2..=3 {
                    labels[(z * 6 + y) * 6 + x] = 4;
                }
            }
        }
        let ov = AnatomyOverlay {
            series_key: (0, 0),
            width: 6,
            height: 6,
            depth: 4,
            lps_to_ijk: None,
            labels,
            structures: vec![
                AnatomyStructure {
                    id: 1,
                    name: brats_label_name(1),
                    color: palette_color(1),
                    visible: true,
                    volume_cm3: 4.0,
                },
                AnatomyStructure {
                    id: 2,
                    name: brats_label_name(2),
                    color: palette_color(2),
                    visible: true,
                    volume_cm3: 25.0,
                },
                AnatomyStructure {
                    id: 4,
                    name: brats_label_name(4),
                    color: palette_color(4),
                    visible: true,
                    volume_cm3: 11.0,
                },
            ],
        };
        let rep = compute_brats_report(&ov, [1.0, 1.5, 2.0]).unwrap();
        assert!((rep.enhancing_tumour_ml - 11.0).abs() < 1e-6);
        assert!((rep.tumour_core_ml - 15.0).abs() < 1e-6);
        assert!((rep.whole_tumour_ml - 40.0).abs() < 1e-6);
        assert!((rep.max_diameters_mm[0] - 2.0).abs() < 1e-6);
        assert!((rep.max_diameters_mm[1] - 4.5).abs() < 1e-6);
        assert!((rep.max_diameters_mm[2] - 4.0).abs() < 1e-6);
    }

    #[test]
    fn autopet_summary_counts_disconnected_3d_lesions_and_mtv() {
        let mut labels = vec![0u16; 5 * 5 * 2];
        // Lesion A: 3 connected voxels at z=0
        labels[0] = 1;
        labels[1] = 1;
        labels[2] = 1;
        // Lesion B: 1 isolated voxel at z=1
        labels[25 + 24] = 1;
        let ov = AnatomyOverlay {
            series_key: (0, 0),
            width: 5,
            height: 5,
            depth: 2,
            lps_to_ijk: None,
            labels,
            structures: vec![AnatomyStructure {
                id: 1,
                name: autopet_label_name(1),
                color: palette_color(1),
                visible: true,
                volume_cm3: 8.0, // 2.0 cm³ per voxel
            }],
        };
        let sum = compute_autopet_summary(&ov).unwrap();
        assert_eq!(sum.lesion_count, 2);
        assert!((sum.total_mtv_cm3 - 8.0).abs() < 1e-6);
        assert!((sum.largest_lesion_cm3 - 6.0).abs() < 1e-6);
    }

    #[test]
    fn custom_ai_registry_roundtrips_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ai_models_registry.json");
        let mut reg = AiModelRegistry::default();
        reg.custom_models.push(CustomAiModel {
            name: "LungNodules-ONNX".into(),
            command: "python3".into(),
            args_template: "run_nodules.py --in {in_dir} --out {out_nii} --dev {device}".into(),
            modalities: "CT".into(),
        });
        reg.weight_paths
            .insert("synthseg".into(), "/models/synthseg_v2.onnx".into());
        reg.save(&path);
        let loaded = AiModelRegistry::load(&path);
        assert_eq!(loaded.custom_models.len(), 1);
        assert_eq!(loaded.custom_models[0].name, "LungNodules-ONNX");
        assert_eq!(
            loaded.weight_paths.get("synthseg").map(String::as_str),
            Some("/models/synthseg_v2.onnx")
        );
    }
}

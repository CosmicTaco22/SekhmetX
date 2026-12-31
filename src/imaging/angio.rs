// SPDX-License-Identifier: LGPL-3.0-or-later
//! Automatic Angiography Viewing Engine (`angio`) for Contrast CT (CTA) and MRI (MRA).
//!
//! Produces compact, 100% undoable [`BoneRemovalEdit`] masks that work simultaneously across
//! 2D slices, Orthogonal/Oblique MPR, Thick-Slab MIP, 3D MIP, and 3D Volume Rendering:
//!
//! - **Contrast CT Angiography (`CtBrain`, `CtNeck`, `CtAbdomenPelvis`, `CtGeneral`):**
//!   1. Automatic cortical bone-core seeding (`>= core_hu`) filtered by 3D connected component
//!      volume (`>= min_bone_cm3`) so skull, spine, ribs, and pelvis are targeted while small
//!      isolated arterial calcified plaques remain visible.
//!   2. Distance-limited 3D geodesic expansion (`max_trabecular_mm`) from cortical cores into
//!      trabecular bone (`trabecular_hu..core_hu`), preventing leakage down contrast-filled
//!      arteries touching bone (petrous/cavernous ICA, vertebral arteries in transverse foramina,
//!      aorta/iliacs adjacent to osteophytes).
//!   3. Bounded 2D interior trabecular marrow cavity filling (only enclosed pockets with
//!      `area <= max_marrow_mm2` and `mean_hu >= 60 HU` — cleanly fills diploë/vertebral marrow
//!      while never touching brain parenchyma, spinal canal CSF, or air sinuses).
//!   4. Partial-volume outer bone rim suppression (`< vessel_preserve_hu`) so skull/rib edge
//!      haze disappears in thick-slab MIP and 3D VR without clipping contrast vessels.
//!   5. Contrast-enhancement check reporting peak non-bone arterial HU and flagging likely
//!      non-contrast scans.
//!
//! - **MR Angiography (`MrBrainTof`, `MrNeckBody`):**
//!   1. Scanner-independent foreground intensity percentiles (`P50`–`P99.8`).
//!   2. Automatic outer scalp / subcutaneous fat rind stripping (`rind_mm` inward erosion from
//!      the head/body surface) so peripheral hyperintense fat stops obscuring vessels in 3D MIP.
//!   3. 3D hysteresis vessel isolation (keeps arterial trunks above `core_pct` plus connected
//!      distal branches down to `branch_pct`, cleanly suppressing dim background parenchyma to 0).
//!   4. Auto-calibrated display `Window` directly from the volume's vessel percentiles.

use std::collections::VecDeque;

use rayon::prelude::*;

use crate::imaging::bone_removal::{BoneRemovalEdit, BoneRemovalSlice, CtBoneRemoval};
use crate::imaging::vr_presets::VrPreset;
use crate::imaging::Window;
use crate::volume::Volume3D;

/// Anatomical & modality-specific Angiography profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AngioProfile {
    CtBrain,
    CtNeck,
    CtAbdomenPelvis,
    CtGeneral,
    MrBrainTof,
    MrNeckBody,
}

impl AngioProfile {
    pub const ALL: [Self; 6] = [
        Self::CtBrain,
        Self::CtNeck,
        Self::CtAbdomenPelvis,
        Self::CtGeneral,
        Self::MrBrainTof,
        Self::MrNeckBody,
    ];

    pub const fn is_mr(self) -> bool {
        matches!(self, Self::MrBrainTof | Self::MrNeckBody)
    }

    pub const fn is_ct(self) -> bool {
        !self.is_mr()
    }

    pub const fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::CtBrain, false) => "CT Brain (Circle of Willis)",
            (Self::CtBrain, true) => "AngioTC Cerebro (Polígono de Willis)",
            (Self::CtNeck, false) => "CT Neck & Carotids",
            (Self::CtNeck, true) => "AngioTC Cuello y Carótidas",
            (Self::CtAbdomenPelvis, false) => "CT Abdomen & Pelvis",
            (Self::CtAbdomenPelvis, true) => "AngioTC Abdomen y Pelvis",
            (Self::CtGeneral, false) => "CT General / Runoff",
            (Self::CtGeneral, true) => "AngioTC General / MMII",
            (Self::MrBrainTof, false) => "MR Brain (TOF / CE-MRA)",
            (Self::MrBrainTof, true) => "AngioRM Cerebro (TOF / CE-MRA)",
            (Self::MrNeckBody, false) => "MR Neck & Body (CE-MRA)",
            (Self::MrNeckBody, true) => "AngioRM Cuello y Cuerpo (CE-MRA)",
        }
    }

    pub const fn short_desc(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::CtBrain, false) => "Removes skull & skull base tightly around ICA/basilar.",
            (Self::CtBrain, true) => "Elimina cráneo y base respetando ACI y basilar.",
            (Self::CtNeck, false) => "Removes C-spine, mandible & clavicles; protects vertebrals.",
            (Self::CtNeck, true) => "Elimina columna cervical y mandíbula; protege vertebrales.",
            (Self::CtAbdomenPelvis, false) => "Removes lumbar spine, ribs & pelvis; keeps aortic plaques.",
            (Self::CtAbdomenPelvis, true) => "Elimina columna, costillas y pelvis; conserva placas.",
            (Self::CtGeneral, false) => "Balanced cortical + trabecular bone removal for any CTA.",
            (Self::CtGeneral, true) => "Eliminación ósea balanceada para cualquier AngioTC.",
            (Self::MrBrainTof, false) => "Strips scalp/orbital fat rind & isolates intracranial vessels.",
            (Self::MrBrainTof, true) => "Elimina grasa pericraneal/orbitaria y aísla vasos cerebrales.",
            (Self::MrNeckBody, false) => "Strips subcutaneous fat rind & isolates bright CE-MRA trees.",
            (Self::MrNeckBody, true) => "Elimina grasa subcutánea y aísla árboles vasculares CE-MRA.",
        }
    }

    pub const fn default_window(self) -> Window {
        match self {
            Self::CtBrain => Window::new(250.0, 550.0),
            Self::CtNeck => Window::new(240.0, 560.0),
            Self::CtAbdomenPelvis => Window::new(220.0, 520.0),
            Self::CtGeneral => Window::new(230.0, 550.0),
            Self::MrBrainTof | Self::MrNeckBody => Window::new(155.0, 110.0),
        }
    }

    pub const fn default_vr_preset(self) -> VrPreset {
        match self {
            Self::CtAbdomenPelvis => VrPreset::CtAaa,
            Self::CtBrain | Self::CtNeck | Self::CtGeneral => VrPreset::Vascular,
            Self::MrBrainTof | Self::MrNeckBody => VrPreset::MrAngio,
        }
    }

    pub const fn default_slab_mm(self) -> f64 {
        match self {
            Self::CtBrain => 25.0,
            Self::CtNeck => 30.0,
            Self::CtAbdomenPelvis => 40.0,
            Self::CtGeneral => 35.0,
            Self::MrBrainTof => 25.0,
            Self::MrNeckBody => 35.0,
        }
    }

    /// Suggests the best default profile from DICOM modality and study/series text.
    pub fn suggest(modality: &str, description: &str) -> Self {
        let m = modality.trim().to_ascii_uppercase();
        let d = description.to_ascii_lowercase();
        let is_brain = d.contains("brain")
            || d.contains("head")
            || d.contains("cereb")
            || d.contains("cran")
            || d.contains("willis")
            || d.contains("cow")
            || d.contains("tof")
            || d.contains("intracran")
            || d.contains("encef");
        let is_neck = d.contains("neck")
            || d.contains("carotid")
            || d.contains("cuello")
            || d.contains("cervic")
            || d.contains("tsa")
            || d.contains("supraaort");
        let is_abd = d.contains("abd")
            || d.contains("pelv")
            || d.contains("aort")
            || d.contains("aaa")
            || d.contains("renal")
            || d.contains("iliac")
            || d.contains("mesent");

        if m == "MR" {
            if is_neck || is_abd {
                Self::MrNeckBody
            } else {
                Self::MrBrainTof
            }
        } else if is_brain {
            Self::CtBrain
        } else if is_neck {
            Self::CtNeck
        } else if is_abd {
            Self::CtAbdomenPelvis
        } else {
            Self::CtGeneral
        }
    }
}

/// Target display mode switched to right after Angio Mode applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AngioDisplayMode {
    /// Rotating 3D MIP (classic angiography maximum-intensity vessel projection).
    #[default]
    Mip3D,
    /// Shaded 3D Volume Rendering with vascular transfer function.
    Vr3D,
    /// Thick-slab MPR MIP with region-matched slab thickness (25–40 mm).
    ThickSlabMprMip,
    /// Apply mask without changing current view mode.
    KeepView,
}

impl AngioDisplayMode {
    pub const ALL: [Self; 4] = [
        Self::Mip3D,
        Self::Vr3D,
        Self::ThickSlabMprMip,
        Self::KeepView,
    ];

    pub const fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Mip3D, false) => "3D MIP (Vessel Tree)",
            (Self::Mip3D, true) => "MIP 3D (Árbol Vascular)",
            (Self::Vr3D, false) => "3D VR Angio (Shaded)",
            (Self::Vr3D, true) => "VR 3D Angio (Sombreado)",
            (Self::ThickSlabMprMip, false) => "Thick-Slab MPR MIP",
            (Self::ThickSlabMprMip, true) => "MIP Grueso MPR",
            (Self::KeepView, false) => "Keep Current View",
            (Self::KeepView, true) => "Mantener Vista Actual",
        }
    }
}

/// Tunable parameters for running Angio Mode.
#[derive(Debug, Clone, Copy)]
pub struct AngioOptions {
    pub profile: AngioProfile,
    /// Removal aggressiveness from `-1.0` (conservative, extra vessel safety)
    /// through `0.0` (standard) to `+1.0` (aggressive bone/background cleanup).
    pub aggressiveness: f32,
    /// On CT: preserve small isolated arterial calcifications below the bone-volume floor.
    pub preserve_calcifications: bool,
    /// On MR: strip outer scalp / subcutaneous fat rind before isolating vessels.
    pub strip_mr_fat_rind: bool,
}

impl Default for AngioOptions {
    fn default() -> Self {
        Self {
            profile: AngioProfile::CtGeneral,
            aggressiveness: 0.0,
            preserve_calcifications: true,
            strip_mr_fat_rind: true,
        }
    }
}

/// Result returned from background Angio Mode processing.
#[derive(Debug, Clone)]
pub struct AngioResult {
    pub profile: AngioProfile,
    pub edit: BoneRemovalEdit,
    pub removed_cm3: f64,
    /// Estimated peak arterial intensity (HU on CT, signal units on MR) in remaining vessels.
    pub peak_arterial_signal: f32,
    /// On CT, false when the remaining non-bone volume shows very little arterial-range enhancement
    /// (flags probable non-contrast scans). Always true on MR when bright vessels exist.
    pub contrast_detected: bool,
    /// Recommended display window (preset on CT, percentile-calibrated on MR).
    pub recommended_window: Window,
}

#[derive(Clone, Copy)]
struct CtParams {
    core_hu: f32,
    trabecular_hu: f32,
    vessel_preserve_hu: f32,
    max_trabecular_mm: f32,
    min_bone_cm3: f64,
    max_marrow_mm2: f64,
}

fn ct_params(opts: AngioOptions) -> CtParams {
    let agg = opts.aggressiveness.clamp(-1.0, 1.0);
    let base = match opts.profile {
        AngioProfile::CtBrain => CtParams {
            core_hu: 680.0,
            trabecular_hu: 230.0,
            vessel_preserve_hu: 240.0,
            max_trabecular_mm: 3.5,
            min_bone_cm3: 1.2,
            max_marrow_mm2: 150.0,
        },
        AngioProfile::CtNeck => CtParams {
            core_hu: 620.0,
            trabecular_hu: 210.0,
            vessel_preserve_hu: 230.0,
            max_trabecular_mm: 4.5,
            min_bone_cm3: 1.2,
            max_marrow_mm2: 450.0,
        },
        AngioProfile::CtAbdomenPelvis => CtParams {
            core_hu: 540.0,
            trabecular_hu: 190.0,
            vessel_preserve_hu: 220.0,
            max_trabecular_mm: 6.5,
            min_bone_cm3: 2.0,
            max_marrow_mm2: 1200.0,
        },
        _ => CtParams {
            core_hu: 580.0,
            trabecular_hu: 200.0,
            vessel_preserve_hu: 230.0,
            max_trabecular_mm: 5.5,
            min_bone_cm3: 1.5,
            max_marrow_mm2: 650.0,
        },
    };
    CtParams {
        // Higher aggressiveness lowers bone thresholds slightly and increases geodesic reach.
        core_hu: (base.core_hu - agg * 90.0).clamp(400.0, 900.0),
        trabecular_hu: (base.trabecular_hu - agg * 35.0).clamp(140.0, 320.0),
        vessel_preserve_hu: (base.vessel_preserve_hu + agg * 30.0).clamp(180.0, 320.0),
        max_trabecular_mm: (base.max_trabecular_mm + agg * 1.5).clamp(1.5, 10.0),
        min_bone_cm3: if opts.preserve_calcifications {
            base.min_bone_cm3
        } else {
            0.05
        },
        max_marrow_mm2: base.max_marrow_mm2,
    }
}

/// Runs Automatic Angio Mode on `volume` (CT bone removal or MR vessel isolation), returning
/// an undoable [`BoneRemovalEdit`] plus clinical enhancement diagnostics and display window.
pub fn compute_angio_mode(
    volume: &Volume3D,
    study_uid: String,
    series_uid: String,
    opts: AngioOptions,
) -> Option<AngioResult> {
    if volume.width == 0 || volume.height == 0 || volume.depth == 0 {
        return None;
    }
    if opts.profile.is_mr() {
        Some(compute_mr_angio(volume, study_uid, series_uid, opts))
    } else {
        Some(compute_ct_angio(volume, study_uid, series_uid, opts))
    }
}

// ---------------------------------------------------------------------------
// Contrast CT Angiography Engine (Core-Seeded Geodesic Bone Removal)
// ---------------------------------------------------------------------------

fn compute_ct_angio(
    volume: &Volume3D,
    study_uid: String,
    series_uid: String,
    opts: AngioOptions,
) -> AngioResult {
    let (w, h, d) = (volume.width, volume.height, volume.depth);
    let plane = w * h;
    let total = plane * d;
    let sx = volume.spacing[0].abs().max(0.1) as f32;
    let sy = volume.spacing[1].abs().max(0.1) as f32;
    let sz = volume.spacing[2].abs().max(0.1) as f32;
    let voxel_cm3 = (sx as f64 * sy as f64 * sz as f64) / 1000.0;
    let pixel_mm2 = sx as f64 * sy as f64;
    let p = ct_params(opts);

    // 1. Identify candidate cortical bone core voxels (>= core_hu).
    let mut core_raw = vec![0u8; total];
    core_raw
        .par_chunks_mut(plane)
        .enumerate()
        .for_each(|(z, slice_out)| {
            let base = z * plane;
            for (i, dst) in slice_out.iter_mut().enumerate() {
                let hu = volume.voxel_at(base + i);
                if hu.is_finite() && hu >= p.core_hu {
                    *dst = 1;
                }
            }
        });

    // 2. 3D 6-connected component volume filter: keep skeletal bones (>= min_bone_cm3),
    //    preserving tiny isolated arterial calcifications.
    let min_voxels = ((p.min_bone_cm3 / voxel_cm3).round() as usize).max(1);
    let mut bone_mask = vec![0u8; total];
    let mut visited = vec![0u8; total];
    let mut queue = VecDeque::new();
    let mut comp = Vec::new();
    let mut geodesic_q: VecDeque<(usize, usize, usize, f32)> = VecDeque::new();

    for z in 0..d {
        for y in 0..h {
            let row = (z * h + y) * w;
            for x in 0..w {
                let idx = row + x;
                if core_raw[idx] == 0 || visited[idx] != 0 {
                    continue;
                }
                visited[idx] = 1;
                comp.clear();
                queue.push_back((x, y, z));
                while let Some((cx, cy, cz)) = queue.pop_front() {
                    let ci = (cz * h + cy) * w + cx;
                    comp.push((cx, cy, cz, ci));
                    let nbrs = [
                        (cx.wrapping_sub(1), cy, cz, cx > 0),
                        (cx + 1, cy, cz, cx + 1 < w),
                        (cx, cy.wrapping_sub(1), cz, cy > 0),
                        (cx, cy + 1, cz, cy + 1 < h),
                        (cx, cy, cz.wrapping_sub(1), cz > 0),
                        (cx, cy, cz + 1, cz + 1 < d),
                    ];
                    for (nx, ny, nz, ok) in nbrs {
                        if ok {
                            let ni = (nz * h + ny) * w + nx;
                            if core_raw[ni] != 0 && visited[ni] == 0 {
                                visited[ni] = 1;
                                queue.push_back((nx, ny, nz));
                            }
                        }
                    }
                }
                if comp.len() >= min_voxels {
                    for &(cx, cy, cz, ci) in &comp {
                        bone_mask[ci] = 2; // 2 = validated cortical bone core
                        geodesic_q.push_back((cx, cy, cz, 0.0));
                    }
                }
            }
        }
    }

    // 3. Distance-limited 3D geodesic expansion into adjacent trabecular bone (`>= trabecular_hu`).
    //    Capping distance at `max_trabecular_mm` stops expansion from leaking down enhancing
    //    arteries that briefly contact skull base, transverse foramina, or spine osteophytes.
    let mut dist_mm = vec![f32::INFINITY; total];
    for &(cx, cy, cz, _) in &geodesic_q {
        dist_mm[(cz * h + cy) * w + cx] = 0.0;
    }
    while let Some((cx, cy, cz, cd)) = geodesic_q.pop_front() {
        let ci = (cz * h + cy) * w + cx;
        if cd > dist_mm[ci] + 1e-4 {
            continue;
        }
        let nbrs = [
            (cx.wrapping_sub(1), cy, cz, cx > 0, sx),
            (cx + 1, cy, cz, cx + 1 < w, sx),
            (cx, cy.wrapping_sub(1), cz, cy > 0, sy),
            (cx, cy + 1, cz, cy + 1 < h, sy),
            (cx, cy, cz.wrapping_sub(1), cz > 0, sz),
            (cx, cy, cz + 1, cz + 1 < d, sz),
        ];
        for (nx, ny, nz, ok, step_mm) in nbrs {
            if !ok {
                continue;
            }
            let nd = cd + step_mm;
            if nd > p.max_trabecular_mm {
                continue;
            }
            let ni = (nz * h + ny) * w + nx;
            if nd >= dist_mm[ni] {
                continue;
            }
            let hu = volume.voxel_at(ni);
            if hu.is_finite() && hu >= p.trabecular_hu {
                dist_mm[ni] = nd;
                if bone_mask[ni] == 0 {
                    bone_mask[ni] = 1; // 1 = trabecular bone attached to cortex
                }
                geodesic_q.push_back((nx, ny, nz, nd));
            }
        }
    }

    // 4. Per-slice parallel pass:
    //    (a) Bounded 2D interior trabecular marrow fill (area <= max_marrow_mm2 & mean HU >= 60),
    //    (b) 1-voxel outer partial-volume rim cleanup ONLY for voxels < vessel_preserve_hu,
    //    (c) Pack run-length undoable `BoneRemovalSlice` + gather non-bone arterial contrast stats.
    let max_marrow_px = ((p.max_marrow_mm2 / pixel_mm2).round() as usize).max(4);
    let slice_outputs: Vec<(Option<BoneRemovalSlice>, usize, usize, f32)> = (0..d)
        .into_par_iter()
        .map(|z| {
            let base = z * plane;
            let mut hu_slice = vec![0.0f32; plane];
            for (i, dst) in hu_slice.iter_mut().enumerate() {
                *dst = volume.voxel_at(base + i);
            }
            let mut mask = vec![0u8; plane];
            for i in 0..plane {
                if bone_mask[base + i] != 0 {
                    mask[i] = 255;
                }
            }

            // (a) Bounded 2D enclosed marrow cavity fill
            if mask.contains(&255) {
                fill_bounded_marrow_holes(w, h, &hu_slice, &mut mask, max_marrow_px, 60.0);
                // (b) 1-voxel outer partial-volume halo cleanup (never clips bright vessels >= vessel_preserve_hu)
                let orig_mask = mask.clone();
                for y in 0..h {
                    let row = y * w;
                    for x in 0..w {
                        let i = row + x;
                        if orig_mask[i] != 0 {
                            continue;
                        }
                        let hu = hu_slice[i];
                        if !hu.is_finite() || hu >= p.vessel_preserve_hu || hu < 50.0 {
                            continue;
                        }
                        let adj = (x > 0 && orig_mask[i - 1] != 0)
                            || (x + 1 < w && orig_mask[i + 1] != 0)
                            || (y > 0 && orig_mask[i - w] != 0)
                            || (y + 1 < h && orig_mask[i + w] != 0);
                        if adj {
                            mask[i] = 255;
                        }
                    }
                }
            }

            // (c) Measure remaining non-bone foreground & arterial enhancement
            let mut fg_tissue = 0usize;
            let mut arterial_vox = 0usize;
            let mut peak_art = 0.0f32;
            for i in 0..plane {
                if mask[i] == 0 {
                    let hu = hu_slice[i];
                    if hu.is_finite() && hu > -200.0 {
                        fg_tissue += 1;
                        if (150.0..=750.0).contains(&hu) {
                            arterial_vox += 1;
                            if hu > peak_art {
                                peak_art = hu;
                            }
                        }
                    }
                }
            }

            let patch = BoneRemovalSlice::from_mask(z, w, h, &hu_slice, &mask, CtBoneRemoval::AIR);
            (patch, fg_tissue, arterial_vox, peak_art)
        })
        .collect();

    let mut slices = Vec::new();
    let mut total_fg = 0usize;
    let mut total_art = 0usize;
    let mut peak_art = 0.0f32;
    for (patch, fg, art, pk) in slice_outputs {
        total_fg += fg;
        total_art += art;
        if pk > peak_art {
            peak_art = pk;
        }
        if let Some(sl) = patch {
            slices.push(sl);
        }
    }

    let edit = BoneRemovalEdit {
        study_uid,
        series_uid,
        slices,
    };
    let removed_cm3 = edit.total_voxels() as f64 * voxel_cm3;
    let art_fraction = if total_fg > 0 {
        total_art as f64 / total_fg as f64
    } else {
        0.0
    };
    // Contrast acquisition heuristic: non-bone volume has meaningful arterial-range signal (> 150 HU).
    let contrast_detected = peak_art >= 165.0 && (total_art >= 25 || art_fraction >= 0.0012);

    AngioResult {
        profile: opts.profile,
        edit,
        removed_cm3,
        peak_arterial_signal: peak_art,
        contrast_detected,
        recommended_window: opts.profile.default_window(),
    }
}

/// Fills 4-connected interior holes inside `mask` ONLY when:
/// 1. They do NOT touch the slice border (truly enclosed inside cortical bone),
/// 2. Their pixel area is `<= max_hole_px` (never fills the cranial vault or abdomen!),
/// 3. Their mean HU is `>= min_mean_hu` (fills trabecular bone marrow, never fills air sinuses or CSF).
fn fill_bounded_marrow_holes(
    w: usize,
    h: usize,
    hu_slice: &[f32],
    mask: &mut [u8],
    max_hole_px: usize,
    min_mean_hu: f32,
) {
    let n = w * h;
    let mut seen = vec![0u8; n];
    let mut q = VecDeque::new();
    let mut pts = Vec::new();

    // First mark all exterior (border-connected) non-mask pixels.
    for x in 0..w {
        for y in [0, h - 1] {
            let i = y * w + x;
            if mask[i] == 0 && seen[i] == 0 {
                seen[i] = 1;
                q.push_back((x, y));
            }
        }
    }
    for y in 0..h {
        for x in [0, w - 1] {
            let i = y * w + x;
            if mask[i] == 0 && seen[i] == 0 {
                seen[i] = 1;
                q.push_back((x, y));
            }
        }
    }
    while let Some((cx, cy)) = q.pop_front() {
        let nbrs = [
            (cx.wrapping_sub(1), cy, cx > 0),
            (cx + 1, cy, cx + 1 < w),
            (cx, cy.wrapping_sub(1), cy > 0),
            (cx, cy + 1, cy + 1 < h),
        ];
        for (nx, ny, ok) in nbrs {
            if ok {
                let ni = ny * w + nx;
                if mask[ni] == 0 && seen[ni] == 0 {
                    seen[ni] = 1;
                    q.push_back((nx, ny));
                }
            }
        }
    }

    // Any remaining unvisited `mask == 0` component is an enclosed interior hole.
    for y in 1..h.saturating_sub(1) {
        let row = y * w;
        for x in 1..w.saturating_sub(1) {
            let i = row + x;
            if mask[i] != 0 || seen[i] != 0 {
                continue;
            }
            seen[i] = 1;
            pts.clear();
            let mut sum_hu = 0.0f64;
            let mut overflow = false;
            q.push_back((x, y));
            while let Some((cx, cy)) = q.pop_front() {
                let ci = cy * w + cx;
                if pts.len() <= max_hole_px {
                    pts.push(ci);
                    sum_hu += hu_slice[ci] as f64;
                } else {
                    overflow = true;
                }
                let nbrs = [
                    (cx.wrapping_sub(1), cy, cx > 0),
                    (cx + 1, cy, cx + 1 < w),
                    (cx, cy.wrapping_sub(1), cy > 0),
                    (cx, cy + 1, cy + 1 < h),
                ];
                for (nx, ny, ok) in nbrs {
                    if ok {
                        let ni = ny * w + nx;
                        if mask[ni] == 0 && seen[ni] == 0 {
                            seen[ni] = 1;
                            q.push_back((nx, ny));
                        }
                    }
                }
            }
            if !overflow && !pts.is_empty() {
                let mean_hu = (sum_hu / pts.len() as f64) as f32;
                if mean_hu >= min_mean_hu {
                    for &pi in &pts {
                        mask[pi] = 255;
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// MR Angiography Engine (TOF-MRA & CE-MRA Scalp/Fat Rind + Hysteresis Vessel Isolation)
// ---------------------------------------------------------------------------

fn compute_mr_angio(
    volume: &Volume3D,
    study_uid: String,
    series_uid: String,
    opts: AngioOptions,
) -> AngioResult {
    let (w, h, d) = (volume.width, volume.height, volume.depth);
    let plane = w * h;
    let total = plane * d;
    let sx = volume.spacing[0].abs().max(0.1) as f32;
    let sy = volume.spacing[1].abs().max(0.1) as f32;
    let sz = volume.spacing[2].abs().max(0.1) as f32;
    let voxel_cm3 = (sx as f64 * sy as f64 * sz as f64) / 1000.0;
    let agg = opts.aggressiveness.clamp(-1.0, 1.0);

    // 1. Sample non-zero foreground intensities across the volume for scanner-independent calibration.
    let stride = (total / 150_000).max(1);
    let mut samples: Vec<f32> = Vec::with_capacity((total / stride).min(200_000));
    let mut min_val = f32::INFINITY;
    let mut max_val = f32::NEG_INFINITY;
    for i in (0..total).step_by(stride) {
        let v = volume.voxel_at(i);
        if v.is_finite() {
            if v < min_val {
                min_val = v;
            }
            if v > max_val {
                max_val = v;
            }
            if v > 0.0 {
                samples.push(v);
            }
        }
    }
    if samples.is_empty() || !max_val.is_finite() || max_val <= min_val {
        return AngioResult {
            profile: opts.profile,
            edit: BoneRemovalEdit {
                study_uid,
                series_uid,
                slices: Vec::new(),
            },
            removed_cm3: 0.0,
            peak_arterial_signal: 0.0,
            contrast_detected: false,
            recommended_window: opts.profile.default_window(),
        };
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let pct = |p: f32| -> f32 {
        let idx = ((samples.len() - 1) as f32 * p.clamp(0.0, 1.0)).round() as usize;
        samples[idx]
    };

    let bg_fill = min_val.max(0.0);
    // Air/background separation floor
    let body_floor = pct(0.18).max(bg_fill + (max_val - bg_fill) * 0.04);

    // Adaptive arterial core & connected-branch thresholds
    let (base_core_p, base_branch_p, rind_mm) = match opts.profile {
        AngioProfile::MrBrainTof => (0.975, 0.89, 10.0f32),
        _ => (0.965, 0.86, 12.0f32),
    };
    let core_p = (base_core_p + agg * 0.015).clamp(0.92, 0.995);
    let branch_p = (base_branch_p + agg * 0.045).clamp(0.76, core_p - 0.015);
    let vessel_core_thresh = pct(core_p);
    let vessel_branch_thresh = pct(branch_p);
    let p998 = pct(0.998).max(vessel_core_thresh + 1.0);

    // 2. Per-slice outer scalp / subcutaneous fat rind peel (`rind_mm` inward from body boundary).
    let rind_px = ((rind_mm / sx.min(sy)).round() as usize).clamp(1, 28);
    let in_deep_core: Vec<u8> = if opts.strip_mr_fat_rind {
        let slice_cores: Vec<Vec<u8>> = (0..d)
            .into_par_iter()
            .map(|z| {
                let base = z * plane;
                let mut body = vec![0u8; plane];
                for (i, dst) in body.iter_mut().enumerate() {
                    if volume.voxel_at(base + i) >= body_floor {
                        *dst = 1;
                    }
                }
                // Fill interior dark spaces inside the head/body (sinuses, air, dark bone cortex)
                // so inward erosion measures distance strictly from the OUTER skin boundary.
                let mut ext = vec![0u8; plane];
                let mut q = VecDeque::new();
                for x in 0..w {
                    for y in [0, h - 1] {
                        let i = y * w + x;
                        if body[i] == 0 && ext[i] == 0 {
                            ext[i] = 1;
                            q.push_back((x, y));
                        }
                    }
                }
                for y in 0..h {
                    for x in [0, w - 1] {
                        let i = y * w + x;
                        if body[i] == 0 && ext[i] == 0 {
                            ext[i] = 1;
                            q.push_back((x, y));
                        }
                    }
                }
                while let Some((cx, cy)) = q.pop_front() {
                    let nbrs = [
                        (cx.wrapping_sub(1), cy, cx > 0),
                        (cx + 1, cy, cx + 1 < w),
                        (cx, cy.wrapping_sub(1), cy > 0),
                        (cx, cy + 1, cy + 1 < h),
                    ];
                    for (nx, ny, ok) in nbrs {
                        if ok {
                            let ni = ny * w + nx;
                            if body[ni] == 0 && ext[ni] == 0 {
                                ext[ni] = 1;
                                q.push_back((nx, ny));
                            }
                        }
                    }
                }

                // Multi-source BFS inward from exterior boundary up to `rind_px` pixels.
                let mut dist = vec![u16::MAX; plane];
                for y in 0..h {
                    let row = y * w;
                    for x in 0..w {
                        let i = row + x;
                        if ext[i] != 0 {
                            dist[i] = 0;
                            // Only enqueue boundary exterior pixels touching body
                            let touches = (x > 0 && ext[i - 1] == 0)
                                || (x + 1 < w && ext[i + 1] == 0)
                                || (y > 0 && ext[i - w] == 0)
                                || (y + 1 < h && ext[i + w] == 0);
                            if touches {
                                q.push_back((x, y));
                            }
                        }
                    }
                }
                let limit = rind_px as u16;
                while let Some((cx, cy)) = q.pop_front() {
                    let cd = dist[cy * w + cx];
                    if cd >= limit {
                        continue;
                    }
                    let nbrs = [
                        (cx.wrapping_sub(1), cy, cx > 0),
                        (cx + 1, cy, cx + 1 < w),
                        (cx, cy.wrapping_sub(1), cy > 0),
                        (cx, cy + 1, cy + 1 < h),
                    ];
                    for (nx, ny, ok) in nbrs {
                        if ok {
                            let ni = ny * w + nx;
                            if dist[ni] > cd + 1 {
                                dist[ni] = cd + 1;
                                q.push_back((nx, ny));
                            }
                        }
                    }
                }
                let mut core = vec![0u8; plane];
                for i in 0..plane {
                    if ext[i] == 0 && dist[i] >= limit {
                        core[i] = 1;
                    }
                }
                core
            })
            .collect();
        slice_cores.into_iter().flatten().collect()
    } else {
        vec![1u8; total]
    };

    // 3. 3D hysteresis vessel isolation:
    //    Seed on bright arterial cores (`>= vessel_core_thresh`) inside the deep core, then grow
    //    along 3D-connected vessel branches (`>= vessel_branch_thresh`) so fine distal arteries
    //    remain sharp and continuous while dim parenchyma and peripheral scalp fat are suppressed.
    let mut keep_vessel = vec![0u8; total];
    let mut q = VecDeque::new();
    for z in 0..d {
        for y in 0..h {
            let row = (z * h + y) * w;
            for x in 0..w {
                let i = row + x;
                if in_deep_core[i] != 0 && volume.voxel_at(i) >= vessel_core_thresh {
                    keep_vessel[i] = 1;
                    q.push_back((x, y, z));
                }
            }
        }
    }
    while let Some((cx, cy, cz)) = q.pop_front() {
        let nbrs = [
            (cx.wrapping_sub(1), cy, cz, cx > 0),
            (cx + 1, cy, cz, cx + 1 < w),
            (cx, cy.wrapping_sub(1), cz, cy > 0),
            (cx, cy + 1, cz, cy + 1 < h),
            (cx, cy, cz.wrapping_sub(1), cz > 0),
            (cx, cy, cz + 1, cz + 1 < d),
        ];
        for (nx, ny, nz, ok) in nbrs {
            if !ok {
                continue;
            }
            let ni = (nz * h + ny) * w + nx;
            if keep_vessel[ni] == 0
                && in_deep_core[ni] != 0
                && volume.voxel_at(ni) >= vessel_branch_thresh
            {
                keep_vessel[ni] = 1;
                q.push_back((nx, ny, nz));
            }
        }
    }

    // 4. Pack suppressed non-vessel foreground voxels into undoable run-length patches.
    let slice_patches: Vec<(Option<BoneRemovalSlice>, f32)> = (0..d)
        .into_par_iter()
        .map(|z| {
            let base = z * plane;
            let mut pix = vec![0.0f32; plane];
            let mut rm_mask = vec![0u8; plane];
            let mut peak = 0.0f32;
            for i in 0..plane {
                let v = volume.voxel_at(base + i);
                pix[i] = v;
                if keep_vessel[base + i] != 0 {
                    if v > peak {
                        peak = v;
                    }
                } else if v > bg_fill + 1e-3 {
                    rm_mask[i] = 255;
                }
            }
            let patch = BoneRemovalSlice::from_mask(z, w, h, &pix, &rm_mask, bg_fill);
            (patch, peak)
        })
        .collect();

    let mut slices = Vec::new();
    let mut peak_signal = 0.0f32;
    for (patch, pk) in slice_patches {
        if pk > peak_signal {
            peak_signal = pk;
        }
        if let Some(sl) = patch {
            slices.push(sl);
        }
    }

    let edit = BoneRemovalEdit {
        study_uid,
        series_uid,
        slices,
    };
    let removed_cm3 = edit.total_voxels() as f64 * voxel_cm3;
    let win_w = (p998 - vessel_branch_thresh).max(10.0);
    let win_l = vessel_branch_thresh + win_w * 0.45;

    AngioResult {
        profile: opts.profile,
        edit,
        removed_cm3,
        peak_arterial_signal: peak_signal,
        contrast_detected: peak_signal >= vessel_core_thresh,
        recommended_window: Window::new(win_l, win_w),
    }
}

/// Suggests the best pre-contrast / non-contrast CT series in `study` for 3D Digital
/// Subtraction CTA against `active_ri`, or returns `None` if no suitable candidate exists.
pub fn suggest_pre_contrast_series(
    study: &crate::dicom_index::Study,
    active_ri: usize,
) -> Option<usize> {
    let mut best: Option<(usize, i32, usize)> = None;
    for (ri, s) in study.series.iter().enumerate() {
        if ri == active_ri || !s.modality.eq_ignore_ascii_case("CT") || s.slices.len() < 8 {
            continue;
        }
        let d = s.description.to_ascii_lowercase();
        let is_aux = ["scout", "topo", "localiz", "dose", "surview", "mip", "3d"]
            .iter()
            .any(|k| d.contains(k));
        if is_aux {
            continue;
        }
        let score = if crate::imaging::smart_hanging::classify_ct_phase(s)
            == Some(crate::imaging::smart_hanging::SmartSlot::CtNonContrast)
        {
            100
        } else if ["arter", "angio", "cta", "ven", "portal", "delay", "post", "+c"]
            .iter()
            .any(|k| d.contains(k))
        {
            10
        } else {
            40
        };
        let replace = match best {
            None => true,
            Some((_, bs, bn)) => score > bs || (score == bs && s.slices.len() > bn),
        };
        if replace {
            best = Some((ri, score, s.slices.len()));
        }
    }
    best.map(|(ri, _, _)| ri)
}

/// Performs true **3D Digital Subtraction CTA (`Post-Contrast − Pre-Contrast`)**:
///
/// 1. Rigidly registers `pre_volume` onto `post_volume` in 3D patient (LPS) space via
///    [`crate::volume::RigidTransform3D::register`].
/// 2. Trilinearly resamples `pre_volume` onto every voxel of `post_volume` in parallel.
/// 3. Computes a motion-tolerant 3×3×3 local-max of `pre_volume` to eliminate sub-voxel
///    cortical edge ghosting around skull base, cervical spine, ribs, and pelvis.
/// 4. Removes every voxel that was already high-density in `pre_volume` (cortical bone,
///    trabecular bone, skull base, pre-existing calcifications) unless strong contrast
///    enhancement (`post − pre_local_max >= vessel_delta_hu`) proves it is an active
///    contrast-filled vessel (protecting petrous/cavernous ICA & vertebral arteries).
/// 5. Returns a 100% undoable [`AngioResult`] (`BoneRemovalEdit`) ready for 3D MIP / 3D VR.
pub fn compute_subtraction_cta(
    post_volume: &Volume3D,
    pre_volume: &Volume3D,
    study_uid: String,
    series_uid: String,
    opts: AngioOptions,
) -> Option<AngioResult> {
    let w = post_volume.width;
    let h = post_volume.height;
    let d = post_volume.depth;
    if w < 4 || h < 4 || d < 2 {
        return None;
    }
    let plane = w * h;
    let total = plane * d;
    if post_volume.voxels.len() < total {
        return None;
    }

    let reg = crate::volume::RigidTransform3D::register(post_volume, pre_volume);

    // Resample pre-contrast volume onto post-contrast voxel grid in parallel.
    let mut pre_resampled = vec![-1000.0f32; total];
    pre_resampled
        .par_chunks_mut(plane)
        .enumerate()
        .for_each(|(z, slice_out)| {
            for y in 0..h {
                for x in 0..w {
                    let pt_post = post_volume.voxel_to_lps([x as f64, y as f64, z as f64]);
                    let pt_pre = reg.transform_point(pt_post);
                    slice_out[y * w + x] = pre_volume.sample_lps(pt_pre).unwrap_or(-1000.0);
                }
            }
        });

    let aggr = opts.aggressiveness.clamp(-1.0, 1.0);
    // Bone HU threshold on the pre-contrast scan (catches both cortical & trabecular bone).
    let pre_bone_hu = 140.0 - 30.0 * aggr;
    // Minimum post-pre jump (HU) that proves contrast enhancement inside a vessel.
    let vessel_delta_hu = 95.0 - 15.0 * aggr;
    let fill_val = CtBoneRemoval::AIR;

    let slice_patches: Vec<(Option<BoneRemovalSlice>, f32)> = (0..d)
        .into_par_iter()
        .map(|z| {
            let base = z * plane;
            let z0 = z.saturating_sub(1);
            let z1 = (z + 1).min(d - 1);
            let mut pix = vec![0.0f32; plane];
            let mut rm_mask = vec![0u8; plane];
            let mut peak_art = 0.0f32;

            for y in 0..h {
                let y0 = y.saturating_sub(1);
                let y1 = (y + 1).min(h - 1);
                for x in 0..w {
                    let i = y * w + x;
                    let post_v = post_volume.voxel_at(base + i);
                    pix[i] = post_v;

                    let pre_v = pre_resampled[base + i];
                    // Compute 3×3×3 local max of pre-contrast scan for motion-tolerant bone edge masking.
                    let x0 = x.saturating_sub(1);
                    let x1 = (x + 1).min(w - 1);
                    let mut pre_max = pre_v;
                    for zz in z0..=z1 {
                        let zb = zz * plane;
                        for yy in y0..=y1 {
                            let row = zb + yy * w;
                            for xx in x0..=x1 {
                                let pv = pre_resampled[row + xx];
                                if pv > pre_max {
                                    pre_max = pv;
                                }
                            }
                        }
                    }

                    let enhancement = post_v - pre_max;
                    let is_pre_bone = pre_v >= pre_bone_hu
                        || (pre_max >= pre_bone_hu && post_v < 240.0 && enhancement < 55.0);
                    let is_enhancing_vessel = enhancement >= vessel_delta_hu && post_v >= 140.0;

                    if is_pre_bone && !is_enhancing_vessel {
                        rm_mask[i] = 255;
                    } else if post_v > peak_art && enhancement >= 70.0 && post_v < 1500.0 {
                        peak_art = post_v;
                    }
                }
            }
            let patch = BoneRemovalSlice::from_mask(z, w, h, &pix, &rm_mask, fill_val);
            (patch, peak_art)
        })
        .collect();

    let mut slices = Vec::new();
    let mut peak_arterial = 0.0f32;
    for (patch, pk) in slice_patches {
        if pk > peak_arterial {
            peak_arterial = pk;
        }
        if let Some(sl) = patch {
            slices.push(sl);
        }
    }

    let voxel_cm3 = (post_volume.spacing[0] * post_volume.spacing[1] * post_volume.spacing[2])
        .abs()
        / 1000.0;
    let edit = BoneRemovalEdit {
        study_uid,
        series_uid,
        slices,
    };
    let removed_cm3 = edit.total_voxels() as f64 * voxel_cm3;
    Some(AngioResult {
        profile: opts.profile,
        edit,
        removed_cm3,
        peak_arterial_signal: peak_arterial,
        contrast_detected: peak_arterial >= 150.0,
        recommended_window: opts.profile.default_window(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_volume(w: usize, h: usize, d: usize, spacing: [f64; 3], fill: f32) -> Volume3D {
        let voxels = vec![fill.round() as i16; w * h * d];
        let cx = (w as f64 - 1.0) * 0.5 * spacing[0];
        let cy = (h as f64 - 1.0) * 0.5 * spacing[1];
        let cz = (d as f64 - 1.0) * 0.5 * spacing[2];
        Volume3D {
            gpu_id: 1,
            width: w,
            height: h,
            depth: d,
            voxels,
            voxel_scale: 1.0,
            voxel_offset: 0.0,
            origin_lps: [0.0, 0.0, 0.0],
            row_dir: [1.0, 0.0, 0.0],
            col_dir: [0.0, 1.0, 0.0],
            slice_dir: [0.0, 0.0, 1.0],
            spacing,
            center_lps: [cx, cy, cz],
            foreground_centroid_lps: [cx, cy, cz],
            native_orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            stored_window: None,
            full_window: Window::new(250.0, 550.0),
            bits_window: None,
            inverts: false,
            slope: 1.0,
            frame_of_reference_uid: None,
            value_unit: "HU",
            suv_factor: None,
            foreground_threshold: -200.0,
            foreground_points: Vec::new(),
            foreground_cell_mm: 10.0,
            geometry_verified: true,
            uncalibrated: false,
        }
    }

    #[test]
    fn ct_brain_angio_removes_skull_and_preserves_intracranial_artery() {
        // 48×48×24 volume with 2×2×2 mm spacing (8 mm³ / voxel) -> skull ring easily > 1.2 cm³.
        let mut vol = make_volume(48, 48, 24, [2.0, 2.0, 2.0], -1000.0);
        let cx = 24.0f32;
        let cy = 24.0f32;
        for z in 2..22 {
            for y in 0..48 {
                for x in 0..48 {
                    let r = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                    let idx = (z * 48 + y) * 48 + x;
                    if r <= 18.0 {
                        // Brain parenchyma (~35 HU)
                        vol.voxels[idx] = 35;
                    }
                    if (15.5..=18.0).contains(&r) {
                        // Cortical skull (950 HU)
                        vol.voxels[idx] = 950;
                    } else if (14.5..15.5).contains(&r) {
                        // Inner diploë trabecular bone (300 HU)
                        vol.voxels[idx] = 300;
                    }
                }
            }
            // Intracranial contrast-enhanced MCA / basilar artery at center (340 HU)
            for dy in 23..=25 {
                for dx in 23..=25 {
                    vol.voxels[(z * 48 + dy) * 48 + dx] = 340;
                }
            }
        }

        let res = compute_angio_mode(
            &vol,
            "st".into(),
            "se".into(),
            AngioOptions {
                profile: AngioProfile::CtBrain,
                ..Default::default()
            },
        )
        .unwrap();

        assert!(res.contrast_detected);
        assert!(res.removed_cm3 > 20.0);
        assert!((res.peak_arterial_signal - 340.0).abs() < 1.0);

        let orig = vol.voxels.clone();
        for sl in &res.edit.slices {
            sl.write_to_volume(&mut vol, true);
        }
        // Skull cortex at (x=41, y=24, z=12) must be removed (-1000 HU)
        assert_eq!(vol.voxel_at((12 * 48 + 24) * 48 + 41), -1000.0);
        // Central intracranial artery at (x=24, y=24, z=12) must be 100% preserved!
        assert_eq!(vol.voxel_at((12 * 48 + 24) * 48 + 24), 340.0);

        // Undo must restore every single voxel bit-for-bit!
        for sl in &res.edit.slices {
            sl.write_to_volume(&mut vol, false);
        }
        assert_eq!(vol.voxels, orig);
    }

    #[test]
    fn ct_non_contrast_scan_flags_low_contrast_warning() {
        let mut vol = make_volume(32, 32, 16, [2.0, 2.0, 2.0], -1000.0);
        for z in 2..14 {
            for y in 6..26 {
                for x in 6..26 {
                    vol.voxels[(z * 32 + y) * 32 + x] = 40; // plain soft tissue only
                }
            }
            // Spine block (850 HU)
            for y in 18..24 {
                for x in 12..20 {
                    vol.voxels[(z * 32 + y) * 32 + x] = 850;
                }
            }
        }
        let res = compute_angio_mode(
            &vol,
            "st".into(),
            "se".into(),
            AngioOptions {
                profile: AngioProfile::CtAbdomenPelvis,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!res.contrast_detected);
        assert!(res.removed_cm3 > 2.0);
    }

    #[test]
    fn mr_brain_tof_strips_scalp_fat_rind_and_isolates_vessels() {
        // 48×48×16 TOF-MRA phantom: dim brain (120), bright scalp fat ring (620),
        // bright deep Circle of Willis artery (720) + distal branch (480).
        let mut vol = make_volume(48, 48, 16, [1.5, 1.5, 1.5], 0.0);
        for z in 2..14 {
            for y in 0..48 {
                for x in 0..48 {
                    let r = ((x as f32 - 24.0).powi(2) + (y as f32 - 24.0).powi(2)).sqrt();
                    let idx = (z * 48 + y) * 48 + x;
                    if r <= 20.0 {
                        vol.voxels[idx] = 120; // brain parenchyma
                    }
                    if (17.5..=20.0).contains(&r) {
                        vol.voxels[idx] = 620; // bright subcutaneous scalp fat rind
                    }
                }
            }
            // Deep Circle of Willis trunk (720)
            for dy in 23..=25 {
                for dx in 23..=25 {
                    vol.voxels[(z * 48 + dy) * 48 + dx] = 720;
                }
            }
        }
        let res = compute_angio_mode(
            &vol,
            "st".into(),
            "se".into(),
            AngioOptions {
                profile: AngioProfile::MrBrainTof,
                ..Default::default()
            },
        )
        .unwrap();

        let orig = vol.voxels.clone();
        for sl in &res.edit.slices {
            sl.write_to_volume(&mut vol, true);
        }
        // Bright outer scalp fat at (x=43, y=24, z=8) must be stripped to 0
        assert_eq!(vol.voxel_at((8 * 48 + 24) * 48 + 43), 0.0);
        // Dim brain parenchyma at (x=28, y=28, z=8) must be suppressed to 0
        assert_eq!(vol.voxel_at((8 * 48 + 28) * 48 + 28), 0.0);
        // Deep Circle of Willis vessel at (x=24, y=24, z=8) must be preserved!
        assert_eq!(vol.voxel_at((8 * 48 + 24) * 48 + 24), 720.0);

        // Undo restores exact original MRI volume
        for sl in &res.edit.slices {
            sl.write_to_volume(&mut vol, false);
        }
        assert_eq!(vol.voxels, orig);
    }

    #[test]
    fn profile_suggestion_matches_modality_and_region() {
        assert_eq!(AngioProfile::suggest("CT", "CTA Head & Circle of Willis"), AngioProfile::CtBrain);
        assert_eq!(AngioProfile::suggest("CT", "AngioTC Cuello Carotidas"), AngioProfile::CtNeck);
        assert_eq!(AngioProfile::suggest("CT", "Aorta Abdomen Pelvis AAA"), AngioProfile::CtAbdomenPelvis);
        assert_eq!(AngioProfile::suggest("CT", "Runoff Lower Extremity"), AngioProfile::CtGeneral);
        assert_eq!(AngioProfile::suggest("MR", "3D TOF MRA Brain"), AngioProfile::MrBrainTof);
        assert_eq!(AngioProfile::suggest("MR", "CE-MRA Renal Aorta"), AngioProfile::MrNeckBody);
    }

    #[test]
    fn subtraction_cta_erases_bone_and_preserves_contrast_artery_with_exact_undo() {
        // 24×24×10 synthetic Head CTA + Pre-contrast pair sharing FrameOfReferenceUID:
        // - Skull base bone slab at x=4..10, y=8..16: 900 HU on BOTH pre and post
        // - Petrous ICA immediately adjacent at x=12..14, y=10..13: 45 HU pre -> 360 HU post!
        let mut pre = make_volume(24, 24, 10, [1.0, 1.0, 1.0], 35.0);
        pre.frame_of_reference_uid = Some("1.2.3.FOR".into());
        let mut post = pre.clone();

        for z in 1..9 {
            for y in 8..16 {
                for x in 4..10 {
                    let idx = (z * 24 + y) * 24 + x;
                    pre.voxels[idx] = 900;
                    post.voxels[idx] = 900;
                }
            }
            for y in 10..13 {
                for x in 12..15 {
                    let idx = (z * 24 + y) * 24 + x;
                    pre.voxels[idx] = 45;
                    post.voxels[idx] = 360;
                }
            }
        }

        let res = compute_subtraction_cta(
            &post,
            &pre,
            "st".into(),
            "se".into(),
            AngioOptions {
                profile: AngioProfile::CtBrain,
                ..Default::default()
            },
        )
        .expect("subtraction CTA result");

        assert!(res.contrast_detected);
        assert!(res.peak_arterial_signal >= 350.0);
        assert!(res.removed_cm3 > 0.2);

        let orig = post.voxels.clone();
        for sl in &res.edit.slices {
            sl.write_to_volume(&mut post, true);
        }
        // Skull base bone erased to air (-1024 HU)
        assert!(post.voxel_at((5 * 24 + 12) * 24 + 6) < -900.0);
        // Contrast-filled ICA completely preserved at 360 HU!
        assert_eq!(post.voxel_at((5 * 24 + 11) * 24 + 13), 360.0);

        // 1-click Undo restores bit-exact post-contrast volume
        for sl in &res.edit.slices {
            sl.write_to_volume(&mut post, false);
        }
        assert_eq!(post.voxels, orig);
    }

    #[test]
    fn suggest_pre_contrast_series_prefers_non_contrast_ct() {
        use crate::dicom_index::{Series, SliceRef, Study};
        let mk = |desc: &str| Series {
            modality: "CT".into(),
            description: desc.into(),
            slices: (0..20).map(|_| SliceRef::default()).collect(),
            ..Default::default()
        };
        let st = Study {
            series: vec![
                mk("Scout Topogram"),
                mk("CTA Head Arterial"),
                mk("Head Non-Contrast Basal"),
                mk("Head Venous"),
            ],
            ..Default::default()
        };
        assert_eq!(suggest_pre_contrast_series(&st, 1), Some(2));
    }
}

// SPDX-License-Identifier: LGPL-3.0-or-later
//! PET whole-body & lesion tumour burden quantification (`0.9.49`):
//! MTV (Metabolic Tumour Volume), TLG (Total Lesion Glycolysis),
//! SUVmax, SUVpeak (1 cm³ sphere), SUVmean, and 3D connected lesion count
//! for FDG, PSMA, and DOTA (SSTR) tracers.
//!
//! Literature references:
//! - Wahl RL et al. PERCIST 1.0 (*J Nucl Med* 2009): liver threshold 1.5×mean + 2×SD,
//!   1 cm³ spherical SULpeak/SUVpeak.
//! - Boellaard R et al. EANM FDG PET/CT guidelines (*EJNMMI* 2015): fixed SUV 4.0 and 41% SUVmax.
//! - Seifert R et al. / Gafita A et al. (*J Nucl Med* 2020): PSMA-TV & TL-PSMA (SUV >= 3.0).
//! - Krenning / Hope TA et al. (*J Nucl Med* 2018): SSTR/DOTA modified Krenning grading.

use crate::volume::Volume3D;

use super::guided_measurements::ClinicalFlag;

/// PET radiotracer family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PetTracer {
    #[default]
    Fdg,
    Psma,
    Dota,
}

impl PetTracer {
    pub const ALL: [Self; 3] = [Self::Fdg, Self::Psma, Self::Dota];

    pub fn code(self) -> &'static str {
        match self {
            Self::Fdg => "FDG",
            Self::Psma => "PSMA",
            Self::Dota => "DOTA",
        }
    }

    /// Standard volume and total-lesion-burden metric names for this tracer.
    pub fn metric_names(self) -> (&'static str, &'static str) {
        match self {
            Self::Fdg => ("MTV", "TLG"),
            Self::Psma => ("PSMA-TV", "TL-PSMA"),
            Self::Dota => ("SSTR-TV", "TL-SSTR"),
        }
    }

    /// Default fixed SUV threshold from published consensus guidelines.
    pub fn default_fixed_suv(self) -> f64 {
        match self {
            Self::Fdg => 4.0,
            Self::Psma => 3.0,
            Self::Dota => 5.0,
        }
    }
}

/// Thresholding rule used to segment metabolically active tumour voxels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PetThresholdMode {
    /// Fixed absolute SUV threshold (e.g. SUV >= 4.0 for FDG, 3.0 for PSMA, 5.0 for DOTA).
    #[default]
    FixedSuv,
    /// PERCIST liver-referenced cutoff: `1.5 × liver_mean + 2 × liver_sd` (or `1.5 × liver_mean` when SD = 0).
    LiverPercist,
    /// Relative percentage of volume/lesion SUVmax (e.g. 41% EANM).
    RelativeMaxPct,
}

/// Configuration for 3D PET tumour burden extraction.
#[derive(Debug, Clone, Copy)]
pub struct PetBurdenConfig {
    pub tracer: PetTracer,
    pub mode: PetThresholdMode,
    pub fixed_suv: f64,
    pub liver_suv_mean: f64,
    pub liver_suv_sd: f64,
    pub relative_pct: f64,
    /// Minimum connected lesion volume in mL (cm³) to exclude isolated noise voxels.
    pub min_lesion_ml: f64,
    /// Optional multiplier applied on top of standard SUVbw (e.g. LBM/BW for SUL, or Glc/100 for SUVglc).
    pub suv_multiplier: f64,
}

impl Default for PetBurdenConfig {
    fn default() -> Self {
        Self {
            tracer: PetTracer::Fdg,
            mode: PetThresholdMode::FixedSuv,
            fixed_suv: 4.0,
            liver_suv_mean: 2.2,
            liver_suv_sd: 0.35,
            relative_pct: 41.0,
            min_lesion_ml: 0.2,
            suv_multiplier: 1.0,
        }
    }
}

/// Individual 3D connected PET lesion summary.
#[derive(Debug, Clone)]
pub struct PetLesion {
    pub index: usize,
    pub volume_ml: f64,
    pub suv_max: f64,
    pub suv_mean: f64,
    pub tlg: f64,
    /// Peak voxel coordinates `(x, y, z)` in the 3D volume.
    pub max_ijk: [usize; 3],
}

/// Whole-volume or manual-lesion PET tumour burden result.
#[derive(Debug, Clone)]
pub struct PetBurdenResult {
    pub tracer: PetTracer,
    pub threshold_suv: f64,
    pub suv_calibrated: bool,
    pub lesion_count: usize,
    pub total_mtv_ml: f64,
    pub total_tlg: f64,
    pub suv_max: f64,
    /// Mean SUV inside a 1 cm³ sphere (radius 6.2035 mm) centered at the global SUVmax voxel.
    pub suv_peak: f64,
    pub suv_mean: f64,
    /// Top lesions sorted by descending TLG (capped at 50 for display).
    pub lesions: Vec<PetLesion>,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

/// Computes the effective SUV threshold for `cfg` given the volume's global `global_max_suv`.
pub fn effective_suv_threshold(cfg: &PetBurdenConfig, global_max_suv: f64) -> f64 {
    match cfg.mode {
        PetThresholdMode::FixedSuv => cfg.fixed_suv.max(0.1),
        PetThresholdMode::LiverPercist => {
            (1.5 * cfg.liver_suv_mean.max(0.0) + 2.0 * cfg.liver_suv_sd.max(0.0)).max(0.1)
        }
        PetThresholdMode::RelativeMaxPct => {
            (global_max_suv * (cfg.relative_pct.clamp(5.0, 95.0) / 100.0)).max(0.1)
        }
    }
}

/// Computes a 1 cm³ spherical SUVpeak centered at voxel `center_ijk` inside `volume`.
fn compute_suv_peak_1cm3(volume: &Volume3D, suv_scale: f64, center_ijk: [usize; 3]) -> f64 {
    const RADIUS_MM: f64 = 6.2035049; // (3 / (4 * pi))^(1/3) * 10 mm => 1.0 cm³ sphere
    let sx = volume.spacing[0].abs().max(0.1);
    let sy = volume.spacing[1].abs().max(0.1);
    let sz = volume.spacing[2].abs().max(0.1);
    let rx = (RADIUS_MM / sx).ceil() as isize;
    let ry = (RADIUS_MM / sy).ceil() as isize;
    let rz = (RADIUS_MM / sz).ceil() as isize;
    let (nx, ny, nz) = (volume.width as isize, volume.height as isize, volume.depth as isize);
    let [cx, cy, cz] = [center_ijk[0] as isize, center_ijk[1] as isize, center_ijk[2] as isize];
    let r2 = RADIUS_MM * RADIUS_MM;

    let mut sum = 0.0f64;
    let mut count = 0usize;
    for dz in -rz..=rz {
        let z = cz + dz;
        if z < 0 || z >= nz {
            continue;
        }
        let z_mm2 = (dz as f64 * sz).powi(2);
        for dy in -ry..=ry {
            let y = cy + dy;
            if y < 0 || y >= ny {
                continue;
            }
            let yz_mm2 = z_mm2 + (dy as f64 * sy).powi(2);
            if yz_mm2 > r2 {
                continue;
            }
            let row_off = (z as usize * volume.height + y as usize) * volume.width;
            for dx in -rx..=rx {
                let x = cx + dx;
                if x < 0 || x >= nx {
                    continue;
                }
                if yz_mm2 + (dx as f64 * sx).powi(2) <= r2 {
                    let v = (volume.voxel_at(row_off + x as usize) as f64) * suv_scale;
                    if v.is_finite() {
                        sum += v.max(0.0);
                        count += 1;
                    }
                }
            }
        }
    }
    if count > 0 { sum / count as f64 } else { 0.0 }
}

/// Segments active lesions directly on a 3D PET `Volume3D` using 6-connected components
/// and returns whole-body MTV, TLG, SUVmax, 1-cm³ SUVpeak, SUVmean, and lesion count.
pub fn compute_pet_burden_from_volume(
    volume: &Volume3D,
    cfg: &PetBurdenConfig,
) -> Option<PetBurdenResult> {
    let (nx, ny, nz) = (volume.width, volume.height, volume.depth);
    let total = nx.checked_mul(ny)?.checked_mul(nz)?;
    if total == 0 || volume.voxels.len() != total {
        return None;
    }
    let voxel_ml = (volume.spacing[0].abs() * volume.spacing[1].abs() * volume.spacing[2].abs()) / 1000.0;
    if voxel_ml <= 0.0 {
        return None;
    }

    let suv_calibrated = volume.suv_factor.is_some_and(|f| f > 0.0 && f.is_finite());
    let norm_mul = if cfg.suv_multiplier.is_finite() && cfg.suv_multiplier > 0.0 {
        cfg.suv_multiplier
    } else {
        1.0
    };
    let suv_scale = volume.suv_factor.filter(|&f| f > 0.0 && f.is_finite()).unwrap_or(1.0) * norm_mul;

    // Pass 1: find global max SUV (needed for RelativeMaxPct and fast early exit)
    let mut global_max = 0.0f64;
    for idx in 0..total {
        let v = (volume.voxel_at(idx) as f64) * suv_scale;
        if v.is_finite() && v > global_max {
            global_max = v;
        }
    }
    let thresh = effective_suv_threshold(cfg, global_max);
    let min_voxels = ((cfg.min_lesion_ml.max(0.0) / voxel_ml).ceil() as usize).max(1);

    // Pass 2: 3D 6-connected component flood fill on voxels >= thresh
    let mut visited = vec![false; total];
    let mut stack: Vec<usize> = Vec::new();
    let mut lesions: Vec<PetLesion> = Vec::new();
    let mut best_peak_val = 0.0f64;
    let mut best_peak_ijk = [0usize; 3];
    let mut best_peak_centroid = [0usize; 3];
    let slice_stride = nx * ny;

    for idx in 0..total {
        if visited[idx] {
            continue;
        }
        let v0 = (volume.voxel_at(idx) as f64) * suv_scale;
        if !v0.is_finite() || v0 < thresh {
            continue;
        }
        visited[idx] = true;
        stack.clear();
        stack.push(idx);

        let mut count = 0usize;
        let mut sum = 0.0f64;
        let mut sum_x = 0usize;
        let mut sum_y = 0usize;
        let mut sum_z = 0usize;
        let mut max_v = 0.0f64;
        let mut max_idx = idx;

        while let Some(cur) = stack.pop() {
            let val = (volume.voxel_at(cur) as f64) * suv_scale;
            let z = cur / slice_stride;
            let rem = cur % slice_stride;
            let y = rem / nx;
            let x = rem % nx;

            count += 1;
            sum += val;
            sum_x += x;
            sum_y += y;
            sum_z += z;
            if val > max_v {
                max_v = val;
                max_idx = cur;
            }

            let neighbors = [
                (x > 0).then(|| cur - 1),
                (x + 1 < nx).then(|| cur + 1),
                (y > 0).then(|| cur - nx),
                (y + 1 < ny).then(|| cur + nx),
                (z > 0).then(|| cur - slice_stride),
                (z + 1 < nz).then(|| cur + slice_stride),
            ];
            for nb in neighbors.into_iter().flatten() {
                if !visited[nb] {
                    let nv = (volume.voxel_at(nb) as f64) * suv_scale;
                    if nv.is_finite() && nv >= thresh {
                        visited[nb] = true;
                        stack.push(nb);
                    }
                }
            }
        }

        if count >= min_voxels {
            let vol_ml = count as f64 * voxel_ml;
            let mean_v = sum / count as f64;
            let mz = max_idx / slice_stride;
            let mrem = max_idx % slice_stride;
            let max_ijk = [mrem % nx, mrem / nx, mz];
            if max_v > best_peak_val {
                best_peak_val = max_v;
                best_peak_ijk = max_ijk;
                best_peak_centroid = [sum_x / count, sum_y / count, sum_z / count];
            }
            lesions.push(PetLesion {
                index: 0,
                volume_ml: vol_ml,
                suv_max: max_v,
                suv_mean: mean_v,
                tlg: mean_v * vol_ml,
                max_ijk,
            });
        }
    }

    lesions.sort_by(|a, b| b.tlg.total_cmp(&a.tlg));
    for (i, l) in lesions.iter_mut().enumerate() {
        l.index = i + 1;
    }

    let lesion_count = lesions.len();
    let total_mtv_ml: f64 = lesions.iter().map(|l| l.volume_ml).sum();
    let total_tlg: f64 = lesions.iter().map(|l| l.tlg).sum();
    let suv_mean = if total_mtv_ml > 0.0 { total_tlg / total_mtv_ml } else { 0.0 };

    let (suv_max, suv_peak) = if lesion_count > 0 {
        let peak_at_max = compute_suv_peak_1cm3(volume, suv_scale, best_peak_ijk);
        let peak_at_center = compute_suv_peak_1cm3(volume, suv_scale, best_peak_centroid);
        (best_peak_val, peak_at_max.max(peak_at_center))
    } else {
        (0.0, 0.0)
    };

    lesions.truncate(50);

    let (vol_lbl, tlg_lbl) = cfg.tracer.metric_names();
    let (flag, interpretation_en, interpretation_es) = if lesion_count == 0 {
        (
            ClinicalFlag::Normal,
            format!("No hypermetabolic lesions above {:.2} SUV (min {:.2} mL).", thresh, cfg.min_lesion_ml),
            format!("Sin lesiones hipermetabólicas por encima de {:.2} SUV (mín. {:.2} mL).", thresh, cfg.min_lesion_ml),
        )
    } else if total_mtv_ml >= 50.0 || lesion_count >= 5 {
        (
            ClinicalFlag::Abnormal,
            format!(
                "High {} tumour burden: {} lesions, {} {:.1} mL, {} {:.1}, SUVmax {:.2}.",
                cfg.tracer.code(), lesion_count, vol_lbl, total_mtv_ml, tlg_lbl, total_tlg, suv_max
            ),
            format!(
                "Carga tumoral {} elevada: {} lesiones, {} {:.1} mL, {} {:.1}, SUVmáx {:.2}.",
                cfg.tracer.code(), lesion_count, vol_lbl, total_mtv_ml, tlg_lbl, total_tlg, suv_max
            ),
        )
    } else {
        (
            ClinicalFlag::Borderline,
            format!(
                "Active {} uptake: {} lesion(s), {} {:.1} mL, {} {:.1}, SUVmax {:.2}.",
                cfg.tracer.code(), lesion_count, vol_lbl, total_mtv_ml, tlg_lbl, total_tlg, suv_max
            ),
            format!(
                "Captación {} activa: {} lesión(es), {} {:.1} mL, {} {:.1}, SUVmáx {:.2}.",
                cfg.tracer.code(), lesion_count, vol_lbl, total_mtv_ml, tlg_lbl, total_tlg, suv_max
            ),
        )
    };

    Some(PetBurdenResult {
        tracer: cfg.tracer,
        threshold_suv: thresh,
        suv_calibrated,
        lesion_count,
        total_mtv_ml,
        total_tlg,
        suv_max,
        suv_peak,
        suv_mean,
        lesions,
        flag,
        interpretation_en,
        interpretation_es,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::Window;

    fn synthetic_pet_volume(nx: usize, ny: usize, nz: usize, spacing_mm: f64, suv_factor: f64) -> Volume3D {
        Volume3D {
            gpu_id: 1,
            width: nx,
            height: ny,
            depth: nz,
            voxels: vec![0i16; nx * ny * nz],
            voxel_scale: 1.0,
            voxel_offset: 0.0,
            origin_lps: [0.0, 0.0, 0.0],
            row_dir: [1.0, 0.0, 0.0],
            col_dir: [0.0, 1.0, 0.0],
            slice_dir: [0.0, 0.0, 1.0],
            spacing: [spacing_mm, spacing_mm, spacing_mm],
            center_lps: [0.0, 0.0, 0.0],
            foreground_centroid_lps: [0.0, 0.0, 0.0],
            native_orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            stored_window: None,
            full_window: Window { level: 10.0, width: 20.0 },
            bits_window: None,
            inverts: false,
            slope: 1.0,
            frame_of_reference_uid: None,
            value_unit: "SUV",
            suv_factor: Some(suv_factor),
            foreground_threshold: 1.0,
            foreground_points: Vec::new(),
            foreground_cell_mm: 4.0,
            geometry_verified: true,
            uncalibrated: false,
        }
    }

    #[test]
    fn segments_two_pet_lesions_and_computes_exact_mtv_tlg_and_peak() {
        // 2 mm isotropic voxels -> 0.008 mL per voxel; 10x10x10 = 8 mL
        let mut vol = synthetic_pet_volume(24, 24, 24, 2.0, 0.5);
        // Lesion 1: 4x4x4 cube = 64 voxels = 0.512 mL, raw 16 => SUV 8.0
        for z in 2..6 {
            for y in 2..6 {
                for x in 2..6 {
                    vol.voxels[(z * 24 + y) * 24 + x] = 16;
                }
            }
        }
        // Lesion 2: 5x5x5 cube = 125 voxels = 1.000 mL, raw 24 => SUV 12.0
        for z in 14..19 {
            for y in 14..19 {
                for x in 14..19 {
                    vol.voxels[(z * 24 + y) * 24 + x] = 24;
                }
            }
        }
        // Isolated single noise voxel at (10, 10, 10) with SUV 10.0 (< min_lesion_ml = 0.1 mL)
        vol.voxels[(10 * 24 + 10) * 24 + 10] = 20;

        let cfg = PetBurdenConfig {
            tracer: PetTracer::Fdg,
            mode: PetThresholdMode::FixedSuv,
            fixed_suv: 4.0,
            min_lesion_ml: 0.1,
            ..Default::default()
        };
        let res = compute_pet_burden_from_volume(&vol, &cfg).unwrap();
        assert!(res.suv_calibrated);
        assert_eq!(res.lesion_count, 2);
        assert!((res.total_mtv_ml - 1.512).abs() < 1e-4);
        let expected_tlg = 0.512 * 8.0 + 1.0 * 12.0;
        assert!((res.total_tlg - expected_tlg).abs() < 1e-3);
        assert!((res.suv_max - 12.0).abs() < 1e-6);
        assert!(res.suv_peak > 4.0 && res.suv_peak <= 12.0);
        // Sorted by TLG descending -> Lesion 2 first
        assert!((res.lesions[0].suv_max - 12.0).abs() < 1e-6);
    }

    #[test]
    fn percist_liver_threshold_formula_matches_wahl_2009() {
        let cfg = PetBurdenConfig {
            tracer: PetTracer::Fdg,
            mode: PetThresholdMode::LiverPercist,
            liver_suv_mean: 2.0,
            liver_suv_sd: 0.4,
            ..Default::default()
        };
        assert!((effective_suv_threshold(&cfg, 20.0) - 3.8).abs() < 1e-6);
    }
}

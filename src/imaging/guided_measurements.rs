// SPDX-License-Identifier: LGPL-3.0-or-later
//! Guided clinical measurement calculators implemented from published radiology literature.
//!
//! Includes nine structured quantitative tools with reference ranges and citations:
//! 1. MRPI & MRPI 2.0 (Quattrone et al., Radiology 2008; Neurology 2018)
//! 2. Evans Index & Callosal Angle (Evans 1942; Ishii et al., AJNR 2008)
//! 3. L3 Body Composition — SMA, SMI, SMD, VAT, SAT, IMAT (Prado et al., Lancet Oncol 2008; Martin et al., JCO 2013)
//! 4. MR Liver Fat (PDFF) & Iron (R2* / LIC) (Reeder et al., JMRI 2011; Wood et al., Blood 2005)
//! 5. CT Emphysema Whole-Lung & Per-Lobe LAA-950% / Perc15 (Gevenois et al., Radiology 1996; COPDGene)
//! 6. Genant Vertebral Fracture Grading (Genant et al., JBMR 1993)
//! 7. Aortic Diameters Perpendicular to Centre Line (ACC/AHA 2022 Guidelines)
//! 8. Cervical Lymph-Node Levels I–VII & Size Classifier (Som et al., AJR 2000; RECIST 1.1)
//! 9. Nasopharynx Cephalometry — Adenoid-Nasopharyngeal (A/N) Ratio (Fujioka et al., AJR 1979)
//!
//! Note: All outputs are for teaching, research, and second-opinion reference; not certified for primary diagnosis.

#![allow(dead_code)]

use crate::volume::Volume3D;

/// Severity / clinical flag used for subtle colour coding from `ui::theme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClinicalFlag {
    Normal,
    Borderline,
    Abnormal,
}

/// Patient biological sex for sex-stratified published reference thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PatientSex {
    #[default]
    Male,
    Female,
}

// ---------------------------------------------------------------------------
// 1. MRPI and MRPI 2.0 (Quattrone et al., Radiology 2008; Neurology 2018)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MrpiInput {
    /// Mid-sagittal pons area (mm²).
    pub pons_area_mm2: f64,
    /// Mid-sagittal midbrain area (mm²).
    pub midbrain_area_mm2: f64,
    /// Mean bilateral middle cerebellar peduncle width (mm).
    pub mcp_width_mm: f64,
    /// Mean bilateral superior cerebellar peduncle width (mm).
    pub scp_width_mm: f64,
    /// Optional axial 3rd ventricle maximum width (mm) for MRPI 2.0.
    pub third_ventricle_mm: Option<f64>,
    /// Optional axial maximum frontal horns width (mm) for MRPI 2.0.
    pub frontal_horns_mm: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MrpiResult {
    pub pons_midbrain_ratio: f64,
    pub mcp_scp_ratio: f64,
    pub mrpi: f64,
    pub mrpi_2: Option<f64>,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn compute_mrpi(inp: &MrpiInput) -> Option<MrpiResult> {
    if inp.pons_area_mm2 <= 0.0
        || inp.midbrain_area_mm2 <= 0.0
        || inp.mcp_width_mm <= 0.0
        || inp.scp_width_mm <= 0.0
    {
        return None;
    }
    let pm = inp.pons_area_mm2 / inp.midbrain_area_mm2;
    let ms = inp.mcp_width_mm / inp.scp_width_mm;
    let mrpi = pm * ms;
    let mrpi_2 = match (inp.third_ventricle_mm, inp.frontal_horns_mm) {
        (Some(v3), Some(fh)) if v3 > 0.0 && fh > 0.0 => Some(mrpi * (v3 / fh)),
        _ => None,
    };

    let (flag, en, es) = if mrpi >= 13.55 || mrpi_2.is_some_and(|v| v >= 2.50) {
        (
            ClinicalFlag::Abnormal,
            "Elevated (above PSP threshold: MRPI ≥ 13.55 or MRPI 2.0 ≥ 2.50)",
            "Elevado (por encima del umbral de PSP: MRPI ≥ 13.55 o MRPI 2.0 ≥ 2.50)",
        )
    } else if mrpi >= 12.0 || mrpi_2.is_some_and(|v| v >= 2.18) {
        (
            ClinicalFlag::Borderline,
            "Borderline (MRPI 12.0–13.55 or MRPI 2.0 2.18–2.50; correlate clinically)",
            "Limítrofe (MRPI 12.0–13.55 o MRPI 2.0 2.18–2.50; correlacionar clínicamente)",
        )
    } else {
        (
            ClinicalFlag::Normal,
            "Within normal / non-PSP range (MRPI < 12.0, MRPI 2.0 < 2.18)",
            "Dentro del rango normal / no-PSP (MRPI < 12.0, MRPI 2.0 < 2.18)",
        )
    };

    Some(MrpiResult {
        pons_midbrain_ratio: pm,
        mcp_scp_ratio: ms,
        mrpi,
        mrpi_2,
        flag,
        interpretation_en: en.into(),
        interpretation_es: es.into(),
    })
}

// ---------------------------------------------------------------------------
// 2. Evans Index & Callosal Angle (Evans 1942; Ishii et al., AJNR 2008)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvansInput {
    /// Maximum width of frontal horns of lateral ventricles (mm).
    pub frontal_horns_mm: f64,
    /// Maximum internal diameter of inner table of skull on the same axial slice (mm).
    pub inner_skull_mm: f64,
    /// Optional coronal callosal angle at the posterior commissure (degrees).
    pub callosal_angle_deg: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvansResult {
    pub evans_index: f64,
    pub callosal_angle_deg: Option<f64>,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn compute_evans_callosal(inp: &EvansInput) -> Option<EvansResult> {
    if inp.frontal_horns_mm <= 0.0 || inp.inner_skull_mm <= 0.0 {
        return None;
    }
    let ei = inp.frontal_horns_mm / inp.inner_skull_mm;
    let ca = inp.callosal_angle_deg.filter(|v| *v > 0.0 && *v <= 180.0);

    let (flag, en, es) = match (ei >= 0.30, ca) {
        (true, Some(angle)) if angle < 90.0 => (
            ClinicalFlag::Abnormal,
            "Ventriculomegaly (Evans ≥ 0.30) with acute callosal angle (< 90°) — supportive of iNPH",
            "Ventriculomegalia (Evans ≥ 0.30) con ángulo calloso agudo (< 90°) — compatible con HPNi",
        ),
        (true, Some(_)) => (
            ClinicalFlag::Borderline,
            "Ventriculomegaly (Evans ≥ 0.30) with non-acute callosal angle (≥ 90°) — consider ex-vacuo atrophy",
            "Ventriculomegalia (Evans ≥ 0.30) con ángulo calloso ≥ 90° — considerar atrofia ex-vacuo",
        ),
        (true, None) => (
            ClinicalFlag::Abnormal,
            "Ventriculomegaly (Evans index ≥ 0.30; measure coronal callosal angle to assess for iNPH)",
            "Ventriculomegalia (índice de Evans ≥ 0.30; mida el ángulo calloso coronal para evaluar HPNi)",
        ),
        (false, Some(angle)) if angle < 90.0 => (
            ClinicalFlag::Borderline,
            "Normal Evans index (< 0.30), though callosal angle is acute (< 90°)",
            "Índice de Evans normal (< 0.30), aunque el ángulo calloso es agudo (< 90°)",
        ),
        (false, _) => (
            ClinicalFlag::Normal,
            "Normal ventricular size (Evans index < 0.30; normal callosal angle 100°–120°)",
            "Tamaño ventricular normal (índice de Evans < 0.30; ángulo calloso normal 100°–120°)",
        ),
    };

    Some(EvansResult {
        evans_index: ei,
        callosal_angle_deg: ca,
        flag,
        interpretation_en: en.into(),
        interpretation_es: es.into(),
    })
}

// ---------------------------------------------------------------------------
// 3. L3 Body Composition (Prado et al., Lancet Oncol 2008; Martin et al. 2013)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct L3BodyCompInput {
    pub sma_cm2: f64,
    pub smd_hu: Option<f64>,
    pub vat_cm2: f64,
    pub sat_cm2: f64,
    pub imat_cm2: f64,
    pub height_cm: f64,
    pub weight_kg: Option<f64>,
    pub sex: PatientSex,
}

#[derive(Debug, Clone, PartialEq)]
pub struct L3BodyCompResult {
    pub smi_cm2_m2: f64,
    pub bmi: Option<f64>,
    pub smi_threshold: f64,
    pub sarcopenia: bool,
    pub myosteatosis: Option<bool>,
    pub visceral_obesity: bool,
    pub vat_sat_ratio: Option<f64>,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn compute_l3_body_composition(inp: &L3BodyCompInput) -> Option<L3BodyCompResult> {
    if inp.height_cm <= 50.0 || inp.sma_cm2 < 0.0 {
        return None;
    }
    let h_m = inp.height_cm / 100.0;
    let smi = inp.sma_cm2 / (h_m * h_m);
    let bmi = inp.weight_kg.filter(|w| *w > 0.0).map(|w| w / (h_m * h_m));

    // Martin et al. (JCO 2013) BMI-stratified male threshold, or Prado et al. (2008) when BMI unknown.
    let smi_threshold = match inp.sex {
        PatientSex::Female => 38.5,
        PatientSex::Male => match bmi {
            Some(b) if b < 25.0 => 43.0,
            Some(_) => 53.0,
            None => 52.4,
        },
    };
    let sarcopenia = inp.sma_cm2 > 0.0 && smi < smi_threshold;
    let myosteatosis = inp.smd_hu.map(|hu| {
        let cutoff = if bmi.is_some_and(|b| b >= 25.0) { 33.0 } else { 41.0 };
        hu < cutoff
    });
    let visceral_obesity = inp.vat_cm2 >= 100.0;
    let vat_sat_ratio = (inp.sat_cm2 > 0.0).then_some(inp.vat_cm2 / inp.sat_cm2);

    let (flag, en, es) = if sarcopenia && visceral_obesity {
        (
            ClinicalFlag::Abnormal,
            "Sarcopenic obesity (low SMI and visceral adipose area ≥ 100 cm²)",
            "Obesidad sarcopénica (SMI bajo y área de grasa visceral ≥ 100 cm²)",
        )
    } else if sarcopenia {
        (
            ClinicalFlag::Abnormal,
            "Low skeletal muscle index (below sarcopenia reference cutoff)",
            "Índice de músculo esquelético bajo (por debajo del umbral de sarcopenia)",
        )
    } else if myosteatosis == Some(true) || visceral_obesity {
        (
            ClinicalFlag::Borderline,
            "Normal SMI with elevated visceral fat or reduced muscle attenuation (myosteatosis)",
            "SMI normal con grasa visceral elevada o atenuación muscular reducida (mioesteatosis)",
        )
    } else {
        (
            ClinicalFlag::Normal,
            "Normal L3 skeletal muscle index and adipose distribution",
            "Índice de músculo esquelético y distribución adiposa en L3 dentro de rango normal",
        )
    };

    Some(L3BodyCompResult {
        smi_cm2_m2: smi,
        bmi,
        smi_threshold,
        sarcopenia,
        myosteatosis,
        visceral_obesity,
        vat_sat_ratio,
        flag,
        interpretation_en: en.into(),
        interpretation_es: es.into(),
    })
}

/// Estimates whole-slice L3 CT tissue areas (`SMA`, `SMD`, total adipose `[-190..-30]`,
/// approximate `VAT` vs `SAT` split by radial body-shell distance) from calibrated HU pixels.
pub fn estimate_l3_areas_from_hu_slice(
    hu_pixels: &[f32],
    width: usize,
    height: usize,
    px_row_mm: f64,
    px_col_mm: f64,
) -> Option<(f64, f64, f64, f64)> {
    if width == 0 || height == 0 || hu_pixels.len() != width * height || px_row_mm <= 0.0 || px_col_mm <= 0.0 {
        return None;
    }
    let px_area_cm2 = (px_row_mm * px_col_mm) / 100.0;
    // Identify body foreground (> -300 HU) and compute centroid + approximate inner torso shell.
    let mut body_count = 0usize;
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    for y in 0..height {
        for x in 0..width {
            if hu_pixels[y * width + x] > -300.0 {
                body_count += 1;
                sum_x += x as f64;
                sum_y += y as f64;
            }
        }
    }
    if body_count < 64 {
        return None;
    }
    let cx = sum_x / body_count as f64;
    let cy = sum_y / body_count as f64;
    let mut sum_r2 = 0.0f64;
    for y in 0..height {
        for x in 0..width {
            if hu_pixels[y * width + x] > -300.0 {
                let dx = (x as f64 - cx) * px_col_mm;
                let dy = (y as f64 - cy) * px_row_mm;
                sum_r2 += dx * dx + dy * dy;
            }
        }
    }
    // Inner 62% of RMS torso radius approximates visceral compartment vs subcutaneous rim.
    let rms_r = (sum_r2 / body_count as f64).sqrt();
    let visceral_r2 = (rms_r * 0.78).powi(2);

    let mut muscle_n = 0usize;
    let mut muscle_hu_sum = 0.0f64;
    let mut vat_n = 0usize;
    let mut sat_n = 0usize;
    for y in 0..height {
        for x in 0..width {
            let v = hu_pixels[y * width + x] as f64;
            if (-29.0..=150.0).contains(&v) {
                muscle_n += 1;
                muscle_hu_sum += v;
            } else if (-190.0..=-30.0).contains(&v) {
                let dx = (x as f64 - cx) * px_col_mm;
                let dy = (y as f64 - cy) * px_row_mm;
                if dx * dx + dy * dy <= visceral_r2 && (-150.0..=-50.0).contains(&v) {
                    vat_n += 1;
                } else {
                    sat_n += 1;
                }
            }
        }
    }
    let sma = muscle_n as f64 * px_area_cm2;
    let smd = if muscle_n > 0 { muscle_hu_sum / muscle_n as f64 } else { 0.0 };
    let vat = vat_n as f64 * px_area_cm2;
    let sat = sat_n as f64 * px_area_cm2;
    Some((sma, smd, vat, sat))
}

// ---------------------------------------------------------------------------
// 4. MR Liver Fat (PDFF) & Iron (R2* / LIC) (Reeder 2011; Wood et al. 2005)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldStrength {
    #[default]
    Tesla1_5,
    Tesla3_0,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiverMrInput {
    /// Direct PDFF (%) if read from a quantitative PDFF map.
    pub direct_pdff_pct: Option<f64>,
    /// Dual-echo In-Phase and Opposed-Phase liver signal intensities.
    pub signal_in_phase: Option<f64>,
    pub signal_opposed_phase: Option<f64>,
    /// Optional direct R2* (s⁻¹) from a quantitative R2* map.
    pub direct_r2_star_s: Option<f64>,
    /// Multi-echo `(TE_ms, signal)` pairs for monoexponential T2*/R2* fit.
    pub multi_echo_pairs: Vec<(f64, f64)>,
    pub field_strength: FieldStrength,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiverMrResult {
    pub pdff_pct: Option<f64>,
    pub steatosis_grade_en: Option<String>,
    pub steatosis_grade_es: Option<String>,
    pub t2_star_ms: Option<f64>,
    pub r2_star_s: Option<f64>,
    pub lic_mg_fe_g: Option<f64>,
    pub iron_grade_en: Option<String>,
    pub iron_grade_es: Option<String>,
    pub flag: ClinicalFlag,
}

/// Fits monoexponential `S(TE) = S0 * exp(-TE / T2*)` via signal-weighted log-linear least squares.
/// Returns `(t2_star_ms, r2_star_s)`.
pub fn fit_t2_star_monoexponential(pairs: &[(f64, f64)]) -> Option<(f64, f64)> {
    let valid: Vec<(f64, f64)> = pairs
        .iter()
        .copied()
        .filter(|(te, s)| te.is_finite() && s.is_finite() && *te > 0.0 && *s > 0.0)
        .collect();
    if valid.len() < 2 {
        return None;
    }
    // Weight by S^2 (standard weighted log-linear fit approximating nonlinear least squares).
    let mut sw = 0.0;
    let mut sx = 0.0;
    let mut sy = 0.0;
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    for (te, sig) in &valid {
        let w = sig * sig;
        let x = *te;
        let y = sig.ln();
        sw += w;
        sx += w * x;
        sy += w * y;
        sxx += w * x * x;
        sxy += w * x * y;
    }
    let denom = sw * sxx - sx * sx;
    if denom.abs() < 1e-12 {
        return None;
    }
    let slope = (sw * sxy - sx * sy) / denom;
    if slope >= 0.0 {
        return None;
    }
    let t2_star_ms = -1.0 / slope;
    let r2_star_s = 1000.0 / t2_star_ms;
    Some((t2_star_ms, r2_star_s))
}

pub fn compute_liver_pdff_iron(inp: &LiverMrInput) -> Option<LiverMrResult> {
    let pdff_pct = inp.direct_pdff_pct.or_else(|| {
        let (ip, op) = (inp.signal_in_phase?, inp.signal_opposed_phase?);
        if ip > 0.0 && op >= 0.0 {
            Some(((ip - op) / (2.0 * ip) * 100.0).clamp(0.0, 100.0))
        } else {
            None
        }
    });

    let (t2_star_ms, r2_star_s) = if let Some(r2) = inp.direct_r2_star_s.filter(|v| *v > 0.0) {
        (Some(1000.0 / r2), Some(r2))
    } else if let Some((t2, r2)) = fit_t2_star_monoexponential(&inp.multi_echo_pairs) {
        (Some(t2), Some(r2))
    } else {
        (None, None)
    };

    if pdff_pct.is_none() && r2_star_s.is_none() {
        return None;
    }

    let (stea_flag, stea_en, stea_es) = match pdff_pct {
        Some(f) if f >= 25.0 => (ClinicalFlag::Abnormal, Some("Severe steatosis (S3, ≥ 25%)".into()), Some("Esteatosis severa (S3, ≥ 25%)".into())),
        Some(f) if f >= 15.0 => (ClinicalFlag::Abnormal, Some("Moderate steatosis (S2, 15–25%)".into()), Some("Esteatosis moderada (S2, 15–25%)".into())),
        Some(f) if f >= 5.0 => (ClinicalFlag::Borderline, Some("Mild steatosis (S1, 5–15%)".into()), Some("Esteatosis leve (S1, 5–15%)".into())),
        Some(_) => (ClinicalFlag::Normal, Some("Normal liver fat (S0, < 5%)".into()), Some("Grasa hepática normal (S0, < 5%)".into())),
        None => (ClinicalFlag::Normal, None, None),
    };

    // Wood et al. (Blood 2005) 1.5T calibration, scaled 0.5x at 3.0T (Storey / Garbowski).
    let lic = r2_star_s.map(|r2| match inp.field_strength {
        FieldStrength::Tesla1_5 => 0.0254 * r2 + 0.202,
        FieldStrength::Tesla3_0 => 0.0127 * r2 + 0.202,
    });
    let (iron_flag, iron_en, iron_es) = match lic {
        Some(v) if v >= 15.0 => (ClinicalFlag::Abnormal, Some("Severe iron overload (LIC ≥ 15 mg Fe/g)".into()), Some("Sobrecarga férrica severa (LIC ≥ 15 mg Fe/g)".into())),
        Some(v) if v >= 7.0 => (ClinicalFlag::Abnormal, Some("Moderate-to-severe iron overload (7–15 mg Fe/g)".into()), Some("Sobrecarga férrica moderada-severa (7–15 mg Fe/g)".into())),
        Some(v) if v >= 3.2 => (ClinicalFlag::Abnormal, Some("Mild-to-moderate iron overload (3.2–7 mg Fe/g)".into()), Some("Sobrecarga férrica leve-moderada (3.2–7 mg Fe/g)".into())),
        Some(v) if v >= 1.8 => (ClinicalFlag::Borderline, Some("Borderline / mild iron elevation (1.8–3.2 mg Fe/g)".into()), Some("Elevación férrica limítrofe / leve (1.8–3.2 mg Fe/g)".into())),
        Some(_) => (ClinicalFlag::Normal, Some("Normal liver iron (< 1.8 mg Fe/g)".into()), Some("Hierro hepático normal (< 1.8 mg Fe/g)".into())),
        None => (ClinicalFlag::Normal, None, None),
    };

    let flag = match (stea_flag, iron_flag) {
        (ClinicalFlag::Abnormal, _) | (_, ClinicalFlag::Abnormal) => ClinicalFlag::Abnormal,
        (ClinicalFlag::Borderline, _) | (_, ClinicalFlag::Borderline) => ClinicalFlag::Borderline,
        _ => ClinicalFlag::Normal,
    };

    Some(LiverMrResult {
        pdff_pct,
        steatosis_grade_en: stea_en,
        steatosis_grade_es: stea_es,
        t2_star_ms,
        r2_star_s,
        lic_mg_fe_g: lic,
        iron_grade_en: iron_en,
        iron_grade_es: iron_es,
        flag,
    })
}

// ---------------------------------------------------------------------------
// 5. CT Emphysema Whole-Lung & Per-Lobe (Gevenois et al., Radiology 1996)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct EmphysemaRegionStats {
    pub name: String,
    pub volume_ml: f64,
    /// Percentage of lung voxels below -950 HU (LAA-950%).
    pub laa_950_pct: f64,
    /// Percentage of lung voxels below -910 HU (LAA-910%).
    pub laa_910_pct: f64,
    /// 15th percentile HU (Perc15).
    pub perc15_hu: f64,
    /// Mean lung density (HU).
    pub mean_hu: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EmphysemaResult {
    pub whole_lung: EmphysemaRegionStats,
    pub regions: Vec<EmphysemaRegionStats>,
    pub used_anatomy_lobes: bool,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

fn summarize_lung_voxels(name: &str, hu_values: &[f32], voxel_ml: f64) -> Option<EmphysemaRegionStats> {
    if hu_values.is_empty() {
        return None;
    }
    let n = hu_values.len();
    let mut c950 = 0usize;
    let mut c910 = 0usize;
    let mut sum = 0.0f64;
    let mut hist = [0u32; 1025]; // -1024..=0 HU
    for &v in hu_values {
        if v < -950.0 {
            c950 += 1;
        }
        if v < -910.0 {
            c910 += 1;
        }
        sum += v as f64;
        let bin = ((v.round() as i32) + 1024).clamp(0, 1024) as usize;
        hist[bin] += 1;
    }
    let target = ((n as f64) * 0.15).ceil().max(1.0) as u32;
    let mut acc = 0u32;
    let mut perc15 = -1024.0;
    for (bin, &count) in hist.iter().enumerate() {
        acc += count;
        if acc >= target {
            perc15 = bin as f64 - 1024.0;
            break;
        }
    }
    Some(EmphysemaRegionStats {
        name: name.to_string(),
        volume_ml: n as f64 * voxel_ml,
        laa_950_pct: (c950 as f64 / n as f64) * 100.0,
        laa_910_pct: (c910 as f64 / n as f64) * 100.0,
        perc15_hu: perc15,
        mean_hu: sum / n as f64,
    })
}

/// Computes whole-lung and per-lobe (or right/left upper-mid-lower zone) CT emphysema metrics
/// (`LAA-950%`, `LAA-910%`, `Perc15`, `MLD`, volume in mL) on `volume`.
///
/// When `lobe_labels` (from TotalSegmentator or an imported DICOM SEG / NIfTI mask) is provided,
/// exact anatomical lobes are quantified; otherwise lung parenchyma (`-1024..=-250 HU`, excluding
/// outside background air via border flood fill) is split into 6 right/left craniocaudal zones.
pub type LobeLabels<'a> = (&'a [u16], &'a [(u16, String)]);

pub fn compute_emphysema_from_volume(
    volume: &Volume3D,
    lobe_labels: Option<LobeLabels<'_>>,
) -> Option<EmphysemaResult> {
    let (nx, ny, nz) = (volume.width, volume.height, volume.depth);
    let total = nx * ny * nz;
    if total == 0 || volume.voxels.len() != total {
        return None;
    }
    let voxel_ml = (volume.spacing[0] * volume.spacing[1] * volume.spacing[2]) / 1000.0;
    if voxel_ml <= 0.0 {
        return None;
    }

    let mut whole = Vec::new();
    let mut regions = Vec::new();
    let mut used_anatomy = false;

    if let Some((labels, names)) = lobe_labels
        && labels.len() == total
    {
        let lung_ids: Vec<(u16, &str)> = names
            .iter()
            .filter(|(_, nm)| {
                let low = nm.to_ascii_lowercase();
                low.contains("lung") || low.contains("lobe")
            })
            .map(|(id, nm)| (*id, nm.as_str()))
            .collect();
        if !lung_ids.is_empty() {
            used_anatomy = true;
            for (lid, lname) in &lung_ids {
                let mut vals = Vec::new();
                for (i, &lbl) in labels.iter().enumerate() {
                    if lbl == *lid {
                        let hu = volume.voxel_at(i);
                        if (-1024.0..=-250.0).contains(&hu) {
                            vals.push(hu);
                            whole.push(hu);
                        }
                    }
                }
                if let Some(st) = summarize_lung_voxels(lname, &vals, voxel_ml) {
                    regions.push(st);
                }
            }
        }
    }

    if !used_anatomy {
        // Automatic interior air/parenchyma segmentation per slice: flood-fill outside air from slice borders.
        let mut outside = vec![false; total];
        let mut queue = Vec::new();
        for z in 0..nz {
            let z_off = z * nx * ny;
            queue.clear();
            for x in 0..nx {
                for y in [0, ny - 1] {
                    let idx = z_off + y * nx + x;
                    if volume.voxel_at(idx) < -250.0 && !outside[idx] {
                        outside[idx] = true;
                        queue.push((x, y));
                    }
                }
            }
            for y in 0..ny {
                for x in [0, nx - 1] {
                    let idx = z_off + y * nx + x;
                    if volume.voxel_at(idx) < -250.0 && !outside[idx] {
                        outside[idx] = true;
                        queue.push((x, y));
                    }
                }
            }
            let mut head = 0;
            while head < queue.len() {
                let (cx, cy) = queue[head];
                head += 1;
                let nbrs = [
                    cx.checked_sub(1).map(|x| (x, cy)),
                    (cx + 1 < nx).then_some((cx + 1, cy)),
                    cy.checked_sub(1).map(|y| (cx, y)),
                    (cy + 1 < ny).then_some((cx, cy + 1)),
                ];
                for n in nbrs.into_iter().flatten() {
                    let idx = z_off + n.1 * nx + n.0;
                    if !outside[idx] && volume.voxel_at(idx) < -250.0 {
                        outside[idx] = true;
                        queue.push(n);
                    }
                }
            }
        }

        // Split interior lung voxels into Right/Left x Upper/Middle/Lower craniocaudal thirds.
        let mut z_min = nz;
        let mut z_max = 0usize;
        let mut x_sum = 0.0f64;
        let mut x_cnt = 0usize;
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let idx = (z * ny + y) * nx + x;
                    let hu = volume.voxel_at(idx);
                    if !outside[idx] && (-1024.0..=-250.0).contains(&hu) {
                        z_min = z_min.min(z);
                        z_max = z_max.max(z);
                        x_sum += x as f64;
                        x_cnt += 1;
                    }
                }
            }
        }
        if x_cnt == 0 {
            return None;
        }
        let mid_x = x_sum / x_cnt as f64;
        let z_span = (z_max - z_min + 1).max(1);
        let mut buckets: [Vec<f32>; 6] = Default::default();
        for z in z_min..=z_max {
            let third = (((z - z_min) * 3) / z_span).min(2);
            for y in 0..ny {
                for x in 0..nx {
                    let idx = (z * ny + y) * nx + x;
                    let hu = volume.voxel_at(idx);
                    if !outside[idx] && (-1024.0..=-250.0).contains(&hu) {
                        whole.push(hu);
                        let side = if (x as f64) < mid_x { 0 } else { 1 }; // radiological right = smaller x
                        buckets[side * 3 + third].push(hu);
                    }
                }
            }
        }
        let zone_names = [
            "Right Upper Zone",
            "Right Middle Zone",
            "Right Lower Zone",
            "Left Upper Zone",
            "Left Middle Zone",
            "Left Lower Zone",
        ];
        for (name, vals) in zone_names.iter().zip(buckets.iter()) {
            if let Some(st) = summarize_lung_voxels(name, vals, voxel_ml) {
                regions.push(st);
            }
        }
    }

    let whole_lung = summarize_lung_voxels("Whole Lung", &whole, voxel_ml)?;
    let (flag, en, es) = if whole_lung.laa_950_pct >= 25.0 {
        (
            ClinicalFlag::Abnormal,
            "Severe emphysema burden (LAA-950 ≥ 25%)",
            "Carga de enfisema severa (LAA-950 ≥ 25%)",
        )
    } else if whole_lung.laa_950_pct >= 15.0 {
        (
            ClinicalFlag::Abnormal,
            "Moderate emphysema burden (LAA-950 15–25%)",
            "Carga de enfisema moderada (LAA-950 15–25%)",
        )
    } else if whole_lung.laa_950_pct >= 5.0 {
        (
            ClinicalFlag::Borderline,
            "Mild emphysema burden (LAA-950 5–15%)",
            "Carga de enfisema leve (LAA-950 5–15%)",
        )
    } else {
        (
            ClinicalFlag::Normal,
            "Normal / trace low-attenuation area (LAA-950 < 5%)",
            "Área de baja atenuación normal / mínima (LAA-950 < 5%)",
        )
    };

    Some(EmphysemaResult {
        whole_lung,
        regions,
        used_anatomy_lobes: used_anatomy,
        flag,
        interpretation_en: en.into(),
        interpretation_es: es.into(),
    })
}

// ---------------------------------------------------------------------------
// 6. Genant Semiquantitative Vertebral Fracture Grading (Genant et al., 1993)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenantMorphology {
    Normal,
    Wedge,
    Biconcave,
    Crush,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenantInput {
    pub anterior_mm: f64,
    pub middle_mm: f64,
    pub posterior_mm: f64,
    /// Optional adjacent normal vertebral body posterior height (mm) for crush evaluation.
    pub reference_posterior_mm: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GenantResult {
    pub grade: u8,
    pub max_loss_pct: f64,
    pub anterior_posterior_loss_pct: f64,
    pub middle_posterior_loss_pct: f64,
    pub crush_loss_pct: f64,
    pub morphology: GenantMorphology,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn compute_genant_grade(inp: &GenantInput) -> Option<GenantResult> {
    if inp.anterior_mm <= 0.0 || inp.middle_mm <= 0.0 || inp.posterior_mm <= 0.0 {
        return None;
    }
    let ap_loss = ((inp.posterior_mm - inp.anterior_mm) / inp.posterior_mm * 100.0).max(0.0);
    let mp_loss = ((inp.posterior_mm - inp.middle_mm) / inp.posterior_mm * 100.0).max(0.0);
    let crush_loss = inp
        .reference_posterior_mm
        .filter(|r| *r > 0.0)
        .map(|r| ((r - inp.posterior_mm) / r * 100.0).max(0.0))
        .unwrap_or(0.0);

    let max_loss = ap_loss.max(mp_loss).max(crush_loss);
    let grade = if max_loss >= 40.0 {
        3
    } else if max_loss >= 25.0 {
        2
    } else if max_loss >= 20.0 {
        1
    } else {
        0
    };

    let morphology = if grade == 0 {
        GenantMorphology::Normal
    } else if crush_loss >= ap_loss && crush_loss >= mp_loss && crush_loss >= 20.0 {
        GenantMorphology::Crush
    } else if ap_loss >= mp_loss {
        GenantMorphology::Wedge
    } else {
        GenantMorphology::Biconcave
    };

    let (flag, en, es) = match (grade, morphology) {
        (0, _) => (
            ClinicalFlag::Normal,
            "Genant Grade 0 — Normal (< 20% height reduction)",
            "Genant Grado 0 — Normal (pérdida de altura < 20%)",
        ),
        (1, m) => (
            ClinicalFlag::Borderline,
            match m {
                GenantMorphology::Wedge => "Genant Grade 1 — Mild wedge deformity (20–25%)",
                GenantMorphology::Biconcave => "Genant Grade 1 — Mild biconcave deformity (20–25%)",
                _ => "Genant Grade 1 — Mild crush deformity (20–25%)",
            },
            match m {
                GenantMorphology::Wedge => "Genant Grado 1 — Acuñamiento anterior leve (20–25%)",
                GenantMorphology::Biconcave => "Genant Grado 1 — Deformidad bicóncava leve (20–25%)",
                _ => "Genant Grado 1 — Aplastamiento leve (20–25%)",
            },
        ),
        (2, m) => (
            ClinicalFlag::Abnormal,
            match m {
                GenantMorphology::Wedge => "Genant Grade 2 — Moderate wedge fracture (25–40%)",
                GenantMorphology::Biconcave => "Genant Grade 2 — Moderate biconcave fracture (25–40%)",
                _ => "Genant Grade 2 — Moderate crush fracture (25–40%)",
            },
            match m {
                GenantMorphology::Wedge => "Genant Grado 2 — Fractura en cuña moderada (25–40%)",
                GenantMorphology::Biconcave => "Genant Grado 2 — Fractura bicóncava moderada (25–40%)",
                _ => "Genant Grado 2 — Fractura por aplastamiento moderada (25–40%)",
            },
        ),
        (_, m) => (
            ClinicalFlag::Abnormal,
            match m {
                GenantMorphology::Wedge => "Genant Grade 3 — Severe wedge fracture (≥ 40%)",
                GenantMorphology::Biconcave => "Genant Grade 3 — Severe biconcave fracture (≥ 40%)",
                _ => "Genant Grade 3 — Severe crush fracture (≥ 40%)",
            },
            match m {
                GenantMorphology::Wedge => "Genant Grado 3 — Fractura en cuña severa (≥ 40%)",
                GenantMorphology::Biconcave => "Genant Grado 3 — Fractura bicóncava severa (≥ 40%)",
                _ => "Genant Grado 3 — Fractura por aplastamiento severa (≥ 40%)",
            },
        ),
    };

    Some(GenantResult {
        grade,
        max_loss_pct: max_loss,
        anterior_posterior_loss_pct: ap_loss,
        middle_posterior_loss_pct: mp_loss,
        crush_loss_pct: crush_loss,
        morphology,
        flag,
        interpretation_en: en.into(),
        interpretation_es: es.into(),
    })
}

// ---------------------------------------------------------------------------
// 7. Aortic Diameters Perpendicular to Centre Line (ACC/AHA 2022)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AorticStation {
    SinusOfValsalva,
    SinotubularJunction,
    #[default]
    MidAscending,
    AorticArch,
    DescendingThoracic,
    SuprarenalAbdominal,
    InfrarenalAbdominal,
}

impl AorticStation {
    pub const ALL: [Self; 7] = [
        Self::SinusOfValsalva,
        Self::SinotubularJunction,
        Self::MidAscending,
        Self::AorticArch,
        Self::DescendingThoracic,
        Self::SuprarenalAbdominal,
        Self::InfrarenalAbdominal,
    ];

    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::SinusOfValsalva => ("Sinus of Valsalva", "Seno de Valsalva"),
            Self::SinotubularJunction => ("Sinotubular Junction", "Unión sinotubular"),
            Self::MidAscending => ("Mid-Ascending Aorta", "Aorta ascendente media"),
            Self::AorticArch => ("Aortic Arch", "Cayado aórtico"),
            Self::DescendingThoracic => ("Descending Thoracic", "Aorta torácica descendente"),
            Self::SuprarenalAbdominal => ("Suprarenal Abdominal", "Aorta abdominal suprarrenal"),
            Self::InfrarenalAbdominal => ("Infrarenal Abdominal", "Aorta abdominal infrarrenal"),
        }
    }

    /// `(upper_normal_mm, aneurysm_mm)` reference cutoffs per ACC/AHA 2022 guidelines.
    pub fn cutoffs_mm(self) -> (f64, f64) {
        match self {
            Self::SinusOfValsalva | Self::MidAscending => (40.0, 45.0),
            Self::SinotubularJunction | Self::AorticArch => (36.0, 42.0),
            Self::DescendingThoracic => (30.0, 40.0),
            Self::SuprarenalAbdominal => (28.0, 35.0),
            Self::InfrarenalAbdominal => (25.0, 30.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AorticAssessment {
    pub station: AorticStation,
    pub max_diam_mm: f64,
    pub min_diam_mm: f64,
    pub equiv_diam_mm: f64,
    pub area_mm2: f64,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn assess_aortic_station(station: AorticStation, max_diam_mm: f64, min_diam_mm: f64) -> Option<AorticAssessment> {
    if max_diam_mm <= 0.0 || min_diam_mm <= 0.0 {
        return None;
    }
    let (hi, lo) = if max_diam_mm >= min_diam_mm {
        (max_diam_mm, min_diam_mm)
    } else {
        (min_diam_mm, max_diam_mm)
    };
    let area = std::f64::consts::PI * 0.25 * hi * lo;
    let equiv = (4.0 * area / std::f64::consts::PI).sqrt();
    let (normal_max, aneurysm_min) = station.cutoffs_mm();
    let (flag, en, es) = if hi >= aneurysm_min {
        (
            ClinicalFlag::Abnormal,
            format!("Aneurysmal dilation (≥ {aneurysm_min:.0} mm at this station)"),
            format!("Dilatación aneurismática (≥ {aneurysm_min:.0} mm en esta estación)"),
        )
    } else if hi >= normal_max {
        (
            ClinicalFlag::Borderline,
            format!("Ectasia / borderline dilation ({normal_max:.0}–{aneurysm_min:.0} mm)"),
            format!("Ectasia / dilatación limítrofe ({normal_max:.0}–{aneurysm_min:.0} mm)"),
        )
    } else {
        (
            ClinicalFlag::Normal,
            format!("Normal caliber (< {normal_max:.0} mm)"),
            format!("Calibre normal (< {normal_max:.0} mm)"),
        )
    };

    Some(AorticAssessment {
        station,
        max_diam_mm: hi,
        min_diam_mm: lo,
        equiv_diam_mm: equiv,
        area_mm2: area,
        flag,
        interpretation_en: en,
        interpretation_es: es,
    })
}

// ---------------------------------------------------------------------------
// 8. Cervical Lymph-Node Levels I–VII (Som et al., AJR 2000; RECIST 1.1)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CervicalNodeLevel {
    LevelIA,
    LevelIB,
    #[default]
    LevelIIA,
    LevelIIB,
    LevelIII,
    LevelIV,
    LevelVA,
    LevelVB,
    LevelVI,
    LevelVII,
    Retropharyngeal,
}

impl CervicalNodeLevel {
    pub const ALL: [Self; 11] = [
        Self::LevelIA,
        Self::LevelIB,
        Self::LevelIIA,
        Self::LevelIIB,
        Self::LevelIII,
        Self::LevelIV,
        Self::LevelVA,
        Self::LevelVB,
        Self::LevelVI,
        Self::LevelVII,
        Self::Retropharyngeal,
    ];

    pub fn code_and_name(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::LevelIA => ("IA", "Submental", "Submentoniano"),
            Self::LevelIB => ("IB", "Submandibular", "Submandibular"),
            Self::LevelIIA => ("IIA", "Upper jugular (anterior to IJV)", "Yugular superior (anterior a VYI)"),
            Self::LevelIIB => ("IIB", "Upper jugular (posterior to IJV)", "Yugular superior (posterior a VYI)"),
            Self::LevelIII => ("III", "Mid jugular (hyoid → cricoid)", "Yugular medio (hioides → cricoides)"),
            Self::LevelIV => ("IV", "Lower jugular (cricoid → clavicle)", "Yugular inferior (cricoides → clavícula)"),
            Self::LevelVA => ("VA", "Posterior triangle (upper)", "Triángulo posterior (superior)"),
            Self::LevelVB => ("VB", "Posterior triangle (lower)", "Triángulo posterior (inferior)"),
            Self::LevelVI => ("VI", "Central / visceral compartment", "Compartimento central / visceral"),
            Self::LevelVII => ("VII", "Superior mediastinal", "Mediastínico superior"),
            Self::Retropharyngeal => ("RP", "Retropharyngeal", "Retrofaríngeo"),
        }
    }

    pub fn boundaries_en(self) -> &'static str {
        match self {
            Self::LevelIA => "Between anterior bellies of digastric muscles; hyoid to mandibular symphysis.",
            Self::LevelIB => "Posterior to anterior digastric belly, anterior to posterior submandibular gland.",
            Self::LevelIIA => "Skull base to bottom of hyoid; anterior/lateral/medial to internal jugular vein.",
            Self::LevelIIB => "Skull base to bottom of hyoid; posterior to internal jugular vein with fat plane.",
            Self::LevelIII => "Bottom of hyoid bone to bottom of cricoid arch; along internal jugular vein.",
            Self::LevelIV => "Bottom of cricoid arch to clavicle; along lower internal jugular vein.",
            Self::LevelVA => "Posterior border of SCM to anterior trapezius; skull base to bottom of cricoid.",
            Self::LevelVB => "Posterior border of SCM to anterior trapezius; bottom of cricoid to clavicle.",
            Self::LevelVI => "Between common carotid arteries; bottom of hyoid to top of manubrium.",
            Self::LevelVII => "Between carotid arteries below top of manubrium to innominate vein.",
            Self::Retropharyngeal => "Skull base to hyoid; medial to internal carotid artery, anterior to prevertebral muscles.",
        }
    }

    /// Som et al. (AJR 2000) short-axis pathologic cutoff in mm.
    pub fn short_axis_cutoff_mm(self) -> f64 {
        match self {
            Self::LevelIIA => 11.0,
            Self::Retropharyngeal => 8.0,
            _ => 10.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CervicalNodeAssessment {
    pub level: CervicalNodeLevel,
    pub short_axis_mm: f64,
    pub long_axis_mm: Option<f64>,
    pub short_long_ratio: Option<f64>,
    pub cutoff_mm: f64,
    pub recist_target: bool,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn classify_cervical_node(
    level: CervicalNodeLevel,
    short_axis_mm: f64,
    long_axis_mm: Option<f64>,
) -> Option<CervicalNodeAssessment> {
    if short_axis_mm <= 0.0 {
        return None;
    }
    let cutoff = level.short_axis_cutoff_mm();
    let ratio = long_axis_mm.filter(|l| *l > 0.0).map(|l| short_axis_mm / l);
    let recist_target = short_axis_mm >= 15.0;
    let rounded = ratio.is_some_and(|r| r > 0.5);

    let (flag, en, es) = if recist_target {
        (
            ClinicalFlag::Abnormal,
            format!("Pathologic & RECIST 1.1 target node (short axis ≥ 15 mm; level cutoff {cutoff:.0} mm)"),
            format!("Ganglio patológico y diana RECIST 1.1 (eje corto ≥ 15 mm; umbral del nivel {cutoff:.0} mm)"),
        )
    } else if short_axis_mm >= cutoff {
        (
            ClinicalFlag::Abnormal,
            format!("Enlarged for level (short axis ≥ {cutoff:.0} mm)"),
            format!("Aumentado de tamaño para el nivel (eje corto ≥ {cutoff:.0} mm)"),
        )
    } else if rounded {
        (
            ClinicalFlag::Borderline,
            format!("Sub-centimetre / below size cutoff (< {cutoff:.0} mm), but rounded morphology (S/L > 0.5)"),
            format!("Por debajo del umbral de tamaño (< {cutoff:.0} mm), pero morfología redondeada (C/L > 0.5)"),
        )
    } else {
        (
            ClinicalFlag::Normal,
            format!("Normal size for level (short axis < {cutoff:.0} mm)"),
            format!("Tamaño normal para el nivel (eje corto < {cutoff:.0} mm)"),
        )
    };

    Some(CervicalNodeAssessment {
        level,
        short_axis_mm,
        long_axis_mm,
        short_long_ratio: ratio,
        cutoff_mm: cutoff,
        recist_target,
        flag,
        interpretation_en: en,
        interpretation_es: es,
    })
}

// ---------------------------------------------------------------------------
// 9. Nasopharynx Cephalometry — A/N Ratio (Fujioka et al., AJR 1979)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct NasopharynxResult {
    pub adenoid_mm: f64,
    pub nasopharynx_mm: f64,
    pub an_ratio: f64,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn compute_nasopharynx_an(adenoid_mm: f64, nasopharynx_mm: f64) -> Option<NasopharynxResult> {
    if adenoid_mm <= 0.0 || nasopharynx_mm <= 0.0 {
        return None;
    }
    let ratio = adenoid_mm / nasopharynx_mm;
    let (flag, en, es) = if ratio > 0.80 {
        (
            ClinicalFlag::Abnormal,
            "Severe adenoid hypertrophy / airway narrowing (A/N > 0.80)",
            "Hipertrofia adenoidea severa / estrechamiento de la vía aérea (A/N > 0.80)",
        )
    } else if ratio > 0.70 {
        (
            ClinicalFlag::Abnormal,
            "Moderate adenoid hypertrophy (A/N 0.71–0.80)",
            "Hipertrofia adenoidea moderada (A/N 0.71–0.80)",
        )
    } else if ratio > 0.60 {
        (
            ClinicalFlag::Borderline,
            "Mild adenoid hypertrophy (A/N 0.61–0.70)",
            "Hipertrofia adenoidea leve (A/N 0.61–0.70)",
        )
    } else {
        (
            ClinicalFlag::Normal,
            "Normal adenoid-nasopharyngeal ratio (A/N ≤ 0.60)",
            "Relación adenoideo-nasofaríngea normal (A/N ≤ 0.60)",
        )
    };
    Some(NasopharynxResult {
        adenoid_mm,
        nasopharynx_mm,
        an_ratio: ratio,
        flag,
        interpretation_en: en.into(),
        interpretation_es: es.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mrpi_and_mrpi2_match_quattrone_thresholds() {
        // Healthy control values: P=520, M=125, MCP=9.5, SCP=4.0 -> P/M=4.16, MCP/SCP=2.375 -> MRPI=9.88
        let normal = compute_mrpi(&MrpiInput {
            pons_area_mm2: 520.0,
            midbrain_area_mm2: 125.0,
            mcp_width_mm: 9.5,
            scp_width_mm: 4.0,
            third_ventricle_mm: Some(5.0),
            frontal_horns_mm: Some(33.0),
        })
        .unwrap();
        assert!((normal.mrpi - 9.88).abs() < 0.01);
        assert!(normal.mrpi_2.unwrap() < 2.18);
        assert_eq!(normal.flag, ClinicalFlag::Normal);

        // PSP values: P=480, M=75, MCP=8.5, SCP=2.8 -> P/M=6.4, MCP/SCP=3.036 -> MRPI=19.43
        let psp = compute_mrpi(&MrpiInput {
            pons_area_mm2: 480.0,
            midbrain_area_mm2: 75.0,
            mcp_width_mm: 8.5,
            scp_width_mm: 2.8,
            third_ventricle_mm: Some(9.5),
            frontal_horns_mm: Some(36.0),
        })
        .unwrap();
        assert!(psp.mrpi > 13.55);
        assert!(psp.mrpi_2.unwrap() > 2.50);
        assert_eq!(psp.flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn evans_and_callosal_angle_classify_inph() {
        let inph = compute_evans_callosal(&EvansInput {
            frontal_horns_mm: 42.0,
            inner_skull_mm: 128.0,
            callosal_angle_deg: Some(72.0),
        })
        .unwrap();
        assert!((inph.evans_index - 0.3281).abs() < 0.001);
        assert_eq!(inph.flag, ClinicalFlag::Abnormal);

        let normal = compute_evans_callosal(&EvansInput {
            frontal_horns_mm: 32.0,
            inner_skull_mm: 130.0,
            callosal_angle_deg: Some(112.0),
        })
        .unwrap();
        assert!(normal.evans_index < 0.30);
        assert_eq!(normal.flag, ClinicalFlag::Normal);
    }

    #[test]
    fn l3_body_composition_detects_sarcopenia_and_slice_areas() {
        let res = compute_l3_body_composition(&L3BodyCompInput {
            sma_cm2: 110.0,
            smd_hu: Some(29.0),
            vat_cm2: 145.0,
            sat_cm2: 180.0,
            imat_cm2: 12.0,
            height_cm: 175.0,
            weight_kg: Some(82.0),
            sex: PatientSex::Male,
        })
        .unwrap();
        assert!((res.smi_cm2_m2 - 35.92).abs() < 0.05);
        assert!(res.sarcopenia);
        assert_eq!(res.myosteatosis, Some(true));
        assert!(res.visceral_obesity);
        assert_eq!(res.flag, ClinicalFlag::Abnormal);

        // Synthetic 10x10 slice with 10x10 mm pixels (1 cm² each): 20 muscle px @ 50 HU, 10 fat px @ -100 HU.
        let mut slice = vec![-1000.0f32; 100];
        for p in &mut slice[20..40] {
            *p = 50.0;
        }
        for p in &mut slice[40..90] {
            *p = -100.0;
        }
        let (sma, smd, vat, sat) = estimate_l3_areas_from_hu_slice(&slice, 10, 10, 10.0, 10.0).unwrap();
        assert!((sma - 20.0).abs() < 1e-6);
        assert!((smd - 50.0).abs() < 1e-6);
        assert!((vat + sat - 50.0).abs() < 1e-6);
    }

    #[test]
    fn liver_pdff_and_wood_r2_star_fit_are_exact() {
        // Synthetic T2* = 10 ms -> R2* = 100 s⁻¹ -> LIC(1.5T) = 0.0254*100 + 0.202 = 2.742 mg Fe/g
        let echoes: Vec<(f64, f64)> = [1.2, 2.4, 3.6, 4.8, 6.0, 9.0]
            .iter()
            .map(|&te| (te, 500.0 * (-te / 10.0_f64).exp()))
            .collect();
        let res = compute_liver_pdff_iron(&LiverMrInput {
            direct_pdff_pct: None,
            signal_in_phase: Some(200.0),
            signal_opposed_phase: Some(120.0), // FF = (200-120)/400 = 20% (S2)
            direct_r2_star_s: None,
            multi_echo_pairs: echoes,
            field_strength: FieldStrength::Tesla1_5,
        })
        .unwrap();
        assert!((res.pdff_pct.unwrap() - 20.0).abs() < 1e-6);
        assert!((res.t2_star_ms.unwrap() - 10.0).abs() < 1e-4);
        assert!((res.r2_star_s.unwrap() - 100.0).abs() < 1e-3);
        assert!((res.lic_mg_fe_g.unwrap() - 2.742).abs() < 1e-3);
        assert_eq!(res.flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn genant_aortic_cervical_and_nasopharynx_formulas() {
        let g2 = compute_genant_grade(&GenantInput {
            anterior_mm: 18.0,
            middle_mm: 22.0,
            posterior_mm: 26.0,
            reference_posterior_mm: None,
        })
        .unwrap();
        assert_eq!(g2.grade, 2);
        assert_eq!(g2.morphology, GenantMorphology::Wedge);

        let aaa = assess_aortic_station(AorticStation::InfrarenalAbdominal, 44.0, 40.0).unwrap();
        assert_eq!(aaa.flag, ClinicalFlag::Abnormal);

        let node = classify_cervical_node(CervicalNodeLevel::LevelIIA, 12.0, Some(18.0)).unwrap();
        assert_eq!(node.flag, ClinicalFlag::Abnormal);
        assert!(!node.recist_target);

        let an = compute_nasopharynx_an(18.0, 21.0).unwrap();
        assert!(an.an_ratio > 0.80);
        assert_eq!(an.flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn emphysema_quantifies_laa950_and_perc15_on_synthetic_lung_volume() {
        // 12x12x6 volume: outer border is air (-1000), chest wall shell is +50 HU, interior lung has
        // 75% normal parenchyma (-850 HU) and 25% emphysema (-975 HU).
        let (nx, ny, nz) = (12, 12, 6);
        let mut voxels = vec![-1000i16; nx * ny * nz];
        for z in 0..nz {
            for y in 1..ny - 1 {
                for x in 1..nx - 1 {
                    let idx = (z * ny + y) * nx + x;
                    if x == 1 || x == nx - 2 || y == 1 || y == ny - 2 {
                        voxels[idx] = 50; // chest wall encloses the lungs
                    } else {
                        voxels[idx] = if (x + y + z) % 4 == 0 { -975 } else { -850 };
                    }
                }
            }
        }
        let vol = Volume3D {
            gpu_id: 1,
            width: nx,
            height: ny,
            depth: nz,
            voxels,
            voxel_scale: 1.0,
            voxel_offset: 0.0,
            origin_lps: [0.0, 0.0, 0.0],
            row_dir: [1.0, 0.0, 0.0],
            col_dir: [0.0, 1.0, 0.0],
            slice_dir: [0.0, 0.0, 1.0],
            spacing: [2.0, 2.0, 2.0],
            center_lps: [12.0, 12.0, 6.0],
            foreground_centroid_lps: [12.0, 12.0, 6.0],
            native_orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            stored_window: None,
            full_window: crate::imaging::Window::new(-600.0, 1500.0),
            bits_window: None,
            inverts: false,
            slope: 1.0,
            frame_of_reference_uid: None,
            value_unit: "HU",
            suv_factor: None,
            foreground_threshold: -300.0,
            foreground_points: Vec::new(),
            foreground_cell_mm: 4.0,
            geometry_verified: true,
            uncalibrated: false,
        };
        let res = compute_emphysema_from_volume(&vol, None).unwrap();
        assert!((res.whole_lung.laa_950_pct - 25.0).abs() < 1.0);
        assert!((res.whole_lung.perc15_hu - (-975.0)).abs() < 1.0);
        assert!(!res.regions.is_empty());
    }
}

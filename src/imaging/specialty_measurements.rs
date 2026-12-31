//! Specialty clinical measurements & cath-lab QCA calculators (Phase 5).
//!
//! Pure, literature-backed clinical formulas with unit tests:
//! - 3-Axis Ellipsoid Volume (mL / cm³) with optional Prostate PSA Density
//! - Cardiothoracic Ratio (CTR) on chest radiographs / scouts
//! - Orthopaedic Suite: Leg-Length Discrepancy (LLD), Hip-Knee-Ankle (HKA) mechanical axis,
//!   and Böhler's calcaneal angle
//! - Per-Vessel Coronary Artery Calcium (LM / LAD / LCx / RCA) Agatston & SCCT CAC-DRS grading
//! - Cath-Lab Quantitative Coronary Angiography (QCA: RVD, MLD, %DS, %AS, lesion length, bifurcation)

#![allow(dead_code)]

use crate::imaging::guided_measurements::ClinicalFlag;

// ---------------------------------------------------------------------------
// 1. 3-Axis Ellipsoid Volume (prostate, thyroid, ovary, bladder, hematoma)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct EllipsoidResult {
    pub volume_ml: f64,
    pub psa_density: Option<f64>,
    pub flag: ClinicalFlag,
    pub summary: String,
}

/// Computes ellipsoid volume `V = (π / 6) · d1 · d2 · d3` (mm³ → mL = cm³)
/// and optional PSA density (`ng/mL / mL`) when `psa_ng_ml` is provided.
pub fn compute_ellipsoid_volume(
    label: &str,
    d1_mm: f64,
    d2_mm: f64,
    d3_mm: f64,
    psa_ng_ml: Option<f64>,
) -> Option<EllipsoidResult> {
    if d1_mm <= 0.0 || d2_mm <= 0.0 || d3_mm <= 0.0 {
        return None;
    }
    let volume_ml = (std::f64::consts::PI / 6.0) * d1_mm * d2_mm * d3_mm / 1000.0;
    let psa_density = psa_ng_ml.filter(|&p| p > 0.0).map(|p| p / volume_ml);
    let flag = match psa_density {
        Some(psad) if psad >= 0.15 => ClinicalFlag::Abnormal,
        Some(psad) if psad >= 0.10 => ClinicalFlag::Borderline,
        _ => ClinicalFlag::Normal,
    };
    let name = if label.trim().is_empty() {
        "Structure"
    } else {
        label.trim()
    };
    let mut summary = format!(
        "{name} Ellipsoid Volume: {volume_ml:.1} mL ({:.1} × {:.1} × {:.1} mm)",
        d1_mm, d2_mm, d3_mm
    );
    if let Some(psad) = psa_density {
        let note = if psad >= 0.15 {
            "elevated ≥ 0.15 ng/mL²"
        } else {
            "< 0.15 ng/mL²"
        };
        summary.push_str(&format!("; PSA density = {psad:.3} ng/mL² ({note})"));
    }
    Some(EllipsoidResult {
        volume_ml,
        psa_density,
        flag,
        summary,
    })
}

// ---------------------------------------------------------------------------
// 2. Cardiothoracic Ratio (CTR)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CtrResult {
    pub ratio: f64,
    pub flag: ClinicalFlag,
    pub interpretation: &'static str,
    pub summary: String,
}

/// Computes Cardiothoracic Ratio `CTR = cardiac_mm / thoracic_mm`.
/// Standard PA upright reference: `< 0.50` normal, `0.50–0.55` mild/borderline enlargement,
/// `> 0.55` cardiomegaly (Danzer 1919 / adult PA chest radiograph standard).
pub fn compute_ctr(cardiac_mm: f64, thoracic_mm: f64) -> Option<CtrResult> {
    if cardiac_mm <= 0.0 || thoracic_mm <= 0.0 {
        return None;
    }
    let ratio = cardiac_mm / thoracic_mm;
    let (flag, interpretation) = if ratio < 0.50 {
        (ClinicalFlag::Normal, "Normal heart size (< 0.50 on PA upright)")
    } else if ratio <= 0.55 {
        (ClinicalFlag::Borderline, "Borderline / mild cardiomegaly (0.50–0.55)")
    } else {
        (ClinicalFlag::Abnormal, "Cardiomegaly (> 0.55)")
    };
    let summary = format!(
        "Cardiothoracic Ratio (CTR): {ratio:.2} ({:.0}% — Cardiac {cardiac_mm:.1} mm / Thoracic {thoracic_mm:.1} mm) — {interpretation}.",
        ratio * 100.0
    );
    Some(CtrResult {
        ratio,
        flag,
        interpretation,
        summary,
    })
}

// ---------------------------------------------------------------------------
// 3. Orthopaedic Suite (LLD, HKA Mechanical Axis, Böhler's Angle)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct LldResult {
    pub right_total_mm: f64,
    pub left_total_mm: f64,
    pub diff_mm: f64,
    pub shorter_side: &'static str,
    pub flag: ClinicalFlag,
    pub summary: String,
}

pub fn compute_lld(
    r_femur_mm: f64,
    r_tibia_mm: f64,
    l_femur_mm: f64,
    l_tibia_mm: f64,
) -> Option<LldResult> {
    let r_tot = r_femur_mm + r_tibia_mm;
    let l_tot = l_femur_mm + l_tibia_mm;
    if r_tot <= 0.0 || l_tot <= 0.0 {
        return None;
    }
    let diff = (r_tot - l_tot).abs();
    let shorter_side = if diff < 1.0 {
        "Equal"
    } else if r_tot < l_tot {
        "Right shorter"
    } else {
        "Left shorter"
    };
    let (flag, grade) = if diff < 5.0 {
        (ClinicalFlag::Normal, "Physiologic (< 5 mm)")
    } else if diff < 20.0 {
        (ClinicalFlag::Borderline, "Mild discrepancy (5–20 mm)")
    } else {
        (ClinicalFlag::Abnormal, "Significant discrepancy (≥ 20 mm)")
    };
    let summary = format!(
        "Leg-Length Discrepancy (LLD): Δ = {diff:.1} mm ({shorter_side}; R {r_tot:.1} mm [F {r_femur_mm:.1} + T {r_tibia_mm:.1}], L {l_tot:.1} mm [F {l_femur_mm:.1} + T {l_tibia_mm:.1}]) — {grade}."
    );
    Some(LldResult {
        right_total_mm: r_tot,
        left_total_mm: l_tot,
        diff_mm: diff,
        shorter_side,
        flag,
        summary,
    })
}

#[derive(Debug, Clone)]
pub struct HkaResult {
    pub angle_deg: f64,
    pub deviation_deg: f64,
    pub alignment: &'static str,
    pub flag: ClinicalFlag,
    pub summary: String,
}

/// Evaluates Hip-Knee-Ankle (HKA) mechanical axis angle (180° = straight neutral;
/// `< 177°` = genu varum; `> 183°` = genu valgum).
pub fn compute_hka(side: &str, hka_deg: f64) -> Option<HkaResult> {
    if !(90.0..=270.0).contains(&hka_deg) {
        return None;
    }
    let dev = hka_deg - 180.0;
    let (flag, alignment) = if dev.abs() <= 3.0 {
        (ClinicalFlag::Normal, "Neutral mechanical alignment (180° ± 3°)")
    } else if dev < -3.0 {
        (ClinicalFlag::Abnormal, "Varus malalignment (genu varum)")
    } else {
        (ClinicalFlag::Abnormal, "Valgus malalignment (genu valgum)")
    };
    let summary = format!(
        "{side} HKA Mechanical Axis: {hka_deg:.1}° ({:+.1}° from 180°) — {alignment}.",
        dev
    );
    Some(HkaResult {
        angle_deg: hka_deg,
        deviation_deg: dev,
        alignment,
        flag,
        summary,
    })
}

#[derive(Debug, Clone)]
pub struct BohlerResult {
    pub angle_deg: f64,
    pub flag: ClinicalFlag,
    pub interpretation: &'static str,
    pub summary: String,
}

/// Evaluates Böhler's tuber-joint calcaneal angle (normal `20°–40°`; `< 20°` indicates
/// depression of the posterior calcaneal facet / intra-articular fracture).
pub fn compute_bohler(side: &str, angle_deg: f64) -> Option<BohlerResult> {
    if !(-40.0..=90.0).contains(&angle_deg) {
        return None;
    }
    let (flag, interpretation) = if (20.0..=40.0).contains(&angle_deg) {
        (ClinicalFlag::Normal, "Normal (20°–40°)")
    } else if angle_deg < 20.0 {
        (ClinicalFlag::Abnormal, "Reduced (< 20°) — suggests depressed calcaneal fracture")
    } else {
        (ClinicalFlag::Borderline, "Elevated (> 40°)")
    };
    let summary = format!("{side} Böhler's Angle: {angle_deg:.1}° — {interpretation}.");
    Some(BohlerResult {
        angle_deg,
        flag,
        interpretation,
        summary,
    })
}

// ---------------------------------------------------------------------------
// 4. Per-Vessel Coronary Artery Calcium Scoring (Agatston + SCCT CAC-DRS)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CoronaryCalciumResult {
    pub total_agatston: f64,
    pub vessels_involved: u8,
    pub cac_drs: String,
    pub risk_category: &'static str,
    pub flag: ClinicalFlag,
    pub summary: String,
}

/// Computes total Agatston score, involved vessel count (`N0–N4`), MESA/SCCT risk category,
/// and SCCT **CAC-DRS** classification (Hecht et al., *JCCT* 2018: `A0` = 0, `A1` = 1–99,
/// `A2` = 100–299, `A3` = ≥ 300; `N1–N4` = number of involved main coronary territories).
pub fn compute_coronary_calcium(lm: f64, lad: f64, lcx: f64, rca: f64) -> CoronaryCalciumResult {
    let lm = lm.max(0.0);
    let lad = lad.max(0.0);
    let lcx = lcx.max(0.0);
    let rca = rca.max(0.0);
    let total = lm + lad + lcx + rca;
    let vessels = [lm, lad, lcx, rca].iter().filter(|&&v| v > 0.0).count() as u8;

    let (a_grade, risk_category, flag) = if total < 0.5 {
        ("A0", "No identifiable plaque (very low risk)", ClinicalFlag::Normal)
    } else if total < 100.0 {
        ("A1", "Mild plaque burden (1–99)", ClinicalFlag::Borderline)
    } else if total < 300.0 {
        ("A2", "Moderate plaque burden (100–299)", ClinicalFlag::Abnormal)
    } else if total < 1000.0 {
        ("A3", "Severe plaque burden (300–999)", ClinicalFlag::Abnormal)
    } else {
        ("A3", "Extensive plaque burden (≥ 1000)", ClinicalFlag::Abnormal)
    };

    let cac_drs = if vessels == 0 {
        "CAC-DRS A0".to_string()
    } else {
        format!("CAC-DRS {a_grade}/N{vessels}")
    };

    let summary = format!(
        "Coronary Artery Calcium (Agatston): Total = {total:.0} ({cac_drs} — {risk_category})\n\
         - LM: {lm:.0}  |  LAD: {lad:.0}  |  LCx: {lcx:.0}  |  RCA: {rca:.0}"
    );
    CoronaryCalciumResult {
        total_agatston: total,
        vessels_involved: vessels,
        cac_drs,
        risk_category,
        flag,
        summary,
    }
}

// ---------------------------------------------------------------------------
// 5. Cath-Lab QCA (Quantitative Coronary Angiography)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct QcaResult {
    pub rvd_mm: f64,
    pub mld_mm: f64,
    pub pct_ds: f64,
    pub pct_as: f64,
    pub lesion_length_mm: f64,
    pub acc_aha_length_class: &'static str,
    pub bifurcation_note: Option<&'static str>,
    pub flag: ClinicalFlag,
    pub summary: String,
}

/// Computes Quantitative Coronary Angiography (QCA) metrics from proximal/distal reference
/// diameters, minimal lumen diameter (`MLD`), lesion length, and optional bifurcation angle.
pub fn compute_qca(
    vessel_name: &str,
    prox_rvd_mm: f64,
    dist_rvd_mm: f64,
    mld_mm: f64,
    lesion_length_mm: f64,
    bifurcation_deg: Option<f64>,
) -> Option<QcaResult> {
    if prox_rvd_mm <= 0.0 || dist_rvd_mm <= 0.0 || mld_mm < 0.0 {
        return None;
    }
    let rvd = 0.5 * (prox_rvd_mm + dist_rvd_mm);
    let ratio = (mld_mm / rvd).clamp(0.0, 1.0);
    let pct_ds = (1.0 - ratio) * 100.0;
    let pct_as = (1.0 - ratio * ratio) * 100.0;

    let acc_aha_length_class = if lesion_length_mm < 10.0 {
        "Discrete (< 10 mm, Type A)"
    } else if lesion_length_mm <= 20.0 {
        "Tubular (10–20 mm, Type B)"
    } else {
        "Diffuse (> 20 mm, Type C)"
    };
    let bifurcation_note = bifurcation_deg.filter(|a| *a > 0.0).map(|a| {
        if a >= 70.0 {
            "Wide bifurcation angle (≥ 70° — higher side-branch occlusion risk)"
        } else {
            "Acute/moderate bifurcation angle (< 70°)"
        }
    });
    let (flag, grade) = if pct_ds >= 70.0 {
        (ClinicalFlag::Abnormal, "Severe stenosis (≥ 70% DS)")
    } else if pct_ds >= 50.0 {
        (ClinicalFlag::Borderline, "Moderate / hemodynamically relevant (50–69% DS)")
    } else {
        (ClinicalFlag::Normal, "Mild / non-obstructive (< 50% DS)")
    };

    let vname = if vessel_name.trim().is_empty() {
        "Coronary Lesion"
    } else {
        vessel_name.trim()
    };
    let mut summary = format!(
        "QCA ({vname}): RVD = {rvd:.2} mm (prox {prox_rvd_mm:.2} / dist {dist_rvd_mm:.2}), \
         MLD = {mld_mm:.2} mm, %DS = {pct_ds:.1}%, %AS = {pct_as:.1}% — {grade}; \
         Lesion length = {lesion_length_mm:.1} mm ({acc_aha_length_class})."
    );
    if let (Some(deg), Some(note)) = (bifurcation_deg.filter(|a| *a > 0.0), bifurcation_note) {
        summary.push_str(&format!(" Bifurcation angle = {deg:.1}° ({note})."));
    }

    Some(QcaResult {
        rvd_mm: rvd,
        mld_mm,
        pct_ds,
        pct_as,
        lesion_length_mm,
        acc_aha_length_class,
        bifurcation_note,
        flag,
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ellipsoid_volume_and_psa_density() {
        // 40 x 40 x 40 mm sphere -> (pi/6)*64 = 33.51 mL
        let r = compute_ellipsoid_volume("Prostate", 40.0, 40.0, 40.0, Some(6.7)).unwrap();
        assert!((r.volume_ml - 33.5103).abs() < 0.05);
        assert!(r.psa_density.unwrap() > 0.19);
        assert_eq!(r.flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn ctr_classifies_normal_and_cardiomegaly() {
        assert_eq!(compute_ctr(130.0, 290.0).unwrap().flag, ClinicalFlag::Normal);
        assert_eq!(compute_ctr(175.0, 290.0).unwrap().flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn ortho_lld_hka_bohler_thresholds() {
        let lld = compute_lld(420.0, 350.0, 435.0, 360.0).unwrap();
        assert!((lld.diff_mm - 25.0).abs() < 1e-6);
        assert_eq!(lld.shorter_side, "Right shorter");
        assert_eq!(lld.flag, ClinicalFlag::Abnormal);

        assert_eq!(compute_hka("Left", 179.5).unwrap().flag, ClinicalFlag::Normal);
        assert_eq!(compute_hka("Left", 172.0).unwrap().flag, ClinicalFlag::Abnormal);
        assert_eq!(compute_bohler("Right", 28.0).unwrap().flag, ClinicalFlag::Normal);
        assert_eq!(compute_bohler("Right", 12.0).unwrap().flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn coronary_calcium_cac_drs_grading() {
        let z = compute_coronary_calcium(0.0, 0.0, 0.0, 0.0);
        assert_eq!(z.cac_drs, "CAC-DRS A0");
        assert_eq!(z.flag, ClinicalFlag::Normal);

        let sev = compute_coronary_calcium(45.0, 210.0, 80.0, 120.0);
        assert!((sev.total_agatston - 455.0).abs() < 1e-6);
        assert_eq!(sev.vessels_involved, 4);
        assert_eq!(sev.cac_drs, "CAC-DRS A3/N4");
        assert_eq!(sev.flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn qca_stenosis_percent_ds_and_as() {
        // RVD = 3.0 mm, MLD = 0.9 mm -> 70% DS, 91% AS
        let r = compute_qca("Proximal LAD", 3.2, 2.8, 0.9, 16.0, Some(78.0)).unwrap();
        assert!((r.rvd_mm - 3.0).abs() < 1e-6);
        assert!((r.pct_ds - 70.0).abs() < 1e-6);
        assert!((r.pct_as - 91.0).abs() < 1e-6);
        assert_eq!(r.flag, ClinicalFlag::Abnormal);
        assert!(r.bifurcation_note.unwrap().contains("70"));
    }
}

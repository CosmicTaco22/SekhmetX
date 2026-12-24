// SPDX-License-Identifier: LGPL-3.0-or-later
//! Structured Prostate PI-RADS v2.1 & Pulmonary Nodule Fleischner 2017 / Lung-RADS v2022 calculators.
//!
//! Literature references:
//! - Turkbey B, Rosenkrantz AB, Haider MA et al. Prostate Imaging Reporting and Data System
//!   Version 2.1: 2019 Update of PI-RADS Version 2 (*Eur Urol* 2019; 76(3):340–351).
//! - MacMahon H, Naidich DP, Goo JM et al. Guidelines for Management of Incidental Pulmonary
//!   Nodules Detected on CT Images: From the Fleischner Society 2017 (*Radiology* 2017; 284:228–243).
//! - Christensen J et al. ACR Lung-RADS v2022: Assessment Categories and Management Recommendations
//!   (*JACR* 2024; 21:473–488).

#![allow(dead_code)]

use super::guided_measurements::ClinicalFlag;

// ──────────────────────────────────────────────────────────────────────────────
// 1. Prostate MRI — PI-RADS v2.1
// ──────────────────────────────────────────────────────────────────────────────

/// Prostate anatomical zone determining dominant sequence in PI-RADS v2.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProstateZone {
    /// Peripheral Zone (DWI dominant; DCE+ upgrades DWI 3 -> PI-RADS 4).
    #[default]
    PeripheralZone,
    /// Transition Zone (T2W dominant; DWI >= 4 upgrades T2W 2 -> 3, DWI 5 upgrades T2W 3 -> 4).
    TransitionZone,
    /// Anterior Fibromuscular Stroma (evaluated using the adjacent zone's criteria, T2W/DWI).
    AnteriorFibromuscularStroma,
}

impl ProstateZone {
    pub const ALL: [Self; 3] = [
        Self::PeripheralZone,
        Self::TransitionZone,
        Self::AnteriorFibromuscularStroma,
    ];

    pub fn short_label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::PeripheralZone, false) => "Peripheral Zone (PZ)",
            (Self::PeripheralZone, true) => "Zona periférica (ZP)",
            (Self::TransitionZone, false) => "Transition Zone (TZ)",
            (Self::TransitionZone, true) => "Zona transicional (ZT)",
            (Self::AnteriorFibromuscularStroma, false) => "Anterior Stroma (AFS)",
            (Self::AnteriorFibromuscularStroma, true) => "Estroma anterior (EFA)",
        }
    }
}

/// Prostate craniocaudal level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProstateLevel {
    Base,
    #[default]
    Midgland,
    Apex,
}

impl ProstateLevel {
    pub const ALL: [Self; 3] = [Self::Base, Self::Midgland, Self::Apex];

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Base, false) => "Base",
            (Self::Base, true) => "Base",
            (Self::Midgland, false) => "Midgland",
            (Self::Midgland, true) => "Tercio medio",
            (Self::Apex, false) => "Apex",
            (Self::Apex, true) => "Ápex",
        }
    }
}

/// Prostate laterality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProstateSide {
    #[default]
    Right,
    Left,
    Midline,
}

impl ProstateSide {
    pub const ALL: [Self; 3] = [Self::Right, Self::Left, Self::Midline];

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Right, false) => "Right",
            (Self::Right, true) => "Derecha",
            (Self::Left, false) => "Left",
            (Self::Left, true) => "Izquierda",
            (Self::Midline, false) => "Midline",
            (Self::Midline, true) => "Línea media",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PiRadsInput {
    pub zone: ProstateZone,
    pub level: ProstateLevel,
    pub side: ProstateSide,
    /// T2W score `1..=5`.
    pub t2w_score: u8,
    /// DWI/ADC score `1..=5`.
    pub dwi_score: u8,
    /// Dynamic contrast enhancement positive (`true` = focal early enhancement).
    pub dce_positive: bool,
    /// Lesion longest diameter in mm (`>= 15 mm` or EPE qualifies for score 5).
    pub lesion_mm: f64,
    /// Definite extraprostatic extension / invasive behaviour.
    pub epe: bool,
    /// Gland dimensions (mm) for ellipsoid volume `0.52 × W × H × L / 1000`.
    pub gland_w_mm: f64,
    pub gland_h_mm: f64,
    pub gland_l_mm: f64,
    /// Serum PSA (ng/mL), optional (`<= 0` omitted).
    pub psa_ng_ml: f64,
}

impl Default for PiRadsInput {
    fn default() -> Self {
        Self {
            zone: ProstateZone::PeripheralZone,
            level: ProstateLevel::Midgland,
            side: ProstateSide::Right,
            t2w_score: 3,
            dwi_score: 3,
            dce_positive: true,
            lesion_mm: 11.0,
            epe: false,
            gland_w_mm: 48.0,
            gland_h_mm: 36.0,
            gland_l_mm: 44.0,
            psa_ng_ml: 6.8,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PiRadsResult {
    pub category: u8,
    pub upgraded_by_secondary: bool,
    pub gland_volume_ml: Option<f64>,
    pub psa_density: Option<f64>,
    pub flag: ClinicalFlag,
    pub summary_en: String,
    pub summary_es: String,
}

/// Evaluates ACR PI-RADS v2.1 overall assessment category, gland volume, and PSA density.
pub fn compute_pirads_v21(input: &PiRadsInput) -> PiRadsResult {
    let t2 = input.t2w_score.clamp(1, 5);
    let dwi = input.dwi_score.clamp(1, 5);
    let mut upgraded = false;

    let mut category = match input.zone {
        ProstateZone::PeripheralZone => {
            if dwi == 3 && input.dce_positive {
                upgraded = true;
                4
            } else {
                dwi
            }
        }
        ProstateZone::TransitionZone | ProstateZone::AnteriorFibromuscularStroma => {
            if t2 == 2 && dwi >= 4 {
                upgraded = true;
                3
            } else if t2 == 3 && dwi == 5 {
                upgraded = true;
                4
            } else {
                t2
            }
        }
    };

    // Size >= 15 mm or definite EPE upgrades a score-4 lesion to PI-RADS 5.
    if category == 4 && (input.lesion_mm >= 15.0 || input.epe) {
        category = 5;
    }

    let gland_volume_ml = if input.gland_w_mm > 0.0 && input.gland_h_mm > 0.0 && input.gland_l_mm > 0.0 {
        Some(0.52 * input.gland_w_mm * input.gland_h_mm * input.gland_l_mm / 1000.0)
    } else {
        None
    };
    let psa_density = gland_volume_ml.and_then(|v| {
        if input.psa_ng_ml > 0.0 && v > 0.1 {
            Some(input.psa_ng_ml / v)
        } else {
            None
        }
    });

    let (risk_en, risk_es, flag) = match category {
        1 => (
            "Very low (clinically significant cancer highly unlikely)",
            "Muy bajo (cáncer clínicamente significativo altamente improbable)",
            ClinicalFlag::Normal,
        ),
        2 => (
            "Low (clinically significant cancer unlikely)",
            "Bajo (cáncer clínicamente significativo improbable)",
            ClinicalFlag::Normal,
        ),
        3 => (
            "Intermediate / Equivocal (clinically significant cancer equivocal)",
            "Intermedio / Equívoco (presencia de cáncer significativo equívoca)",
            ClinicalFlag::Borderline,
        ),
        4 => (
            "High (clinically significant cancer likely)",
            "Alto (cáncer clínicamente significativo probable)",
            ClinicalFlag::Abnormal,
        ),
        _ => (
            "Very high (clinically significant cancer highly likely)",
            "Muy alto (cáncer clínicamente significativo altamente probable)",
            ClinicalFlag::Abnormal,
        ),
    };

    let vol_en = match (gland_volume_ml, psa_density) {
        (Some(v), Some(d)) => format!(
            " Prostate volume: {:.1} mL; PSA density: {:.2} ng/mL/cm³{}.",
            v,
            d,
            if d >= 0.15 { " (elevated ≥0.15)" } else { "" }
        ),
        (Some(v), None) => format!(" Prostate volume: {:.1} mL.", v),
        _ => String::new(),
    };
    let vol_es = match (gland_volume_ml, psa_density) {
        (Some(v), Some(d)) => format!(
            " Volumen prostático: {:.1} mL; densidad de PSA: {:.2} ng/mL/cm³{}.",
            v,
            d,
            if d >= 0.15 { " (elevada ≥0,15)" } else { "" }
        ),
        (Some(v), None) => format!(" Volumen prostático: {:.1} mL.", v),
        _ => String::new(),
    };

    let epe_en = if input.epe { "; definite EPE/invasion" } else { "" };
    let epe_es = if input.epe { "; extensión extraprostática/invasión" } else { "" };

    let summary_en = format!(
        "PI-RADS v2.1 Category {}: {} — {} {} {}, {:.1} mm (T2W {}, DWI {}, DCE {}{}).{}",
        category,
        risk_en,
        input.side.label(false),
        input.level.label(false),
        input.zone.short_label(false),
        input.lesion_mm,
        t2,
        dwi,
        if input.dce_positive { "+" } else { "-" },
        epe_en,
        vol_en
    );
    let summary_es = format!(
        "PI-RADS v2.1 Categoría {}: {} — {} {}, {}, {:.1} mm (T2 {}, DWI {}, DCE {}{}).{}",
        category,
        risk_es,
        input.zone.short_label(true),
        input.side.label(true),
        input.level.label(true),
        input.lesion_mm,
        t2,
        dwi,
        if input.dce_positive { "+" } else { "-" },
        epe_es,
        vol_es
    );

    PiRadsResult {
        category,
        upgraded_by_secondary: upgraded,
        gland_volume_ml,
        psa_density,
        flag,
        summary_en,
        summary_es,
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// 2. Pulmonary Nodule Workup — Fleischner 2017 & ACR Lung-RADS v2022
// ──────────────────────────────────────────────────────────────────────────────

/// Pulmonary nodule attenuation type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoduleAttenuation {
    #[default]
    Solid,
    PartSolid,
    PureGroundGlass,
}

impl NoduleAttenuation {
    pub const ALL: [Self; 3] = [Self::Solid, Self::PartSolid, Self::PureGroundGlass];

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Solid, false) => "Solid",
            (Self::Solid, true) => "Sólido",
            (Self::PartSolid, false) => "Part-solid",
            (Self::PartSolid, true) => "Subsólido (mixto)",
            (Self::PureGroundGlass, false) => "Pure ground-glass (GGN)",
            (Self::PureGroundGlass, true) => "Vidrio deslustrado puro",
        }
    }
}

/// Guideline context for pulmonary nodule evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoduleGuideline {
    /// Incidental CT nodule in adults ≥35 y without known cancer (Fleischner 2017).
    #[default]
    Fleischner2017,
    /// Low-dose CT lung cancer screening (ACR Lung-RADS v2022).
    LungRads2022,
}

#[derive(Debug, Clone)]
pub struct LungNoduleInput {
    pub guideline: NoduleGuideline,
    pub attenuation: NoduleAttenuation,
    /// Long-axis diameter (mm) on axial lung window.
    pub long_mm: f64,
    /// Short-axis diameter (mm) perpendicular to long axis.
    pub short_mm: f64,
    /// Solid component mean diameter (mm) for part-solid nodules.
    pub solid_component_mm: f64,
    pub multiple_nodules: bool,
    /// High clinical/morphologic risk (Fleischner: smoking/upper lobe/spiculation).
    pub high_risk: bool,
    /// Suspicious morphology / additional features (spiculation, lymphadenopathy -> Lung-RADS 4X).
    pub suspicious_features: bool,
    /// Optional prior mean diameter (mm) & interval (days) for Volume Doubling Time (VDT).
    pub prior_mean_mm: f64,
    pub interval_days: f64,
}

impl Default for LungNoduleInput {
    fn default() -> Self {
        Self {
            guideline: NoduleGuideline::LungRads2022,
            attenuation: NoduleAttenuation::Solid,
            long_mm: 9.0,
            short_mm: 7.0,
            solid_component_mm: 0.0,
            multiple_nodules: false,
            high_risk: true,
            suspicious_features: false,
            prior_mean_mm: 0.0,
            interval_days: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LungNoduleResult {
    pub mean_diameter_mm: f64,
    pub est_volume_mm3: f64,
    /// Volume doubling time in days (computed if prior diameter and interval provided and grown).
    pub vdt_days: Option<f64>,
    pub category_code: String,
    pub flag: ClinicalFlag,
    pub recommendation_en: String,
    pub recommendation_es: String,
    pub summary_en: String,
    pub summary_es: String,
}

/// Evaluates a pulmonary nodule per Fleischner Society 2017 or ACR Lung-RADS v2022.
pub fn compute_lung_nodule_workup(input: &LungNoduleInput) -> Option<LungNoduleResult> {
    if !input.long_mm.is_finite()
        || !input.short_mm.is_finite()
        || input.long_mm <= 0.0
        || input.short_mm <= 0.0
    {
        return None;
    }
    let mean_mm = 0.5 * (input.long_mm + input.short_mm);
    let est_vol = (std::f64::consts::PI / 6.0) * mean_mm.powi(3);
    let vdt_days = if input.prior_mean_mm > 0.5 && input.interval_days > 1.0 && mean_mm > input.prior_mean_mm {
        let v0 = (std::f64::consts::PI / 6.0) * input.prior_mean_mm.powi(3);
        let ratio = est_vol / v0;
        if ratio > 1.001 {
            Some((input.interval_days * std::f64::consts::LN_2) / ratio.ln())
        } else {
            None
        }
    } else {
        None
    };
    let fast_growth = vdt_days.is_some_and(|d| d < 400.0);

    let (cat, flag, rec_en, rec_es) = match input.guideline {
        NoduleGuideline::LungRads2022 => {
            let (base_cat, base_flag, r_en, r_es) = match input.attenuation {
                NoduleAttenuation::Solid => {
                    if mean_mm < 6.0 && !fast_growth {
                        ("2", ClinicalFlag::Normal, "Continue annual LDCT screening in 12 months.", "Continuar tamizaje anual con TC de baja dosis en 12 meses.")
                    } else if mean_mm < 8.0 && !fast_growth {
                        ("3", ClinicalFlag::Borderline, "6-month follow-up LDCT.", "Control con TC de baja dosis en 6 meses.")
                    } else if mean_mm < 15.0 {
                        ("4A", ClinicalFlag::Abnormal, "3-month LDCT; PET/CT may be considered if solid component ≥8 mm.", "TC de baja dosis en 3 meses; considerar PET/TC si componente sólido ≥8 mm.")
                    } else {
                        ("4B", ClinicalFlag::Abnormal, "Diagnostic chest CT with/without contrast, PET/CT, and/or tissue sampling.", "TC torácica diagnóstica, PET/TC y/o biopsia según probabilidad clínica.")
                    }
                }
                NoduleAttenuation::PartSolid => {
                    let sol = input.solid_component_mm.max(0.0);
                    if mean_mm < 6.0 {
                        ("2", ClinicalFlag::Normal, "Continue annual LDCT screening in 12 months.", "Continuar tamizaje anual con TC de baja dosis en 12 meses.")
                    } else if sol < 6.0 {
                        ("3", ClinicalFlag::Borderline, "6-month follow-up LDCT.", "Control con TC de baja dosis en 6 meses.")
                    } else if sol < 8.0 {
                        ("4A", ClinicalFlag::Abnormal, "3-month LDCT; PET/CT if solid component ≥8 mm.", "TC de baja dosis en 3 meses; PET/TC si componente sólido ≥8 mm.")
                    } else {
                        ("4B", ClinicalFlag::Abnormal, "Diagnostic chest CT, PET/CT, and/or tissue sampling.", "TC torácica diagnóstica, PET/TC y/o biopsia.")
                    }
                }
                NoduleAttenuation::PureGroundGlass => {
                    if mean_mm < 30.0 && !fast_growth {
                        ("2", ClinicalFlag::Normal, "Continue annual LDCT screening in 12 months.", "Continuar tamizaje anual con TC de baja dosis en 12 meses.")
                    } else {
                        ("3", ClinicalFlag::Borderline, "6-month follow-up LDCT.", "Control con TC de baja dosis en 6 meses.")
                    }
                }
            };
            if input.suspicious_features && matches!(base_cat, "3" | "4A" | "4B") {
                (
                    "Lung-RADS 4X".to_string(),
                    ClinicalFlag::Abnormal,
                    "Additional suspicious features: diagnostic chest CT, PET/CT, and/or tissue sampling.",
                    "Rasgos sospechosos adicionales: TC diagnóstica, PET/TC y/o muestreo tisular.",
                )
            } else {
                (format!("Lung-RADS {base_cat}"), base_flag, r_en, r_es)
            }
        }
        NoduleGuideline::Fleischner2017 => match input.attenuation {
            NoduleAttenuation::Solid => {
                if mean_mm < 6.0 {
                    if input.high_risk {
                        ("Fleischner <6 mm (High Risk)".into(), ClinicalFlag::Normal, "Optional CT at 12 months.", "TC opcional a los 12 meses.")
                    } else {
                        ("Fleischner <6 mm (Low Risk)".into(), ClinicalFlag::Normal, "No routine follow-up.", "No requiere seguimiento de rutina.")
                    }
                } else if mean_mm <= 8.0 {
                    if input.multiple_nodules {
                        ("Fleischner 6–8 mm (Multiple)".into(), ClinicalFlag::Borderline, "CT at 3–6 months, then consider CT at 18–24 months.", "TC a los 3–6 meses; luego considerar a los 18–24 meses.")
                    } else if input.high_risk {
                        ("Fleischner 6–8 mm (High Risk)".into(), ClinicalFlag::Borderline, "CT at 6–12 months, then CT at 18–24 months.", "TC a los 6–12 meses y luego a los 18–24 meses.")
                    } else {
                        ("Fleischner 6–8 mm (Low Risk)".into(), ClinicalFlag::Borderline, "CT at 6–12 months, then consider CT at 18–24 months.", "TC a los 6–12 meses; luego considerar a los 18–24 meses.")
                    }
                } else {
                    ("Fleischner >8 mm".into(), ClinicalFlag::Abnormal, "Consider CT at 3 months, PET/CT, or tissue sampling.", "Considerar TC a los 3 meses, PET/TC o biopsia.")
                }
            }
            NoduleAttenuation::PartSolid => {
                if mean_mm < 6.0 {
                    ("Fleischner Part-Solid <6 mm".into(), ClinicalFlag::Normal, "No routine follow-up.", "No requiere seguimiento de rutina.")
                } else if input.solid_component_mm >= 6.0 {
                    ("Fleischner Part-Solid (Solid ≥6 mm)".into(), ClinicalFlag::Abnormal, "CT at 3–6 months to confirm persistence; highly suspicious — consider PET/CT or biopsy.", "TC a los 3–6 meses para confirmar persistencia; altamente sospechoso, considerar PET/TC o biopsia.")
                } else {
                    ("Fleischner Part-Solid ≥6 mm".into(), ClinicalFlag::Borderline, "CT at 3–6 months to confirm persistence; if unchanged and solid <6 mm, annual CT for 5 years.", "TC a los 3–6 meses para confirmar persistencia; si estable con sólido <6 mm, TC anual por 5 años.")
                }
            }
            NoduleAttenuation::PureGroundGlass => {
                if mean_mm < 6.0 {
                    ("Fleischner GGN <6 mm".into(), ClinicalFlag::Normal, "No routine follow-up.", "No requiere seguimiento de rutina.")
                } else {
                    ("Fleischner GGN ≥6 mm".into(), ClinicalFlag::Borderline, "CT at 6–12 months to confirm persistence, then CT every 2 years until 5 years.", "TC a los 6–12 meses para confirmar persistencia y luego cada 2 años hasta completar 5 años.")
                }
            }
        },
    };

    let vdt_en = vdt_days
        .map(|d| format!("; VDT {:.0} d{}", d, if d < 400.0 { " (rapid <400 d)" } else { "" }))
        .unwrap_or_default();
    let vdt_es = vdt_days
        .map(|d| format!("; VDT {:.0} d{}", d, if d < 400.0 { " (rápido <400 d)" } else { "" }))
        .unwrap_or_default();

    let summary_en = format!(
        "{}: {} nodule, mean {:.1} mm ({:.1} × {:.1} mm; est. vol {:.0} mm³{}). Recommendation: {}",
        cat,
        input.attenuation.label(false),
        mean_mm,
        input.long_mm,
        input.short_mm,
        est_vol,
        vdt_en,
        rec_en
    );
    let summary_es = format!(
        "{}: nódulo {}, diámetro medio {:.1} mm ({:.1} × {:.1} mm; vol. est. {:.0} mm³{}). Recomendación: {}",
        cat,
        input.attenuation.label(true),
        mean_mm,
        input.long_mm,
        input.short_mm,
        est_vol,
        vdt_es,
        rec_es
    );

    Some(LungNoduleResult {
        mean_diameter_mm: mean_mm,
        est_volume_mm3: est_vol,
        vdt_days,
        category_code: cat,
        flag,
        recommendation_en: rec_en.to_string(),
        recommendation_es: rec_es.to_string(),
        summary_en,
        summary_es,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pirads_v21_pz_dce_and_tz_dwi_upgrade_rules_match_acr() {
        // PZ: DWI 3 + DCE+ -> PI-RADS 4
        let pz = compute_pirads_v21(&PiRadsInput {
            zone: ProstateZone::PeripheralZone,
            t2w_score: 2,
            dwi_score: 3,
            dce_positive: true,
            lesion_mm: 10.0,
            ..Default::default()
        });
        assert_eq!(pz.category, 4);
        assert!(pz.upgraded_by_secondary);

        // TZ: T2W 2 + DWI 4 -> upgraded to PI-RADS 3
        let tz3 = compute_pirads_v21(&PiRadsInput {
            zone: ProstateZone::TransitionZone,
            t2w_score: 2,
            dwi_score: 4,
            dce_positive: false,
            lesion_mm: 9.0,
            ..Default::default()
        });
        assert_eq!(tz3.category, 3);
        assert!(tz3.upgraded_by_secondary);

        // Size >= 15 mm upgrades 4 -> 5
        let pz5 = compute_pirads_v21(&PiRadsInput {
            zone: ProstateZone::PeripheralZone,
            t2w_score: 4,
            dwi_score: 4,
            dce_positive: true,
            lesion_mm: 16.0,
            ..Default::default()
        });
        assert_eq!(pz5.category, 5);
    }

    #[test]
    fn lung_rads_2022_and_fleischner_2017_match_published_thresholds() {
        let lr4a = compute_lung_nodule_workup(&LungNoduleInput {
            guideline: NoduleGuideline::LungRads2022,
            attenuation: NoduleAttenuation::Solid,
            long_mm: 11.0,
            short_mm: 9.0,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(lr4a.category_code, "Lung-RADS 4A");
        assert!((lr4a.mean_diameter_mm - 10.0).abs() < 1e-6);

        let lr4x = compute_lung_nodule_workup(&LungNoduleInput {
            guideline: NoduleGuideline::LungRads2022,
            attenuation: NoduleAttenuation::Solid,
            long_mm: 11.0,
            short_mm: 9.0,
            suspicious_features: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(lr4x.category_code, "Lung-RADS 4X");

        let fl_low = compute_lung_nodule_workup(&LungNoduleInput {
            guideline: NoduleGuideline::Fleischner2017,
            attenuation: NoduleAttenuation::Solid,
            long_mm: 5.0,
            short_mm: 4.0,
            high_risk: false,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(fl_low.flag, ClinicalFlag::Normal);
    }
}

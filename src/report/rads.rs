// SPDX-License-Identifier: LGPL-3.0-or-later
//! ACR structured radiology scoring systems for the Report Editor (`0.9.49`):
//! - ACR BI-RADS (5th Edition): categories 0, 1, 2, 3, 4A, 4B, 4C, 5, 6
//! - ACR LI-RADS (v2018 CT/MRI): LR-NC, LR-1..LR-5, LR-M, LR-TIV
//! - ACR TI-RADS (2017): 5-feature point calculator (TR1–TR5) with nodule-size FNA/follow-up cutoffs
//!
//! Literature references:
//! - ACR BI-RADS Atlas, 5th Edition (2013).
//! - ACR LI-RADS CT/MRI v2018 Core.
//! - Tessler FN et al. ACR Thyroid Imaging, Reporting and Data System (TI-RADS): White Paper (*JACR* 2017).

/// Active RADS scoring system in the Report Editor picker.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RadsSystem {
    #[default]
    BiRads,
    LiRads,
    TiRads,
}

impl RadsSystem {
    pub const ALL: [Self; 3] = [Self::BiRads, Self::LiRads, Self::TiRads];

    pub fn label(self) -> &'static str {
        match self {
            Self::BiRads => "BI-RADS",
            Self::LiRads => "LI-RADS",
            Self::TiRads => "TI-RADS",
        }
    }
}

/// Static catalog entry for a BI-RADS or LI-RADS category.
#[derive(Debug, Clone, Copy)]
pub struct RadsEntry {
    pub code: &'static str,
    pub title_en: &'static str,
    pub title_es: &'static str,
    pub action_en: &'static str,
    pub action_es: &'static str,
}

impl RadsEntry {
    pub fn format_markdown(self, es: bool) -> String {
        if es {
            format!("**{}:** {}. Conducta: {}.", self.code, self.title_es, self.action_es)
        } else {
            format!("**{}:** {}. Management: {}.", self.code, self.title_en, self.action_en)
        }
    }
}

pub const BIRADS_ENTRIES: &[RadsEntry] = &[
    RadsEntry {
        code: "BI-RADS 0",
        title_en: "Incomplete — Need additional imaging evaluation and/or prior exams",
        title_es: "Incompleto — Requiere evaluación adicional por imagen y/o estudios previos",
        action_en: "Recall for additional imaging and/or comparison with priors",
        action_es: "Recitar para proyecciones adicionales y/o comparación con previos",
    },
    RadsEntry {
        code: "BI-RADS 1",
        title_en: "Negative (0% malignancy likelihood)",
        title_es: "Negativo (0% probabilidad de malignidad)",
        action_en: "Routine screening",
        action_es: "Tamizaje de rutina",
    },
    RadsEntry {
        code: "BI-RADS 2",
        title_en: "Benign finding (0% malignancy likelihood)",
        title_es: "Hallazgo benigno (0% probabilidad de malignidad)",
        action_en: "Routine screening",
        action_es: "Tamizaje de rutina",
    },
    RadsEntry {
        code: "BI-RADS 3",
        title_en: "Probably benign (≤2% malignancy likelihood)",
        title_es: "Probablemente benigno (≤2% probabilidad de malignidad)",
        action_en: "Short-interval follow-up (6 months)",
        action_es: "Control a corto intervalo (6 meses)",
    },
    RadsEntry {
        code: "BI-RADS 4A",
        title_en: "Low suspicion for malignancy (>2% to ≤10%)",
        title_es: "Sospecha baja de malignidad (>2% a ≤10%)",
        action_en: "Tissue diagnosis (biopsy)",
        action_es: "Diagnóstico histológico (biopsia)",
    },
    RadsEntry {
        code: "BI-RADS 4B",
        title_en: "Moderate suspicion for malignancy (>10% to ≤50%)",
        title_es: "Sospecha moderada de malignidad (>10% a ≤50%)",
        action_en: "Tissue diagnosis (biopsy)",
        action_es: "Diagnóstico histológico (biopsia)",
    },
    RadsEntry {
        code: "BI-RADS 4C",
        title_en: "High suspicion for malignancy (>50% to <95%)",
        title_es: "Sospecha alta de malignidad (>50% a <95%)",
        action_en: "Tissue diagnosis (biopsy)",
        action_es: "Diagnóstico histológico (biopsia)",
    },
    RadsEntry {
        code: "BI-RADS 5",
        title_en: "Highly suggestive of malignancy (≥95%)",
        title_es: "Altamente sugestivo de malignidad (≥95%)",
        action_en: "Tissue diagnosis (biopsy) and appropriate oncologic action",
        action_es: "Diagnóstico histológico (biopsia) y conducta oncológica apropiada",
    },
    RadsEntry {
        code: "BI-RADS 6",
        title_en: "Known biopsy-proven malignancy",
        title_es: "Malignidad conocida confirmada por biopsia",
        action_en: "Surgical/oncologic management as clinically appropriate",
        action_es: "Manejo quirúrgico/oncológico según indicación clínica",
    },
];

pub const LIRADS_ENTRIES: &[RadsEntry] = &[
    RadsEntry {
        code: "LR-NC",
        title_en: "Not categorizable due to image omission or degradation",
        title_es: "No categorizable por omisión o degradación de imagen",
        action_en: "Repeat or alternative diagnostic imaging within ≤3 months",
        action_es: "Repetir o realizar imagen diagnóstica alternativa en ≤3 meses",
    },
    RadsEntry {
        code: "LR-1",
        title_en: "Definitely benign",
        title_es: "Definitivamente benigno",
        action_en: "Return to routine surveillance (6 months)",
        action_es: "Volver a vigilancia de rutina (6 meses)",
    },
    RadsEntry {
        code: "LR-2",
        title_en: "Probably benign",
        title_es: "Probablemente benigno",
        action_en: "Continue routine surveillance (6 months); consider repeat diagnostic imaging in ≤6 months",
        action_es: "Continuar vigilancia de rutina (6 meses); considerar control diagnóstico en ≤6 meses",
    },
    RadsEntry {
        code: "LR-3",
        title_en: "Intermediate probability of malignancy",
        title_es: "Probabilidad intermedia de malignidad",
        action_en: "Repeat or alternative diagnostic imaging in 3–6 months",
        action_es: "Repetir o imagen diagnóstica alternativa en 3–6 meses",
    },
    RadsEntry {
        code: "LR-4",
        title_en: "Probably HCC",
        title_es: "Probablemente CHC",
        action_en: "Multidisciplinary discussion (biopsy, repeat imaging in ≤3 months, or presumptive treatment)",
        action_es: "Discusión multidisciplinaria (biopsia, control en ≤3 meses o tratamiento presuntivo)",
    },
    RadsEntry {
        code: "LR-5",
        title_en: "Definitely HCC",
        title_es: "Definitivamente CHC",
        action_en: "Multidisciplinary discussion for HCC staging and management (biopsy usually not required)",
        action_es: "Discusión multidisciplinaria para estadificación y manejo de CHC (habitualmente sin requerir biopsia)",
    },
    RadsEntry {
        code: "LR-M",
        title_en: "Probably or definitely malignant, not HCC specific",
        title_es: "Probable o definitivamente maligno, no específico de CHC",
        action_en: "Multidisciplinary discussion; biopsy is frequently indicated",
        action_es: "Discusión multidisciplinaria; frecuentemente indicada biopsia",
    },
    RadsEntry {
        code: "LR-TIV",
        title_en: "Definite tumor in vein",
        title_es: "Trombo tumoral venoso definitivo",
        action_en: "Multidisciplinary discussion; biopsy if needed to establish etiology",
        action_es: "Discusión multidisciplinaria; biopsia si se requiere definir etiología",
    },
];

/// ACR TI-RADS 2017 5-category thyroid nodule input.
#[derive(Debug, Clone, Copy)]
pub struct TiRadsInput {
    /// 0 = cystic/spongiform, 1 = mixed cystic/solid, 2 = solid/almost completely solid.
    pub composition_pts: u8,
    /// 0 = anechoic, 1 = hyper/isoechoic, 2 = hypoechoic, 3 = very hypoechoic.
    pub echogenicity_pts: u8,
    /// 0 = wider-than-tall, 3 = taller-than-wide.
    pub shape_pts: u8,
    /// 0 = smooth/ill-defined, 2 = lobulated/irregular, 3 = extrathyroidal extension.
    pub margin_pts: u8,
    /// 0 = none/comet-tail, 1 = macrocalcifications, 2 = rim calcifications, 3 = punctate echogenic foci.
    pub foci_pts: u8,
    /// Largest nodule diameter in cm.
    pub size_cm: f64,
}

impl Default for TiRadsInput {
    fn default() -> Self {
        Self {
            composition_pts: 2,
            echogenicity_pts: 2,
            shape_pts: 0,
            margin_pts: 0,
            foci_pts: 0,
            size_cm: 1.6,
        }
    }
}

/// Computed ACR TI-RADS level and published size-based recommendation.
#[derive(Debug, Clone)]
pub struct TiRadsResult {
    pub points: u8,
    pub level: &'static str,
    pub label_en: &'static str,
    pub label_es: &'static str,
    pub recommendation_en: &'static str,
    pub recommendation_es: &'static str,
}

impl TiRadsResult {
    pub fn format_markdown(&self, size_cm: f64, es: bool) -> String {
        if es {
            format!(
                "**ACR TI-RADS {} ({} pts, {:.1} cm):** {}. Recomendación: {}.",
                self.level, self.points, size_cm, self.label_es, self.recommendation_es
            )
        } else {
            format!(
                "**ACR TI-RADS {} ({} pts, {:.1} cm):** {}. Recommendation: {}.",
                self.level, self.points, size_cm, self.label_en, self.recommendation_en
            )
        }
    }
}

/// Computes ACR TI-RADS (2017) score, category (`TR1`–`TR5`), and nodule-size FNA/follow-up guidance.
pub fn compute_tirads(inp: TiRadsInput) -> TiRadsResult {
    let pts = inp.composition_pts + inp.echogenicity_pts + inp.shape_pts + inp.margin_pts + inp.foci_pts;
    let sz = inp.size_cm.max(0.0);

    match pts {
        0 => TiRadsResult {
            points: pts,
            level: "TR1",
            label_en: "Benign",
            label_es: "Benigno",
            recommendation_en: "No FNA or follow-up",
            recommendation_es: "No requiere PAAF ni seguimiento",
        },
        1..=2 => TiRadsResult {
            points: pts,
            level: "TR2",
            label_en: "Not suspicious",
            label_es: "No sospechoso",
            recommendation_en: "No FNA or follow-up",
            recommendation_es: "No requiere PAAF ni seguimiento",
        },
        3 => {
            let (rec_en, rec_es) = if sz >= 2.5 {
                ("FNA recommended (≥2.5 cm)", "PAAF recomendada (≥2.5 cm)")
            } else if sz >= 1.5 {
                ("Follow-up ultrasound (1, 3, 5 years; ≥1.5 cm)", "Seguimiento ecográfico (1, 3 y 5 años; ≥1.5 cm)")
            } else {
                ("No FNA or follow-up (<1.5 cm)", "Sin PAAF ni seguimiento (<1.5 cm)")
            };
            TiRadsResult {
                points: pts,
                level: "TR3",
                label_en: "Mildly suspicious",
                label_es: "Levemente sospechoso",
                recommendation_en: rec_en,
                recommendation_es: rec_es,
            }
        }
        4..=6 => {
            let (rec_en, rec_es) = if sz >= 1.5 {
                ("FNA recommended (≥1.5 cm)", "PAAF recomendada (≥1.5 cm)")
            } else if sz >= 1.0 {
                ("Follow-up ultrasound (1, 2, 3, 5 years; ≥1.0 cm)", "Seguimiento ecográfico (1, 2, 3 y 5 años; ≥1.0 cm)")
            } else {
                ("No FNA or follow-up (<1.0 cm)", "Sin PAAF ni seguimiento (<1.0 cm)")
            };
            TiRadsResult {
                points: pts,
                level: "TR4",
                label_en: "Moderately suspicious",
                label_es: "Moderadamente sospechoso",
                recommendation_en: rec_en,
                recommendation_es: rec_es,
            }
        }
        _ => {
            let (rec_en, rec_es) = if sz >= 1.0 {
                ("FNA recommended (≥1.0 cm)", "PAAF recomendada (≥1.0 cm)")
            } else if sz >= 0.5 {
                ("Annual follow-up ultrasound for 5 years (≥0.5 cm)", "Seguimiento ecográfico anual por 5 años (≥0.5 cm)")
            } else {
                ("No FNA or follow-up (<0.5 cm)", "Sin PAAF ni seguimiento (<0.5 cm)")
            };
            TiRadsResult {
                points: pts,
                level: "TR5",
                label_en: "Highly suspicious",
                label_es: "Altamente sospechoso",
                recommendation_en: rec_en,
                recommendation_es: rec_es,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tirads_computes_points_and_size_thresholds_per_acr_2017() {
        // Solid (2) + hypoechoic (2) = 4 pts => TR4; 1.6 cm => FNA recommended
        let r4 = compute_tirads(TiRadsInput {
            composition_pts: 2,
            echogenicity_pts: 2,
            shape_pts: 0,
            margin_pts: 0,
            foci_pts: 0,
            size_cm: 1.6,
        });
        assert_eq!(r4.points, 4);
        assert_eq!(r4.level, "TR4");
        assert!(r4.recommendation_en.contains("FNA"));

        // Solid (2) + very hypoechoic (3) + taller-than-wide (3) = 8 pts => TR5; 0.7 cm => Annual follow-up
        let r5 = compute_tirads(TiRadsInput {
            composition_pts: 2,
            echogenicity_pts: 3,
            shape_pts: 3,
            margin_pts: 0,
            foci_pts: 0,
            size_cm: 0.7,
        });
        assert_eq!(r5.level, "TR5");
        assert!(r5.recommendation_en.contains("Annual"));
    }

    #[test]
    fn birads_and_lirads_catalogs_format_clean_markdown() {
        assert_eq!(BIRADS_ENTRIES.len(), 9);
        assert_eq!(LIRADS_ENTRIES.len(), 8);
        let md = BIRADS_ENTRIES[5].format_markdown(false);
        assert!(md.starts_with("**BI-RADS 4B:**"));
        let lr = LIRADS_ENTRIES[5].format_markdown(true);
        assert!(lr.starts_with("**LR-5:**"));
    }
}

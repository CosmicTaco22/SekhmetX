// SPDX-License-Identifier: LGPL-3.0-or-later
//! Quantitative Nuclear Medicine Scintigraphy calculators (`0.9.49`):
//! - Diuretic Renogram (MAG3 / DTPA): split renal function, Tmax, and T1/2 obstruction grading
//! - Solid-Meal Gastric Emptying: geometric mean (`sqrt(Ant * Post)`) + Tc-99m decay correction
//! - Hepatobiliary HIDA: Gallbladder Ejection Fraction (GBEF)
//! - DMSA Renal Split Function & Thyroid Radioactive Iodine Uptake (RAIU)
//!
//! Literature references:
//! - Taylor AT et al. SNMMI/EANM Practice Guideline for Diuretic Renography (*J Nucl Med* 2018).
//! - Abell TL / Tougas G et al. Consensus Recommendations for Gastric Emptying Scintigraphy (*Am J Gastroenterol* / *J Nucl Med Technol* 2008).
//! - Tulchinsky M et al. SNMMI Practice Guideline for Hepatobiliary Scintigraphy (*J Nucl Med Technol* 2010).
//! - Piepsz A et al. EANM Guidelines for Tc-99m DMSA Scintigraphy (*EJNMMI* 2009).
//! - Balon HR et al. SNMMI Procedure Standard for Thyroid Uptake Measurement.

use super::guided_measurements::ClinicalFlag;

/// Tc-99m physical half-life in hours (6.0067 h ≈ 6.01 h).
pub const TC99M_HALF_LIFE_H: f64 = 6.01;

/// Sub-mode inside the Nuclear Medicine tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NucMedStudy {
    #[default]
    Renogram,
    GastricEmptying,
    HidaGbef,
    DmsaThyroid,
}

impl NucMedStudy {
    pub const ALL: [Self; 4] = [
        Self::Renogram,
        Self::GastricEmptying,
        Self::HidaGbef,
        Self::DmsaThyroid,
    ];

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Renogram, false) => "Renogram (MAG3/DTPA)",
            (Self::Renogram, true) => "Renograma (MAG3/DTPA)",
            (Self::GastricEmptying, false) => "Gastric Emptying",
            (Self::GastricEmptying, true) => "Vaciamiento gástrico",
            (Self::HidaGbef, false) => "HIDA (GBEF)",
            (Self::HidaGbef, true) => "HIDA (FEVB)",
            (Self::DmsaThyroid, false) => "DMSA & Thyroid RAIU",
            (Self::DmsaThyroid, true) => "DMSA y captación tiroidea",
        }
    }
}

/// Geometric mean of conjugate anterior and posterior counts: `sqrt(max(ant, 0) * max(post, 0))`.
pub fn geometric_mean(ant: f64, post: f64) -> f64 {
    (ant.max(0.0) * post.max(0.0)).sqrt()
}

/// Decay-corrects a count measured at `time_hours` back to `t = 0` for a given radionuclide half-life.
pub fn decay_correct(counts: f64, time_hours: f64, half_life_hours: f64) -> f64 {
    if half_life_hours <= 0.0 || time_hours <= 0.0 {
        return counts.max(0.0);
    }
    let lambda = std::f64::consts::LN_2 / half_life_hours;
    counts.max(0.0) * (lambda * time_hours).exp()
}

/// Renogram result (split function + T1/2 obstruction grading per SNMMI/EANM).
#[derive(Debug, Clone)]
pub struct RenogramResult {
    pub left_split_pct: f64,
    pub right_split_pct: f64,
    pub left_grade_en: &'static str,
    pub left_grade_es: &'static str,
    pub right_grade_en: &'static str,
    pub right_grade_es: &'static str,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

fn grade_t_half(t_half_min: f64) -> (&'static str, &'static str, ClinicalFlag) {
    if t_half_min < 10.0 {
        ("Non-obstructed (<10 min)", "No obstruido (<10 min)", ClinicalFlag::Normal)
    } else if t_half_min <= 20.0 {
        ("Indeterminate (10–20 min)", "Indeterminado (10–20 min)", ClinicalFlag::Borderline)
    } else {
        ("Obstructed (>20 min)", "Obstruido (>20 min)", ClinicalFlag::Abnormal)
    }
}

pub fn compute_renogram(
    left_uptake: f64,
    right_uptake: f64,
    left_tmax_min: f64,
    right_tmax_min: f64,
    left_t_half_min: f64,
    right_t_half_min: f64,
) -> Option<RenogramResult> {
    let total = left_uptake.max(0.0) + right_uptake.max(0.0);
    if total <= 0.0 {
        return None;
    }
    let left_split_pct = (left_uptake.max(0.0) / total) * 100.0;
    let right_split_pct = 100.0 - left_split_pct;
    let (lg_en, lg_es, lf) = grade_t_half(left_t_half_min);
    let (rg_en, rg_es, rf) = grade_t_half(right_t_half_min);

    let split_asym = !(45.0..=55.0).contains(&left_split_pct);
    let flag = if lf == ClinicalFlag::Abnormal || rf == ClinicalFlag::Abnormal {
        ClinicalFlag::Abnormal
    } else if lf == ClinicalFlag::Borderline || rf == ClinicalFlag::Borderline || split_asym {
        ClinicalFlag::Borderline
    } else {
        ClinicalFlag::Normal
    };

    let interpretation_en = format!(
        "Split function L {:.1}% / R {:.1}%. Left Tmax {:.1} min, T1/2 {:.1} min ({}); Right Tmax {:.1} min, T1/2 {:.1} min ({}).",
        left_split_pct, right_split_pct, left_tmax_min, left_t_half_min, lg_en, right_tmax_min, right_t_half_min, rg_en
    );
    let interpretation_es = format!(
        "Función diferencial I {:.1}% / D {:.1}%. Izquierdo Tmáx {:.1} min, T1/2 {:.1} min ({}); Derecho Tmáx {:.1} min, T1/2 {:.1} min ({}).",
        left_split_pct, right_split_pct, left_tmax_min, left_t_half_min, lg_es, right_tmax_min, right_t_half_min, rg_es
    );

    Some(RenogramResult {
        left_split_pct,
        right_split_pct,
        left_grade_en: lg_en,
        left_grade_es: lg_es,
        right_grade_en: rg_en,
        right_grade_es: rg_es,
        flag,
        interpretation_en,
        interpretation_es,
    })
}

/// Solid-meal gastric emptying result (Tougas / SNMMI consensus).
#[derive(Debug, Clone)]
pub struct GastricEmptyingResult {
    pub ret_1h_pct: f64,
    pub ret_2h_pct: f64,
    pub ret_4h_pct: f64,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

/// Computes decay-corrected geometric-mean gastric retention percentages at 1 h, 2 h, and 4 h.
/// `ant` and `post` hold `[0h, 1h, 2h, 4h]` counts.
pub fn compute_gastric_emptying(ant: [f64; 4], post: [f64; 4]) -> Option<GastricEmptyingResult> {
    let gm0 = geometric_mean(ant[0], post[0]);
    if gm0 <= 0.0 {
        return None;
    }
    let gm1 = decay_correct(geometric_mean(ant[1], post[1]), 1.0, TC99M_HALF_LIFE_H);
    let gm2 = decay_correct(geometric_mean(ant[2], post[2]), 2.0, TC99M_HALF_LIFE_H);
    let gm4 = decay_correct(geometric_mean(ant[3], post[3]), 4.0, TC99M_HALF_LIFE_H);

    let ret_1h_pct = (gm1 / gm0) * 100.0;
    let ret_2h_pct = (gm2 / gm0) * 100.0;
    let ret_4h_pct = (gm4 / gm0) * 100.0;

    let (flag, interpretation_en, interpretation_es) = if ret_4h_pct > 10.0 || ret_2h_pct > 60.0 {
        (
            ClinicalFlag::Abnormal,
            format!(
                "Delayed solid gastric emptying (retention 1 h {:.0}%, 2 h {:.0}% [>60%], 4 h {:.0}% [>10%]).",
                ret_1h_pct, ret_2h_pct, ret_4h_pct
            ),
            format!(
                "Vaciamiento gástrico de sólidos retrasado (retención 1 h {:.0}%, 2 h {:.0}% [>60%], 4 h {:.0}% [>10%]).",
                ret_1h_pct, ret_2h_pct, ret_4h_pct
            ),
        )
    } else if ret_1h_pct < 30.0 {
        (
            ClinicalFlag::Borderline,
            format!(
                "Rapid gastric emptying at 1 h (retention 1 h {:.0}% [<30%], 2 h {:.0}%, 4 h {:.0}%).",
                ret_1h_pct, ret_2h_pct, ret_4h_pct
            ),
            format!(
                "Vaciamiento gástrico acelerado a la 1 h (retención 1 h {:.0}% [<30%], 2 h {:.0}%, 4 h {:.0}%).",
                ret_1h_pct, ret_2h_pct, ret_4h_pct
            ),
        )
    } else {
        (
            ClinicalFlag::Normal,
            format!(
                "Normal solid gastric emptying (retention 1 h {:.0}%, 2 h {:.0}%, 4 h {:.0}%).",
                ret_1h_pct, ret_2h_pct, ret_4h_pct
            ),
            format!(
                "Vaciamiento gástrico de sólidos normal (retención 1 h {:.0}%, 2 h {:.0}%, 4 h {:.0}%).",
                ret_1h_pct, ret_2h_pct, ret_4h_pct
            ),
        )
    };

    Some(GastricEmptyingResult {
        ret_1h_pct,
        ret_2h_pct,
        ret_4h_pct,
        flag,
        interpretation_en,
        interpretation_es,
    })
}

/// HIDA Gallbladder Ejection Fraction result.
#[derive(Debug, Clone)]
pub struct HidaResult {
    pub gbef_pct: f64,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn compute_hida_gbef(gb_pre: f64, bg_pre: f64, gb_post: f64, bg_post: f64) -> Option<HidaResult> {
    let net_pre = (gb_pre - bg_pre).max(0.0);
    let net_post = (gb_post - bg_post).max(0.0);
    if net_pre <= 0.0 {
        return None;
    }
    let gbef_pct = ((net_pre - net_post) / net_pre) * 100.0;
    let (flag, interpretation_en, interpretation_es) = if gbef_pct < 35.0 {
        (
            ClinicalFlag::Abnormal,
            format!("Reduced GBEF ({:.1}%, cutoff ≥35%): consistent with biliary dyskinesia / impaired contraction.", gbef_pct),
            format!("FEVB disminuida ({:.1}%, umbral ≥35%): compatible con discinesia biliar / hipocontractilidad.", gbef_pct),
        )
    } else if gbef_pct < 38.0 {
        (
            ClinicalFlag::Borderline,
            format!("Borderline GBEF ({:.1}%; SNMMI CCK normal ≥38%).", gbef_pct),
            format!("FEVB limítrofe ({:.1}%; normal con CCK SNMMI ≥38%).", gbef_pct),
        )
    } else {
        (
            ClinicalFlag::Normal,
            format!("Normal gallbladder ejection fraction (GBEF {:.1}%).", gbef_pct),
            format!("Fracción de eyección vesicular normal (FEVB {:.1}%).", gbef_pct),
        )
    };

    Some(HidaResult {
        gbef_pct,
        flag,
        interpretation_en,
        interpretation_es,
    })
}

/// Combined DMSA geometric-mean split function & Thyroid RAIU result.
#[derive(Debug, Clone)]
pub struct DmsaThyroidResult {
    pub dmsa_left_pct: f64,
    pub dmsa_right_pct: f64,
    pub raiu_pct: Option<f64>,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

/// `dmsa_left`/`dmsa_right` hold `[anterior, posterior]` counts; `raiu` holds `[neck, thigh, standard, room_bg]`.
pub fn compute_dmsa_and_thyroid(
    dmsa_left: [f64; 2],
    dmsa_right: [f64; 2],
    raiu: [f64; 4],
) -> Option<DmsaThyroidResult> {
    let gm_l = geometric_mean(dmsa_left[0], dmsa_left[1]);
    let gm_r = geometric_mean(dmsa_right[0], dmsa_right[1]);
    let dmsa_tot = gm_l + gm_r;
    if dmsa_tot <= 0.0 {
        return None;
    }
    let dmsa_left_pct = (gm_l / dmsa_tot) * 100.0;
    let dmsa_right_pct = 100.0 - dmsa_left_pct;

    let [neck_counts, thigh_counts, standard_counts, room_bg_counts] = raiu;
    let std_net = standard_counts - room_bg_counts;
    let raiu_pct = if std_net > 0.0 {
        Some(((neck_counts - thigh_counts).max(0.0) / std_net) * 100.0)
    } else {
        None
    };

    let dmsa_abn = !(45.0..=55.0).contains(&dmsa_left_pct);
    let raiu_abn = raiu_pct.is_some_and(|r| !(10.0..=30.0).contains(&r));
    let flag = if dmsa_abn && raiu_abn {
        ClinicalFlag::Abnormal
    } else if dmsa_abn || raiu_abn {
        ClinicalFlag::Borderline
    } else {
        ClinicalFlag::Normal
    };

    let raiu_en = match raiu_pct {
        Some(r) if r > 30.0 => format!("Thyroid 24 h RAIU {:.1}% (elevated >30%).", r),
        Some(r) if r < 10.0 => format!("Thyroid 24 h RAIU {:.1}% (decreased <10%).", r),
        Some(r) => format!("Thyroid 24 h RAIU {:.1}% (normal 10–30%).", r),
        None => "Thyroid RAIU not computed.".into(),
    };
    let raiu_es = match raiu_pct {
        Some(r) if r > 30.0 => format!("Captación tiroidea 24 h {:.1}% (elevada >30%).", r),
        Some(r) if r < 10.0 => format!("Captación tiroidea 24 h {:.1}% (disminuida <10%).", r),
        Some(r) => format!("Captación tiroidea 24 h {:.1}% (normal 10–30%).", r),
        None => "Captación tiroidea no calculada.".into(),
    };

    let interpretation_en = format!(
        "DMSA geometric-mean split: L {:.1}% / R {:.1}% (normal 45–55%). {}",
        dmsa_left_pct, dmsa_right_pct, raiu_en
    );
    let interpretation_es = format!(
        "Función diferencial DMSA (media geométrica): I {:.1}% / D {:.1}% (normal 45–55%). {}",
        dmsa_left_pct, dmsa_right_pct, raiu_es
    );

    Some(DmsaThyroidResult {
        dmsa_left_pct,
        dmsa_right_pct,
        raiu_pct,
        flag,
        interpretation_en,
        interpretation_es,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gastric_emptying_applies_geometric_mean_and_tc99m_decay_correction() {
        // Decay factor at 4h for Tc-99m (T1/2 = 6.01h) is 2^(4/6.01) ≈ 1.5861
        // If measured GM at 4h is 100 vs baseline 1000, decay-corrected retention ≈ 15.86% (>10% delayed)
        let res = compute_gastric_emptying([1000.0, 600.0, 350.0, 100.0], [1000.0, 600.0, 350.0, 100.0]).unwrap();
        assert!((res.ret_4h_pct - 15.86).abs() < 0.15);
        assert_eq!(res.flag, ClinicalFlag::Abnormal);
    }

    #[test]
    fn renogram_hida_and_dmsa_raiu_match_snmmi_cutoffs() {
        let reno = compute_renogram(400.0, 600.0, 4.0, 6.0, 8.0, 25.0).unwrap();
        assert!((reno.left_split_pct - 40.0).abs() < 1e-6);
        assert_eq!(reno.flag, ClinicalFlag::Abnormal);

        let hida = compute_hida_gbef(1200.0, 200.0, 900.0, 200.0).unwrap();
        // Net pre = 1000, net post = 700 -> GBEF = 30% (< 35% abnormal)
        assert!((hida.gbef_pct - 30.0).abs() < 1e-6);
        assert_eq!(hida.flag, ClinicalFlag::Abnormal);

        let dt = compute_dmsa_and_thyroid([500.0, 500.0], [500.0, 500.0], [2600.0, 100.0, 10100.0, 100.0]).unwrap();
        assert!((dt.dmsa_left_pct - 50.0).abs() < 1e-6);
        assert!((dt.raiu_pct.unwrap() - 25.0).abs() < 1e-6);
        assert_eq!(dt.flag, ClinicalFlag::Normal);
    }
}

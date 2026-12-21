// SPDX-License-Identifier: LGPL-3.0-or-later
//! Quantitative MRI calculators (`0.9.49`):
//! - DWI / IVIM: mono-exponential ADC and simplified two-step IVIM (`D`, perfusion fraction `f`)
//! - DTI: Fractional Anisotropy (FA), Mean Diffusivity (MD), Axial (AD) and Radial (RD) diffusivity
//! - DSC Perfusion: rCBV, rCBF, MTT, and Tmax neuro-oncology & stroke thresholds
//!
//! Literature references:
//! - Le Bihan D et al. Intravoxel Incoherent Motion (IVIM), *Radiology* 1988; 168:497-505.
//! - Basser PJ, Pierpaoli C. Microstructural and physiological features of tissues elucidated by
//!   quantitative-diffusion-tensor MRI, *J Magn Reson B* 1996; 111(3):209-219.
//! - Law M et al. Glioma grading with DSC-MRI rCBV (>1.75 cutoff), *Radiology* 2008; 247:490-498.
//! - Albers GW et al. DEFUSE 3 (Tmax > 6 s critical hypoperfusion), *NEJM* 2018.

use super::guided_measurements::ClinicalFlag;

/// Active sub-mode inside the Quantitative MR tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MrQuantMode {
    #[default]
    DwiIvim,
    DtiTensor,
    DscPerfusion,
}

impl MrQuantMode {
    pub const ALL: [Self; 3] = [Self::DwiIvim, Self::DtiTensor, Self::DscPerfusion];

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::DwiIvim, false) => "DWI / IVIM (ADC, D, f)",
            (Self::DwiIvim, true) => "DWI / IVIM (ADC, D, f)",
            (Self::DtiTensor, false) => "DTI (FA, MD, AD, RD)",
            (Self::DtiTensor, true) => "DTI (FA, MD, AD, RD)",
            (Self::DscPerfusion, false) => "DSC Perfusion (rCBV, Tmax)",
            (Self::DscPerfusion, true) => "Perfusión DSC (rCBV, Tmáx)",
        }
    }
}

/// One `(b-value s/mm², signal)` diffusion measurement.
#[derive(Debug, Clone, Copy)]
pub struct DwiSample {
    pub b_value: f64,
    pub signal: f64,
}

/// Computed mono-exponential ADC and simplified IVIM result.
#[derive(Debug, Clone)]
pub struct DwiIvimResult {
    /// Apparent Diffusion Coefficient in `10^-3 mm²/s`.
    pub adc_e3: f64,
    /// IVIM true diffusion `D` in `10^-3 mm²/s` (fit on `b >= 200` when ≥2 high-b points exist).
    pub ivim_d_e3: Option<f64>,
    /// IVIM microvascular perfusion fraction `f` (%) estimated from high-b intercept vs `S(b=0)`.
    pub ivim_f_pct: Option<f64>,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

/// Log-linear ordinary least squares fit of `ln(S) = intercept - slope * b`.
/// Returns `(slope_in_mm2_per_s, exp(intercept))`.
fn log_linear_fit(pts: &[(f64, f64)]) -> Option<(f64, f64)> {
    let valid: Vec<(f64, f64)> = pts
        .iter()
        .copied()
        .filter(|&(b, s)| b.is_finite() && b >= 0.0 && s.is_finite() && s > 0.0)
        .collect();
    if valid.len() < 2 {
        return None;
    }
    let n = valid.len() as f64;
    let mean_b = valid.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y = valid.iter().map(|p| p.1.ln()).sum::<f64>() / n;
    let mut num = 0.0;
    let mut den = 0.0;
    for &(b, s) in &valid {
        let db = b - mean_b;
        num += db * (s.ln() - mean_y);
        den += db * db;
    }
    if den <= 1e-12 {
        return None;
    }
    let slope = -(num / den);
    let intercept = mean_y + slope * mean_b;
    Some((slope, intercept.exp()))
}

pub fn compute_dwi_ivim(samples: &[DwiSample]) -> Option<DwiIvimResult> {
    let pairs: Vec<(f64, f64)> = samples.iter().map(|s| (s.b_value, s.signal)).collect();
    let (adc_raw, _) = log_linear_fit(&pairs)?;
    let adc_e3 = (adc_raw * 1000.0).max(0.0);

    // Simplified IVIM (b >= 200 s/mm² asymptotic fit + b=0 reference)
    let s0 = samples
        .iter()
        .filter(|s| s.b_value <= 5.0 && s.signal > 0.0)
        .map(|s| s.signal)
        .next();
    let high_b: Vec<(f64, f64)> = pairs.iter().copied().filter(|&(b, _)| b >= 200.0).collect();
    let (ivim_d_e3, ivim_f_pct) = if let (Some(s0_val), Some((d_raw, s_int))) = (s0, log_linear_fit(&high_b)) {
        let f_pct = ((1.0 - (s_int / s0_val)) * 100.0).clamp(0.0, 99.0);
        (Some((d_raw * 1000.0).max(0.0)), Some(f_pct))
    } else {
        (None, None)
    };

    let (flag, desc_en, desc_es) = if adc_e3 < 0.80 {
        (
            ClinicalFlag::Abnormal,
            "Markedly restricted diffusion (high cellularity, acute ischemia, or abscess)",
            "Restricción marcada de la difusión (alta celularidad, isquemia aguda o absceso)",
        )
    } else if adc_e3 < 1.10 {
        (
            ClinicalFlag::Borderline,
            "Mildly restricted / intermediate diffusion",
            "Restricción leve / difusión intermedia",
        )
    } else {
        (
            ClinicalFlag::Normal,
            "Facilitated / non-restricted diffusion",
            "Difusión facilitada / sin restricción",
        )
    };

    let ivim_en = match (ivim_d_e3, ivim_f_pct) {
        (Some(d), Some(f)) => format!("; IVIM D = {:.2} ×10⁻³ mm²/s, perfusion fraction f = {:.1}%", d, f),
        _ => String::new(),
    };
    let ivim_es = match (ivim_d_e3, ivim_f_pct) {
        (Some(d), Some(f)) => format!("; IVIM D = {:.2} ×10⁻³ mm²/s, fracción de perfusión f = {:.1}%", d, f),
        _ => String::new(),
    };

    Some(DwiIvimResult {
        adc_e3,
        ivim_d_e3,
        ivim_f_pct,
        flag,
        interpretation_en: format!("ADC = {:.2} ×10⁻³ mm²/s{} — {}.", adc_e3, ivim_en, desc_en),
        interpretation_es: format!("ADC = {:.2} ×10⁻³ mm²/s{} — {}.", adc_e3, ivim_es, desc_es),
    })
}

/// DTI scalar invariants computed from eigenvalues `λ1 >= λ2 >= λ3` (in `10^-3 mm²/s`).
#[derive(Debug, Clone)]
pub struct DtiResult {
    pub fa: f64,
    pub md_e3: f64,
    pub ad_e3: f64,
    pub rd_e3: f64,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn compute_dti_metrics(l1: f64, l2: f64, l3: f64) -> Option<DtiResult> {
    let mut vals = [l1, l2, l3];
    if vals.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return None;
    }
    vals.sort_by(|a, b| b.total_cmp(a));
    let [e1, e2, e3] = vals;
    let denom = e1 * e1 + e2 * e2 + e3 * e3;
    if denom <= 1e-12 {
        return None;
    }
    let md = (e1 + e2 + e3) / 3.0;
    let ad = e1;
    let rd = (e2 + e3) / 2.0;
    let num = (e1 - md).powi(2) + (e2 - md).powi(2) + (e3 - md).powi(2);
    let fa = (1.5 * num / denom).sqrt().clamp(0.0, 1.0);

    let (flag, desc_en, desc_es) = if fa >= 0.45 {
        (
            ClinicalFlag::Normal,
            "Preserved white-matter tract anisotropy",
            "Anisotropía de tractos de sustancia blanca preservada",
        )
    } else if fa >= 0.25 {
        (
            ClinicalFlag::Borderline,
            "Reduced anisotropy (partial infiltration, edema, or crossing fibers)",
            "Anisotropía reducida (infiltración parcial, edema o fibras cruzadas)",
        )
    } else {
        (
            ClinicalFlag::Abnormal,
            "Low / nearly isotropic diffusion (tract disruption, gray matter, or necrotic core)",
            "Difusión baja / casi isotrópica (disrupción de tracto, sustancia gris o necrosis)",
        )
    };

    Some(DtiResult {
        fa,
        md_e3: md,
        ad_e3: ad,
        rd_e3: rd,
        flag,
        interpretation_en: format!(
            "DTI: FA = {:.2}, MD = {:.2}, AD = {:.2}, RD = {:.2} (×10⁻³ mm²/s) — {}.",
            fa, md, ad, rd, desc_en
        ),
        interpretation_es: format!(
            "DTI: FA = {:.2}, MD = {:.2}, AD = {:.2}, RD = {:.2} (×10⁻³ mm²/s) — {}.",
            fa, md, ad, rd, desc_es
        ),
    })
}

/// DSC-MRI relative perfusion result (rCBV, rCBF, MTT, Tmax).
#[derive(Debug, Clone)]
pub struct DscPerfusionResult {
    pub rcbv: f64,
    pub rcbf: f64,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

pub fn compute_dsc_perfusion(
    lesion_cbv: f64,
    ref_cbv: f64,
    lesion_cbf: f64,
    ref_cbf: f64,
    mtt_s: f64,
    tmax_s: f64,
) -> Option<DscPerfusionResult> {
    if ref_cbv <= 0.0 || ref_cbf <= 0.0 || lesion_cbv < 0.0 || lesion_cbf < 0.0 {
        return None;
    }
    let rcbv = lesion_cbv / ref_cbv;
    let rcbf = lesion_cbf / ref_cbf;

    let (flag, desc_en, desc_es) = if rcbv > 1.75 {
        (
            ClinicalFlag::Abnormal,
            "Elevated rCBV (>1.75): favours neoangiogenesis / high-grade tumour or progression",
            "rCBV elevado (>1.75): sugiere neoangiogénesis / tumor de alto grado o progresión",
        )
    } else if tmax_s > 6.0 {
        (
            ClinicalFlag::Abnormal,
            "Prolonged Tmax (>6 s): critical hypoperfusion / ischemic penumbra",
            "Tmáx prolongado (>6 s): hipoperfusión crítica / penumbra isquémica",
        )
    } else if rcbv >= 1.2 || tmax_s >= 4.0 {
        (
            ClinicalFlag::Borderline,
            "Mildly altered perfusion (correlate with contrast enhancement and DWI)",
            "Perfusión levemente alterada (correlacionar con realce y DWI)",
        )
    } else {
        (
            ClinicalFlag::Normal,
            "Non-elevated rCBV (<1.2) and preserved Tmax (<4 s)",
            "rCBV no elevado (<1.2) y Tmáx preservado (<4 s)",
        )
    };

    Some(DscPerfusionResult {
        rcbv,
        rcbf,
        flag,
        interpretation_en: format!(
            "DSC-MRI: rCBV = {:.2}, rCBF = {:.2}, MTT = {:.1} s, Tmax = {:.1} s — {}.",
            rcbv, rcbf, mtt_s, tmax_s, desc_en
        ),
        interpretation_es: format!(
            "Perfusión DSC: rCBV = {:.2}, rCBF = {:.2}, MTT = {:.1} s, Tmáx = {:.1} s — {}.",
            rcbv, rcbf, mtt_s, tmax_s, desc_es
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dwi_ivim_recovers_adc_and_perfusion_fraction() {
        // Pure bi-exponential IVIM: S(b) = S0 * (f * exp(-b*D*) + (1-f) * exp(-b*D))
        // S0 = 1000, f = 0.20, D = 1.0e-3 mm²/s, D* = 20e-3 mm²/s
        let s0 = 1000.0;
        let f = 0.20;
        let d = 1.0e-3;
        let d_star = 20.0e-3;
        let samples: Vec<DwiSample> = [0.0, 50.0, 200.0, 500.0, 800.0, 1000.0]
            .into_iter()
            .map(|b| DwiSample {
                b_value: b,
                signal: s0 * (f * (-b * d_star).exp() + (1.0 - f) * (-b * d).exp()),
            })
            .collect();
        let res = compute_dwi_ivim(&samples).unwrap();
        // High-b D should recover ~1.00 x10^-3 and f ~20%
        assert!((res.ivim_d_e3.unwrap() - 1.0).abs() < 0.05);
        assert!((res.ivim_f_pct.unwrap() - 20.0).abs() < 2.5);
        assert!(res.adc_e3 > 1.0);
    }

    #[test]
    fn dti_and_dsc_match_published_formulas_and_cutoffs() {
        // Isotropic tensor -> FA = 0, MD = 1.0
        let iso = compute_dti_metrics(1.0, 1.0, 1.0).unwrap();
        assert!(iso.fa.abs() < 1e-6);
        assert!((iso.md_e3 - 1.0).abs() < 1e-6);

        // Coherent WM tract -> high FA
        let wm = compute_dti_metrics(1.8, 0.4, 0.4).unwrap();
        assert!(wm.fa > 0.65);
        assert_eq!(wm.flag, ClinicalFlag::Normal);

        // High-grade glioma rCBV = 2.4 > 1.75
        let dsc = compute_dsc_perfusion(7.2, 3.0, 90.0, 50.0, 4.5, 3.0).unwrap();
        assert!((dsc.rcbv - 2.4).abs() < 1e-6);
        assert_eq!(dsc.flag, ClinicalFlag::Abnormal);
    }
}

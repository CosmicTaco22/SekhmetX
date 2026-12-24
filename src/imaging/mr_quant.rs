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
    ExtendedTofts,
}

impl MrQuantMode {
    pub const ALL: [Self; 4] = [
        Self::DwiIvim,
        Self::DtiTensor,
        Self::DscPerfusion,
        Self::ExtendedTofts,
    ];

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::DwiIvim, false) => "DWI / IVIM (ADC, D, f)",
            (Self::DwiIvim, true) => "DWI / IVIM (ADC, D, f)",
            (Self::DtiTensor, false) => "DTI (FA, MD, AD, RD)",
            (Self::DtiTensor, true) => "DTI (FA, MD, AD, RD)",
            (Self::DscPerfusion, false) => "DSC Perfusion (rCBV, Tmax)",
            (Self::DscPerfusion, true) => "Perfusión DSC (rCBV, Tmáx)",
            (Self::ExtendedTofts, false) => "DCE Tofts (Ktrans, ve, vp)",
            (Self::ExtendedTofts, true) => "DCE Tofts (Ktrans, ve, vp)",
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

/// One `(time_min, tissue_gd_conc_mM)` dynamic contrast-enhanced MRI measurement.
#[derive(Debug, Clone, Copy)]
pub struct ToftsSample {
    pub time_min: f64,
    pub conc_mm: f64,
}

/// Extended Tofts pharmacokinetic model output (Tofts 1999; Murase 2004; Parker 2006 AIF).
#[derive(Debug, Clone)]
pub struct ExtendedToftsResult {
    /// Volume transfer constant $K^{trans}$ in $\text{min}^{-1}$.
    pub ktrans: f64,
    /// Extravascular extracellular space volume fraction $v_e$ (`0..1`).
    pub ve: f64,
    /// Blood plasma volume fraction $v_p$ (`0..1`).
    pub vp: f64,
    /// Rate constant $k_{ep} = K^{trans} / v_e$ in $\text{min}^{-1}$.
    pub kep: f64,
    /// Goodness of fit $R^2$ (`0..1`).
    pub r_squared: f64,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

/// Population-averaged arterial input function (Parker GJM et al., *MRM* 2006; 56:993–1000)
/// converted from whole-blood to plasma concentration via `1 / (1 - hematocrit)`.
pub fn parker_aif_plasma(time_min: f64, bolus_arrival_min: f64, hematocrit: f64) -> f64 {
    let t = time_min - bolus_arrival_min;
    if t <= 0.0 {
        return 0.0;
    }
    const A1: f64 = 0.809;
    const A2: f64 = 0.330;
    const T1: f64 = 0.17046;
    const T2: f64 = 0.365;
    const S1: f64 = 0.0563;
    const S2: f64 = 0.132;
    const ALPHA: f64 = 1.050;
    const BETA: f64 = 0.1685;
    const S_MOD: f64 = 38.078;
    const TAU: f64 = 0.483;
    let inv_sqrt_2pi = 1.0 / (2.0 * std::f64::consts::PI).sqrt();
    let g1 = (A1 / (S1 * (2.0 * std::f64::consts::PI).sqrt()))
        * (-0.5 * ((t - T1) / S1).powi(2)).exp();
    let g2 = (A2 / (S2 * (2.0 * std::f64::consts::PI).sqrt()))
        * (-0.5 * ((t - T2) / S2).powi(2)).exp();
    let _ = inv_sqrt_2pi;
    let sigmoid = 1.0 / (1.0 + (-S_MOD * (t - TAU)).exp());
    let cb = g1 + g2 + ALPHA * (-BETA * t).exp() * sigmoid;
    let hct = hematocrit.clamp(0.15, 0.70);
    (cb / (1.0 - hct)).max(0.0)
}

fn solve_3x3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let mut piv = col;
        for row in (col + 1)..3 {
            if a[row][col].abs() > a[piv][col].abs() {
                piv = row;
            }
        }
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        let diag = a[col][col];
        for row in (col + 1)..3 {
            let factor = a[row][col] / diag;
            for k in col..3 {
                a[row][k] -= factor * a[col][k];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0; 3];
    for i in (0..3).rev() {
        let mut rhs = b[i];
        for k in (i + 1)..3 {
            rhs -= a[i][k] * x[k];
        }
        x[i] = rhs / a[i][i];
    }
    Some(x)
}

/// Fits the Extended Tofts model via Murase's linear least-squares integral formulation:
/// $C_t(t) = v_p C_p(t) + (K^{trans} + k_{ep} v_p)\int_0^t C_p - k_{ep}\int_0^t C_t$.
pub fn compute_extended_tofts(
    samples: &[ToftsSample],
    bolus_arrival_min: f64,
    hematocrit: f64,
) -> Option<ExtendedToftsResult> {
    let mut pts: Vec<ToftsSample> = samples
        .iter()
        .copied()
        .filter(|s| s.time_min.is_finite() && s.conc_mm.is_finite() && s.time_min >= 0.0)
        .collect();
    if pts.len() < 4 {
        return None;
    }
    pts.sort_by(|a, b| a.time_min.total_cmp(&b.time_min));

    let n = pts.len();
    let cp: Vec<f64> = pts
        .iter()
        .map(|p| parker_aif_plasma(p.time_min, bolus_arrival_min, hematocrit))
        .collect();
    let mut int_cp = vec![0.0; n];
    let mut int_ct = vec![0.0; n];
    for i in 1..n {
        let dt = (pts[i].time_min - pts[i - 1].time_min).max(0.0);
        int_cp[i] = int_cp[i - 1] + 0.5 * (cp[i - 1] + cp[i]) * dt;
        int_ct[i] = int_ct[i - 1] + 0.5 * (pts[i - 1].conc_mm + pts[i].conc_mm) * dt;
    }

    // Build 3×3 normal equations X^T X θ = X^T y where X_i = [Cp_i, int_Cp_i, -int_Ct_i].
    let mut ata = [[0.0f64; 3]; 3];
    let mut aty = [0.0f64; 3];
    for i in 0..n {
        let row = [cp[i], int_cp[i], -int_ct[i]];
        let y = pts[i].conc_mm;
        for r in 0..3 {
            aty[r] += row[r] * y;
            for c in 0..3 {
                ata[r][c] += row[r] * row[c];
            }
        }
    }
    let theta = solve_3x3(ata, aty)?;
    let vp = theta[0].clamp(0.0, 1.0);
    let kep = theta[2].max(0.0);
    let ktrans = (theta[1] - kep * vp).max(0.0);
    let ve = if kep > 1e-4 {
        (ktrans / kep).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // R² goodness of fit.
    let y_mean = pts.iter().map(|p| p.conc_mm).sum::<f64>() / n as f64;
    let mut ss_res = 0.0;
    let mut ss_tot = 0.0;
    for i in 0..n {
        let y_hat = theta[0] * cp[i] + theta[1] * int_cp[i] - theta[2] * int_ct[i];
        ss_res += (pts[i].conc_mm - y_hat).powi(2);
        ss_tot += (pts[i].conc_mm - y_mean).powi(2);
    }
    let r_squared = if ss_tot > 1e-12 {
        (1.0 - ss_res / ss_tot).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let (flag, desc_en, desc_es) = if ktrans > 0.25 {
        (
            ClinicalFlag::Abnormal,
            "Markedly elevated Ktrans (>0.25 min⁻¹): high capillary permeability / active neoangiogenesis",
            "Ktrans marcadamente elevado (>0.25 min⁻¹): alta permeabilidad capilar / neoangiogénesis activa",
        )
    } else if ktrans >= 0.10 {
        (
            ClinicalFlag::Borderline,
            "Moderately elevated Ktrans (0.10–0.25 min⁻¹): intermediate microvascular permeability",
            "Ktrans moderadamente elevado (0.10–0.25 min⁻¹): permeabilidad microvascular intermedia",
        )
    } else {
        (
            ClinicalFlag::Normal,
            "Low Ktrans (<0.10 min⁻¹): low permeability / preserved endothelial barrier",
            "Ktrans bajo (<0.10 min⁻¹): baja permeabilidad / barrera endotelial preservada",
        )
    };

    Some(ExtendedToftsResult {
        ktrans,
        ve,
        vp,
        kep,
        r_squared,
        flag,
        interpretation_en: format!(
            "DCE Extended Tofts: Ktrans = {:.3} min⁻¹, ve = {:.2}, vp = {:.3}, kep = {:.2} min⁻¹ (R² = {:.3}) — {}.",
            ktrans, ve, vp, kep, r_squared, desc_en
        ),
        interpretation_es: format!(
            "DCE Tofts extendido: Ktrans = {:.3} min⁻¹, ve = {:.2}, vp = {:.3}, kep = {:.2} min⁻¹ (R² = {:.3}) — {}.",
            ktrans, ve, vp, kep, r_squared, desc_es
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

    #[test]
    fn extended_tofts_recovers_ktrans_ve_and_vp_from_synthetic_curve() {
        let true_ktrans = 0.35;
        let true_ve = 0.40;
        let true_vp = 0.05;
        let true_kep = true_ktrans / true_ve;
        let t0 = 0.2;
        let hct = 0.42;
        let dt = 0.05; // 3 s temporal resolution over 4 minutes
        let n = 81;
        let mut samples = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f64 * dt;
            let cp = parker_aif_plasma(t, t0, hct);
            // Trapezoidal convolution integral_0^t Cp(tau) exp(-kep * (t - tau)) dtau
            let mut conv = 0.0;
            for j in 1..=i {
                let tau0 = (j - 1) as f64 * dt;
                let tau1 = j as f64 * dt;
                let f0 = parker_aif_plasma(tau0, t0, hct) * (-true_kep * (t - tau0)).exp();
                let f1 = parker_aif_plasma(tau1, t0, hct) * (-true_kep * (t - tau1)).exp();
                conv += 0.5 * (f0 + f1) * dt;
            }
            let ct = true_vp * cp + true_ktrans * conv;
            samples.push(ToftsSample { time_min: t, conc_mm: ct });
        }
        let fit = compute_extended_tofts(&samples, t0, hct).unwrap();
        assert!((fit.ktrans - true_ktrans).abs() < 0.02, "ktrans={}", fit.ktrans);
        assert!((fit.ve - true_ve).abs() < 0.02, "ve={}", fit.ve);
        assert!((fit.vp - true_vp).abs() < 0.01, "vp={}", fit.vp);
        assert!(fit.r_squared > 0.995, "r2={}", fit.r_squared);
        assert_eq!(fit.flag, ClinicalFlag::Abnormal);
    }
}

// SPDX-License-Identifier: LGPL-3.0-or-later
//! Longitudinal lesion follow-up tracking, Volume Doubling Time (VDT), and
//! RECIST 1.1 response assessment (`0.9.49`).
//!
//! Formulas and thresholds from published medical literature:
//! - Schwartz M. A biomathematical approach to clinical tumor growth. *Cancer* 1961.
//! - MacMahon H et al. Fleischner Society 2017 guidelines (*Radiology* 2017) &
//!   BTS Pulmonary Nodule Guidelines (*Thorax* 2015): VDT < 400 d suspicious growth,
//!   400–600 d indeterminate, > 600 d indolent.
//! - Eisenhauer EA et al. New response evaluation criteria in solid tumours:
//!   Revised RECIST guideline (version 1.1). *Eur J Cancer* 2009.

use super::guided_measurements::ClinicalFlag;

/// Input measurement at a single dated imaging timepoint.
#[derive(Debug, Clone, PartialEq)]
pub struct LesionTimepoint {
    /// Study date (`YYYY-MM-DD` or `YYYYMMDD`).
    pub date: String,
    /// Longest diameter in mm (used for RECIST 1.1 and spherical volume fallback).
    pub diameter_mm: f64,
    /// Optional direct 3D volume in cm³ (e.g. from 3D Seeded Lesion Volumetry or Brush ROI).
    /// When `None`, spherical volume `π/6 · d³` is estimated from `diameter_mm`.
    pub volume_cm3: Option<f64>,
}

impl LesionTimepoint {
    /// Effective volume in cm³ (direct when supplied, else spherical from `diameter_mm`).
    pub fn effective_volume_cm3(&self) -> f64 {
        if let Some(v) = self.volume_cm3
            && v >= 0.0
        {
            return v;
        }
        let d_cm = (self.diameter_mm.max(0.0)) / 10.0;
        std::f64::consts::PI / 6.0 * d_cm * d_cm * d_cm
    }
}

/// RECIST 1.1 target-lesion response category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecistResponse {
    CompleteResponse,
    PartialResponse,
    StableDisease,
    ProgressiveDisease,
}

impl RecistResponse {
    pub fn code_and_label(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::CompleteResponse => ("CR", "Complete Response", "Respuesta completa"),
            Self::PartialResponse => ("PR", "Partial Response", "Respuesta parcial"),
            Self::StableDisease => ("SD", "Stable Disease", "Enfermedad estable"),
            Self::ProgressiveDisease => ("PD", "Progressive Disease", "Enfermedad progresiva"),
        }
    }
}

/// Longitudinal follow-up calculation result across 2+ dated timepoints.
#[derive(Debug, Clone)]
pub struct LesionFollowUpResult {
    pub lesion_label: String,
    pub baseline_date: String,
    pub current_date: String,
    pub interval_days: i64,
    pub baseline_diam_mm: f64,
    pub nadir_diam_mm: f64,
    pub current_diam_mm: f64,
    pub diam_change_vs_baseline_pct: f64,
    pub diam_change_vs_nadir_pct: f64,
    pub diam_change_vs_nadir_mm: f64,
    pub baseline_vol_cm3: f64,
    pub current_vol_cm3: f64,
    pub vol_change_pct: f64,
    /// Volume doubling time in days (`Some(pos)` = growing, `Some(neg)` = shrinking, `None` = unchanged/invalid).
    pub vdt_days: Option<f64>,
    pub recist: RecistResponse,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

/// Parses `YYYY-MM-DD` or `YYYYMMDD` into days since civil epoch (Howard Hinnant algorithm).
pub fn parse_date_days(s: &str) -> Option<i64> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 8 {
        return None;
    }
    let y: i64 = digits[0..4].parse().ok()?;
    let m: u32 = digits[4..6].parse().ok()?;
    let d: u32 = digits[6..8].parse().ok()?;
    if !(1900..=2100).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe as i64)
}

/// Exponential volume doubling time (Schwartz 1961) in days.
/// Returns `None` when interval <= 0, either volume <= 0, or change is < 1% (effectively stable).
pub fn volume_doubling_time_days(v1: f64, v2: f64, interval_days: i64) -> Option<f64> {
    if interval_days <= 0 || v1 <= 0.0 || v2 <= 0.0 {
        return None;
    }
    let ratio = v2 / v1;
    if (ratio - 1.0).abs() < 0.01 {
        return None;
    }
    let ln_r = ratio.ln();
    if ln_r.abs() < 1e-9 {
        return None;
    }
    Some((interval_days as f64) * std::f64::consts::LN_2 / ln_r)
}

/// Computes longitudinal lesion change, VDT, and RECIST 1.1 response from 2+ dated timepoints.
/// Timepoints are automatically sorted chronologically by date.
pub fn compute_lesion_followup(
    label: &str,
    timepoints: &[LesionTimepoint],
) -> Option<LesionFollowUpResult> {
    let mut dated: Vec<(i64, &LesionTimepoint)> = timepoints
        .iter()
        .filter_map(|tp| Some((parse_date_days(&tp.date)?, tp)))
        .collect();
    if dated.len() < 2 {
        return None;
    }
    dated.sort_by_key(|(days, _)| *days);

    let (d0, base) = dated[0];
    let (dn, curr) = *dated.last()?;
    let interval_days = dn - d0;
    if interval_days <= 0 {
        return None;
    }

    let baseline_diam_mm = base.diameter_mm.max(0.0);
    let current_diam_mm = curr.diameter_mm.max(0.0);
    let nadir_diam_mm = dated[..dated.len() - 1]
        .iter()
        .map(|(_, tp)| tp.diameter_mm.max(0.0))
        .fold(f64::INFINITY, f64::min)
        .min(baseline_diam_mm);

    let diam_change_vs_baseline_pct = if baseline_diam_mm > 0.0 {
        (current_diam_mm - baseline_diam_mm) / baseline_diam_mm * 100.0
    } else {
        0.0
    };
    let diam_change_vs_nadir_mm = current_diam_mm - nadir_diam_mm;
    let diam_change_vs_nadir_pct = if nadir_diam_mm > 0.0 {
        diam_change_vs_nadir_mm / nadir_diam_mm * 100.0
    } else if current_diam_mm > 0.0 {
        100.0
    } else {
        0.0
    };

    let baseline_vol_cm3 = base.effective_volume_cm3();
    let current_vol_cm3 = curr.effective_volume_cm3();
    let vol_change_pct = if baseline_vol_cm3 > 0.0 {
        (current_vol_cm3 - baseline_vol_cm3) / baseline_vol_cm3 * 100.0
    } else {
        0.0
    };

    let vdt_days = volume_doubling_time_days(baseline_vol_cm3, current_vol_cm3, interval_days);

    // RECIST 1.1 response
    let recist = if current_diam_mm <= 0.05 {
        RecistResponse::CompleteResponse
    } else if diam_change_vs_nadir_pct >= 20.0 && diam_change_vs_nadir_mm >= 5.0 {
        RecistResponse::ProgressiveDisease
    } else if diam_change_vs_baseline_pct <= -30.0 {
        RecistResponse::PartialResponse
    } else {
        RecistResponse::StableDisease
    };

    let (flag, interpretation_en, interpretation_es) = match vdt_days {
        Some(vdt) if vdt > 0.0 && vdt < 400.0 => (
            ClinicalFlag::Abnormal,
            format!("Suspicious growth (VDT {vdt:.0} d < 400 d); RECIST: {}.", recist.code_and_label().1),
            format!("Crecimiento sospechoso (TDV {vdt:.0} d < 400 d); RECIST: {}.", recist.code_and_label().2),
        ),
        Some(vdt) if (400.0..=600.0).contains(&vdt) => (
            ClinicalFlag::Borderline,
            format!("Indeterminate growth rate (VDT {vdt:.0} d, 400–600 d); RECIST: {}.", recist.code_and_label().1),
            format!("Crecimiento indeterminado (TDV {vdt:.0} d, 400–600 d); RECIST: {}.", recist.code_and_label().2),
        ),
        Some(vdt) if vdt > 600.0 => (
            if recist == RecistResponse::ProgressiveDisease { ClinicalFlag::Borderline } else { ClinicalFlag::Normal },
            format!("Slow / indolent growth (VDT {vdt:.0} d > 600 d); RECIST: {}.", recist.code_and_label().1),
            format!("Crecimiento lento / indolente (TDV {vdt:.0} d > 600 d); RECIST: {}.", recist.code_and_label().2),
        ),
        Some(vdt) => (
            ClinicalFlag::Normal,
            format!("Decreasing lesion (halving time {:.0} d); RECIST: {}.", -vdt, recist.code_and_label().1),
            format!("Lesión en regresión (tiempo de reducción a la mitad {:.0} d); RECIST: {}.", -vdt, recist.code_and_label().2),
        ),
        None => (
            if recist == RecistResponse::ProgressiveDisease { ClinicalFlag::Abnormal } else { ClinicalFlag::Normal },
            format!("Stable volume over {interval_days} d; RECIST: {}.", recist.code_and_label().1),
            format!("Volumen estable durante {interval_days} d; RECIST: {}.", recist.code_and_label().2),
        ),
    };

    Some(LesionFollowUpResult {
        lesion_label: if label.trim().is_empty() { "Target lesion".into() } else { label.trim().into() },
        baseline_date: base.date.clone(),
        current_date: curr.date.clone(),
        interval_days,
        baseline_diam_mm,
        nadir_diam_mm,
        current_diam_mm,
        diam_change_vs_baseline_pct,
        diam_change_vs_nadir_pct,
        diam_change_vs_nadir_mm,
        baseline_vol_cm3,
        current_vol_cm3,
        vol_change_pct,
        vdt_days,
        recist,
        flag,
        interpretation_en,
        interpretation_es,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vdt_exact_doubling_equals_interval() {
        let vdt = volume_doubling_time_days(1.0, 2.0, 180).unwrap();
        assert!((vdt - 180.0).abs() < 1e-6);
    }

    #[test]
    fn recist_and_vdt_detect_progression_and_partial_response() {
        // Growing pulmonary nodule: 10 mm -> 16 mm over 180 days (VDT ~ 88 d, PD)
        let growing = [
            LesionTimepoint { date: "2026-01-01".into(), diameter_mm: 10.0, volume_cm3: None },
            LesionTimepoint { date: "2026-06-30".into(), diameter_mm: 16.0, volume_cm3: None },
        ];
        let res = compute_lesion_followup("RUL nodule", &growing).unwrap();
        assert_eq!(res.interval_days, 180);
        assert_eq!(res.recist, RecistResponse::ProgressiveDisease);
        assert_eq!(res.flag, ClinicalFlag::Abnormal);
        assert!(res.vdt_days.unwrap() < 120.0);

        // Responding mass: 30 mm -> 18 mm over 90 days (-40% -> PR, negative VDT)
        let shrinking = [
            LesionTimepoint { date: "2026-01-01".into(), diameter_mm: 30.0, volume_cm3: Some(14.0) },
            LesionTimepoint { date: "2026-04-01".into(), diameter_mm: 18.0, volume_cm3: Some(3.5) },
        ];
        let res2 = compute_lesion_followup("Liver lesion", &shrinking).unwrap();
        assert_eq!(res2.recist, RecistResponse::PartialResponse);
        assert_eq!(res2.flag, ClinicalFlag::Normal);
        assert!((res2.vdt_days.unwrap() + 45.0).abs() < 1e-6);
    }

    #[test]
    fn nadir_tracking_catches_regrowth_after_shrinkage() {
        let pts = [
            LesionTimepoint { date: "2025-01-01".into(), diameter_mm: 20.0, volume_cm3: None },
            LesionTimepoint { date: "2025-06-01".into(), diameter_mm: 12.0, volume_cm3: None },
            LesionTimepoint { date: "2025-12-01".into(), diameter_mm: 18.0, volume_cm3: None },
        ];
        let res = compute_lesion_followup("Target 1", &pts).unwrap();
        // +50% and +6 mm above 12 mm nadir => Progressive Disease even though still < 20 mm baseline!
        assert_eq!(res.nadir_diam_mm, 12.0);
        assert_eq!(res.recist, RecistResponse::ProgressiveDisease);
    }
}

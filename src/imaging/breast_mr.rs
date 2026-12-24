// SPDX-License-Identifier: LGPL-3.0-or-later
//! Breast MRI dynamic contrast-enhanced (DCE) kinetics, BI-RADS composition/BPE,
//! and anatomical landmark distance reporting (`0.9.49`).
//!
//! Literature references:
//! - Kuhl CK et al., *Radiology* 1999; 211(1):101-110 (Types I/II/III time-intensity curves).
//! - ACR BI-RADS Atlas, 5th Edition (MRI lexicon: initial enhancement slow/medium/fast,
//!   delayed persistent/plateau/washout, breast composition A-D, BPE minimal-marked).
//! - Esserman L / Hylton N et al., *Radiology* 1999; *JMRI* 2006 (Signal Enhancement Ratio, SER).

use super::guided_measurements::ClinicalFlag;

/// ACR BI-RADS breast composition category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BreastDensity {
    A,
    #[default]
    B,
    C,
    D,
}

impl BreastDensity {
    pub const ALL: [Self; 4] = [Self::A, Self::B, Self::C, Self::D];

    pub fn code(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
        }
    }

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::A, false) => "A — Almost entirely fat",
            (Self::A, true) => "A — Casi enteramente grasa",
            (Self::B, false) => "B — Scattered fibroglandular",
            (Self::B, true) => "B — Tejido fibroglandular disperso",
            (Self::C, false) => "C — Heterogeneous fibroglandular",
            (Self::C, true) => "C — Tejido fibroglandular heterogéneo",
            (Self::D, false) => "D — Extreme fibroglandular",
            (Self::D, true) => "D — Tejido fibroglandular extremo",
        }
    }
}

/// ACR BI-RADS MRI Background Parenchymal Enhancement (BPE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BreastBpe {
    #[default]
    Minimal,
    Mild,
    Moderate,
    Marked,
}

impl BreastBpe {
    pub const ALL: [Self; 4] = [Self::Minimal, Self::Mild, Self::Moderate, Self::Marked];

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Minimal, false) => "Minimal",
            (Self::Minimal, true) => "Mínimo",
            (Self::Mild, false) => "Mild",
            (Self::Mild, true) => "Leve",
            (Self::Moderate, false) => "Moderate",
            (Self::Moderate, true) => "Moderado",
            (Self::Marked, false) => "Marked",
            (Self::Marked, true) => "Marcado",
        }
    }
}

/// Breast laterality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BreastSide {
    #[default]
    Right,
    Left,
}

impl BreastSide {
    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Right, false) => "Right",
            (Self::Right, true) => "Derecha",
            (Self::Left, false) => "Left",
            (Self::Left, true) => "Izquierda",
        }
    }
}

/// ACR BI-RADS initial-phase enhancement speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitialPhase {
    Slow,
    Medium,
    Fast,
}

impl InitialPhase {
    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Slow, false) => "Slow (<50%)",
            (Self::Slow, true) => "Lento (<50%)",
            (Self::Medium, false) => "Medium (50–100%)",
            (Self::Medium, true) => "Medio (50–100%)",
            (Self::Fast, false) => "Fast (>100%)",
            (Self::Fast, true) => "Rápido (>100%)",
        }
    }
}

/// Kuhl / ACR BI-RADS delayed-phase kinetic curve type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KineticCurveType {
    /// Type I: continued rise > 10% after early phase.
    Persistent,
    /// Type II: within ±10% of early peak.
    Plateau,
    /// Type III: decline > 10% from early peak.
    Washout,
}

impl KineticCurveType {
    pub fn code(self) -> &'static str {
        match self {
            Self::Persistent => "Type I",
            Self::Plateau => "Type II",
            Self::Washout => "Type III",
        }
    }

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Persistent, false) => "Type I — Persistent",
            (Self::Persistent, true) => "Tipo I — Persistente",
            (Self::Plateau, false) => "Type II — Plateau",
            (Self::Plateau, true) => "Tipo II — Meseta",
            (Self::Washout, false) => "Type III — Washout",
            (Self::Washout, true) => "Tipo III — Lavado (washout)",
        }
    }
}

/// A single DCE-MRI time-intensity sample `(time_min, signal_intensity)`.
#[derive(Debug, Clone, Copy)]
pub struct KineticSample {
    pub time_min: f64,
    pub signal: f64,
}

/// Input parameters for Breast MRI kinetics and proximity flags.
#[derive(Debug, Clone)]
pub struct BreastMrInput {
    pub dist_skin_mm: f64,
    pub dist_pectoralis_mm: f64,
    pub samples: Vec<KineticSample>,
}

/// Computed Breast MRI DCE kinetic metrics and BI-RADS interpretation.
#[derive(Debug, Clone)]
pub struct BreastMrResult {
    /// Relative enhancement percentages `((S - S0) / S0) * 100` for plotting `(time_min, enh_pct)`.
    pub enhancement_curve: Vec<(f64, f64)>,
    /// Peak Enhancement Index (% above baseline S0).
    pub pei_pct: f64,
    /// Maximum Slope of Increase (% enhancement per minute on upslope).
    pub msi_pct_per_min: f64,
    /// Signal Enhancement Ratio `(S_early - S0) / (S_delayed - S0)`.
    pub ser: Option<f64>,
    /// Delayed-phase signal change (%) relative to early peak (`(S_delayed - S_peak) / S_peak * 100`).
    pub delayed_change_pct: f64,
    pub initial_phase: InitialPhase,
    pub curve_type: KineticCurveType,
    pub skin_or_pec_abutment: bool,
    pub flag: ClinicalFlag,
    pub interpretation_en: String,
    pub interpretation_es: String,
}

/// Evaluates DCE breast MRI time-intensity kinetics (PEI, MSI, SER, Kuhl Type I/II/III)
/// and anatomical proximity flags. Requires at least 3 samples with baseline `S0 > 0`.
pub fn compute_breast_mr_kinetics(input: &BreastMrInput) -> Option<BreastMrResult> {
    if input.samples.len() < 3 {
        return None;
    }
    let mut pts = input.samples.clone();
    pts.sort_by(|a, b| a.time_min.total_cmp(&b.time_min));

    let s0 = pts[0].signal;
    if !s0.is_finite() || s0 <= 0.0 {
        return None;
    }

    let enhancement_curve: Vec<(f64, f64)> = pts
        .iter()
        .map(|p| (p.time_min, ((p.signal - s0) / s0) * 100.0))
        .collect();

    // Early post-contrast window: first post-contrast point up to ~2.5 min (or index 1..n-1 if compressed).
    let n = pts.len();
    let mut early_idx = 1usize;
    let mut early_signal = pts[1].signal;
    for (i, p) in pts.iter().enumerate().take(n - 1).skip(1) {
        if (p.time_min - pts[0].time_min) <= 3.0 && p.signal > early_signal {
            early_signal = p.signal;
            early_idx = i;
        }
    }

    // Overall peak signal across all post-contrast points
    let peak_signal = pts[1..]
        .iter()
        .map(|p| p.signal)
        .fold(f64::NEG_INFINITY, f64::max);
    let pei_pct = ((peak_signal - s0) / s0) * 100.0;
    let initial_enh_pct = ((early_signal - s0) / s0) * 100.0;

    let initial_phase = if initial_enh_pct > 100.0 {
        InitialPhase::Fast
    } else if initial_enh_pct >= 50.0 {
        InitialPhase::Medium
    } else {
        InitialPhase::Slow
    };

    // Maximum Slope of Increase (%/min) across consecutive intervals on upslope
    let mut msi_pct_per_min = 0.0f64;
    for w in enhancement_curve.windows(2) {
        let dt = w[1].0 - w[0].0;
        if dt > 1e-6 {
            let slope = (w[1].1 - w[0].1) / dt;
            if slope > msi_pct_per_min {
                msi_pct_per_min = slope;
            }
        }
    }

    // Delayed phase: final sample vs early reference peak
    let s_delayed = pts[n - 1].signal;
    let early_ref = pts[early_idx].signal.max(1e-6);
    let delayed_change_pct = ((s_delayed - early_ref) / early_ref) * 100.0;

    let curve_type = if delayed_change_pct < -10.0 {
        KineticCurveType::Washout
    } else if delayed_change_pct > 10.0 {
        KineticCurveType::Persistent
    } else {
        KineticCurveType::Plateau
    };

    let denom = s_delayed - s0;
    let ser = if denom.abs() > 1e-3 && (early_signal - s0) > 0.0 {
        Some((early_signal - s0) / denom)
    } else {
        None
    };

    let skin_or_pec_abutment = input.dist_skin_mm <= 2.0 || input.dist_pectoralis_mm <= 2.0;

    let flag = match curve_type {
        KineticCurveType::Washout => ClinicalFlag::Abnormal,
        KineticCurveType::Plateau => ClinicalFlag::Borderline,
        KineticCurveType::Persistent => {
            if skin_or_pec_abutment {
                ClinicalFlag::Borderline
            } else {
                ClinicalFlag::Normal
            }
        }
    };

    let abutment_en = if skin_or_pec_abutment {
        " Close abutment (≤2 mm) to skin or pectoralis."
    } else {
        ""
    };
    let abutment_es = if skin_or_pec_abutment {
        " Contacto/proximidad (≤2 mm) con piel o músculo pectoral."
    } else {
        ""
    };

    let (interpretation_en, interpretation_es) = match curve_type {
        KineticCurveType::Washout => (
            format!(
                "Suspicious washout kinetics (Type III, {:+.1}% delayed; PEI {:.0}%). Correlate with morphology and DWI.{}",
                delayed_change_pct, pei_pct, abutment_en
            ),
            format!(
                "Cinética sospechosa de lavado (Tipo III, {:+.1}% tardío; PEI {:.0}%). Correlacionar con morfología y DWI.{}",
                delayed_change_pct, pei_pct, abutment_es
            ),
        ),
        KineticCurveType::Plateau => (
            format!(
                "Intermediate plateau kinetics (Type II, {:+.1}% delayed; PEI {:.0}%). Evaluate margins and internal enhancement.{}",
                delayed_change_pct, pei_pct, abutment_en
            ),
            format!(
                "Cinética intermedia en meseta (Tipo II, {:+.1}% tardío; PEI {:.0}%). Valorar márgenes y realce interno.{}",
                delayed_change_pct, pei_pct, abutment_es
            ),
        ),
        KineticCurveType::Persistent => (
            format!(
                "Persistent enhancement kinetics (Type I, {:+.1}% delayed; PEI {:.0}%), typically seen in benign lesions.{}",
                delayed_change_pct, pei_pct, abutment_en
            ),
            format!(
                "Cinética de realce persistente (Tipo I, {:+.1}% tardío; PEI {:.0}%), habitualmente asociada a lesiones benignas.{}",
                delayed_change_pct, pei_pct, abutment_es
            ),
        ),
    };

    Some(BreastMrResult {
        enhancement_curve,
        pei_pct,
        msi_pct_per_min,
        ser,
        delayed_change_pct,
        initial_phase,
        curve_type,
        skin_or_pec_abutment,
        flag,
        interpretation_en,
        interpretation_es,
    })
}

/// Pixel-wise Breast DCE-MRI kinetic parametric maps for one 2D slice.
///
/// Follows the standard 6-colour kinetic colour map convention (CADstream style):
/// - **Washout (Type III):** Bright Red (Fast >100%) / Dark Red (Medium 50–100%)
/// - **Plateau (Type II):** Bright Yellow (Fast) / Amber-Gold (Medium)
/// - **Persistent (Type I):** Bright Blue (Fast) / Cyan-Blue (Medium)
/// - Sub-threshold or background pixels are fully transparent (`alpha = 0`).
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct BreastDcePixelMaps {
    pub width: usize,
    pub height: usize,
    /// Straight-alpha RGBA (`width * height * 4`) 6-colour kinetic map.
    pub kinetic_rgba: Vec<u8>,
    /// Pixel-wise Signal Enhancement Ratio (`(S_early - S0) / (S_delayed - S0)`).
    pub ser_map: Vec<f32>,
    /// Pixel-wise Peak Enhancement Index (`%` above baseline `S0`).
    pub pei_map: Vec<f32>,
    /// Pixel-wise Maximum Slope of Increase (`%/min`).
    pub msi_map: Vec<f32>,
    pub washout_pixels: usize,
    pub plateau_pixels: usize,
    pub persistent_pixels: usize,
}

impl BreastDcePixelMaps {
    /// Total enhancing pixels (`washout + plateau + persistent`), proportional to angiovolume.
    pub fn enhancing_pixels(&self) -> usize {
        self.washout_pixels + self.plateau_pixels + self.persistent_pixels
    }
}

/// Computes pixel-wise 6-colour kinetic RGBA overlay, SER, PEI (%), and MSI (%/min) maps
/// across `phases` (`(time_min, slice_pixels)` sorted by time; requires ≥ 3 phases of size `width * height`).
///
/// - `enh_threshold_pct`: minimum early enhancement (%) to colour a pixel (typically 50%).
/// - `noise_floor_frac`: minimum baseline intensity relative to baseline max to suppress air noise (typically 0.05).
pub fn compute_breast_dce_pixel_maps(
    width: usize,
    height: usize,
    phases: &[(f64, &[f32])],
    enh_threshold_pct: f32,
    noise_floor_frac: f32,
) -> Option<BreastDcePixelMaps> {
    let n_px = width.checked_mul(height)?;
    if n_px == 0 || phases.len() < 3 || phases.iter().any(|(_, p)| p.len() != n_px) {
        return None;
    }
    let mut order: Vec<usize> = (0..phases.len()).collect();
    order.sort_by(|&a, &b| phases[a].0.total_cmp(&phases[b].0));

    let t0 = phases[order[0]].0;
    let s0_slice = phases[order[0]].1;
    let max_s0 = s0_slice.iter().copied().fold(0.0f32, f32::max);
    let noise_floor = (max_s0 * noise_floor_frac.clamp(0.0, 0.5)).max(1e-3);

    // Choose early post-contrast phase (first phase <= 3 min, or phase 1).
    let early_pos = order[1..order.len() - 1]
        .iter()
        .copied()
        .find(|&idx| (phases[idx].0 - t0) <= 3.0)
        .unwrap_or(order[1]);
    let delayed_pos = *order.last()?;

    let mut kinetic_rgba = vec![0u8; n_px * 4];
    let mut ser_map = vec![0.0f32; n_px];
    let mut pei_map = vec![0.0f32; n_px];
    let mut msi_map = vec![0.0f32; n_px];
    let mut washout_pixels = 0usize;
    let mut plateau_pixels = 0usize;
    let mut persistent_pixels = 0usize;
    let min_enh = enh_threshold_pct.max(10.0);

    for i in 0..n_px {
        let s0 = s0_slice[i];
        if !s0.is_finite() || s0 < noise_floor {
            continue;
        }
        let s_early = phases[early_pos].1[i];
        let s_delayed = phases[delayed_pos].1[i];
        if !s_early.is_finite() || !s_delayed.is_finite() {
            continue;
        }

        // Peak enhancement & maximum upslope across phases
        let mut peak = s_early;
        let mut max_slope = 0.0f32;
        for w in order.windows(2) {
            let (ta, sa) = (phases[w[0]].0, phases[w[0]].1[i]);
            let (tb, sb) = (phases[w[1]].0, phases[w[1]].1[i]);
            if sb > peak {
                peak = sb;
            }
            let dt = (tb - ta) as f32;
            if dt > 1e-4 {
                let slope = (((sb - sa) / s0) * 100.0) / dt;
                if slope > max_slope {
                    max_slope = slope;
                }
            }
        }

        let initial_enh_pct = ((s_early - s0) / s0) * 100.0;
        let pei = ((peak - s0) / s0) * 100.0;
        pei_map[i] = pei.max(0.0);
        msi_map[i] = max_slope.max(0.0);

        let denom = s_delayed - s0;
        if denom.abs() > 1e-3 && (s_early - s0) > 0.0 {
            ser_map[i] = ((s_early - s0) / denom).clamp(0.0, 10.0);
        }

        if initial_enh_pct < min_enh {
            continue;
        }

        let fast = initial_enh_pct > 100.0;
        let delayed_change_pct = ((s_delayed - s_early) / s_early.max(1e-5)) * 100.0;
        let rgba: [u8; 4] = if delayed_change_pct < -10.0 {
            washout_pixels += 1;
            if fast { [235, 38, 42, 220] } else { [175, 28, 38, 200] }
        } else if delayed_change_pct > 10.0 {
            persistent_pixels += 1;
            if fast { [38, 128, 240, 210] } else { [54, 182, 215, 190] }
        } else {
            plateau_pixels += 1;
            if fast { [248, 215, 38, 215] } else { [215, 165, 32, 195] }
        };
        kinetic_rgba[i * 4..i * 4 + 4].copy_from_slice(&rgba);
    }

    Some(BreastDcePixelMaps {
        width,
        height,
        kinetic_rgba,
        ser_map,
        pei_map,
        msi_map,
        washout_pixels,
        plateau_pixels,
        persistent_pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_input(samples: Vec<(f64, f64)>) -> BreastMrInput {
        BreastMrInput {
            dist_skin_mm: 12.0,
            dist_pectoralis_mm: 18.0,
            samples: samples
                .into_iter()
                .map(|(time_min, signal)| KineticSample { time_min, signal })
                .collect(),
        }
    }

    #[test]
    fn classifies_type_iii_washout_with_ser_above_one() {
        // S0 = 100 -> early peak 260 (+160% Fast) -> delayed 200 (washout -23.1%, SER = 160/100 = 1.6)
        let inp = base_input(vec![(0.0, 100.0), (1.5, 260.0), (3.0, 235.0), (5.0, 200.0)]);
        let res = compute_breast_mr_kinetics(&inp).unwrap();
        assert_eq!(res.initial_phase, InitialPhase::Fast);
        assert_eq!(res.curve_type, KineticCurveType::Washout);
        assert_eq!(res.flag, ClinicalFlag::Abnormal);
        assert!((res.pei_pct - 160.0).abs() < 1e-6);
        assert!((res.ser.unwrap() - 1.6).abs() < 1e-6);
        assert!((res.msi_pct_per_min - (160.0 / 1.5)).abs() < 1e-4);
    }

    #[test]
    fn classifies_type_i_persistent_and_type_ii_plateau() {
        let persistent = base_input(vec![(0.0, 100.0), (1.5, 160.0), (3.0, 185.0), (5.0, 210.0)]);
        let r1 = compute_breast_mr_kinetics(&persistent).unwrap();
        assert_eq!(r1.initial_phase, InitialPhase::Medium);
        assert_eq!(r1.curve_type, KineticCurveType::Persistent);
        assert_eq!(r1.flag, ClinicalFlag::Normal);
        assert!(r1.ser.unwrap() < 1.0);

        let plateau = base_input(vec![(0.0, 100.0), (1.5, 220.0), (3.5, 222.0), (5.5, 215.0)]);
        let r2 = compute_breast_mr_kinetics(&plateau).unwrap();
        assert_eq!(r2.curve_type, KineticCurveType::Plateau);
        assert_eq!(r2.flag, ClinicalFlag::Borderline);
    }

    #[test]
    fn pixel_wise_kinetic_map_separates_washout_plateau_persistent_and_background() {
        // 4 pixels: [background, washout, plateau, persistent]
        let p0 = [0.0f32, 100.0, 100.0, 100.0];
        let p1 = [0.0f32, 260.0, 220.0, 165.0];
        let p2 = [0.0f32, 195.0, 218.0, 210.0];
        let maps = compute_breast_dce_pixel_maps(
            4,
            1,
            &[(0.0, &p0), (1.5, &p1), (5.0, &p2)],
            50.0,
            0.05,
        )
        .unwrap();
        assert_eq!(maps.washout_pixels, 1);
        assert_eq!(maps.plateau_pixels, 1);
        assert_eq!(maps.persistent_pixels, 1);
        assert_eq!(maps.enhancing_pixels(), 3);
        // Background transparent; washout red; plateau yellow; persistent blue
        assert_eq!(maps.kinetic_rgba[3], 0);
        assert!(maps.kinetic_rgba[4] > 200 && maps.kinetic_rgba[5] < 60);
        assert!(maps.kinetic_rgba[8] > 200 && maps.kinetic_rgba[9] > 190);
        assert!(maps.kinetic_rgba[14] > 180);
        assert!(maps.ser_map[1] > 1.5);
    }
}

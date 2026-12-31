//! Mammography & Digital Breast Tomosynthesis (DBT) hanging protocol and breast
//! density estimation (`0.9.50`).
//!
//! Implements standard ACR / BI-RADS back-to-back mirror hanging:
//! - 4-view (`2×2`): `[RCC | LCC]` on top, `[RMLO | LMLO]` on bottom
//! - 2-view (`1×2`): `[RCC | LCC]` or `[RMLO | LMLO]`
//!
//! Also provides an automated fibroglandular area-percentage estimator mapping
//! mammographic pixels onto ACR BI-RADS 5th-edition density categories (A–D).

use dicom_core::Tag;
use dicom_object::OpenFileOptions;

use crate::dicom_index::{Series, Study};

/// Breast laterality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MammoLaterality {
    Right,
    Left,
}

/// Mammographic projection view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MammoView {
    Cc,
    Mlo,
    Ml,
    Lm,
    Other,
}

/// Standard 4-view BI-RADS hanging slots (`2×2` row-major).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MammoSlot {
    Rcc,
    Lcc,
    Rmlo,
    Lmlo,
}

impl MammoSlot {
    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rcc => "RCC",
            Self::Lcc => "LCC",
            Self::Rmlo => "RMLO",
            Self::Lmlo => "LMLO",
        }
    }

    /// Standard ACR back-to-back mirror alignment: right breast sits on the left
    /// with chest wall facing right; left breast sits on the right with chest wall
    /// facing left.
    #[allow(dead_code)]
    pub const fn chest_wall_right(self) -> bool {
        matches!(self, Self::Rcc | Self::Rmlo)
    }
}

/// Classified mammography / tomosynthesis series metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MammoSeriesInfo {
    pub laterality: MammoLaterality,
    pub view: MammoView,
    pub is_tomo: bool,
}

/// Planned viewport assignment for a mammography / DBT study.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MammoHangingPlan {
    pub rows: usize,
    pub cols: usize,
    /// `(series_index, slot)` for each viewport cell (`None` = leave empty).
    pub cells: Vec<Option<(usize, MammoSlot)>>,
    pub has_tomosynthesis: bool,
}

/// Classifies laterality and view from a series description string.
pub fn parse_description_view(desc: &str) -> Option<(MammoLaterality, MammoView)> {
    let up = desc.to_ascii_uppercase();
    // Normalize separators to spaces for clean token matching.
    let norm: String = up
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let tokens: Vec<&str> = norm.split_whitespace().collect();

    // Direct compound tokens first (`RCC`, `LCC`, `RMLO`, `LMLO`, `RML`, `LML`, `RLM`, `LLM`).
    for &tok in &tokens {
        match tok {
            "RCC" | "RXCCL" | "RXCCM" => return Some((MammoLaterality::Right, MammoView::Cc)),
            "LCC" | "LXCCL" | "LXCCM" => return Some((MammoLaterality::Left, MammoView::Cc)),
            "RMLO" => return Some((MammoLaterality::Right, MammoView::Mlo)),
            "LMLO" => return Some((MammoLaterality::Left, MammoView::Mlo)),
            "RML" => return Some((MammoLaterality::Right, MammoView::Ml)),
            "LML" => return Some((MammoLaterality::Left, MammoView::Ml)),
            "RLM" => return Some((MammoLaterality::Right, MammoView::Lm)),
            "LLM" => return Some((MammoLaterality::Left, MammoView::Lm)),
            _ => {}
        }
    }

    // Separate laterality + view tokens (`R CC`, `RIGHT MLO`, `LEFT CRANIOCAUDAL`, etc.).
    let lat = if tokens.iter().any(|&t| matches!(t, "R" | "RT" | "RIGHT" | "DER" | "DERECHA")) {
        Some(MammoLaterality::Right)
    } else if tokens.iter().any(|&t| matches!(t, "L" | "LT" | "LEFT" | "IZQ" | "IZQUIERDA")) {
        Some(MammoLaterality::Left)
    } else {
        None
    }?;

    let view = if tokens.iter().any(|&t| matches!(t, "MLO" | "OBLIQUE" | "OBLICUA")) {
        MammoView::Mlo
    } else if tokens.iter().any(|&t| matches!(t, "CC" | "CRANIOCAUDAL" | "XCCL" | "XCCM")) {
        MammoView::Cc
    } else if tokens.contains(&"ML") {
        MammoView::Ml
    } else if tokens.contains(&"LM") {
        MammoView::Lm
    } else {
        return None;
    };

    Some((lat, view))
}

fn is_tomo_series(series: &Series) -> bool {
    let up = series.description.to_ascii_uppercase();
    series.slices.len() >= 5
        || up.contains("TOMO")
        || up.contains("DBT")
        || up.contains("BTO")
        || up.contains("3D")
}

/// Reads `(0020,0062)` ImageLaterality / `(0020,0060)` Laterality and `(0018,5101)` ViewPosition
/// from the series's first DICOM header when description parsing is inconclusive.
fn probe_dicom_mammo_tags(series: &Series) -> Option<(MammoLaterality, MammoView)> {
    let first = series.slices.first()?;
    let obj = OpenFileOptions::new()
        .read_until(Tag(0x0028, 0x0000))
        .open_file(&first.path)
        .ok()?;
    let lat_str = obj
        .element(Tag(0x0020, 0x0062))
        .or_else(|_| obj.element(Tag(0x0020, 0x0060)))
        .ok()
        .and_then(|e| e.to_str().ok())
        .map(|s| s.trim().to_ascii_uppercase())?;
    let lat = match lat_str.as_str() {
        "R" => MammoLaterality::Right,
        "L" => MammoLaterality::Left,
        _ => return None,
    };
    let view_str = obj
        .element(Tag(0x0018, 0x5101))
        .ok()
        .and_then(|e| e.to_str().ok())
        .map(|s| s.trim().to_ascii_uppercase())
        .unwrap_or_default();
    let view = match view_str.as_str() {
        "CC" | "XCCL" | "XCCM" | "CCID" => MammoView::Cc,
        "MLO" | "MLOID" => MammoView::Mlo,
        "ML" => MammoView::Ml,
        "LM" => MammoView::Lm,
        _ => MammoView::Other,
    };
    if view == MammoView::Other {
        None
    } else {
        Some((lat, view))
    }
}

/// Classifies a mammography / tomosynthesis series.
pub fn classify_series(series: &Series) -> Option<MammoSeriesInfo> {
    if !series.modality.eq_ignore_ascii_case("MG")
        && !series.modality.eq_ignore_ascii_case("BTO")
    {
        return None;
    }
    let (laterality, view) =
        parse_description_view(&series.description).or_else(|| probe_dicom_mammo_tags(series))?;
    Some(MammoSeriesInfo {
        laterality,
        view,
        is_tomo: is_tomo_series(series),
    })
}

/// Builds a standard ACR 4-view (`2×2`) or 2-view (`1×2`) hanging plan for a mammography or
/// tomosynthesis study. Set `prefer_tomo = true` to hang multi-slice DBT stacks when both
/// 2D FFDM/C-View and 3D DBT series exist in the same study.
pub fn plan_mammography_hanging(study: &Study, prefer_tomo: bool) -> Option<MammoHangingPlan> {
    let mut rcc: Option<(usize, bool)> = None;
    let mut lcc: Option<(usize, bool)> = None;
    let mut rmlo: Option<(usize, bool)> = None;
    let mut lmlo: Option<(usize, bool)> = None;
    let mut has_tomo = false;

    let mut consider = |slot: &mut Option<(usize, bool)>, ri: usize, tomo: bool| {
        if tomo {
            has_tomo = true;
        }
        match *slot {
            None => *slot = Some((ri, tomo)),
            Some((_, prev_tomo)) if prev_tomo != prefer_tomo && tomo == prefer_tomo => {
                *slot = Some((ri, tomo));
            }
            _ => {}
        }
    };

    for (ri, se) in study.series.iter().enumerate() {
        let Some(info) = classify_series(se) else {
            continue;
        };
        match (info.laterality, info.view) {
            (MammoLaterality::Right, MammoView::Cc) => consider(&mut rcc, ri, info.is_tomo),
            (MammoLaterality::Left, MammoView::Cc) => consider(&mut lcc, ri, info.is_tomo),
            (MammoLaterality::Right, MammoView::Mlo | MammoView::Ml) => {
                consider(&mut rmlo, ri, info.is_tomo)
            }
            (MammoLaterality::Left, MammoView::Mlo | MammoView::Ml) => {
                consider(&mut lmlo, ri, info.is_tomo)
            }
            _ => {}
        }
    }

    let cc_count = usize::from(rcc.is_some()) + usize::from(lcc.is_some());
    let mlo_count = usize::from(rmlo.is_some()) + usize::from(lmlo.is_some());
    if cc_count + mlo_count < 2 {
        return None;
    }

    if cc_count > 0 && mlo_count > 0 {
        // Full 4-view (2×2): top row RCC | LCC, bottom row RMLO | LMLO.
        Some(MammoHangingPlan {
            rows: 2,
            cols: 2,
            cells: vec![
                rcc.map(|(ri, _)| (ri, MammoSlot::Rcc)),
                lcc.map(|(ri, _)| (ri, MammoSlot::Lcc)),
                rmlo.map(|(ri, _)| (ri, MammoSlot::Rmlo)),
                lmlo.map(|(ri, _)| (ri, MammoSlot::Lmlo)),
            ],
            has_tomosynthesis: has_tomo,
        })
    } else if cc_count == 2 {
        Some(MammoHangingPlan {
            rows: 1,
            cols: 2,
            cells: vec![
                rcc.map(|(ri, _)| (ri, MammoSlot::Rcc)),
                lcc.map(|(ri, _)| (ri, MammoSlot::Lcc)),
            ],
            has_tomosynthesis: has_tomo,
        })
    } else if mlo_count == 2 {
        Some(MammoHangingPlan {
            rows: 1,
            cols: 2,
            cells: vec![
                rmlo.map(|(ri, _)| (ri, MammoSlot::Rmlo)),
                lmlo.map(|(ri, _)| (ri, MammoSlot::Lmlo)),
            ],
            has_tomosynthesis: has_tomo,
        })
    } else {
        None
    }
}

/// Automated mammographic breast density estimate mapped to ACR BI-RADS 5th edition categories.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreastDensityEstimate {
    /// Fibroglandular area divided by segmented breast area (`0.0..=100.0`).
    pub dense_percent: f64,
    /// ACR BI-RADS letter: `'A'`, `'B'`, `'C'`, or `'D'`.
    pub birads_category: char,
    pub breast_pixels: usize,
    pub dense_pixels: usize,
}

impl BreastDensityEstimate {
    pub fn description(self, es: bool) -> &'static str {
        match (self.birads_category, es) {
            ('A', false) => "ACR A — Almost entirely fatty (<25%)",
            ('A', true) => "ACR A — Casi enteramente adiposa (<25%)",
            ('B', false) => "ACR B — Scattered fibroglandular densities (25–50%)",
            ('B', true) => "ACR B — Densidades fibroglandulares dispersas (25–50%)",
            ('C', false) => "ACR C — Heterogeneously dense (50–75%)",
            ('C', true) => "ACR C — Heterogéneamente densa (50–75%)",
            (_, false) => "ACR D — Extremely dense (≥75%)",
            (_, true) => "ACR D — Extremadamente densa (≥75%)",
        }
    }
}

/// Estimates fibroglandular breast density percentage from a mammogram pixel buffer
/// (`monochrome2` convention: brighter = denser; pass `monochrome1 = true` if dark = dense).
pub fn estimate_breast_density(pixels: &[f32], monochrome1: bool) -> Option<BreastDensityEstimate> {
    if pixels.len() < 64 {
        return None;
    }
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &p in pixels {
        if p.is_finite() {
            if p < min_v {
                min_v = p;
            }
            if p > max_v {
                max_v = p;
            }
        }
    }
    let span = max_v - min_v;
    if !span.is_finite() || span <= 1e-6 {
        return None;
    }

    // Normalize to 0..1 where 0 = background air and 1 = densest tissue.
    let norm = |p: f32| -> f32 {
        let u = ((p - min_v) / span).clamp(0.0, 1.0);
        if monochrome1 { 1.0 - u } else { u }
    };

    // Build a 256-bin histogram to separate background air (low bin) from breast tissue.
    let mut hist = [0usize; 256];
    let mut valid_n = 0usize;
    for &p in pixels {
        if p.is_finite() {
            let b = (norm(p) * 255.0).round() as usize;
            hist[b.min(255)] += 1;
            valid_n += 1;
        }
    }
    if valid_n < 64 {
        return None;
    }

    // Background air cutoff: 8% of dynamic range (excludes black air & collimator border).
    let air_bin = 20usize;
    let mut breast_pixels = 0usize;
    let mut sum_tissue = 0.0f64;
    for (b, &cnt) in hist.iter().enumerate().skip(air_bin) {
        breast_pixels += cnt;
        sum_tissue += (b as f64) * (cnt as f64);
    }
    if breast_pixels < 32 {
        return None;
    }

    // Fibroglandular cutoff: pixels above 55% of dynamic range (normalized intensity >= 0.55)
    // represent radiopaque fibroglandular parenchyma vs radiolucent adipose tissue.
    let dense_bin = 140usize;
    let mut dense_pixels = 0usize;
    for &cnt in hist.iter().skip(dense_bin) {
        dense_pixels += cnt;
    }
    let _mean_tissue = sum_tissue / breast_pixels as f64;
    let dense_percent = (dense_pixels as f64 / breast_pixels as f64) * 100.0;
    let birads_category = if dense_percent < 25.0 {
        'A'
    } else if dense_percent < 50.0 {
        'B'
    } else if dense_percent < 75.0 {
        'C'
    } else {
        'D'
    };

    Some(BreastDensityEstimate {
        dense_percent,
        birads_category,
        breast_pixels,
        dense_pixels,
    })
}

/// Mammogram ACR breast density estimate paired with a pixel-wise fibroglandular mask overlay.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct BreastDensityMask {
    pub width: usize,
    pub height: usize,
    pub estimate: BreastDensityEstimate,
    /// Mammogram grayscale blended with translucent emerald/cyan fibroglandular parenchyma highlight (`width * height * 4`).
    pub blended_rgba: Vec<u8>,
}

/// Segments the breast silhouette and fibroglandular parenchyma from a mammogram (`width × height`)
/// and returns both the ACR BI-RADS density estimate and a visual RGBA overlay showing the
/// fibroglandular mask (`dense_threshold_01` defaults to `0.55` when `None`).
pub fn compute_breast_density_mask(
    pixels: &[f32],
    width: usize,
    height: usize,
    monochrome1: bool,
    dense_threshold_01: Option<f32>,
) -> Option<BreastDensityMask> {
    let n = width.checked_mul(height)?;
    if n < 64 || pixels.len() != n {
        return None;
    }
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &p in pixels {
        if p.is_finite() {
            min_v = min_v.min(p);
            max_v = max_v.max(p);
        }
    }
    let span = max_v - min_v;
    if !span.is_finite() || span <= 1e-6 {
        return None;
    }
    let air_cut = 20.0 / 255.0;
    let dense_cut = dense_threshold_01.unwrap_or(140.0 / 255.0).clamp(0.15, 0.90);

    let mut breast_pixels = 0usize;
    let mut dense_pixels = 0usize;
    let mut blended_rgba = vec![0u8; n * 4];

    for (i, &p) in pixels.iter().enumerate() {
        let u = if p.is_finite() {
            let raw = ((p - min_v) / span).clamp(0.0, 1.0);
            if monochrome1 { 1.0 - raw } else { raw }
        } else {
            0.0
        };
        let g = (u * 255.0).round().clamp(0.0, 255.0) as u8;
        let rgba = if u >= dense_cut {
            breast_pixels += 1;
            dense_pixels += 1;
            // Highlight fibroglandular dense parenchyma in translucent magenta/rose over grayscale
            let r = (g as f32 * 0.55 + 235.0 * 0.45).round() as u8;
            let gg = (g as f32 * 0.55 + 55.0 * 0.45).round() as u8;
            let b = (g as f32 * 0.55 + 165.0 * 0.45).round() as u8;
            [r, gg, b, 255]
        } else if u >= air_cut {
            breast_pixels += 1;
            // Subtle teal tint on adipose breast tissue to distinguish from background air
            let r = (g as f32 * 0.90).round() as u8;
            let gg = (g as f32 * 0.95 + 12.0).min(255.0).round() as u8;
            let b = (g as f32 * 0.95 + 18.0).min(255.0).round() as u8;
            [r, gg, b, 255]
        } else {
            [g, g, g, 255]
        };
        blended_rgba[i * 4..i * 4 + 4].copy_from_slice(&rgba);
    }
    if breast_pixels < 32 {
        return None;
    }
    let dense_percent = (dense_pixels as f64 / breast_pixels as f64) * 100.0;
    let birads_category = if dense_percent < 25.0 {
        'A'
    } else if dense_percent < 50.0 {
        'B'
    } else if dense_percent < 75.0 {
        'C'
    } else {
        'D'
    };

    Some(BreastDensityMask {
        width,
        height,
        estimate: BreastDensityEstimate {
            dense_percent,
            birads_category,
            breast_pixels,
            dense_pixels,
        },
        blended_rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dicom_index::{DominantPlane, SliceRef};
    use std::path::PathBuf;

    fn mk_series(desc: &str, modality: &str, n_slices: usize) -> Series {
        Series {
            uid: format!("1.2.3.{desc}"),
            number: 1,
            description: desc.into(),
            modality: modality.into(),
            rows: 2048,
            columns: 1664,
            normal: None,
            dominant_plane: DominantPlane::Unknown,
            frame_of_reference_uid: None,
            acquisition_time_secs: None,
            acquisition_number: None,
            convolution_kernel: None,
            window_center: None,
            window_width: None,
            mpr_group_id: None,
            slices: (0..n_slices)
                .map(|i| SliceRef {
                    path: PathBuf::from(format!("/nonexistent/{desc}_{i}.dcm")),
                    frame: i as u32,
                    instance: (i + 1) as i64,
                    position: None,
                    orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                    is_3d_plane: false,
                    spacing: Some((0.07, 0.07)),
                    slice_location: None,
                    frame_of_reference_uid: None,
                })
                .collect(),
        }
    }

    fn mk_study(series: Vec<Series>) -> Study {
        Study {
            uid: "1.2.840.999".into(),
            patient_name: "TEST^PATIENT".into(),
            patient_id: "P1".into(),
            birth_date: "1975-01-01".into(),
            date: "2026-12-24".into(),
            description: "SCREENING MAMMOGRAM".into(),
            accession: String::new(),
            series,
            mpr_groups: Vec::new(),
            reformats: Vec::new(),
            cut_badges: Vec::new(),
            full_volumes: Vec::new(),
            files_missing: false,
        }
    }

    #[test]
    fn plans_standard_4_view_and_prefers_2d_or_tomo() {
        let study = mk_study(vec![
            mk_series("L-MLO", "MG", 1),
            mk_series("R-CC", "MG", 1),
            mk_series("L-CC", "MG", 1),
            mk_series("R-MLO", "MG", 1),
            mk_series("R-CC TOMO", "MG", 45),
            mk_series("L-CC TOMO", "MG", 45),
            mk_series("R-MLO TOMO", "MG", 45),
            mk_series("L-MLO TOMO", "MG", 45),
        ]);
        let plan_2d = plan_mammography_hanging(&study, false).unwrap();
        assert_eq!((plan_2d.rows, plan_2d.cols), (2, 2));
        assert!(plan_2d.has_tomosynthesis);
        assert_eq!(
            plan_2d.cells,
            vec![
                Some((1, MammoSlot::Rcc)),
                Some((2, MammoSlot::Lcc)),
                Some((3, MammoSlot::Rmlo)),
                Some((0, MammoSlot::Lmlo)),
            ]
        );
        let plan_dbt = plan_mammography_hanging(&study, true).unwrap();
        assert_eq!(
            plan_dbt.cells,
            vec![
                Some((4, MammoSlot::Rcc)),
                Some((5, MammoSlot::Lcc)),
                Some((6, MammoSlot::Rmlo)),
                Some((7, MammoSlot::Lmlo)),
            ]
        );
    }

    #[test]
    fn plans_2_view_cc_only_layout() {
        let study = mk_study(vec![
            mk_series("LEFT CC", "MG", 1),
            mk_series("RIGHT CC", "MG", 1),
        ]);
        let plan = plan_mammography_hanging(&study, false).unwrap();
        assert_eq!((plan.rows, plan.cols), (1, 2));
        assert_eq!(
            plan.cells,
            vec![Some((1, MammoSlot::Rcc)), Some((0, MammoSlot::Lcc))]
        );
    }

    #[test]
    fn breast_density_classifies_acr_categories() {
        // 500 air pixels (0.0), 400 adipose (0.3), 100 dense (0.9) => 20% dense => ACR A
        let mut fatty = vec![0.0f32; 500];
        fatty.extend(std::iter::repeat_n(300.0f32, 400));
        fatty.extend(std::iter::repeat_n(900.0f32, 100));
        let est_a = estimate_breast_density(&fatty, false).unwrap();
        assert_eq!(est_a.birads_category, 'A');
        assert!((est_a.dense_percent - 20.0).abs() < 0.5);

        // 400 air, 100 adipose (0.3), 500 dense (0.95) => 83.3% dense => ACR D
        let mut dense = vec![0.0f32; 400];
        dense.extend(std::iter::repeat_n(300.0f32, 100));
        dense.extend(std::iter::repeat_n(950.0f32, 500));
        let est_d = estimate_breast_density(&dense, false).unwrap();
        assert_eq!(est_d.birads_category, 'D');
        assert!(est_d.dense_percent > 80.0);
    }
}

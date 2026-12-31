//! Smart Hanging Protocols: automatic clinical viewport arrangement by exam
//! description, contrast phase, MR pulse sequence, and CT reconstruction kernel.
//!
//! Pure-Rust logic with zero UI dependencies so it can be unit-tested exhaustively
//! and triggered either automatically on study open or on demand from the toolbar.

use crate::dicom_index::{Series, Study};

/// Semantic clinical slot assigned to a viewport cell by a Smart Hanging plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartSlot {
    // Multi-phase CT
    CtNonContrast,
    CtArterial,
    CtVenous,
    CtDelayed,
    // Multi-sequence MR (Brain / Body)
    MrT1,
    MrT2,
    MrFlair,
    MrDwiAdc,
    MrT1Post,
    MrSwiGre,
    // Multi-kernel CT
    CtSoftTissue,
    CtLung,
    CtBone,
}

impl SmartSlot {
    /// Short badge label shown in status notifications / tooltips.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::CtNonContrast => "Non-Con",
            Self::CtArterial => "Arterial",
            Self::CtVenous => "Venous",
            Self::CtDelayed => "Delayed",
            Self::MrT1 => "T1",
            Self::MrT2 => "T2",
            Self::MrFlair => "FLAIR",
            Self::MrDwiAdc => "DWI/ADC",
            Self::MrT1Post => "T1+C",
            Self::MrSwiGre => "SWI/GRE",
            Self::CtSoftTissue => "Soft",
            Self::CtLung => "Lung",
            Self::CtBone => "Bone",
        }
    }

    /// Optional recommended `(level, width)` window for CT kernel slots.
    pub const fn recommended_window(self) -> Option<(f64, f64)> {
        match self {
            Self::CtLung => Some((-600.0, 1500.0)),
            Self::CtSoftTissue => Some((40.0, 400.0)),
            Self::CtBone => Some((400.0, 1800.0)),
            _ => None,
        }
    }
}

/// High-level protocol family selected for a study.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartProtocolKind {
    MultiPhaseCt,
    MultiSequenceMr,
    MultiKernelCt,
}

impl SmartProtocolKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::MultiPhaseCt => {
                crate::i18n::l("Multi-Phase CT", "TC Multifase")
            }
            Self::MultiSequenceMr => {
                crate::i18n::l("Multi-Sequence MR", "RM Multisecuencia")
            }
            Self::MultiKernelCt => {
                crate::i18n::l("Multi-Kernel CT", "TC Multi-Filtro")
            }
        }
    }
}

/// Planned viewport layout produced by [`plan_smart_hanging`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartHangingPlan {
    pub kind: SmartProtocolKind,
    pub rows: usize,
    pub cols: usize,
    /// Ordered viewport cells (`(series_index, slot)`). Length <= `rows * cols`.
    pub cells: Vec<(usize, SmartSlot)>,
    /// Whether slices should be linked across viewports automatically.
    pub link_slices: bool,
}

fn is_scout_or_auxiliary(s: &Series) -> bool {
    if s.slices.len() < 6 {
        return true;
    }
    let d = s.description.to_ascii_lowercase();
    let bad = [
        "scout",
        "topogram",
        "topo",
        "localizer",
        "loc ",
        "surview",
        "scanogram",
        "dose report",
        "patient protocol",
        "smartprep",
        "bolus track",
        "monitoring",
        "calibrat",
        "mip",
        "3d",
        "vr ",
    ];
    bad.iter().any(|k| d.contains(k))
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

/// Classifies a CT series into one of the four dynamic contrast phases, if recognizable.
pub fn classify_ct_phase(s: &Series) -> Option<SmartSlot> {
    if !s.modality.eq_ignore_ascii_case("CT") || is_scout_or_auxiliary(s) {
        return None;
    }
    let d = s.description.to_ascii_lowercase();
    // Delayed / equilibrium / excretory first (often also mentions "post" or "contrast").
    if contains_any(
        &d,
        &[
            "delay",
            "tard",
            "equil",
            "excret",
            "urogr",
            "3min",
            "3 min",
            "5min",
            "5 min",
            "7min",
            "10min",
            "late phase",
            "washout",
        ],
    ) {
        return Some(SmartSlot::CtDelayed);
    }
    // Non-contrast / pre-contrast before arterial/venous (handles "non-contrast" vs "contrast").
    if contains_any(
        &d,
        &[
            "non-con",
            "noncon",
            "non con",
            "without",
            "w/o",
            "sin contraste",
            "sin cte",
            "pre-con",
            "precon",
            "pre con",
            "precontrast",
            "basal",
            "simple",
            "native",
            "unenh",
            "plain",
            "nc ",
            " nc",
        ],
    ) || d == "pre"
        || d.starts_with("pre ")
        || d.ends_with(" pre")
    {
        return Some(SmartSlot::CtNonContrast);
    }
    // Arterial / angiographic phase.
    if contains_any(
        &d,
        &[
            "arter",
            "art ",
            " art",
            "angio",
            "cta",
            "bolus",
            "early",
            "aort",
            "carot",
            "willis",
            "cow",
            "pulm art",
            "ctpa",
            "pe ",
            "tep",
            "25s",
            "30s",
            "35s",
        ],
    ) {
        return Some(SmartSlot::CtArterial);
    }
    // Venous / portal venous phase.
    if contains_any(
        &d,
        &[
            "venous",
            "venos",
            "portal",
            "pv ",
            " pv",
            "pvp",
            "70s",
            "65s",
            "60s",
            "post",
            "con contraste",
            "con cte",
            "+c",
            "c+",
            "contrast",
            "enhanc",
        ],
    ) {
        return Some(SmartSlot::CtVenous);
    }
    None
}

/// Classifies an MR series into a standard clinical sequence bucket.
pub fn classify_mr_sequence(s: &Series) -> Option<SmartSlot> {
    if !s.modality.eq_ignore_ascii_case("MR") || is_scout_or_auxiliary(s) {
        return None;
    }
    let d = s.description.to_ascii_lowercase();
    let is_post = contains_any(
        &d,
        &[
            "+c",
            "c+",
            "gd",
            "gad",
            "post",
            "ce ",
            " ce",
            "contrast",
            "cte",
        ],
    );
    if contains_any(&d, &["flair", "dark-fluid", "dark fluid", "tirm", "fluid"]) {
        return Some(SmartSlot::MrFlair);
    }
    if contains_any(
        &d,
        &[
            "dwi", "diff", "trace", "b1000", "b800", "adc", "resolve", "ep2d_diff",
        ],
    ) {
        return Some(SmartSlot::MrDwiAdc);
    }
    if contains_any(
        &d,
        &["swi", "suscept", "t2*", "t2star", "hemo", "swan", "gre"],
    ) {
        return Some(SmartSlot::MrSwiGre);
    }
    if contains_any(
        &d,
        &["t1", "mprage", "mp-rage", "bravo", "fspgr", "spgr", "vibe", "lava", "thrive"],
    ) {
        return if is_post {
            Some(SmartSlot::MrT1Post)
        } else {
            Some(SmartSlot::MrT1)
        };
    }
    if contains_any(
        &d,
        &["t2", "tse", "fse", "propeller", "blade", "fiesta", "ciss", "space", "haste", "stir"],
    ) {
        return Some(SmartSlot::MrT2);
    }
    None
}

/// Classifies a CT series by reconstruction kernel (Lung / Soft Tissue / Bone).
pub fn classify_ct_kernel(s: &Series) -> Option<SmartSlot> {
    if !s.modality.eq_ignore_ascii_case("CT") || is_scout_or_auxiliary(s) {
        return None;
    }
    let desc = s.description.to_ascii_lowercase();
    let kern = s
        .convolution_kernel
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let combined = format!("{desc} {kern}");

    if contains_any(
        &combined,
        &[
            "lung", "pulm", "hrct", "b70", "b80", "bl57", "bl64", "fc51", "fc52", "fc81", "i70",
            "sharp",
        ],
    ) {
        return Some(SmartSlot::CtLung);
    }
    if contains_any(
        &combined,
        &[
            "bone", "oseo", "óseo", "hueso", "osteo", "b60", "br59", "br64", "fc30", "fc80",
            "i50", "spine",
        ],
    ) {
        return Some(SmartSlot::CtBone);
    }
    if contains_any(
        &combined,
        &[
            "soft", "mediast", "std", "standard", "b30", "b31", "b40", "br36", "br40", "fc08",
            "fc13", "fc18", "body", "abdo", "tissue", "tejido",
        ],
    ) {
        return Some(SmartSlot::CtSoftTissue);
    }
    None
}

fn pick_best_for_slot(
    series: &[Series],
    candidates: &[(usize, SmartSlot)],
    target: SmartSlot,
) -> Option<usize> {
    candidates
        .iter()
        .filter(|&&(_, slot)| slot == target)
        .map(|&(ri, _)| ri)
        .max_by_key(|&ri| {
            let s = &series[ri];
            // Prefer axial orientation first, then higher slice count (thinner reconstruction).
            let axial_bonus = usize::from(matches!(
                s.dominant_plane,
                crate::dicom_index::DominantPlane::Axial
            ));
            (axial_bonus, s.slices.len())
        })
}

fn grid_for_count(n: usize) -> (usize, usize) {
    match n {
        0 | 1 => (1, 1),
        2 => (1, 2),
        3 => (1, 3),
        _ => (2, 2),
    }
}

/// Computes an automatic clinical Smart Hanging layout for `study`, if it matches
/// a multi-phase CT, multi-sequence MR, or multi-kernel CT pattern.
pub fn plan_smart_hanging(study: &Study) -> Option<SmartHangingPlan> {
    if study.series.len() < 2 {
        return None;
    }

    // 1) Multi-phase CT (Non-Contrast -> Arterial -> Venous -> Delayed)
    let ct_phases: Vec<(usize, SmartSlot)> = study
        .series
        .iter()
        .enumerate()
        .filter_map(|(ri, s)| classify_ct_phase(s).map(|slot| (ri, slot)))
        .collect();
    let phase_order = [
        SmartSlot::CtNonContrast,
        SmartSlot::CtArterial,
        SmartSlot::CtVenous,
        SmartSlot::CtDelayed,
    ];
    let mut phase_cells: Vec<(usize, SmartSlot)> = Vec::new();
    for slot in phase_order {
        if let Some(ri) = pick_best_for_slot(&study.series, &ct_phases, slot) {
            phase_cells.push((ri, slot));
        }
    }
    if phase_cells.len() >= 2 {
        let (rows, cols) = grid_for_count(phase_cells.len());
        return Some(SmartHangingPlan {
            kind: SmartProtocolKind::MultiPhaseCt,
            rows,
            cols,
            cells: phase_cells,
            link_slices: true,
        });
    }

    // 2) Multi-sequence MR (Brain / Body: T1 / T2 / FLAIR / DWI+ADC / T1+C / SWI)
    let mr_seqs: Vec<(usize, SmartSlot)> = study
        .series
        .iter()
        .enumerate()
        .filter_map(|(ri, s)| classify_mr_sequence(s).map(|slot| (ri, slot)))
        .collect();
    let mr_order = [
        SmartSlot::MrT1,
        SmartSlot::MrT2,
        SmartSlot::MrFlair,
        SmartSlot::MrDwiAdc,
        SmartSlot::MrT1Post,
        SmartSlot::MrSwiGre,
    ];
    let mut mr_cells: Vec<(usize, SmartSlot)> = Vec::new();
    for slot in mr_order {
        if mr_cells.len() >= 4 {
            break;
        }
        if let Some(ri) = pick_best_for_slot(&study.series, &mr_seqs, slot) {
            mr_cells.push((ri, slot));
        }
    }
    if mr_cells.len() >= 2 {
        let (rows, cols) = grid_for_count(mr_cells.len());
        return Some(SmartHangingPlan {
            kind: SmartProtocolKind::MultiSequenceMr,
            rows,
            cols,
            cells: mr_cells,
            link_slices: true,
        });
    }

    // 3) Multi-kernel CT (Soft Tissue / Lung / Bone)
    let ct_kernels: Vec<(usize, SmartSlot)> = study
        .series
        .iter()
        .enumerate()
        .filter_map(|(ri, s)| classify_ct_kernel(s).map(|slot| (ri, slot)))
        .collect();
    let kernel_order = [
        SmartSlot::CtSoftTissue,
        SmartSlot::CtLung,
        SmartSlot::CtBone,
    ];
    let mut kernel_cells: Vec<(usize, SmartSlot)> = Vec::new();
    for slot in kernel_order {
        if let Some(ri) = pick_best_for_slot(&study.series, &ct_kernels, slot) {
            kernel_cells.push((ri, slot));
        }
    }
    if kernel_cells.len() >= 2 {
        let (rows, cols) = grid_for_count(kernel_cells.len());
        return Some(SmartHangingPlan {
            kind: SmartProtocolKind::MultiKernelCt,
            rows,
            cols,
            cells: kernel_cells,
            link_slices: true,
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dicom_index::{DominantPlane, SliceRef};

    fn fake_series(modality: &str, desc: &str, kernel: Option<&str>, n_slices: usize) -> Series {
        Series {
            uid: format!("1.2.3.{desc}"),
            number: 1,
            description: desc.to_string(),
            modality: modality.to_string(),
            dominant_plane: DominantPlane::Axial,
            convolution_kernel: kernel.map(str::to_string),
            slices: (0..n_slices).map(|_| SliceRef::default()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn plans_four_phase_ct_in_chronological_order() {
        let study = Study {
            series: vec![
                fake_series("CT", "Scout Topogram", None, 2),
                fake_series("CT", "Abdomen Delayed 5min", None, 90),
                fake_series("CT", "Abdomen Portal Venous 70s", None, 120),
                fake_series("CT", "Abdomen Arterial Phase", None, 110),
                fake_series("CT", "Abdomen Non-Contrast Basal", None, 100),
            ],
            ..Default::default()
        };
        let plan = plan_smart_hanging(&study).expect("multi-phase CT plan");
        assert_eq!(plan.kind, SmartProtocolKind::MultiPhaseCt);
        assert_eq!((plan.rows, plan.cols), (2, 2));
        assert!(plan.link_slices);
        assert_eq!(
            plan.cells,
            vec![
                (4, SmartSlot::CtNonContrast),
                (3, SmartSlot::CtArterial),
                (2, SmartSlot::CtVenous),
                (1, SmartSlot::CtDelayed),
            ]
        );
    }

    #[test]
    fn plans_brain_mr_2x2_t1_t2_flair_dwi() {
        let study = Study {
            series: vec![
                fake_series("MR", "3-Plane Localizer", None, 3),
                fake_series("MR", "AX T2 FLAIR", None, 32),
                fake_series("MR", "AX DWI b1000", None, 32),
                fake_series("MR", "AX T1 MPRAGE", None, 160),
                fake_series("MR", "AX T2 TSE", None, 32),
            ],
            ..Default::default()
        };
        let plan = plan_smart_hanging(&study).expect("brain MR plan");
        assert_eq!(plan.kind, SmartProtocolKind::MultiSequenceMr);
        assert_eq!((plan.rows, plan.cols), (2, 2));
        assert_eq!(
            plan.cells,
            vec![
                (3, SmartSlot::MrT1),
                (4, SmartSlot::MrT2),
                (1, SmartSlot::MrFlair),
                (2, SmartSlot::MrDwiAdc),
            ]
        );
    }

    #[test]
    fn plans_chest_ct_soft_lung_bone_kernels() {
        let study = Study {
            series: vec![
                fake_series("CT", "Chest Axial", Some("B70f"), 220),
                fake_series("CT", "Chest Axial", Some("B31f"), 220),
                fake_series("CT", "Chest Bone", Some("B60f"), 220),
            ],
            ..Default::default()
        };
        let plan = plan_smart_hanging(&study).expect("multi-kernel CT plan");
        assert_eq!(plan.kind, SmartProtocolKind::MultiKernelCt);
        assert_eq!((plan.rows, plan.cols), (1, 3));
        assert_eq!(
            plan.cells,
            vec![
                (1, SmartSlot::CtSoftTissue),
                (0, SmartSlot::CtLung),
                (2, SmartSlot::CtBone),
            ]
        );
        assert_eq!(
            SmartSlot::CtLung.recommended_window(),
            Some((-600.0, 1500.0))
        );
    }
}

// SPDX-License-Identifier: LGPL-3.0-or-later
//! Couinaud hepatic segmentation (Segments I–VIII) & focal liver lesion structured reporting.
//!
//! Literature references:
//! - Couinaud C. *Le foie: études anatomiques et chirurgicales* (Masson, Paris, 1957).
//! - Bismuth H. Surgical anatomy and anatomical surgery of the liver (*World J Surg* 1982; 6:3–9).
//! - ACR LI-RADS v2018 CT/MRI diagnostic categories (LR-1 through LR-5, LR-M, LR-TIV).

#![allow(dead_code)]

use super::guided_measurements::ClinicalFlag;

/// Anatomical Couinaud hepatic segment (I through VIII, with IV divided into IVa/IVb).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CouinaudSegment {
    /// Segment I — Caudate lobe (posterior to porta hepatis, anterior to IVC).
    SegI,
    /// Segment II — Left lateral superior (left of LHV, above left portal vein).
    SegII,
    /// Segment III — Left lateral inferior (left of LHV, below left portal vein).
    SegIII,
    /// Segment IVa — Left medial superior (between LHV and MHV, above portal bifurcation).
    SegIVa,
    /// Segment IVb — Left medial inferior (between LHV and MHV, below portal bifurcation).
    SegIVb,
    /// Segment V — Right anterior inferior (between MHV and RHV, below portal bifurcation).
    SegV,
    /// Segment VI — Right posterior inferior (right/posterior to RHV, below portal bifurcation).
    SegVI,
    /// Segment VII — Right posterior superior (right/posterior to RHV, above portal bifurcation).
    SegVII,
    /// Segment VIII — Right anterior superior (between MHV and RHV, above portal bifurcation).
    #[default]
    SegVIII,
}

impl CouinaudSegment {
    pub const ALL: [Self; 9] = [
        Self::SegI,
        Self::SegII,
        Self::SegIII,
        Self::SegIVa,
        Self::SegIVb,
        Self::SegV,
        Self::SegVI,
        Self::SegVII,
        Self::SegVIII,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::SegI => "I",
            Self::SegII => "II",
            Self::SegIII => "III",
            Self::SegIVa => "IVa",
            Self::SegIVb => "IVb",
            Self::SegV => "V",
            Self::SegVI => "VI",
            Self::SegVII => "VII",
            Self::SegVIII => "VIII",
        }
    }

    pub fn anatomy_name(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::SegI, false) => "Caudate lobe",
            (Self::SegI, true) => "Lóbulo caudado",
            (Self::SegII, false) => "Left lateral superior",
            (Self::SegII, true) => "Lateral izquierdo superior",
            (Self::SegIII, false) => "Left lateral inferior",
            (Self::SegIII, true) => "Lateral izquierdo inferior",
            (Self::SegIVa, false) => "Left medial superior",
            (Self::SegIVa, true) => "Medial izquierdo superior",
            (Self::SegIVb, false) => "Left medial inferior",
            (Self::SegIVb, true) => "Medial izquierdo inferior",
            (Self::SegV, false) => "Right anterior inferior",
            (Self::SegV, true) => "Anterior derecho inferior",
            (Self::SegVI, false) => "Right posterior inferior",
            (Self::SegVI, true) => "Posterior derecho inferior",
            (Self::SegVII, false) => "Right posterior superior",
            (Self::SegVII, true) => "Posterior derecho superior",
            (Self::SegVIII, false) => "Right anterior superior",
            (Self::SegVIII, true) => "Anterior derecho superior",
        }
    }

    pub fn lobe(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::SegI, false) => "Caudate lobe",
            (Self::SegI, true) => "Lóbulo caudado",
            (Self::SegII | Self::SegIII | Self::SegIVa | Self::SegIVb, false) => "Left hepatic lobe",
            (Self::SegII | Self::SegIII | Self::SegIVa | Self::SegIVb, true) => "Lóbulo hepático izquierdo",
            (_, false) => "Right hepatic lobe",
            (_, true) => "Lóbulo hepático derecho",
        }
    }
}

/// Classifies a focal liver lesion into its Couinaud segment using standard hepatic venous
/// (RHV, MHV, LHV / Cantlie line) and portal-bifurcation planes.
pub fn classify_couinaud_segment(
    is_caudate: bool,
    above_portal_plane: bool,
    left_of_mhv: bool,
    lateral_to_lhv: bool,
    posterior_to_rhv: bool,
) -> CouinaudSegment {
    if is_caudate {
        return CouinaudSegment::SegI;
    }
    if left_of_mhv {
        match (lateral_to_lhv, above_portal_plane) {
            (true, true) => CouinaudSegment::SegII,
            (true, false) => CouinaudSegment::SegIII,
            (false, true) => CouinaudSegment::SegIVa,
            (false, false) => CouinaudSegment::SegIVb,
        }
    } else {
        match (posterior_to_rhv, above_portal_plane) {
            (true, true) => CouinaudSegment::SegVII,
            (true, false) => CouinaudSegment::SegVI,
            (false, true) => CouinaudSegment::SegVIII,
            (false, false) => CouinaudSegment::SegV,
        }
    }
}

/// Optional ACR LI-RADS category for a focal hepatic observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiRadsCategory {
    #[default]
    NotApplicable,
    Lr1,
    Lr2,
    Lr3,
    Lr4,
    Lr5,
    LrM,
    LrTiv,
}

impl LiRadsCategory {
    pub const ALL: [Self; 8] = [
        Self::NotApplicable,
        Self::Lr1,
        Self::Lr2,
        Self::Lr3,
        Self::Lr4,
        Self::Lr5,
        Self::LrM,
        Self::LrTiv,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::NotApplicable => "—",
            Self::Lr1 => "LR-1",
            Self::Lr2 => "LR-2",
            Self::Lr3 => "LR-3",
            Self::Lr4 => "LR-4",
            Self::Lr5 => "LR-5",
            Self::LrM => "LR-M",
            Self::LrTiv => "LR-TIV",
        }
    }

    pub fn flag(self) -> ClinicalFlag {
        match self {
            Self::NotApplicable | Self::Lr1 | Self::Lr2 => ClinicalFlag::Normal,
            Self::Lr3 => ClinicalFlag::Borderline,
            Self::Lr4 | Self::Lr5 | Self::LrM | Self::LrTiv => ClinicalFlag::Abnormal,
        }
    }
}

/// One tagged focal liver lesion in a Couinaud segment.
#[derive(Debug, Clone)]
pub struct LiverLesionEntry {
    pub segment: CouinaudSegment,
    pub diameter_mm: f64,
    pub description: String,
    pub lirads: LiRadsCategory,
}

/// Formats all tagged liver lesions into a concise structured report paragraph.
pub fn format_couinaud_report(lesions: &[LiverLesionEntry], es: bool) -> Option<String> {
    if lesions.is_empty() {
        return None;
    }
    let mut lines = Vec::with_capacity(lesions.len() + 1);
    lines.push(if es {
        "Lesiones focales hepáticas (segmentación de Couinaud):".to_string()
    } else {
        "Focal hepatic lesions (Couinaud segmentation):".to_string()
    });
    for (idx, l) in lesions.iter().enumerate() {
        let lr = if l.lirads == LiRadsCategory::NotApplicable {
            String::new()
        } else {
            format!(" [{}]", l.lirads.code())
        };
        let desc = l.description.trim();
        let desc_part = if desc.is_empty() {
            String::new()
        } else {
            format!(" — {desc}")
        };
        if es {
            lines.push(format!(
                "  {}. Segmento {} ({}, {}): {:.1} mm{}{}",
                idx + 1,
                l.segment.code(),
                l.segment.anatomy_name(true),
                l.segment.lobe(true),
                l.diameter_mm,
                lr,
                desc_part
            ));
        } else {
            lines.push(format!(
                "  {}. Segment {} ({}, {}): {:.1} mm{}{}",
                idx + 1,
                l.segment.code(),
                l.segment.anatomy_name(false),
                l.segment.lobe(false),
                l.diameter_mm,
                lr,
                desc_part
            ));
        }
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couinaud_landmark_classifier_maps_all_nine_segments() {
        assert_eq!(classify_couinaud_segment(true, true, false, false, false), CouinaudSegment::SegI);
        assert_eq!(classify_couinaud_segment(false, true, true, true, false), CouinaudSegment::SegII);
        assert_eq!(classify_couinaud_segment(false, false, true, true, false), CouinaudSegment::SegIII);
        assert_eq!(classify_couinaud_segment(false, true, true, false, false), CouinaudSegment::SegIVa);
        assert_eq!(classify_couinaud_segment(false, false, true, false, false), CouinaudSegment::SegIVb);
        assert_eq!(classify_couinaud_segment(false, false, false, false, false), CouinaudSegment::SegV);
        assert_eq!(classify_couinaud_segment(false, false, false, false, true), CouinaudSegment::SegVI);
        assert_eq!(classify_couinaud_segment(false, true, false, false, true), CouinaudSegment::SegVII);
        assert_eq!(classify_couinaud_segment(false, true, false, false, false), CouinaudSegment::SegVIII);
    }

    #[test]
    fn couinaud_report_formats_lesions_with_lirads() {
        let rep = format_couinaud_report(
            &[LiverLesionEntry {
                segment: CouinaudSegment::SegVIII,
                diameter_mm: 24.5,
                description: "Arterial hyperenhancement with washout".into(),
                lirads: LiRadsCategory::Lr5,
            }],
            false,
        )
        .unwrap();
        assert!(rep.contains("Segment VIII"));
        assert!(rep.contains("24.5 mm"));
        assert!(rep.contains("[LR-5]"));
    }
}

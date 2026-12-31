// SPDX-License-Identifier: LGPL-3.0-or-later
//! Reviewable AI Findings workflow (Confirm / Correct / Discard) & per-study AI status badges.
//!
//! Ensures AI-generated organ volumes, 3D lesion measurements, and segmentation findings are
//! explicitly reviewed by the radiologist before entering the clinical report, and persists
//! review state per study UID so the Study Browser can display `✦` (AI ready/reviewed) and
//! `⚙` (AI running) badges.

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Radiologist review decision for an individual AI-generated finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AiReviewStatus {
    #[default]
    Pending,
    Confirmed,
    Corrected,
    Discarded,
}

impl AiReviewStatus {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Pending => "○",
            Self::Confirmed => "✓",
            Self::Corrected => "✎",
            Self::Discarded => "✕",
        }
    }

    pub fn label(self, es: bool) -> &'static str {
        match (self, es) {
            (Self::Pending, false) => "Pending",
            (Self::Pending, true) => "Pendiente",
            (Self::Confirmed, false) => "Confirmed",
            (Self::Confirmed, true) => "Confirmado",
            (Self::Corrected, false) => "Corrected",
            (Self::Corrected, true) => "Corregido",
            (Self::Discarded, false) => "Discarded",
            (Self::Discarded, true) => "Descartado",
        }
    }
}

/// One reviewable AI finding (segmented organ volume, 3D lesion volumetry, or detection).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiFinding {
    pub id: String,
    pub label: String,
    pub measurement: String,
    pub status: AiReviewStatus,
    /// Radiologist's edited note / corrected value (used when `status == Corrected`).
    pub corrected_text: String,
}

impl AiFinding {
    pub fn new(id: impl Into<String>, label: impl Into<String>, measurement: impl Into<String>) -> Self {
        let label = label.into();
        let measurement = measurement.into();
        let corrected_text = format!("{label}: {measurement}");
        Self {
            id: id.into(),
            label,
            measurement,
            status: AiReviewStatus::Pending,
            corrected_text,
        }
    }

    /// Returns the report line if accepted (`Confirmed` or `Corrected`), or `None` if `Pending`/`Discarded`.
    pub fn report_line(&self) -> Option<String> {
        match self.status {
            AiReviewStatus::Confirmed => Some(format!("- {}: {}", self.label, self.measurement)),
            AiReviewStatus::Corrected => {
                let t = self.corrected_text.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(format!("- {t}"))
                }
            }
            AiReviewStatus::Pending | AiReviewStatus::Discarded => None,
        }
    }
}

/// Study-level AI indicator shown in the Study Browser (`✦` = results ready, `⚙` = AI running).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiStudyBadge {
    None,
    Running,
    Ready,
    Reviewed,
}

impl AiStudyBadge {
    pub fn glyph(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Running => "⚙",
            Self::Ready | Self::Reviewed => "✦",
        }
    }
}

/// Persistent per-study reviewable AI findings store (`ai_findings.json` in app data dir).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AiReviewStore {
    pub by_study: HashMap<String, Vec<AiFinding>>,
}

impl AiReviewStore {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn badge_for(&self, study_uid: &str, running: bool) -> AiStudyBadge {
        if running {
            return AiStudyBadge::Running;
        }
        let Some(items) = self.by_study.get(study_uid) else {
            return AiStudyBadge::None;
        };
        if items.is_empty() {
            return AiStudyBadge::None;
        }
        if items.iter().all(|f| f.status != AiReviewStatus::Pending) {
            AiStudyBadge::Reviewed
        } else {
            AiStudyBadge::Ready
        }
    }

    /// Upserts findings for `study_uid`, preserving any existing radiologist review status
    /// on matching finding IDs.
    pub fn merge_findings(&mut self, study_uid: &str, incoming: Vec<AiFinding>) {
        let entry = self.by_study.entry(study_uid.to_string()).or_default();
        for mut f in incoming {
            if let Some(existing) = entry.iter_mut().find(|e| e.id == f.id) {
                existing.measurement = f.measurement;
                if existing.status == AiReviewStatus::Pending {
                    existing.corrected_text = f.corrected_text;
                }
            } else {
                f.status = AiReviewStatus::Pending;
                entry.push(f);
            }
        }
    }
}

/// Builds a report block containing ONLY `Confirmed` and `Corrected` AI findings.
pub fn format_reviewed_ai_report(findings: &[AiFinding], es: bool) -> Option<String> {
    let lines: Vec<String> = findings.iter().filter_map(AiFinding::report_line).collect();
    if lines.is_empty() {
        return None;
    }
    let header = if es {
        "Hallazgos cuantitativos asistidos por IA (revisados por el radiólogo):"
    } else {
        "AI-assisted quantitative findings (radiologist-reviewed):"
    };
    Some(format!("{header}\n{}", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_review_exports_only_confirmed_and_corrected_findings_and_persists() {
        let mut store = AiReviewStore::default();
        store.merge_findings(
            "1.2.3.study",
            vec![
                AiFinding::new("liver", "Liver", "1420.5 mL (54 HU)"),
                AiFinding::new("spleen", "Spleen", "185.0 mL (48 HU)"),
                AiFinding::new("artifact", "False vessel", "2.1 mL"),
            ],
        );
        assert_eq!(store.badge_for("1.2.3.study", false), AiStudyBadge::Ready);
        assert_eq!(store.badge_for("1.2.3.study", true), AiStudyBadge::Running);

        let list = store.by_study.get_mut("1.2.3.study").unwrap();
        list[0].status = AiReviewStatus::Confirmed;
        list[1].status = AiReviewStatus::Corrected;
        list[1].corrected_text = "Spleen: mildly enlarged (195 mL)".into();
        list[2].status = AiReviewStatus::Discarded;

        assert_eq!(store.badge_for("1.2.3.study", false), AiStudyBadge::Reviewed);
        let report = format_reviewed_ai_report(store.by_study.get("1.2.3.study").unwrap(), false).unwrap();
        assert!(report.contains("Liver: 1420.5 mL"));
        assert!(report.contains("mildly enlarged (195 mL)"));
        assert!(!report.contains("False vessel"));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ai_findings.json");
        store.save(&path);
        let loaded = AiReviewStore::load(&path);
        assert_eq!(loaded.badge_for("1.2.3.study", false), AiStudyBadge::Reviewed);
    }
}

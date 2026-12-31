//! Automatic PACS / DICOMweb prior-study prefetch matching and deduplication.
//!
//! Pure-Rust logic that constructs patient-scoped prior queries and filters
//! remote results against the currently open study and already-local studies.

use std::collections::HashSet;

use crate::net::{QueryFilter, StudyQueryResult};

/// Identifies which configured server returned a remote prior candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefetchSource {
    DimseNode(usize),
    DicomWeb(usize),
}

/// A remote prior study discovered on a configured PACS or DICOMweb server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePriorStudy {
    pub study: StudyQueryResult,
    pub source: PrefetchSource,
    pub source_name: String,
    pub retrieving: bool,
}

/// Builds a patient-scoped `QueryFilter` to locate prior studies for the active patient.
/// Returns `None` if neither `patient_id` nor `patient_name` carries usable text.
pub fn build_prior_query(
    patient_id: &str,
    patient_name: &str,
    primary_modality: &str,
    same_modality_only: bool,
) -> Option<QueryFilter> {
    let pid = patient_id.trim();
    let pname = patient_name.trim();
    if pid.is_empty() && pname.is_empty() {
        return None;
    }
    let mut filter = QueryFilter::default();
    if !pid.is_empty() {
        filter.patient_id = pid.to_string();
    } else {
        filter.patient_name = pname.to_string();
    }
    if same_modality_only && !primary_modality.trim().is_empty() {
        filter.modality = primary_modality.trim().to_ascii_uppercase();
    }
    Some(filter)
}

fn modality_matches(study_modalities: &str, target_modality: &str) -> bool {
    let target = target_modality.trim();
    if target.is_empty() || study_modalities.trim().is_empty() {
        return true;
    }
    study_modalities
        .split(['\\', ',', '/', ' '])
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .any(|m| m.eq_ignore_ascii_case(target))
}

/// Filters, deduplicates, and sorts remote prior candidates newest-first,
/// excluding the current study and any study already present locally.
pub fn filter_prior_candidates(
    candidates: Vec<RemotePriorStudy>,
    current_study_uid: &str,
    local_study_uids: &HashSet<String>,
    same_modality_only: bool,
    primary_modality: &str,
    max_priors: usize,
) -> Vec<RemotePriorStudy> {
    let limit = max_priors.clamp(1, 20);
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<RemotePriorStudy> = Vec::new();

    for cand in candidates {
        let uid = cand.study.study_uid.trim();
        if uid.is_empty() || uid == current_study_uid || local_study_uids.contains(uid) {
            continue;
        }
        if same_modality_only && !modality_matches(&cand.study.modalities, primary_modality) {
            continue;
        }
        if !seen.insert(uid.to_string()) {
            continue;
        }
        out.push(cand);
    }

    // Sort newest prior first by DICOM YYYYMMDD date string, tie-breaking on UID.
    out.sort_by(|a, b| {
        b.study
            .study_date
            .cmp(&a.study.study_date)
            .then_with(|| a.study.study_uid.cmp(&b.study.study_uid))
    });
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_prior(uid: &str, date: &str, mod_str: &str) -> RemotePriorStudy {
        RemotePriorStudy {
            study: StudyQueryResult {
                study_uid: uid.into(),
                patient_name: "DOE^JANE".into(),
                patient_id: "P123".into(),
                study_date: date.into(),
                modalities: mod_str.into(),
                description: format!("Exam {date}"),
                ..Default::default()
            },
            source: PrefetchSource::DimseNode(0),
            source_name: "Hospital PACS".into(),
            retrieving: false,
        }
    }

    #[test]
    fn builds_patient_id_query_when_available() {
        let q = build_prior_query("P123", "DOE^JANE", "CT", true).expect("query");
        assert_eq!(q.patient_id, "P123");
        assert!(q.patient_name.is_empty());
        assert_eq!(q.modality, "CT");

        let q2 = build_prior_query("  ", "DOE^JANE", "MR", false).expect("name fallback");
        assert!(q2.patient_id.is_empty());
        assert_eq!(q2.patient_name, "DOE^JANE");
        assert!(q2.modality.is_empty());

        assert!(build_prior_query("", " ", "CT", true).is_none());
    }

    #[test]
    fn filters_dedups_and_sorts_newest_priors_first() {
        let local: HashSet<String> = ["1.2.local".to_string()].into_iter().collect();
        let cands = vec![
            mk_prior("1.2.current", "20261201", "CT"),
            mk_prior("1.2.local", "20260601", "CT"),
            mk_prior("1.2.old1", "20240115", "CT"),
            mk_prior("1.2.mr", "20251010", "MR"),
            mk_prior("1.2.mid", "20250901", "CT\\SR"),
            mk_prior("1.2.mid", "20250901", "CT"), // duplicate from second server
            mk_prior("1.2.oldest", "20230202", "CT"),
        ];
        let res = filter_prior_candidates(cands, "1.2.current", &local, true, "CT", 2);
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].study.study_uid, "1.2.mid");
        assert_eq!(res[1].study.study_uid, "1.2.old1");
    }
}

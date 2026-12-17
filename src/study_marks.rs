//! Previous-study detection, patient study ordering, and study-rank colour palette
//! (`IsiXImaging` — `PreviousStudyRule.swift`, `PatientStudyOrder.swift`, `StudyColourPalette.swift`).
//!
//! Ported from IsiX 6.1.5 under LGPL-3.0-or-later:
//! - Compares studies by calendar day (YYYYMMDD): same-day exams are never marked previous to
//!   each other; studies without a date or patient identifier are never marked previous.
//! - Supports comparing against either the patient's newest study in the local library
//!   (`Reference::Database`, default — so an older exam opened alone is still marked "Previous"
//!   and tinted with its study colour) or only against other open viewports (`Reference::OpenWindows`).
//! - Provides IsiX's 12-colour study palette and per-patient newest-first study ranking.

#![allow(dead_code)]

use std::collections::{BTreeSet, HashMap};

/// Which study a patient's exams are compared against to decide whether one is a previous exam.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviousStudyReference {
    /// Compare against the newest study of the patient in the library (open or not).
    Database = 0,
    /// Compare only against other studies currently open in viewports.
    OpenWindows = 1,
}

impl PreviousStudyReference {
    pub const fn from_stored(v: i32) -> Self {
        match v {
            1 => Self::OpenWindows,
            _ => Self::Database,
        }
    }
}

/// Calendar day represented as `(year, month, day)` for timezone-free DICOM `StudyDate` comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDay {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl CalendarDay {
    /// Parses a DICOM `StudyDate` (`YYYYMMDD`, `YYYY-MM-DD`, or `YYYY.MM.DD`) into a `CalendarDay`.
    pub fn parse_dicom_date(raw: &str) -> Option<Self> {
        let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() < 8 {
            return None;
        }
        let year = digits[0..4].parse::<i32>().ok()?;
        let month = digits[4..6].parse::<u8>().ok()?;
        let day = digits[6..8].parse::<u8>().ok()?;
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        Some(Self { year, month, day })
    }
}

/// One open viewport's study metadata for previous-study comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenStudy {
    pub patient: String,
    pub date: Option<CalendarDay>,
    pub newest_in_database: Option<CalendarDay>,
}

/// Previous-study detection rules (`PreviousStudyRule.swift`).
pub struct PreviousStudyRule;

impl PreviousStudyRule {
    /// Normalized patient key ignoring surrounding spaces, case, and Latin diacritics;
    /// returns `None` for empty strings or `"0"` (which stands for no patient ID).
    pub fn patient_key(patient: &str) -> Option<String> {
        let trimmed = patient.trim();
        if trimmed.is_empty() || trimmed == "0" {
            return None;
        }
        let folded: String = trimmed
            .chars()
            .flat_map(fold_latin_char)
            .collect();
        if folded.is_empty() || folded == "0" {
            None
        } else {
            Some(folded)
        }
    }

    /// Newest calendar day among `dates`, or `None` if no valid date is present.
    pub fn newest<I: IntoIterator<Item = Option<CalendarDay>>>(dates: I) -> Option<CalendarDay> {
        dates.into_iter().flatten().max()
    }

    /// Indices in `studies` that are previous exams of their patient.
    ///
    /// With `PreviousStudyReference::Database`, compares against the newest of both the open
    /// studies and `newest_in_database` so an older exam opened alone in a single viewport is
    /// still recognized as a previous study.
    pub fn previous_indices(
        studies: &[OpenStudy],
        reference: PreviousStudyReference,
    ) -> BTreeSet<usize> {
        let mut newest_open: HashMap<String, CalendarDay> = HashMap::new();
        for st in studies {
            let (Some(key), Some(day)) = (Self::patient_key(&st.patient), st.date) else {
                continue;
            };
            newest_open
                .entry(key)
                .and_modify(|cur| {
                    if day > *cur {
                        *cur = day;
                    }
                })
                .or_insert(day);
        }
        let mut previous = BTreeSet::new();
        for (idx, st) in studies.iter().enumerate() {
            let (Some(key), Some(day)) = (Self::patient_key(&st.patient), st.date) else {
                continue;
            };
            let Some(&open_latest) = newest_open.get(&key) else {
                continue;
            };
            let mut latest = open_latest;
            if reference == PreviousStudyReference::Database
                && let Some(db_latest) = st.newest_in_database
                && db_latest > latest
            {
                latest = db_latest;
            }
            if day < latest {
                previous.insert(idx);
            }
        }
        previous
    }
}

/// RGB study colour (0..=1 components, matching `StudyColourPalette.swift`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudyColour {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl StudyColour {
    pub const fn new(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b }
    }

    pub fn to_rgb_u8(self) -> [u8; 3] {
        [
            (self.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }

    /// Brighter border tint derived from the study rank colour for dark-theme readability.
    pub fn border_rgb_u8(self) -> [u8; 3] {
        let boost = |c: f32| ((c * 1.45 + 0.18).clamp(0.0, 1.0) * 255.0).round() as u8;
        [boost(self.r), boost(self.g), boost(self.b)]
    }
}

/// IsiX's 12 viewer study colours (`StudyColourPalette.viewers`).
pub const STUDY_COLOUR_PALETTE: [StudyColour; 12] = [
    StudyColour::new(0.4, 0.4, 0.0),
    StudyColour::new(0.4, 0.0, 0.4),
    StudyColour::new(0.0, 0.4, 0.4),
    StudyColour::new(0.4, 0.0, 0.0),
    StudyColour::new(0.0, 0.4, 0.0),
    StudyColour::new(0.0, 0.0, 0.4),
    StudyColour::new(0.3, 0.5, 0.0),
    StudyColour::new(0.3, 0.0, 0.6),
    StudyColour::new(0.0, 0.5, 0.6),
    StudyColour::new(0.3, 0.0, 0.0),
    StudyColour::new(0.0, 0.5, 0.0),
    StudyColour::new(0.0, 0.0, 0.6),
];

/// Study rank colour & 1-based exam number for a viewport (`StudyColour.Mark`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudyMark {
    /// 1-based rank among the patient's studies (1 = newest, 2 = first prior, ...).
    pub number: usize,
    pub colour: StudyColour,
    pub is_previous: bool,
}

/// Ranks a patient's studies newest-first (undated studies last) and returns the 1-based rank
/// and palette colour for `study_uid` (`PatientStudyOrder.swift`).
pub fn study_mark_for_patient(
    study_uid: &str,
    patient_studies: &[(String, Option<CalendarDay>)],
    is_previous: bool,
    colour_lone_window: bool,
    open_viewports_with_studies: usize,
) -> Option<StudyMark> {
    if patient_studies.len() <= 1 {
        return None;
    }
    if open_viewports_with_studies <= 1 && (!is_previous || !colour_lone_window) {
        return None;
    }
    let mut ordered: Vec<&(String, Option<CalendarDay>)> = patient_studies.iter().collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let pos = ordered.iter().position(|(uid, _)| uid == study_uid)?;
    let colour = STUDY_COLOUR_PALETTE[pos % STUDY_COLOUR_PALETTE.len()];
    Some(StudyMark {
        number: pos + 1,
        colour,
        is_previous,
    })
}

fn fold_latin_char(c: char) -> Vec<char> {
    let base = match c {
        'À'..='Å' | 'à'..='å' => 'a',
        'Ç' | 'ç' => 'c',
        'È'..='Ë' | 'è'..='ë' => 'e',
        'Ì'..='Ï' | 'ì'..='ï' => 'i',
        'Ñ' | 'ñ' => 'n',
        'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' => 'o',
        'Ù'..='Ü' | 'ù'..='ü' => 'u',
        'Ý' | 'ý' | 'ÿ' => 'y',
        _ => return c.to_lowercase().collect(),
    };
    vec![base]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> Option<CalendarDay> {
        CalendarDay::parse_dicom_date(s)
    }

    #[test]
    fn patient_key_folds_case_accents_and_ignores_zero() {
        assert_eq!(PreviousStudyRule::patient_key("  "), None);
        assert_eq!(PreviousStudyRule::patient_key("0"), None);
        assert_eq!(
            PreviousStudyRule::patient_key("  José_123 "),
            PreviousStudyRule::patient_key("jose_123")
        );
    }

    #[test]
    fn previous_indices_respects_database_and_open_windows_references() {
        // Lone window showing an older exam whose patient has a newer exam in the library.
        let lone = vec![OpenStudy {
            patient: "P-100".to_string(),
            date: day("20250110"),
            newest_in_database: day("20260501"),
        }];
        assert!(PreviousStudyRule::previous_indices(&lone, PreviousStudyReference::Database).contains(&0));
        assert!(
            PreviousStudyRule::previous_indices(&lone, PreviousStudyReference::OpenWindows)
                .is_empty()
        );

        // Two studies on the same calendar day are never previous to each other.
        let same_day = vec![
            OpenStudy {
                patient: "P-100".to_string(),
                date: day("20260501"),
                newest_in_database: day("20260501"),
            },
            OpenStudy {
                patient: "P-100".to_string(),
                date: day("20260501"),
                newest_in_database: day("20260501"),
            },
        ];
        assert!(
            PreviousStudyRule::previous_indices(&same_day, PreviousStudyReference::Database)
                .is_empty()
        );
    }

    #[test]
    fn lone_window_previous_study_colours_by_default_and_honors_opt_out() {
        let studies = vec![
            ("uid-new".to_string(), day("20260501")),
            ("uid-old".to_string(), day("20250110")),
        ];
        // Lone window showing the older exam: coloured when colour_lone_window is true (default).
        let mark = study_mark_for_patient("uid-old", &studies, true, true, 1).unwrap();
        assert_eq!(mark.number, 2);
        assert_eq!(mark.colour, STUDY_COLOUR_PALETTE[1]);
        assert!(mark.is_previous);

        // Opt-out disables lone-window colouring.
        assert!(study_mark_for_patient("uid-old", &studies, true, false, 1).is_none());

        // Lone window showing the newest exam gets no prior colour.
        assert!(study_mark_for_patient("uid-new", &studies, false, true, 1).is_none());
    }
}

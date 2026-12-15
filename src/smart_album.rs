// SPDX-License-Identifier: LGPL-3.0-only
//! Smart albums: albums defined by a rule instead of a list of studies.
//!
//! `SmartRule::from_horos` is ported from Ruthos (github.com/Ruthos/Ruthos64,
//! LGPL-3.0-only), `crates/ruthos-core/src/horos.rs` (`convert_predicate`,
//! `split_and`, `split_operator`, `quoted`, `date_variable`, and its test),
//! which turns a Horos smart album's rule (an NSPredicate) into a filter.
//! This file stays under Ruthos's licence. Rules on when a study was added or
//! opened, OR, NOT and other fields are not converted (SekhmetX does not keep
//! those dates); the import counts them.

use serde::{Deserialize, Serialize};

/// Text compared without case or accents ("Tórax" matches "TORAX").
pub fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// What a study must have to be in a smart album; empty parts match all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartRule {
    /// A modality code (CT, MR, US, CR…), or empty.
    pub modality: String,
    /// Words in the patient's name or ID, the study description or accession.
    pub text: String,
    /// Only studies with a comment.
    pub has_comment: bool,
    /// Only studies done in the last so many days (0 = today).
    pub within_days: Option<u32>,
}

impl SmartRule {
    /// Whether a study fits. `today` is `YYYYMMDD`, `modalities` the study's.
    pub fn matches(&self, study: &crate::dicom_index::Study, has_comment: bool, cutoff_yyyymmdd: Option<&str>) -> bool {
        if self.has_comment && !has_comment {
            return false;
        }
        if !self.modality.is_empty()
            && !study.series.iter().any(|s| s.modality.eq_ignore_ascii_case(&self.modality))
        {
            return false;
        }
        if !self.text.trim().is_empty() {
            let t = self.text.trim().to_lowercase();
            let hay = [&study.patient_name, &study.patient_id, &study.description, &study.accession];
            if !hay.iter().any(|h| h.to_lowercase().contains(&t)) {
                return false;
            }
        }
        if let (Some(_), Some(cut)) = (self.within_days, cutoff_yyyymmdd) {
            let digits: String = study.date.chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() < 8 || digits[..8] < *cut {
                return false;
            }
        }
        true
    }

    /// A Horos smart album's rule as a SekhmetX rule, or `None` when it uses
    /// something SekhmetX cannot filter on.
    pub fn from_horos(predicate: &str) -> Option<Self> {
        let p = predicate.trim();
        if p.is_empty() {
            return None;
        }
        let upper = p.to_ascii_uppercase();
        if upper.contains(" OR ") || upper.contains("NOT ") || upper.contains("ANY ") || upper.contains("SUBQUERY") {
            return None;
        }
        let mut f = SmartRule::default();
        let mut any = false;
        for clause in split_and(p) {
            let c = clause.trim().trim_start_matches('(').trim_end_matches(')').trim();
            if c.is_empty() {
                continue;
            }
            let (field, rest) = c.split_once(char::is_whitespace)?;
            let field = field.trim().to_ascii_lowercase();
            let (op, value) = split_operator(rest.trim())?;
            let text = quoted(value);
            match field.as_str() {
                "modality" => {
                    let m = text?;
                    if !matches!(op.as_str(), "==" | "=" | "CONTAINS" | "LIKE" | "BEGINSWITH") || !f.modality.is_empty() {
                        return None;
                    }
                    f.modality = m.trim_matches('*').to_ascii_uppercase();
                }
                "name" | "patientid" | "studyname" | "accessionnumber" | "id" | "comment" | "institutionname"
                | "referringphysician"
                    if text.is_some() && matches!(op.as_str(), "==" | "=" | "CONTAINS" | "LIKE" | "BEGINSWITH") =>
                {
                    if !f.text.is_empty() {
                        return None;
                    }
                    f.text = text?.trim_matches('*').to_string();
                }
                "comment" if matches!(op.as_str(), "!=" | "<>") && (value == "nil" || text.as_deref() == Some("")) => {
                    f.has_comment = true;
                }
                "date" if matches!(op.as_str(), ">=" | ">") => {
                    f.within_days = Some(match date_variable(value)? {
                        "TODAY" => 0,
                        "YESTERDAY" | "2DAYS" => 1,
                        "WEEK" => 7,
                        "MONTH" => 30,
                        "2MONTHS" => 60,
                        "3MONTHS" => 90,
                        "YEAR" => 365,
                        _ => return None,
                    });
                }
                _ => return None,
            }
            any = true;
        }
        any.then_some(f)
    }
}

/// Split on top-level `AND` (also `&&`), outside quotes.
fn split_and(p: &str) -> Vec<String> {
    let normalised = p.replace("&&", " AND ");
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let chars: Vec<char> = normalised.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            in_quote = !in_quote;
        }
        if !in_quote && i + 5 <= chars.len() {
            let w: String = chars[i..i + 5].iter().collect();
            if w.eq_ignore_ascii_case(" AND ") {
                out.push(std::mem::take(&mut cur));
                i += 5;
                continue;
            }
        }
        cur.push(ch);
        i += 1;
    }
    out.push(cur);
    out
}

/// The comparison and the right-hand side: `CONTAINS[cd] "US"` gives
/// (`CONTAINS`, `"US"`).
fn split_operator(rest: &str) -> Option<(String, &str)> {
    for op in [">=", "<=", "!=", "<>", "==", "=", ">", "<"] {
        if let Some(v) = rest.strip_prefix(op) {
            return Some((op.to_string(), v.trim()));
        }
    }
    let (word, v) = rest.split_once(char::is_whitespace)?;
    let word = word.split('[').next().unwrap_or(word).to_ascii_uppercase();
    Some((word, v.trim()))
}

fn quoted(v: &str) -> Option<String> {
    let v = v.trim();
    let inner = v
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
    Some(inner.to_string())
}

/// `$NSDATE_WEEK` or `CAST($NSDATE_WEEK, "NSDate")` gives `WEEK`.
fn date_variable(v: &str) -> Option<&str> {
    let i = v.find("$NSDATE_")?;
    let rest = &v[i + "$NSDATE_".len()..];
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    Some(&rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    // From Ruthos horos.rs tests (`smart_album_rules_convert`).
    #[test]
    fn horos_smart_album_rules_convert() {
        let f = SmartRule::from_horos("(modality CONTAINS[cd] \"US\")").unwrap();
        assert_eq!(f.modality, "US");
        let f = SmartRule::from_horos("(modality == \"CR\") AND (date >= CAST($NSDATE_WEEK, \"NSDate\"))").unwrap();
        assert_eq!((f.modality.as_str(), f.within_days), ("CR", Some(7)));
        let f = SmartRule::from_horos("name CONTAINS[cd] \"bertie\"").unwrap();
        assert_eq!(f.text, "bertie");
        let f = SmartRule::from_horos("(comment != nil)").unwrap();
        assert!(f.has_comment);
        // SekhmetX keeps no date added: left out.
        assert!(SmartRule::from_horos("dateAdded >= CAST($NSDATE_LASTHOUR, \"NSDate\")").is_none());
        assert!(SmartRule::from_horos("(modality == \"CT\") OR (modality == \"MR\")").is_none());
        assert!(SmartRule::from_horos("(numberOfImages > 100)").is_none());
        assert!(SmartRule::from_horos("").is_none());
    }

    #[test]
    fn rules_match_studies() {
        let mut st = crate::dicom_index::Study { patient_name: "PHANTOM^ANNA".into(), date: "2026-12-10".into(), ..Default::default() };
        st.series.push(crate::dicom_index::Series { modality: "US".into(), ..Default::default() });
        let us = SmartRule { modality: "us".into(), ..Default::default() };
        assert!(us.matches(&st, false, None));
        assert!(!SmartRule { modality: "CT".into(), ..Default::default() }.matches(&st, false, None));
        assert!(SmartRule { text: "anna".into(), ..Default::default() }.matches(&st, false, None));
        assert!(!SmartRule { has_comment: true, ..Default::default() }.matches(&st, false, None));
        let recent = SmartRule { within_days: Some(7), ..Default::default() };
        assert!(recent.matches(&st, false, Some("20261208")));
        assert!(!recent.matches(&st, false, Some("20261211")));
    }
}

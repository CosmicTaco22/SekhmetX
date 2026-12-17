// SPDX-License-Identifier: LGPL-3.0-or-later
//! RIS / URL-scheme request parsing, validation, and safe redaction.
//!
//! Ported from IsiX `RISRequestRules.swift`:
//! - Case-insensitive (exact-name-first) parameter reading for RIS links
//!   (`sekhmetx://`, `horos://`, `osirix://`) and XML-RPC requests.
//! - Study and series identifier extraction (`DisplayStudy`, `DisplaySeries`).
//! - Retrieve filter validation refusing empty/wildcard-only or unknown keys so
//!   a malformed RIS link never pulls an entire PACS archive.
//! - Query/credential stripping (`address_without_query`) before showing URLs
//!   in alerts or logs.

#![allow(dead_code)]
use std::collections::BTreeMap;

/// Parsed RIS / deep-link parameters with exact-case priority and case-folded fallback.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RisParameters {
    exact: BTreeMap<String, String>,
    folded: BTreeMap<String, String>,
}

impl RisParameters {
    pub fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut exact = BTreeMap::new();
        for (k, v) in pairs {
            exact.insert(k, v);
        }
        let mut folded = BTreeMap::new();
        // BTreeMap iterates in sorted key order, matching IsiX's deterministic fold order.
        for (k, v) in &exact {
            folded.entry(k.to_ascii_lowercase()).or_insert_with(|| v.clone());
        }
        Self { exact, folded }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.exact
            .get(name)
            .or_else(|| self.folded.get(&name.to_ascii_lowercase()))
            .map(String::as_str)
    }

    pub fn non_empty(&self, name: &str) -> Option<&str> {
        self.get(name).filter(|s| !s.is_empty())
    }

    pub fn flag(&self, name: &str) -> bool {
        self.get(name).is_some_and(parse_flag)
    }

    pub fn raw_map(&self) -> &BTreeMap<String, String> {
        &self.exact
    }
}

/// Parses a boolean parameter (`yes`, `true`, `1`, non-zero integer), matching Obj-C `-boolValue`.
pub fn parse_flag(s: &str) -> bool {
    let t = s.trim().trim_start_matches('+');
    let Some(first) = t.chars().next() else { return false };
    matches!(first, 'Y' | 'y' | 'T' | 't' | '1'..='9')
}

/// Study identifiers accepted by `DisplayStudy` (IsiX `RISRequestRules.StudyIdentifiers`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StudyIdentifiers {
    pub patient_id: Option<String>,
    pub study_instance_uid: Option<String>,
    pub accession_number: Option<String>,
    pub study_id: Option<String>,
}

impl StudyIdentifiers {
    pub fn from_params(params: &RisParameters) -> Self {
        let read = |name: &str, alias: &str| {
            params
                .exact
                .get(name)
                .or_else(|| params.exact.get(alias))
                .or_else(|| params.folded.get(&name.to_ascii_lowercase()))
                .cloned()
        };
        Self {
            patient_id: read("PatientID", "patientID"),
            study_instance_uid: read("StudyInstanceUID", "studyInstanceUID"),
            accession_number: read("AccessionNumber", "accessionNumber"),
            study_id: read("StudyID", "studyID"),
        }
    }

    pub fn query_keys(&self) -> BTreeMap<String, String> {
        let mut keys = BTreeMap::new();
        if let Some(v) = self.patient_id.as_deref().filter(|s| !s.is_empty()) {
            keys.insert("PatientID".into(), v.into());
        }
        if let Some(v) = self.study_instance_uid.as_deref().filter(|s| !s.is_empty()) {
            keys.insert("StudyInstanceUID".into(), v.into());
        }
        if let Some(v) = self.accession_number.as_deref().filter(|s| !s.is_empty()) {
            keys.insert("AccessionNumber".into(), v.into());
        }
        if let Some(v) = self.study_id.as_deref().filter(|s| !s.is_empty()) {
            keys.insert("StudyID".into(), v.into());
        }
        keys
    }

    pub fn is_empty(&self) -> bool {
        self.query_keys().is_empty()
    }
}

/// Series identifiers accepted by `DisplaySeries` (IsiX `RISRequestRules.SeriesIdentifiers`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeriesIdentifiers {
    pub patient_id: Option<String>,
    pub series_instance_uid: Option<String>,
}

impl SeriesIdentifiers {
    pub fn from_params(params: &RisParameters) -> Self {
        Self {
            patient_id: params.get("PatientID").map(str::to_string),
            series_instance_uid: params.get("SeriesInstanceUID").map(str::to_string),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.patient_id.as_deref().is_none_or(str::is_empty)
            && self.series_instance_uid.as_deref().is_none_or(str::is_empty)
    }
}

/// What a Retrieve request does once the study arrives (IsiX `RISRequestRules.RetrieveFollowUp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RetrieveFollowUp {
    #[default]
    None,
    Open,
    Select,
}

impl RetrieveFollowUp {
    pub fn from_then(value: Option<&str>) -> Self {
        match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("open" | "display") => Self::Open,
            Some("select") => Self::Select,
            _ => Self::None,
        }
    }
}

/// Why a RIS Retrieve request must be refused before hitting the PACS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetrieveFilterRefusal {
    /// No filter has a concrete value beyond blanks and `*`/`?` wildcards.
    NoValue,
    /// One or more filter keys are unknown DICOM query attributes.
    UnknownKeys(Vec<String>),
}

/// Extracts `filterKey`/`filterValue` through `filterKey9`/`filterValue9`.
pub fn retrieve_filters(params: &RisParameters) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for index in 1..10 {
        let suffix = if index == 1 { String::new() } else { index.to_string() };
        let k_name = format!("filterKey{suffix}");
        let v_name = format!("filterValue{suffix}");
        if let (Some(k), Some(v)) = (params.get(&k_name), params.get(&v_name)) {
            out.push((k.to_string(), v.to_string()));
        }
    }
    out
}

/// Validates RIS retrieve filters (IsiX `RISRequestRules.refusal(ofRetrieveFilters:isAttribute:)`).
pub fn validate_retrieve_filters(
    filters: &[(String, String)],
    is_attribute: impl Fn(&str) -> bool,
) -> Option<RetrieveFilterRefusal> {
    let unknown: Vec<String> = filters
        .iter()
        .filter(|(k, _)| !is_attribute(k))
        .map(|(k, _)| k.clone())
        .collect();
    if !unknown.is_empty() {
        return Some(RetrieveFilterRefusal::UnknownKeys(unknown));
    }
    let has_value = filters.iter().any(|(_, v)| {
        !v.trim_matches(|c: char| c.is_whitespace() || c == '*' || c == '?')
            .is_empty()
    });
    if has_value { None } else { Some(RetrieveFilterRefusal::NoValue) }
}

/// Whether a study still needs fetching under "retrieve only if needed" (IsiX `retrieveIsNeeded`).
pub fn retrieve_is_needed(local_instances: usize, reported_instances: usize) -> bool {
    reported_instances == 0 || local_instances < reported_instances
}

/// Extracts `studyUID` and `seriesUID` from a WADO URL's query string (last value wins).
pub fn wado_identifiers(url: &str) -> (Option<String>, Option<String>) {
    let Some((_, query)) = url.split_once('?') else { return (None, None) };
    let mut study_uid = None;
    let mut series_uid = None;
    for term in query.split('&') {
        if let Some((name, val)) = term.split_once('=') {
            if name == "studyUID" {
                study_uid = Some(val.to_string());
            } else if name == "seriesUID" {
                series_uid = Some(val.to_string());
            }
        }
    }
    (study_uid, series_uid)
}

/// Strips query parameters, fragment, and embedded credentials before displaying a URL.
pub fn address_without_query(address: &str) -> String {
    let mut text = address.to_string();
    let mut had_query = false;
    if let Some(i) = text.find('#') {
        text.truncate(i);
    }
    if let Some(i) = text.find('?') {
        had_query = true;
        text.truncate(i);
    }
    if let Some(scheme_idx) = text.find("://") {
        let rest_start = scheme_idx + 3;
        let rest = &text[rest_start..];
        let auth_end = rest.find('/').unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        if let Some(at) = authority.rfind('@') {
            text = format!("{}{}", &text[..rest_start], &rest[at + 1..]);
        }
    }
    if had_query {
        text.push_str("?…");
    }
    text
}

/// Human-readable, secret-redacted description of a RIS request (IsiX `describe(method:parameters:)`).
pub fn describe_request(method: Option<&str>, params: &BTreeMap<String, String>) -> String {
    let mut filtered: BTreeMap<String, String> = params
        .iter()
        .filter(|(k, _)| k.as_str() != "methodName")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if method.is_some_and(|m| m.eq_ignore_ascii_case("downloadurl")) {
        for (k, v) in filtered.iter_mut() {
            if k.eq_ignore_ascii_case("url") {
                *v = address_without_query(v);
            }
        }
    }
    let name = method.unwrap_or("image");
    if filtered.is_empty() {
        name.to_string()
    } else {
        let terms: Vec<String> = filtered.iter().map(|(k, v)| format!("{k} = {v}")).collect();
        format!("{name} ({})", terms.join(", "))
    }
}

/// A parsed `sekhmetx://`, `horos://`, or `osirix://` deep link from a RIS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RisLink {
    pub method: String,
    pub params: RisParameters,
}

/// Parses a `sekhmetx://`, `horos://`, or `osirix://` URI into its exact `methodName` and parameters.
pub fn parse_ris_uri(uri: &str) -> Option<RisLink> {
    let trimmed = uri.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("sekhmetx://") || lower.starts_with("horos://") || lower.starts_with("osirix://")) {
        return None;
    }
    let (_, query) = trimmed.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    let mut pairs = Vec::new();
    for term in query.split('&') {
        if let Some((k, v)) = term.split_once('=') {
            pairs.push((percent_decode(k), percent_decode(v)));
        }
    }
    let params = RisParameters::from_pairs(pairs);
    // IsiX rule: `methodName` is always read with exact spelling.
    let method = params.exact.get("methodName")?.trim().to_string();
    if method.is_empty() {
        return None;
    }
    Some(RisLink { method, params })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ris_parameters_and_study_identifiers_match_isix() {
        let link = parse_ris_uri(
            "horos://?methodName=DisplayStudy&accessionNumber=ACC%20123&ServerName=MainPACS&then=open",
        )
        .unwrap();
        assert_eq!(link.method, "DisplayStudy");
        assert_eq!(link.params.get("serverName"), Some("MainPACS"));
        let ids = StudyIdentifiers::from_params(&link.params);
        assert_eq!(ids.accession_number.as_deref(), Some("ACC 123"));
        assert_eq!(RetrieveFollowUp::from_then(link.params.get("then")), RetrieveFollowUp::Open);

        // Wrong casing of methodName is refused (IsiX RISRequestRules).
        assert!(parse_ris_uri("sekhmetx://?methodname=DisplayStudy&PatientID=1").is_none());
    }

    #[test]
    fn retrieve_filter_validation_refuses_wildcards_and_unknown_keys() {
        let ok = vec![("AccessionNumber".into(), "A123".into())];
        assert_eq!(validate_retrieve_filters(&ok, |k| k == "AccessionNumber"), None);

        let wildcard_only = vec![("AccessionNumber".into(), " * ? ".into())];
        assert_eq!(
            validate_retrieve_filters(&wildcard_only, |k| k == "AccessionNumber"),
            Some(RetrieveFilterRefusal::NoValue)
        );

        let bad_key = vec![("UnknownTag".into(), "123".into())];
        assert_eq!(
            validate_retrieve_filters(&bad_key, |k| k == "AccessionNumber"),
            Some(RetrieveFilterRefusal::UnknownKeys(vec!["UnknownTag".into()]))
        );
    }

    #[test]
    fn redacts_download_url_tokens_and_credentials() {
        assert_eq!(
            address_without_query("https://user:secret@pacs.example.org/wado?token=xyz#top"),
            "https://pacs.example.org/wado?…"
        );
        let mut params = BTreeMap::new();
        params.insert("methodName".into(), "DownloadURL".into());
        params.insert("URL".into(), "https://u:p@pacs.example/file?auth=secret".into());
        assert_eq!(
            describe_request(Some("DownloadURL"), &params),
            "DownloadURL (URL = https://pacs.example/file?…)"
        );
    }
}

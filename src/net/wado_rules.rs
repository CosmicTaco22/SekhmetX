// SPDX-License-Identifier: LGPL-3.0-or-later
//! WADO-URI / DICOMweb retrieve rules, credential hygiene, and wildcard syntax fallback.
//!
//! Ported from IsiX `WADORetrieveRules.swift`, `WADOCredentialRules.swift`,
//! and `WADOOriginalSyntax.swift`.

#![allow(dead_code)]
use std::collections::{BTreeMap, HashSet};
use std::sync::{LazyLock, Mutex};

use base64::Engine;

/// WADO retrieve pacing and retry settings (IsiX `WADORetrieveSettings`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WadoRetrieveSettings {
    pub maximum_concurrent_downloads: u32,
    pub timeout_secs: f32,
}

impl WadoRetrieveSettings {
    pub const MINIMUM_TIMEOUT_SECS: f32 = 240.0;
    pub const MAXIMUM_RETRY_ATTEMPTS: usize = 5;
    pub const ADAPTIVE_RETRY_ATTEMPTS: usize = 4;

    pub fn new(node_limit: i32, stored_limit: i32, stored_timeout: f32) -> Self {
        Self {
            maximum_concurrent_downloads: Self::concurrent_downloads(node_limit, stored_limit),
            timeout_secs: Self::timeout(stored_timeout),
        }
    }

    pub fn concurrent_downloads(node_limit: i32, stored: i32) -> u32 {
        let chosen = if node_limit > 0 { node_limit } else { stored };
        chosen.max(1) as u32
    }

    pub fn timeout(stored: f32) -> f32 {
        stored.max(Self::MINIMUM_TIMEOUT_SECS)
    }

    pub fn retry_attempts(stored: i32, adaptive: bool) -> usize {
        let mut attempts = stored.clamp(0, Self::MAXIMUM_RETRY_ATTEMPTS as i32) as usize;
        if adaptive {
            attempts = attempts.max(Self::ADAPTIVE_RETRY_ATTEMPTS);
        }
        attempts
    }
}

/// HTTP/payload inspection rules for WADO responses (IsiX `WADORequestRules`).
pub struct WadoRequestRules;

impl WadoRequestRules {
    pub fn refuses(status: u16) -> bool {
        status >= 300
    }

    pub fn refuses_credential(status: u16) -> bool {
        status == 401 || status == 403
    }

    pub fn carries_object(body: &[u8]) -> bool {
        body.len() > 2
    }

    /// `"osirixzip"` for ZIP payloads, else `"dcm"`.
    pub fn file_extension_of_body(body: &[u8]) -> &'static str {
        if body.len() >= 2 && &body[..2] == b"PK" { "osirixzip" } else { "dcm" }
    }

    /// Checks for the DICOM `"DICM"` magic after the 128-byte preamble so HTML
    /// login pages returned with HTTP 200 are rejected before import.
    pub fn looks_like_dicom(body: &[u8]) -> bool {
        body.len() > 132 && &body[128..132] == b"DICM"
    }
}

/// Aggregated privacy-safe WADO transfer summary (IsiX `WADONetworkTally`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WadoNetworkTally {
    pub issues: BTreeMap<String, usize>,
    pub requests: usize,
    pub retries: usize,
    pub cancelled: bool,
}

impl WadoNetworkTally {
    pub const MAXIMUM_REASONS: usize = 20;

    pub fn record(&mut self, reason: &str) {
        if self.issues.contains_key(reason) || self.issues.len() < Self::MAXIMUM_REASONS {
            *self.issues.entry(reason.to_string()).or_insert(0) += 1;
        } else {
            *self.issues.entry("other errors".to_string()).or_insert(0) += 1;
        }
    }

    pub fn message(&self, finished: bool, complete: bool) -> &'static str {
        if !finished {
            "In Progress"
        } else if self.cancelled {
            "Cancelled"
        } else if complete {
            "Complete"
        } else {
            "Incomplete"
        }
    }

    pub fn details(&self, received: usize, requested: usize, missing: usize, policy: Option<&str>) -> String {
        let mut parts = vec![
            "WADO".to_string(),
            format!("received={received}/{requested}"),
            format!("missing={missing}"),
            format!("requests={}", self.requests),
            format!("retries={}", self.retries),
        ];
        if let Some(p) = policy.filter(|s| !s.is_empty()) {
            parts.push(p.to_string());
        }
        if !self.issues.is_empty() {
            let summary: Vec<String> = self.issues.iter().map(|(k, v)| format!("{k}×{v}")).collect();
            parts.push(format!("issues=[{}]", summary.join(", ")));
        }
        parts.join("; ")
    }
}

/// Credential migration decision for legacy plaintext passwords (IsiX `WADOCredentialRules.Migration`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialMigration {
    None,
    Store { username: String, password: String },
    Remove,
}

/// HTTP Basic credential & same-origin redirect rules (IsiX `WADOCredentialRules`).
pub struct WadoCredentialRules;

impl WadoCredentialRules {
    pub fn basic_authorization(username: Option<&str>, password: Option<&str>) -> Option<String> {
        let u = username.filter(|s| !s.is_empty())?;
        let p = password.filter(|s| !s.is_empty())?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
        Some(format!("Basic {encoded}"))
    }

    pub fn password_of_basic_authorization(value: &str) -> Option<String> {
        if value.len() < 6 || !value[..6].eq_ignore_ascii_case("basic ") {
            return None;
        }
        let decoded = base64::engine::general_purpose::STANDARD.decode(&value[6..]).ok()?;
        let pair = String::from_utf8(decoded).ok()?;
        let (_, pwd) = pair.split_once(':')?;
        Some(pwd.to_string())
    }

    /// Whether two URLs share scheme, host, and effective port (80 for http, 443 for https).
    pub fn same_origin(a: &str, b: &str) -> bool {
        let Some((sa, ha, pa)) = split_origin(a) else { return false };
        let Some((sb, hb, pb)) = split_origin(b) else { return false };
        sa == sb && ha == hb && pa == pb
    }

    /// Keeps `Authorization` header only when a redirect stays on the exact same origin.
    pub fn redirect_authorization<'a>(target: &str, original: &str, auth: Option<&'a str>) -> Option<&'a str> {
        if Self::same_origin(target, original) { auth } else { None }
    }

    pub fn migration(username: Option<&str>, password: Option<&str>) -> CredentialMigration {
        let Some(p) = password else { return CredentialMigration::None };
        let u = username.unwrap_or("");
        if !p.is_empty() && !u.is_empty() {
            CredentialMigration::Store { username: u.to_string(), password: p.to_string() }
        } else {
            CredentialMigration::Remove
        }
    }
}

fn split_origin(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port.is_empty() {
        return None;
    }
    let default_port = match scheme.as_str() {
        "http" => Some(80u16),
        "https" => Some(443u16),
        _ => None,
    };
    let (host, port) = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        let h = &host_port[..=end];
        let p = host_port[end + 1..]
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .or(default_port)?;
        (h, p)
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        let p = p_str.parse::<u16>().ok()?;
        (h, p)
    } else {
        (host_port, default_port?)
    };
    Some((scheme, host.to_ascii_lowercase(), port))
}

static REFUSING_ENDPOINTS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// Remembers WADO endpoints that reject `transferSyntax=*` and automatically falls back
/// to `useOrig=true` alone (IsiX `WADOOriginalSyntax`).
pub struct WadoOriginalSyntax;

impl WadoOriginalSyntax {
    pub fn carries_wildcard(url: &str) -> bool {
        let Some((_, query)) = url.split_once('?') else { return false };
        let query = query.split('#').next().unwrap_or(query);
        let mut has_star = false;
        let mut has_orig = false;
        for pair in query.split('&') {
            if pair == "transferSyntax=*" {
                has_star = true;
            } else if pair == "useOrig=true" {
                has_orig = true;
            }
        }
        has_star && has_orig
    }

    pub fn refuses_wildcard(status: u16) -> bool {
        matches!(status, 400 | 404 | 406)
    }

    pub fn endpoint(url: &str) -> Option<String> {
        let base = url.split(['?', '#']).next()?;
        let (scheme, rest) = base.split_once("://")?;
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        if host_port.is_empty() {
            return None;
        }
        Some(format!("{}://{}{}", scheme.to_ascii_lowercase(), host_port.to_ascii_lowercase(), path.to_ascii_lowercase()))
    }

    pub fn without_wildcard(url: &str) -> String {
        let (before_frag, frag) = match url.split_once('#') {
            Some((b, f)) => (b, Some(f)),
            None => (url, None),
        };
        let Some((base, query)) = before_frag.split_once('?') else {
            return url.to_string();
        };
        let kept: Vec<&str> = query.split('&').filter(|p| *p != "transferSyntax=*").collect();
        let mut out = if kept.is_empty() {
            base.to_string()
        } else {
            format!("{base}?{}", kept.join("&"))
        };
        if let Some(f) = frag {
            out.push('#');
            out.push_str(f);
        }
        out
    }

    pub fn note_refusal(url: &str) {
        if let Some(ep) = Self::endpoint(url) {
            REFUSING_ENDPOINTS.lock().unwrap_or_else(|e| e.into_inner()).insert(ep);
        }
    }

    pub fn note_refusal_without_wildcard(url: &str) {
        if let Some(ep) = Self::endpoint(url) {
            REFUSING_ENDPOINTS.lock().unwrap_or_else(|e| e.into_inner()).remove(&ep);
        }
    }

    pub fn refuses(url: &str) -> bool {
        let Some(ep) = Self::endpoint(url) else { return false };
        REFUSING_ENDPOINTS.lock().unwrap_or_else(|e| e.into_inner()).contains(&ep)
    }

    pub fn request_url(url: &str, force_without_wildcard: bool) -> String {
        if Self::carries_wildcard(url) && (force_without_wildcard || Self::refuses(url)) {
            Self::without_wildcard(url)
        } else {
            url.to_string()
        }
    }

    #[cfg(test)]
    pub fn reset() {
        REFUSING_ENDPOINTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wado_settings_and_magic_checks_match_isix() {
        assert_eq!(WadoRetrieveSettings::concurrent_downloads(0, 0), 1);
        assert_eq!(WadoRetrieveSettings::concurrent_downloads(4, 8), 4);
        assert_eq!(WadoRetrieveSettings::concurrent_downloads(0, 8), 8);
        assert_eq!(WadoRetrieveSettings::timeout(30.0), 240.0);
        assert_eq!(WadoRetrieveSettings::timeout(600.0), 600.0);
        assert_eq!(WadoRetrieveSettings::retry_attempts(1, false), 1);
        assert_eq!(WadoRetrieveSettings::retry_attempts(1, true), 4);
        assert_eq!(WadoRetrieveSettings::retry_attempts(99, true), 5);

        let mut dicm = vec![0u8; 140];
        dicm[128..132].copy_from_slice(b"DICM");
        assert!(WadoRequestRules::looks_like_dicom(&dicm));
        assert!(!WadoRequestRules::looks_like_dicom(b"<html>Login</html>"));
        assert_eq!(WadoRequestRules::file_extension_of_body(b"PK\x03\x04"), "osirixzip");
        assert_eq!(WadoRequestRules::file_extension_of_body(&dicm), "dcm");
    }

    #[test]
    fn wado_credentials_and_redirect_origin_rules() {
        let hdr = WadoCredentialRules::basic_authorization(Some("reader"), Some("s3cr:et")).unwrap();
        assert_eq!(WadoCredentialRules::password_of_basic_authorization(&hdr).as_deref(), Some("s3cr:et"));
        assert!(WadoCredentialRules::basic_authorization(Some(""), Some("pw")).is_none());

        assert!(WadoCredentialRules::same_origin("https://pacs.example.org/a", "https://PACS.EXAMPLE.ORG:443/b"));
        assert!(!WadoCredentialRules::same_origin("https://pacs.example.org/a", "http://pacs.example.org/b"));
        assert!(WadoCredentialRules::redirect_authorization("https://other.example/x", "https://pacs.example/a", Some("Basic abc")).is_none());
        assert_eq!(
            WadoCredentialRules::redirect_authorization("https://pacs.example:443/x", "https://pacs.example/a", Some("Basic abc")),
            Some("Basic abc")
        );
    }

    #[test]
    fn wado_original_syntax_downgrades_and_recovers() {
        WadoOriginalSyntax::reset();
        let url = "https://pacs.example.org/wado?requestType=WADO&transferSyntax=*&useOrig=true";
        assert!(WadoOriginalSyntax::carries_wildcard(url));
        assert_eq!(WadoOriginalSyntax::request_url(url, false), url);

        WadoOriginalSyntax::note_refusal(url);
        assert_eq!(
            WadoOriginalSyntax::request_url(url, false),
            "https://pacs.example.org/wado?requestType=WADO&useOrig=true"
        );
        // If refused without wildcard too, restore wildcard for the endpoint.
        WadoOriginalSyntax::note_refusal_without_wildcard(url);
        assert_eq!(WadoOriginalSyntax::request_url(url, false), url);
    }
}

//! Direct study download from HTTP/HTTPS URLs (`Ctrl+Shift+U`), including automatic
//! link rewriting for Google Drive and Dropbox share links.
//!
//! Validates downloaded bytes (rejecting HTML sign-in or error pages cleanly) and
//! saves `.zip` archives or single `.dcm` files to a local staging directory ready
//! for SekhmetX's standard library import pipeline.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Maximum download size allowed from a single URL (4 GiB).
const MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Normalizes common cloud-sharing URLs into direct-download URLs.
///
/// - Google Drive `/file/d/<ID>/...` or `?id=<ID>` → `https://drive.usercontent.google.com/download?id=<ID>&export=download&confirm=t`
/// - Dropbox `dropbox.com/...` → forces `dl=1`
/// - Direct `http://` or `https://` URLs pass through unchanged.
pub fn normalize_study_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("URL is empty.".into());
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("URL must start with https:// or http://.".into());
    }

    // Google Drive share links:
    //   https://drive.google.com/file/d/<ID>/view?usp=sharing
    //   https://drive.google.com/open?id=<ID>
    //   https://drive.google.com/uc?id=<ID>&export=download
    if let Some(id) = extract_gdrive_id(url) {
        return Ok(format!(
            "https://drive.usercontent.google.com/download?id={id}&export=download&confirm=t"
        ));
    }

    // Dropbox share links: replace dl=0 with dl=1 or append dl=1.
    let lower = url.to_ascii_lowercase();
    if lower.contains("://www.dropbox.com/") || lower.contains("://dropbox.com/") {
        if url.contains("dl=0") {
            return Ok(url.replacen("dl=0", "dl=1", 1));
        }
        if !url.contains("dl=1") {
            let sep = if url.contains('?') { '&' } else { '?' };
            return Ok(format!("{url}{sep}dl=1"));
        }
    }

    Ok(url.to_string())
}

fn extract_gdrive_id(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if !lower.contains("drive.google.com/") {
        return None;
    }
    if let Some(pos) = url.find("/file/d/") {
        let rest = &url[pos + "/file/d/".len()..];
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if id.len() >= 10 {
            return Some(id);
        }
    }
    for marker in ["?id=", "&id="] {
        if let Some(pos) = url.find(marker) {
            let rest = &url[pos + marker.len()..];
            let id: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if id.len() >= 10 {
                return Some(id);
            }
        }
    }
    None
}

/// Sniffs magic bytes to choose `.zip` vs `.dcm` and reject HTML sign-in pages.
pub fn detect_payload_extension(head: &[u8], content_type: &str, url: &str) -> Result<&'static str, String> {
    if head.len() >= 4 && &head[0..4] == b"PK\x03\x04" {
        return Ok("zip");
    }
    if head.len() >= 132 && &head[128..132] == b"DICM" {
        return Ok("dcm");
    }
    let ct_low = content_type.to_ascii_lowercase();
    let trimmed_head = head
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(32)
        .collect::<Vec<u8>>();
    let head_str = String::from_utf8_lossy(&trimmed_head).to_ascii_lowercase();
    if ct_low.contains("text/html")
        || head_str.starts_with("<!doctype html")
        || head_str.starts_with("<html")
    {
        return Err(
            "The link returned a web page (e.g., sign-in wall or permission prompt) instead of a DICOM or ZIP file. Make sure link sharing is set to 'Anyone with the link'.".into(),
        );
    }
    if url.to_ascii_lowercase().contains(".zip") || ct_low.contains("application/zip") {
        return Ok("zip");
    }
    Ok("dcm")
}

/// Downloads a study archive (`.zip`) or DICOM file (`.dcm`) from `raw_url` into `staging_dir`.
pub fn download_study_url(raw_url: &str, staging_dir: &Path) -> Result<PathBuf, String> {
    let url = normalize_study_url(raw_url)?;
    std::fs::create_dir_all(staging_dir)
        .map_err(|e| format!("Failed to create download folder: {e}"))?;

    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .new_agent();

    let mut resp = agent
        .get(&url)
        .header("User-Agent", "SekhmetX-DICOM-Viewer/0.9")
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;

    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let mut reader = resp.body_mut().as_reader().take(MAX_DOWNLOAD_BYTES + 1);
    let mut head = Vec::with_capacity(512);
    let mut chunk = [0u8; 64 * 1024];

    // Read initial header bytes for magic sniffing.
    while head.len() < 256 {
        let n = reader
            .read(&mut chunk[..256 - head.len()])
            .map_err(|e| format!("Network read error: {e}"))?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&chunk[..n]);
    }
    if head.is_empty() {
        return Err("Remote server returned an empty file.".into());
    }

    let ext = detect_payload_extension(&head, &content_type, &url)?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let out_path = staging_dir.join(format!("url_study_{ts}.{ext}"));
    let mut file = std::fs::File::create(&out_path)
        .map_err(|e| format!("Failed to create staging file: {e}"))?;
    file.write_all(&head)
        .map_err(|e| format!("Write error: {e}"))?;

    let mut total = head.len() as u64;
    loop {
        let n = reader
            .read(&mut chunk)
            .map_err(|e| format!("Network read error: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_DOWNLOAD_BYTES {
            let _ = std::fs::remove_file(&out_path);
            return Err("File exceeds 4 GB URL download safety limit.".into());
        }
        file.write_all(&chunk[..n])
            .map_err(|e| format!("Write error: {e}"))?;
    }
    file.flush().map_err(|e| format!("Flush error: {e}"))?;
    Ok(out_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_google_drive_and_dropbox_links() {
        let gd = normalize_study_url(
            "https://drive.google.com/file/d/1AbCdEfGhIjKlMnOpQrStUvWxYz1234/view?usp=sharing",
        )
        .unwrap();
        assert_eq!(
            gd,
            "https://drive.usercontent.google.com/download?id=1AbCdEfGhIjKlMnOpQrStUvWxYz1234&export=download&confirm=t"
        );

        let db = normalize_study_url("https://www.dropbox.com/s/abc123/chest.zip?dl=0").unwrap();
        assert_eq!(db, "https://www.dropbox.com/s/abc123/chest.zip?dl=1");

        let direct = normalize_study_url("https://example.org/study.zip").unwrap();
        assert_eq!(direct, "https://example.org/study.zip");

        assert!(normalize_study_url("ftp://example.org/a.zip").is_err());
    }

    #[test]
    fn sniffs_zip_dicom_and_rejects_html_login_pages() {
        assert_eq!(detect_payload_extension(b"PK\x03\x04rest", "", "").unwrap(), "zip");
        let mut dcm = vec![0u8; 132];
        dcm[128..132].copy_from_slice(b"DICM");
        assert_eq!(detect_payload_extension(&dcm, "", "").unwrap(), "dcm");
        assert!(detect_payload_extension(b"<!DOCTYPE html><html>Sign in", "text/html", "").is_err());
    }
}

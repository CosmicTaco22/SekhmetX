//! Turns a report template saved as Word (.docx), RTF or plain text into the
//! editor's text: one line per paragraph, `**bold**` kept.
//!
//! Follows the approach of ThalesMMS/reports-to-llm (MIT, `src/converters.rs`):
//! read `word/document.xml` from the .docx zip and keep the `w:t` text, one line
//! per `w:p`; for RTF, skip the font, colour, style, picture, header and footer
//! groups and decode `\'hh` as Windows-1252. Bold (`w:b`, `\b`) is kept here too.
//! Only the document body is read, so letterheads in Word headers and footers stay
//! out; text in the body is kept as is, so names written there must be removed by
//! hand.

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};

/// Reads `path` (.docx, .rtf, .txt or .md) as editor text.
pub fn import_file(path: &Path) -> Result<String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let bytes = std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    let text = match ext.as_str() {
        "docx" => docx_to_text(&bytes)?,
        "rtf" => rtf_to_text(&bytes),
        "txt" | "md" => String::from_utf8_lossy(&bytes).replace("\r\n", "\n"),
        _ => bail!("unsupported file type: .{ext}"),
    };
    Ok(tidy(&text))
}

/// The text of a .docx file's body.
pub fn docx_to_text(bytes: &[u8]) -> Result<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("not a .docx (zip) file")?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .context("the .docx has no word/document.xml")?
        .read_to_string(&mut xml)?;
    Ok(document_xml_to_text(&xml))
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// `word/document.xml` to lines, with bold runs wrapped in `**`.
pub fn document_xml_to_text(xml: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    let bytes = xml.as_bytes();
    let mut in_text = false;
    let mut in_rpr = false;
    let mut run_bold = false;
    let mut bold_open = false;
    let mut text_buf = String::new();
    // Bold state of the paragraph's runs; closed at each run end / paragraph end.
    let flush = |out: &mut String, text: &mut String, bold: bool, bold_open: &mut bool| {
        if text.is_empty() {
            return;
        }
        if bold && !*bold_open {
            out.push_str("**");
            *bold_open = true;
        } else if !bold && *bold_open {
            out.push_str("**");
            *bold_open = false;
        }
        out.push_str(&xml_unescape(text));
        text.clear();
    };
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let end = match xml[i..].find('>') {
                Some(e) => i + e,
                None => break,
            };
            let tag = &xml[i + 1..end];
            let name = tag.split([' ', '/']).find(|s| !s.is_empty()).unwrap_or("");
            let closing = tag.starts_with('/');
            let self_closing = tag.ends_with('/');
            match (name, closing) {
                ("w:t", false) => in_text = !self_closing,
                ("w:t", true) => in_text = false,
                ("w:r", false) if !self_closing => run_bold = false,
                ("w:rPr", false) => in_rpr = !self_closing,
                ("w:rPr", true) => in_rpr = false,
                ("w:b", false) if in_rpr => {
                    run_bold = !(tag.contains("w:val=\"0\"") || tag.contains("w:val=\"false\""));
                }
                ("w:r", true) => flush(&mut out, &mut text_buf, run_bold, &mut bold_open),
                ("w:tab", false) => text_buf.push(' '),
                ("w:br", false) | ("w:cr", false) => {
                    flush(&mut out, &mut text_buf, run_bold, &mut bold_open);
                    if bold_open {
                        out.push_str("**");
                        bold_open = false;
                    }
                    out.push('\n');
                }
                ("w:p", true) => {
                    flush(&mut out, &mut text_buf, run_bold, &mut bold_open);
                    if bold_open {
                        out.push_str("**");
                        bold_open = false;
                    }
                    out.push('\n');
                }
                _ => {}
            }
            i = end + 1;
        } else {
            let next = xml[i..].find('<').map_or(xml.len(), |n| i + n);
            if in_text {
                text_buf.push_str(&xml[i..next]);
            }
            i = next;
        }
    }
    out
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’',
        '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

/// The visible text of an RTF document, with `\b` bold kept as `**`.
pub fn rtf_to_text(bytes: &[u8]) -> String {
    // Destinations whose content is not body text.
    const SKIP: [&str; 12] = [
        "fonttbl", "colortbl", "stylesheet", "info", "pict", "header", "footer", "headerl", "headerr", "footerl",
        "footerr", "generator",
    ];
    let mut out = String::new();
    // (skipping, bold) per group.
    let mut stack: Vec<(bool, bool)> = vec![(false, false)];
    let mut bold_open = false;
    let mut uc_skip = 1usize;
    let mut pending_skip = 0usize;
    let mut i = 0;
    let set_bold = |out: &mut String, bold: bool, open: &mut bool| {
        if bold != *open {
            out.push_str("**");
            *open = bold;
        }
    };
    while i < bytes.len() {
        let c = bytes[i];
        let (skipping, bold) = *stack.last().unwrap_or(&(false, false));
        match c {
            b'{' => {
                stack.push((skipping, bold));
                i += 1;
            }
            b'}' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                let n = bytes[i];
                if n == b'\'' && i + 2 < bytes.len() {
                    let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                    i += 3;
                    if pending_skip > 0 {
                        pending_skip -= 1;
                        continue;
                    }
                    if !skipping && let Ok(v) = u8::from_str_radix(hex, 16) {
                        set_bold(&mut out, bold, &mut bold_open);
                        out.push(cp1252(v));
                    }
                    continue;
                }
                if !n.is_ascii_alphabetic() {
                    // Control symbol: \\ \{ \} \~ \* …
                    i += 1;
                    if n == b'*' {
                        if let Some(top) = stack.last_mut() {
                            top.0 = true;
                        }
                    } else if !skipping && matches!(n, b'\\' | b'{' | b'}') {
                        set_bold(&mut out, bold, &mut bold_open);
                        out.push(n as char);
                    } else if !skipping && n == b'~' {
                        out.push(' ');
                    }
                    continue;
                }
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word = std::str::from_utf8(&bytes[start..i]).unwrap_or("");
                let pstart = i;
                if i < bytes.len() && (bytes[i] == b'-' || bytes[i].is_ascii_digit()) {
                    i += 1;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let param: Option<i32> = std::str::from_utf8(&bytes[pstart..i]).ok().and_then(|p| p.parse().ok());
                if i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
                if SKIP.contains(&word) {
                    if let Some(top) = stack.last_mut() {
                        top.0 = true;
                    }
                    continue;
                }
                if skipping {
                    continue;
                }
                match word {
                    "par" | "line" | "sect" | "page" => {
                        set_bold(&mut out, false, &mut bold_open);
                        out.push('\n');
                    }
                    "tab" => out.push(' '),
                    "b" => {
                        if let Some(top) = stack.last_mut() {
                            top.1 = param != Some(0);
                        }
                    }
                    "plain" => {
                        if let Some(top) = stack.last_mut() {
                            top.1 = false;
                        }
                    }
                    "uc" => uc_skip = param.unwrap_or(1).max(0) as usize,
                    "u" => {
                        if let Some(p) = param {
                            let code = if p < 0 { (p + 65536) as u32 } else { p as u32 };
                            if let Some(ch) = char::from_u32(code) {
                                set_bold(&mut out, bold, &mut bold_open);
                                out.push(ch);
                            }
                            pending_skip = uc_skip;
                        }
                    }
                    _ => {}
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                i += 1;
                if pending_skip > 0 {
                    pending_skip -= 1;
                    continue;
                }
                if !skipping {
                    set_bold(&mut out, bold, &mut bold_open);
                    out.push(c as char);
                }
            }
        }
    }
    if bold_open {
        out.push_str("**");
    }
    out
}

/// Trims each line, joins runs of spaces, drops empty `****`, and keeps at most
/// one empty line in a row.
pub fn tidy(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let mut l = raw.replace('\t', " ").replace("****", "");
        while l.contains("  ") {
            l = l.replace("  ", " ");
        }
        let l = l.trim().to_string();
        if l.is_empty() && lines.last().is_none_or(|p| p.is_empty()) {
            continue;
        }
        lines.push(l);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docx_body_keeps_paragraphs_and_bold() {
        let xml = r#"<w:document><w:body>
            <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>TOMOGRAFÍA DE TÓRAX</w:t></w:r></w:p>
            <w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Técnica: </w:t></w:r><w:r><w:t>sin contraste &amp; MPR.</w:t></w:r></w:p>
            <w:p><w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t>Normal.</w:t></w:r><w:r><w:br/><w:t>Segunda línea</w:t></w:r></w:p>
        </w:body></w:document>"#;
        let t = tidy(&document_xml_to_text(xml));
        assert_eq!(
            t,
            "**TOMOGRAFÍA DE TÓRAX**\n**Técnica: **sin contraste & MPR.\nNormal.\nSegunda línea"
        );
    }

    #[test]
    fn rtf_skips_tables_and_decodes_accents_and_bold() {
        let rtf = br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\colortbl;\red0\green0\blue0;}{\*\generator Word;}
{\header Hospital X\par}\f0 {\b IMPRESI\'d3N:}\par Ausencia de alteraciones\'2e\par \u241?and\'fa\par}";
        let t = tidy(&rtf_to_text(rtf));
        assert_eq!(t, "**IMPRESIÓN:**\nAusencia de alteraciones.\nñandú");
        assert!(!t.contains("Hospital"), "header text is left out");
        assert!(!t.contains("Arial"));
    }

    #[test]
    fn tidy_collapses_spaces_and_blank_lines() {
        assert_eq!(tidy("  a   b \n\n\n\n c\t d \n\n"), "a b\n\nc d");
    }
}

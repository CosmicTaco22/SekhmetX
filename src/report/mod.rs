//! Reports: templates, the report text and its PDF.
//!
//! Report text is plain lines with light marks: `**bold**`, a first line wholly in
//! `**` is the title (centred), and a line wholly in single `*` is a small note
//! (disclaimers). Templates come from the user's own folder first
//! (`<data folder>/templates`, `.md`/`.txt`, imported from Word or RTF with
//! `import`), then the templates built into the app (`assets/templates`).
//!
//! Not from IsiX; the bundled templates are adapted from ThalesMMS/Radiology-Templates
//! (MIT) and the format follows its Markdown files.

pub mod encapsulated_pdf;
pub mod film_composer;
pub mod import;
pub mod pdf;
pub mod rads;

use std::path::{Path, PathBuf};

use pdf::{Block, Span};

/// Where a template comes from; the user's own are listed first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Own,
    Builtin,
    RadReport,
}

#[derive(Debug, Clone)]
pub struct Template {
    pub source: Source,
    /// Group shown in the picker (modality / region / subspecialty).
    pub group: String,
    pub name: String,
    pub body: String,
    /// ISO 2-letter language code (e.g. `"en"`, `"es"`), empty for user files.
    pub lang: String,
    /// Optional upstream template ID (e.g. RSNA RadReport ID `"50890"`).
    pub id: Option<String>,
    /// File of a user's template (for deleting it).
    pub path: Option<PathBuf>,
}

const BUILTIN_ES: &str = include_str!("../../assets/templates/es.md");
const BUILTIN_EN: &str = include_str!("../../assets/templates/en.md");
const RADREPORT_JSON: &str = include_str!("../../assets/templates/radreport.json");

#[derive(serde::Deserialize)]
struct RadReportEntry {
    id: String,
    title: String,
    lang: String,
    specialty: String,
    body: String,
}

/// Parses a bundled template file: each template starts with a line
/// `=== Group / Name ===`.
pub fn parse_bundle(text: &str) -> Vec<Template> {
    let mut out = Vec::new();
    let mut current: Option<(String, String, String)> = None;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("===") && t.ends_with("===") && t.len() > 6 {
            if let Some((g, n, b)) = current.take() {
                out.push(Template {
                    source: Source::Builtin,
                    group: g,
                    name: n,
                    body: b.trim().to_string(),
                    lang: String::new(),
                    id: None,
                    path: None,
                });
            }
            let inner = t.trim_matches('=').trim();
            let (g, n) = inner.split_once(" / ").unwrap_or(("", inner));
            current = Some((g.trim().to_string(), n.trim().to_string(), String::new()));
        } else if let Some((_, _, b)) = current.as_mut() {
            b.push_str(line);
            b.push('\n');
        }
    }
    if let Some((g, n, b)) = current {
        out.push(Template {
            source: Source::Builtin,
            group: g,
            name: n,
            body: b.trim().to_string(),
            lang: String::new(),
            id: None,
            path: None,
        });
    }
    out
}

/// All bundled RSNA RadReport structured templates (radreport.org).
pub fn radreport_templates() -> Vec<Template> {
    let entries: Vec<RadReportEntry> = serde_json::from_str(RADREPORT_JSON).unwrap_or_default();
    entries
        .into_iter()
        .map(|e| Template {
            source: Source::RadReport,
            group: format!("RadReport · {}", e.specialty),
            name: e.title,
            body: e.body,
            lang: e.lang,
            id: Some(e.id),
            path: None,
        })
        .collect()
}

/// The folder for the user's own templates.
pub fn own_dir() -> PathBuf {
    crate::crash_log::app_data_dir().join("templates")
}

/// The user's templates (`.md`/`.txt` in `dir`), by name.
pub fn own_templates(dir: &Path, group: &str) -> Vec<Template> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext != "md" && ext != "txt" {
                continue;
            }
            if let Ok(body) = std::fs::read_to_string(&p) {
                let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                out.push(Template {
                    source: Source::Own,
                    group: group.to_string(),
                    name,
                    body,
                    lang: String::new(),
                    id: None,
                    path: Some(p),
                });
            }
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

/// All templates for the interface language: the user's first, then the starter bundled ones.
pub fn all_templates(es: bool) -> Vec<Template> {
    let mut v = own_templates(&own_dir(), if es { "Mis plantillas" } else { "My templates" });
    v.extend(parse_bundle(if es { BUILTIN_ES } else { BUILTIN_EN }));
    v
}

/// All templates including the RSNA RadReport structured reporting library.
/// When `include_all_radreport_langs` is false, includes templates matching `lang_code`
/// (shown first) plus English (`en`) templates.
pub fn all_templates_with_radreport(
    lang_code: &str,
    include_all_radreport_langs: bool,
) -> Vec<Template> {
    let es = lang_code == "es";
    let mut v = all_templates(es);
    let mut rr = radreport_templates();
    if !include_all_radreport_langs {
        rr.retain(|t| t.lang == lang_code || t.lang == "en");
    }
    rr.sort_by(|a, b| {
        let rank = |l: &str| {
            if l == lang_code {
                0u8
            } else if l == "en" {
                1u8
            } else {
                2u8
            }
        };
        rank(&a.lang)
            .cmp(&rank(&b.lang))
            .then_with(|| a.group.to_lowercase().cmp(&b.group.to_lowercase()))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    v.extend(rr);
    v
}

/// Saves `body` as the user's template `name` and returns its path.
pub fn save_own(name: &str, body: &str) -> std::io::Result<PathBuf> {
    let dir = own_dir();
    std::fs::create_dir_all(&dir)?;
    let safe: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_.()áéíóúñÁÉÍÓÚÑüÜ".contains(c) { c } else { '_' })
        .collect();
    let safe = safe.trim().trim_matches('.').to_string();
    let path = dir.join(format!("{}.md", if safe.is_empty() { "template" } else { &safe }));
    std::fs::write(&path, body)?;
    Ok(path)
}

/// Splits a line into spans at `**` marks.
pub fn spans(line: &str) -> Vec<Span> {
    let mut out = Vec::new();
    for (i, part) in line.split("**").enumerate() {
        if !part.is_empty() {
            out.push(Span { text: part.to_string(), bold: i % 2 == 1 });
        }
    }
    out
}

/// Report text to PDF blocks: the title, paragraphs, notes and blank-line spacing.
pub fn text_to_blocks(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut first = true;
    for raw in text.lines() {
        let line = raw.trim_end();
        let t = line.trim();
        if t.is_empty() {
            blocks.push(Block::Space(6.0));
            continue;
        }
        let whole_bold = t.len() > 4 && t.starts_with("**") && t.ends_with("**") && !t[2..t.len() - 2].contains("**");
        if first && whole_bold {
            blocks.push(Block::Heading { text: t[2..t.len() - 2].to_string(), center: true });
        } else if let Some(h) = t.strip_prefix("# ") {
            blocks.push(Block::Heading { text: h.trim().to_string(), center: false });
        } else if t.len() > 2 && t.starts_with('*') && t.ends_with('*') && !t.starts_with("**") {
            blocks.push(Block::Note(t.trim_matches('*').to_string()));
        } else {
            blocks.push(Block::Paragraph(spans(line)));
        }
        first = false;
    }
    blocks
}

/// The study details printed under the report's title.
#[derive(Debug, Clone, Default)]
pub struct Header {
    pub patient: String,
    pub patient_id: String,
    pub birth: String,
    pub study: String,
    pub date: String,
    pub accession: String,
}

/// The whole report as PDF blocks: the title (when the text starts with one), the
/// study lines (patient lines only when `with_patient`), the text, then `images`
/// under a "Key images" heading.
pub fn assemble(text: &str, header: &Header, with_patient: bool, images: Vec<Block>, es: bool) -> Vec<Block> {
    let t = |en: &'static str, sp: &'static str| if es { sp } else { en };
    let mut text_blocks = text_to_blocks(text);
    let mut out = Vec::new();
    if matches!(text_blocks.first(), Some(Block::Heading { center: true, .. })) {
        out.push(text_blocks.remove(0));
        out.push(Block::Space(6.0));
    }
    let line = |pairs: &[(&str, &str)]| -> Option<Block> {
        let mut spans = Vec::new();
        for (label, value) in pairs {
            if value.trim().is_empty() {
                continue;
            }
            if !spans.is_empty() {
                spans.push(Span { text: "      ".into(), bold: false });
            }
            spans.push(Span { text: format!("{label}: "), bold: true });
            spans.push(Span { text: value.trim().to_string(), bold: false });
        }
        (!spans.is_empty()).then_some(Block::Paragraph(spans))
    };
    let mut lines = Vec::new();
    if with_patient {
        lines.extend(line(&[(t("Patient", "Paciente"), &header.patient), ("ID", &header.patient_id)]));
        lines.extend(line(&[(t("Birth date", "Fecha de nacimiento"), &header.birth)]));
    }
    lines.extend(line(&[(t("Study", "Estudio"), &header.study), (t("Date", "Fecha"), &header.date)]));
    lines.extend(line(&[(t("Accession", "Acceso"), &header.accession)]));
    if !lines.is_empty() {
        out.extend(lines);
        out.push(Block::Space(10.0));
    }
    out.extend(text_blocks);
    if !images.is_empty() {
        out.push(Block::Space(12.0));
        out.push(Block::Heading { text: t("Key images", "Imágenes clave").into(), center: false });
        out.push(Block::Space(4.0));
        out.extend(images);
    }
    out
}

/// The text of the report without marks (for copying into other programs).
pub fn plain_text(text: &str) -> String {
    text.lines()
        .map(|l| {
            let t = l.replace("**", "");
            let t = t.strip_prefix("# ").map(str::to_string).unwrap_or(t);
            let tt = t.trim();
            if tt.len() > 2 && tt.starts_with('*') && tt.ends_with('*') { tt.trim_matches('*').to_string() } else { t }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundles_parse_into_named_groups_in_both_languages() {
        for (bundle, lang) in [(BUILTIN_ES, "es"), (BUILTIN_EN, "en")] {
            let t = parse_bundle(bundle);
            assert!(t.len() >= 10, "{lang}: {} templates", t.len());
            for tpl in &t {
                assert!(!tpl.group.is_empty() && !tpl.name.is_empty(), "{lang}: unnamed template");
                assert!(tpl.body.lines().count() >= 3, "{lang}: {} is too short", tpl.name);
                // Templates are generic: no placeholders for real people or places.
                let lower = tpl.body.to_lowercase();
                let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).collect();
                for word in ["hospital", "clínica", "clinica", "sanatorio", "dr", "dra", "crm", "matrícula"] {
                    assert!(!words.contains(&word), "{lang}: {} mentions '{word}'", tpl.name);
                }
            }
        }
        // Each language has the same templates, in the same groups.
        let es = parse_bundle(BUILTIN_ES);
        let en = parse_bundle(BUILTIN_EN);
        assert_eq!(es.len(), en.len(), "Spanish and English bundles differ in size");
    }

    #[test]
    fn report_text_becomes_title_paragraphs_and_notes() {
        let blocks = text_to_blocks("**TC DE TÓRAX**\n\n**Técnica:** sin contraste.\n*Nota al pie.*");
        assert!(matches!(&blocks[0], Block::Heading { text, center: true } if text == "TC DE TÓRAX"));
        assert!(matches!(&blocks[1], Block::Space(_)));
        match &blocks[2] {
            Block::Paragraph(s) => {
                assert_eq!(s[0], Span { text: "Técnica:".into(), bold: true });
                assert_eq!(s[1], Span { text: " sin contraste.".into(), bold: false });
            }
            other => panic!("expected a paragraph, got {other:?}"),
        }
        assert!(matches!(&blocks[3], Block::Note(n) if n == "Nota al pie."));
        assert_eq!(plain_text("**A** b\n*nota*"), "A b\nnota");
    }

    #[test]
    fn every_bundled_template_renders_to_a_pdf() {
        let (regular, bold) = pdf::report_faces();
        for bundle in [BUILTIN_ES, BUILTIN_EN] {
            for tpl in parse_bundle(bundle) {
                let mut blocks = text_to_blocks(&tpl.body);
                blocks.push(Block::Image { width: 2, height: 2, rgb: vec![128; 12], width_pt: 120.0, caption: "Se 1".into() });
                let pdf = pdf::render(&tpl.name, &blocks, &regular, bold.as_ref()).expect(&tpl.name);
                assert!(pdf.starts_with(b"%PDF-") && pdf.ends_with(b"%%EOF\n"), "{}", tpl.name);
                if let Ok(dir) = std::env::var("SEKHMETX_SAMPLE_PDF_DIR") {
                    std::fs::write(std::path::Path::new(&dir).join(format!("{}.pdf", tpl.name)), &pdf).unwrap();
                }
            }
        }
    }

    #[test]
    fn assembled_report_puts_details_under_the_title_and_images_last() {
        let header = Header {
            patient: "PHANTOM^TEST".into(),
            patient_id: "RD1".into(),
            study: "CT".into(),
            ..Default::default()
        };
        let img = Block::Image { width: 1, height: 1, rgb: vec![0; 3], width_pt: 50.0, caption: String::new() };
        let b = assemble("**TITLE**\nBody", &header, true, vec![img.clone()], false);
        assert!(matches!(&b[0], Block::Heading { text, center: true } if text == "TITLE"));
        let para = |b: &Block| match b {
            Block::Paragraph(s) => s.iter().map(|s| s.text.as_str()).collect::<String>(),
            _ => String::new(),
        };
        assert!(para(&b[2]).starts_with("Patient: PHANTOM^TEST") && para(&b[2]).contains("ID: RD1"));
        assert_eq!(para(&b[3]), "Study: CT");
        assert!(matches!(b.last(), Some(Block::Image { .. })));
        // Without patient details, no patient line; without images, no heading.
        let b = assemble("Body", &header, false, Vec::new(), true);
        assert!(b.iter().all(|x| !para(x).contains("PHANTOM")));
        assert_eq!(para(&b[0]), "Estudio: CT");
        assert!(!b.iter().any(|x| matches!(x, Block::Heading { .. })));
        let (regular, bold) = pdf::report_faces();
        let b = assemble("**T**\nx", &header, true, vec![img], true);
        assert!(pdf::render("t", &b, &regular, bold.as_ref()).is_ok());
    }

    #[test]
    fn own_templates_are_read_from_the_folder() {
        let dir = std::env::temp_dir().join(format!("sekhmetx_tpl_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Mi TC.md"), "**X**\nA\nB").unwrap();
        std::fs::write(dir.join("ignored.docx"), "x").unwrap();
        let t = own_templates(&dir, "Mis plantillas");
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].name, "Mi TC");
        assert_eq!(t[0].source, Source::Own);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn radreport_library_loads_and_filters() {
        let rr = radreport_templates();
        assert!(rr.len() >= 400, "expected >=400 RadReport templates, got {}", rr.len());
        assert!(rr.iter().all(|t| t.source == Source::RadReport && !t.name.is_empty() && !t.body.is_empty()));
        assert!(rr.iter().any(|t| t.lang == "en"));
        assert!(rr.iter().any(|t| t.lang == "es"));
        let es_all = all_templates_with_radreport("es", false);
        assert!(es_all.iter().any(|t| t.source == Source::RadReport && t.lang == "es"));
        assert!(es_all.iter().any(|t| t.source == Source::RadReport && t.lang == "en"));
        assert!(!es_all.iter().any(|t| t.source == Source::RadReport && t.lang == "nl"));
        let all_langs = all_templates_with_radreport("es", true);
        assert!(all_langs.iter().any(|t| t.source == Source::RadReport && t.lang == "nl"));
    }
}

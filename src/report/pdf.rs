//! A small PDF writer for reports: A4 pages of wrapped text with bold spans and
//! headings, then images (key images), with an embedded TrueType font.
//!
//! The font is embedded whole as a Type0/CIDFontType2 font with Identity-H
//! encoding and a ToUnicode map, so any script the font covers prints, and the
//! text can be copied out of the PDF. Bold uses the font's bold face when one is
//! given, else the regular face drawn with a thin outline (render mode 2).
//!
//! Not from IsiX (it prints reports through macOS); written for SekhmetX.

use std::collections::BTreeMap;
use std::io::Write;

use anyhow::{Context, Result};

/// One piece of text in a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
}

/// A block of the document, laid out top to bottom.
#[derive(Debug, Clone)]
pub enum Block {
    /// A heading line (larger, bold, centred when `center`).
    Heading { text: String, center: bool },
    /// A paragraph, wrapped to the page width.
    Paragraph(Vec<Span>),
    /// Vertical space, in points.
    Space(f32),
    /// An RGB image (8 bits per channel), drawn `width_pt` wide.
    Image { width: u32, height: u32, rgb: Vec<u8>, width_pt: f32, caption: String },
    /// Small grey text (footer notes).
    Note(String),
}

/// A TrueType face to embed.
pub struct Face {
    pub data: Vec<u8>,
    pub index: u32,
}

const PAGE_W: f32 = 595.28; // A4
const PAGE_H: f32 = 841.89;
const MARGIN: f32 = 56.0;
const BODY_SIZE: f32 = 10.5;
const HEADING_SIZE: f32 = 13.0;
const NOTE_SIZE: f32 = 8.0;

struct FontInfo<'a> {
    face: ttf_parser::Face<'a>,
    upem: f32,
    used: BTreeMap<u16, (char, u16)>, // gid -> (char, advance)
}

impl<'a> FontInfo<'a> {
    fn new(f: &'a Face) -> Result<Self> {
        let face = ttf_parser::Face::parse(&f.data, f.index).context("font could not be read")?;
        let upem = face.units_per_em() as f32;
        Ok(Self { face, upem, used: BTreeMap::new() })
    }

    /// Glyph id and advance (in 1/1000 em) of `c`, remembering it for the widths table.
    fn glyph(&mut self, c: char) -> (u16, f32) {
        let gid = self.face.glyph_index(c).or_else(|| self.face.glyph_index('?')).map_or(0, |g| g.0);
        let adv = self.face.glyph_hor_advance(ttf_parser::GlyphId(gid)).unwrap_or(0);
        self.used.entry(gid).or_insert((c, adv));
        (gid, adv as f32 * 1000.0 / self.upem)
    }

    fn width(&mut self, s: &str, size: f32) -> f32 {
        s.chars().map(|c| self.glyph(c).1).sum::<f32>() * size / 1000.0
    }
}

struct Fonts<'a> {
    reg: FontInfo<'a>,
    bold: Option<FontInfo<'a>>,
}

impl<'a> Fonts<'a> {
    /// The face for regular or bold text (bold falls back to regular).
    fn pick(&mut self, bold: bool) -> &mut FontInfo<'a> {
        match (bold, self.bold.as_mut()) {
            (true, Some(b)) => b,
            _ => &mut self.reg,
        }
    }
}

/// A positioned run of text on a page.
struct Run {
    x: f32,
    y: f32,
    size: f32,
    bold: bool,
    gray: bool,
    glyphs: Vec<u16>,
}

struct Placed {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    image: usize,
}

#[derive(Default)]
struct Page {
    runs: Vec<Run>,
    images: Vec<Placed>,
}

/// Lays out `blocks` on A4 pages and returns the PDF file's bytes.
/// `bold` is an optional bold face; without it bold text is outlined.
pub fn render(title: &str, blocks: &[Block], regular: &Face, bold: Option<&Face>) -> Result<Vec<u8>> {
    let mut fonts = Fonts {
        reg: FontInfo::new(regular)?,
        bold: match bold {
            Some(b) => Some(FontInfo::new(b)?),
            None => None,
        },
    };
    let mut pages: Vec<Page> = vec![Page::default()];
    let mut images: Vec<(u32, u32, Vec<u8>)> = Vec::new();
    let mut y = PAGE_H - MARGIN;
    let text_w = PAGE_W - 2.0 * MARGIN;

    macro_rules! new_page_if {
        ($need:expr) => {
            if y - $need < MARGIN {
                pages.push(Page::default());
                y = PAGE_H - MARGIN;
            }
        };
    }

    for block in blocks {
        match block {
            Block::Space(h) => y -= h,
            Block::Heading { text, center } => {
                let size = HEADING_SIZE;
                let lines = wrap(&[Span { text: text.clone(), bold: true }], size, text_w, &mut fonts);
                for line in lines {
                    new_page_if!(size * 1.4);
                    y -= size * 1.25;
                    let lw: f32 = line.iter().map(|(_, w, _)| *w).sum();
                    let mut x = if *center { MARGIN + (text_w - lw) / 2.0 } else { MARGIN };
                    for (s, w, b) in line {
                        push_run(pages.last_mut().unwrap(), x, y, size, b, false, &s, &mut fonts);
                        x += w;
                    }
                }
                y -= size * 0.4;
            }
            Block::Paragraph(spans) => {
                let size = BODY_SIZE;
                let lines = wrap(spans, size, text_w, &mut fonts);
                for line in lines {
                    new_page_if!(size * 1.4);
                    y -= size * 1.35;
                    let mut x = MARGIN;
                    for (s, w, b) in line {
                        push_run(pages.last_mut().unwrap(), x, y, size, b, false, &s, &mut fonts);
                        x += w;
                    }
                }
            }
            Block::Note(text) => {
                let size = NOTE_SIZE;
                let lines = wrap(&[Span { text: text.clone(), bold: false }], size, text_w, &mut fonts);
                for line in lines {
                    new_page_if!(size * 1.4);
                    y -= size * 1.3;
                    let mut x = MARGIN;
                    for (s, w, b) in line {
                        push_run(pages.last_mut().unwrap(), x, y, size, b, true, &s, &mut fonts);
                        x += w;
                    }
                }
            }
            Block::Image { width, height, rgb, width_pt, caption } => {
                if *width == 0 || *height == 0 || rgb.len() < (*width * *height * 3) as usize {
                    continue;
                }
                let w = width_pt.min(text_w);
                let h = w * *height as f32 / *width as f32;
                new_page_if!(h + 26.0);
                // `y` is the last text baseline: leave room for its descenders.
                y -= 6.0 + h;
                images.push((*width, *height, rgb.clone()));
                pages.last_mut().unwrap().images.push(Placed { x: MARGIN, y, w, h, image: images.len() - 1 });
                if !caption.is_empty() {
                    y -= NOTE_SIZE * 1.4;
                    push_run(pages.last_mut().unwrap(), MARGIN, y, NOTE_SIZE, false, true, caption, &mut fonts);
                }
                y -= 8.0;
            }
        }
    }
    write_pdf(title, &pages, &images, regular, &fonts.reg, bold.zip(fonts.bold.as_ref()))
}

#[allow(clippy::too_many_arguments)]
fn push_run(page: &mut Page, x: f32, y: f32, size: f32, bold: bool, gray: bool, text: &str, fonts: &mut Fonts) {
    let font = fonts.pick(bold);
    let glyphs = text.chars().map(|c| font.glyph(c).0).collect();
    page.runs.push(Run { x, y, size, bold, gray, glyphs });
}

/// Splits spans into lines no wider than `max_w`: (text, width, bold) pieces per line.
fn wrap(spans: &[Span], size: f32, max_w: f32, fonts: &mut Fonts) -> Vec<Vec<(String, f32, bool)>> {
    // Words keep their span's weight; spaces belong to the word before.
    let mut words: Vec<(String, bool)> = Vec::new();
    for s in spans {
        let mut cur = String::new();
        for c in s.text.chars() {
            cur.push(c);
            if c == ' ' {
                words.push((std::mem::take(&mut cur), s.bold));
            }
        }
        if !cur.is_empty() {
            words.push((cur, s.bold));
        }
    }
    let mut lines = vec![Vec::new()];
    let mut line_w = 0.0f32;
    for (word, bold) in words {
        let font = fonts.pick(bold);
        let w = font.width(&word, size);
        let trimmed_w = font.width(word.trim_end(), size);
        if line_w + trimmed_w > max_w && line_w > 0.0 {
            lines.push(Vec::new());
            line_w = 0.0;
        }
        let line: &mut Vec<(String, f32, bool)> = lines.last_mut().unwrap();
        match line.last_mut() {
            Some((t, lw, b)) if *b == bold => {
                t.push_str(&word);
                *lw += w;
            }
            _ => line.push((word, w, bold)),
        }
        line_w += w;
    }
    if lines.len() == 1 && lines[0].is_empty() {
        lines[0].push((String::new(), 0.0, false));
    }
    lines
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

fn pdf_string(s: &str) -> String {
    // UTF-16BE hex string, readable for any script.
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        out.push_str(&format!("{u:04X}"));
    }
    out.push('>');
    out
}

struct Writer {
    buf: Vec<u8>,
    offsets: Vec<usize>,
}

impl Writer {
    fn reserve(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len()
    }
    fn obj(&mut self, id: usize, body: &[u8]) {
        self.offsets[id - 1] = self.buf.len();
        self.buf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        self.buf.extend_from_slice(body);
        self.buf.extend_from_slice(b"\nendobj\n");
    }
    fn stream(&mut self, id: usize, dict: &str, data: &[u8]) {
        let mut body = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.obj(id, &body);
    }
}

fn font_objects(w: &mut Writer, face: &Face, info: &FontInfo, name: &str) -> usize {
    let type0 = w.reserve();
    let cid = w.reserve();
    let desc = w.reserve();
    let file = w.reserve();
    let tounicode = w.reserve();
    let scale = 1000.0 / info.upem;
    let f = &info.face;
    let bbox = f.global_bounding_box();
    let mut widths = String::new();
    for (gid, (_, adv)) in &info.used {
        widths.push_str(&format!("{gid} [{}] ", (*adv as f32 * scale).round()));
    }
    w.obj(
        type0,
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {tounicode} 0 R >>"
        )
        .as_bytes(),
    );
    w.obj(
        cid,
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc} 0 R /CIDToGIDMap /Identity /DW 500 /W [{widths}] >>"
        )
        .as_bytes(),
    );
    w.obj(
        desc,
        format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 {file} 0 R >>",
            (bbox.x_min as f32 * scale).round(),
            (bbox.y_min as f32 * scale).round(),
            (bbox.x_max as f32 * scale).round(),
            (bbox.y_max as f32 * scale).round(),
            (f.ascender() as f32 * scale).round(),
            (f.descender() as f32 * scale).round(),
            (f.capital_height().unwrap_or(f.ascender()) as f32 * scale).round(),
        )
        .as_bytes(),
    );
    let font_data = deflate(&face.data);
    w.stream(file, &format!("/Filter /FlateDecode /Length1 {}", face.data.len()), &font_data);
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<_> = info.used.iter().collect();
    for chunk in entries.chunks(100) {
        cmap.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (gid, (c, _)) in chunk {
            let mut utf16 = [0u16; 2];
            let hex: String = c.encode_utf16(&mut utf16).iter().map(|u| format!("{u:04X}")).collect();
            cmap.push_str(&format!("<{gid:04X}> <{hex}>\n"));
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    w.stream(tounicode, "", cmap.as_bytes());
    type0
}

fn write_pdf(
    title: &str,
    pages: &[Page],
    images: &[(u32, u32, Vec<u8>)],
    regular: &Face,
    reg: &FontInfo,
    bold: Option<(&Face, &FontInfo)>,
) -> Result<Vec<u8>> {
    let mut w = Writer { buf: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(), offsets: Vec::new() };
    let catalog = w.reserve();
    let pages_id = w.reserve();
    let info_id = w.reserve();
    let f1 = font_objects(&mut w, regular, reg, "SekhmetXRegular");
    let f2 = bold.map(|(face, info)| font_objects(&mut w, face, info, "SekhmetXBold"));
    let mut image_ids = Vec::new();
    for (iw, ih, rgb) in images {
        let id = w.reserve();
        let data = deflate(rgb);
        w.stream(
            id,
            &format!("/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode"),
            &data,
        );
        image_ids.push(id);
    }
    let mut page_ids = Vec::new();
    for page in pages {
        let mut content = String::new();
        for p in &page.images {
            content.push_str(&format!("q {:.2} 0 0 {:.2} {:.2} {:.2} cm /Im{} Do Q\n", p.w, p.h, p.x, p.y, p.image));
        }
        for r in &page.runs {
            if r.glyphs.is_empty() {
                continue;
            }
            let (font, fake_bold) = match (r.bold, f2) {
                (true, Some(_)) => ("/F2", false),
                (true, None) => ("/F1", true),
                _ => ("/F1", false),
            };
            let gray = if r.gray { "0.45 g 0.45 G" } else { "0 g 0 G" };
            let mode = if fake_bold { format!("2 Tr {:.2} w", r.size * 0.035) } else { "0 Tr".into() };
            let hex: String = r.glyphs.iter().map(|g| format!("{g:04X}")).collect();
            content.push_str(&format!(
                "BT {gray} {mode} {font} {:.1} Tf {:.2} {:.2} Td <{hex}> Tj ET\n",
                r.size, r.x, r.y
            ));
        }
        let content_id = w.reserve();
        w.stream(content_id, "/Filter /FlateDecode", &deflate(content.as_bytes()));
        let page_id = w.reserve();
        let mut xobjects = String::new();
        for (i, id) in image_ids.iter().enumerate() {
            xobjects.push_str(&format!("/Im{i} {id} 0 R "));
        }
        let fonts = match f2 {
            Some(f2) => format!("/F1 {f1} 0 R /F2 {f2} 0 R"),
            None => format!("/F1 {f1} 0 R"),
        };
        w.obj(
            page_id,
            format!(
                "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << {fonts} >> /XObject << {xobjects}>> >> /Contents {content_id} 0 R >>"
            )
            .as_bytes(),
        );
        page_ids.push(page_id);
    }
    let kids: String = page_ids.iter().map(|id| format!("{id} 0 R ")).collect();
    w.obj(pages_id, format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", page_ids.len()).as_bytes());
    w.obj(catalog, format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").as_bytes());
    w.obj(
        info_id,
        format!("<< /Title {} /Producer {} >>", pdf_string(title), pdf_string(&format!("SekhmetX {}", env!("CARGO_PKG_VERSION")))).as_bytes(),
    );
    let xref = w.buf.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", w.offsets.len() + 1);
    for off in &w.offsets {
        tail.push_str(&format!("{off:010} 00000 n \n"));
    }
    tail.push_str(&format!(
        "trailer\n<< /Size {} /Root {catalog} 0 R /Info {info_id} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        w.offsets.len() + 1
    ));
    w.buf.extend_from_slice(tail.as_bytes());
    Ok(w.buf)
}

/// The report fonts: Arial (regular and bold) where the system has it, else the
/// font built into the app (Ubuntu Light, outlined for bold).
pub fn report_faces() -> (Face, Option<Face>) {
    let candidates: &[(&str, &str)] = &[
        ("C:\\Windows\\Fonts\\arial.ttf", "C:\\Windows\\Fonts\\arialbd.ttf"),
        ("/System/Library/Fonts/Supplemental/Arial.ttf", "/System/Library/Fonts/Supplemental/Arial Bold.ttf"),
        ("/Library/Fonts/Arial.ttf", "/Library/Fonts/Arial Bold.ttf"),
        ("/usr/share/fonts/truetype/msttcorefonts/Arial.ttf", "/usr/share/fonts/truetype/msttcorefonts/Arial_Bold.ttf"),
        ("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"),
        ("/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf", "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf"),
        ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
    ];
    for (r, b) in candidates {
        if let Ok(data) = std::fs::read(r)
            && ttf_parser::Face::parse(&data, 0).is_ok()
        {
            let bold = std::fs::read(b)
                .ok()
                .filter(|d| ttf_parser::Face::parse(d, 0).is_ok())
                .map(|data| Face { data, index: 0 });
            return (Face { data, index: 0 }, bold);
        }
    }
    (Face { data: epaint_default_fonts::UBUNTU_LIGHT.to_vec(), index: 0 }, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtin() -> Face {
        Face { data: epaint_default_fonts::UBUNTU_LIGHT.to_vec(), index: 0 }
    }

    #[test]
    fn writes_a_well_formed_pdf_with_accents_and_pages() {
        let mut blocks = vec![
            Block::Heading { text: "TOMOGRAFÍA COMPUTADA DE TÓRAX".into(), center: true },
            Block::Paragraph(vec![
                Span { text: "Impresión: ".into(), bold: true },
                Span { text: "sin alteraciones significativas. ".repeat(40), bold: false },
            ]),
        ];
        for _ in 0..80 {
            blocks.push(Block::Paragraph(vec![Span { text: "Línea de prueba ñandú.".into(), bold: false }]));
        }
        blocks.push(Block::Image { width: 2, height: 2, rgb: vec![255; 12], width_pt: 100.0, caption: "Imagen clave 1".into() });
        let pdf = render("Informe", &blocks, &builtin(), None).unwrap();
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.starts_with("%PDF-1.7"));
        assert!(s.trim_end().ends_with("%%EOF"));
        // Long text spills onto a second page.
        assert!(s.contains("/Count 2") || s.contains("/Count 3"), "expected several pages");
        // Every xref offset points at the start of its object.
        let xref_at: usize = s.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        let table = &s[xref_at..];
        for (i, line) in table.lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            assert!(s[off..].starts_with(&format!("{} 0 obj", i + 1)), "object {} misplaced", i + 1);
        }
        // Accented letters are mapped back to Unicode for copying.
        assert!(s.contains("<00ED>"), "í in the ToUnicode map");
    }

    #[test]
    fn wraps_words_without_overflowing_the_line() {
        let face = builtin();
        let mut fonts = Fonts { reg: FontInfo::new(&face).unwrap(), bold: None };
        let text = "palabra ".repeat(60);
        let lines = wrap(&[Span { text, bold: false }], 10.0, 200.0, &mut fonts);
        assert!(lines.len() > 3);
        for line in &lines {
            let w: f32 = line.iter().map(|(t, _, _)| fonts.reg.width(t.trim_end(), 10.0)).sum();
            assert!(w <= 200.5, "line {w} wider than 200");
        }
    }
}

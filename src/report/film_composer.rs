//! Multi-image radiology Film Sheet Composer (`0.9.50`).
//!
//! Lays out captured viewport snapshots / key images onto dark-film or white-paper
//! multi-page PDF grids (`1×1` through `3×4`) in A4, US Letter, or 14×17 inch
//! radiology film sizes with optional patient/study header and per-tile captions.

use std::collections::BTreeMap;
use std::io::Write;

use anyhow::{bail, Context, Result};

use super::pdf::Face;

/// Grid layout per film page (`rows × columns`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FilmLayout {
    Grid1x1,
    Grid1x2,
    #[default]
    Grid2x2,
    Grid2x3,
    Grid3x3,
    Grid3x4,
}

impl FilmLayout {
    pub const ALL: [Self; 6] = [
        Self::Grid1x1,
        Self::Grid1x2,
        Self::Grid2x2,
        Self::Grid2x3,
        Self::Grid3x3,
        Self::Grid3x4,
    ];

    pub const fn cols(self) -> usize {
        match self {
            Self::Grid1x1 => 1,
            Self::Grid1x2 | Self::Grid2x2 => 2,
            Self::Grid2x3 | Self::Grid3x3 => 3,
            Self::Grid3x4 => 4,
        }
    }

    pub const fn rows(self) -> usize {
        match self {
            Self::Grid1x1 | Self::Grid1x2 => 1,
            Self::Grid2x2 | Self::Grid2x3 => 2,
            Self::Grid3x3 | Self::Grid3x4 => 3,
        }
    }

    pub const fn per_page(self) -> usize {
        self.cols() * self.rows()
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Grid1x1 => "1×1",
            Self::Grid1x2 => "1×2",
            Self::Grid2x2 => "2×2",
            Self::Grid2x3 => "2×3",
            Self::Grid3x3 => "3×3",
            Self::Grid3x4 => "3×4",
        }
    }
}

/// Physical page dimensions in PostScript points (`1 pt = 1/72 in`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FilmPageSize {
    #[default]
    A4,
    Letter,
    Film14x17,
}

impl FilmPageSize {
    pub const ALL: [Self; 3] = [Self::A4, Self::Letter, Self::Film14x17];

    /// `(width_pt, height_pt)` in portrait orientation.
    pub const fn portrait_pt(self) -> (f32, f32) {
        match self {
            Self::A4 => (595.28, 841.89),
            Self::Letter => (612.0, 792.0),
            Self::Film14x17 => (1008.0, 1224.0),
        }
    }

    pub const fn dimensions_pt(self, landscape: bool) -> (f32, f32) {
        let (w, h) = self.portrait_pt();
        if landscape { (h, w) } else { (w, h) }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::Letter => "Letter",
            Self::Film14x17 => "14×17\" Film",
        }
    }
}

/// One RGB8 image tile placed onto the film sheet.
#[derive(Clone, Debug)]
pub struct FilmTile {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGB8 (`width * height * 3` bytes).
    pub rgb: Vec<u8>,
    pub caption: String,
}

/// Layout and visual options for `render_film_pdf`.
#[derive(Clone, Debug)]
pub struct FilmSheetOptions {
    pub title: String,
    pub header_line: Option<String>,
    pub layout: FilmLayout,
    pub page_size: FilmPageSize,
    pub landscape: bool,
    pub dark_background: bool,
    pub show_captions: bool,
}

impl Default for FilmSheetOptions {
    fn default() -> Self {
        Self {
            title: "SekhmetX Film Sheet".into(),
            header_line: None,
            layout: FilmLayout::Grid2x2,
            page_size: FilmPageSize::A4,
            landscape: false,
            dark_background: true,
            show_captions: true,
        }
    }
}

struct FontState<'a> {
    face: ttf_parser::Face<'a>,
    upem: f32,
    used: BTreeMap<u16, (char, u16)>,
}

impl<'a> FontState<'a> {
    fn new(face_data: &'a Face) -> Result<Self> {
        let face = ttf_parser::Face::parse(&face_data.data, face_data.index)
            .context("could not parse font for film PDF")?;
        let upem = face.units_per_em() as f32;
        Ok(Self {
            face,
            upem,
            used: BTreeMap::new(),
        })
    }

    fn glyphs_for(&mut self, text: &str, max_width_pt: f32, size_pt: f32) -> Vec<u16> {
        let mut out = Vec::new();
        let mut width = 0.0f32;
        for ch in text.chars() {
            let gid = self
                .face
                .glyph_index(ch)
                .or_else(|| self.face.glyph_index('?'))
                .map_or(0, |g| g.0);
            let adv = self
                .face
                .glyph_hor_advance(ttf_parser::GlyphId(gid))
                .unwrap_or(500);
            let ch_w = (adv as f32 * 1000.0 / self.upem) * size_pt / 1000.0;
            if width + ch_w > max_width_pt && !out.is_empty() {
                break;
            }
            self.used.entry(gid).or_insert((ch, adv));
            out.push(gid);
            width += ch_w;
        }
        out
    }
}

struct PdfWriter {
    buf: Vec<u8>,
    offsets: Vec<usize>,
}

impl PdfWriter {
    fn new() -> Self {
        Self {
            buf: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(),
            offsets: Vec::new(),
        }
    }

    fn reserve(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len()
    }

    fn obj(&mut self, id: usize, body: &[u8]) {
        self.offsets[id - 1] = self.buf.len();
        self.buf
            .extend_from_slice(format!("{id} 0 obj\n").as_bytes());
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

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = enc.write_all(data);
    enc.finish().unwrap_or_default()
}

fn pdf_utf16_string(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        out.push_str(&format!("{u:04X}"));
    }
    out.push('>');
    out
}

fn write_font_objects(w: &mut PdfWriter, face: &Face, state: &FontState) -> usize {
    let type0 = w.reserve();
    let cid = w.reserve();
    let desc = w.reserve();
    let file = w.reserve();
    let tounicode = w.reserve();
    let scale = 1000.0 / state.upem;
    let f = &state.face;
    let bbox = f.global_bounding_box();
    let mut widths = String::new();
    for (gid, (_, adv)) in &state.used {
        widths.push_str(&format!("{gid} [{}] ", (*adv as f32 * scale).round()));
    }
    w.obj(
        type0,
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /SekhmetXFilm /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {tounicode} 0 R >>"
        )
        .as_bytes(),
    );
    w.obj(
        cid,
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /SekhmetXFilm /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc} 0 R /CIDToGIDMap /Identity /DW 500 /W [{widths}] >>"
        )
        .as_bytes(),
    );
    w.obj(
        desc,
        format!(
            "<< /Type /FontDescriptor /FontName /SekhmetXFilm /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 {file} 0 R >>",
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
    w.stream(
        file,
        &format!("/Filter /FlateDecode /Length1 {}", face.data.len()),
        &font_data,
    );
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<_> = state.used.iter().collect();
    for chunk in entries.chunks(100) {
        cmap.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (gid, (c, _)) in chunk {
            let mut utf16 = [0u16; 2];
            let hex: String = c
                .encode_utf16(&mut utf16)
                .iter()
                .map(|u| format!("{u:04X}"))
                .collect();
            cmap.push_str(&format!("<{gid:04X}> <{hex}>\n"));
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    w.stream(tounicode, "", cmap.as_bytes());
    type0
}

/// Renders `tiles` onto a multi-page radiology film sheet PDF.
pub fn render_film_pdf(
    tiles: &[FilmTile],
    opts: &FilmSheetOptions,
    face: &Face,
) -> Result<Vec<u8>> {
    if tiles.is_empty() {
        bail!("film sheet has no images to export");
    }
    for (idx, t) in tiles.iter().enumerate() {
        let expected = (t.width as usize)
            .saturating_mul(t.height as usize)
            .saturating_mul(3);
        if t.width == 0 || t.height == 0 || t.rgb.len() != expected {
            bail!("tile {} has invalid RGB dimensions", idx + 1);
        }
    }

    let mut font = FontState::new(face)?;
    let (page_w, page_h) = opts.page_size.dimensions_pt(opts.landscape);
    let margin = 24.0f32;
    let gap = 8.0f32;
    let header_h = if opts.header_line.is_some() { 22.0f32 } else { 0.0 };
    let footer_h = 14.0f32;
    let caption_h = if opts.show_captions { 13.0f32 } else { 0.0 };

    let cols = opts.layout.cols();
    let rows = opts.layout.rows();
    let per_page = opts.layout.per_page();
    let total_pages = tiles.len().div_ceil(per_page);

    let grid_w = (page_w - 2.0 * margin - gap * (cols.saturating_sub(1)) as f32).max(40.0);
    let grid_h = (page_h - 2.0 * margin - header_h - footer_h - gap * (rows.saturating_sub(1)) as f32)
        .max(40.0);
    let cell_w = grid_w / cols as f32;
    let cell_h = grid_h / rows as f32;

    let mut page_streams: Vec<(String, Vec<usize>)> = Vec::with_capacity(total_pages);
    let (bg_rgb, border_rgb, text_rgb, sub_rgb) = if opts.dark_background {
        ("0.04 0.04 0.05", "0.22 0.24 0.28", "0.93 0.94 0.96", "0.68 0.72 0.78")
    } else {
        ("1.0 1.0 1.0", "0.78 0.80 0.84", "0.10 0.11 0.14", "0.35 0.38 0.44")
    };

    for (page_idx, chunk) in tiles.chunks(per_page).enumerate() {
        let mut s = String::new();
        let mut page_img_indices = Vec::new();
        // Full-page background fill.
        s.push_str(&format!(
            "{bg_rgb} rg 0 0 {page_w:.2} {page_h:.2} re f\n"
        ));

        // Optional patient/study banner at top.
        if let Some(ref hdr) = opts.header_line {
            let glyphs = font.glyphs_for(hdr, page_w - 2.0 * margin - 80.0, 9.5);
            if !glyphs.is_empty() {
                let hex: String = glyphs.iter().map(|g| format!("{g:04X}")).collect();
                let y = page_h - margin - 11.0;
                s.push_str(&format!(
                    "BT {text_rgb} rg /F1 9.5 Tf {margin:.2} {y:.2} Td <{hex}> Tj ET\n"
                ));
            }
        }

        // Page counter in bottom-right footer.
        let page_lbl = format!(
            "SekhmetX  ·  {} / {}",
            page_idx + 1,
            total_pages
        );
        let pg_glyphs = font.glyphs_for(&page_lbl, page_w - 2.0 * margin, 7.5);
        if !pg_glyphs.is_empty() {
            let hex: String = pg_glyphs.iter().map(|g| format!("{g:04X}")).collect();
            let y = margin * 0.55;
            s.push_str(&format!(
                "BT {sub_rgb} rg /F1 7.5 Tf {margin:.2} {y:.2} Td <{hex}> Tj ET\n"
            ));
        }

        for (slot, tile) in chunk.iter().enumerate() {
            let global_idx = page_idx * per_page + slot;
            page_img_indices.push(global_idx);
            let col = slot % cols;
            let row = slot / cols;
            let cx = margin + col as f32 * (cell_w + gap);
            let cy_top = page_h - margin - header_h - row as f32 * (cell_h + gap);
            let cy_bot = cy_top - cell_h;

            // Cell background (pure black for film tiles) and subtle border.
            if opts.dark_background {
                s.push_str(&format!(
                    "0 0 0 rg {cx:.2} {cy_bot:.2} {cell_w:.2} {cell_h:.2} re f\n"
                ));
            }
            s.push_str(&format!(
                "{border_rgb} RG 0.6 w {cx:.2} {cy_bot:.2} {cell_w:.2} {cell_h:.2} re S\n"
            ));

            // Aspect-ratio-preserving placement inside the image sub-box.
            let pad = 3.0f32;
            let avail_w = (cell_w - 2.0 * pad).max(4.0);
            let avail_h = (cell_h - 2.0 * pad - caption_h).max(4.0);
            let img_aspect = tile.width as f32 / tile.height as f32;
            let box_aspect = avail_w / avail_h;
            let (draw_w, draw_h) = if img_aspect > box_aspect {
                (avail_w, avail_w / img_aspect)
            } else {
                (avail_h * img_aspect, avail_h)
            };
            let ix = cx + pad + (avail_w - draw_w) * 0.5;
            let iy = cy_bot + caption_h + pad + (avail_h - draw_h) * 0.5;
            s.push_str(&format!(
                "q {draw_w:.2} 0 0 {draw_h:.2} {ix:.2} {iy:.2} cm /Im{global_idx} Do Q\n"
            ));

            // Optional per-tile caption.
            if opts.show_captions && !tile.caption.trim().is_empty() {
                let cap_glyphs = font.glyphs_for(tile.caption.trim(), cell_w - 8.0, 7.5);
                if !cap_glyphs.is_empty() {
                    let hex: String = cap_glyphs.iter().map(|g| format!("{g:04X}")).collect();
                    let tx = cx + 4.0;
                    let ty = cy_bot + 4.0;
                    s.push_str(&format!(
                        "BT {sub_rgb} rg /F1 7.5 Tf {tx:.2} {ty:.2} Td <{hex}> Tj ET\n"
                    ));
                }
            }
        }
        page_streams.push((s, page_img_indices));
    }

    let mut w = PdfWriter::new();
    let catalog = w.reserve();
    let pages_id = w.reserve();
    let info_id = w.reserve();
    let font_id = write_font_objects(&mut w, face, &font);

    let mut img_obj_ids = Vec::with_capacity(tiles.len());
    for tile in tiles {
        let id = w.reserve();
        let compressed = deflate(&tile.rgb);
        w.stream(
            id,
            &format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode",
                tile.width, tile.height
            ),
            &compressed,
        );
        img_obj_ids.push(id);
    }

    let mut page_ids = Vec::with_capacity(page_streams.len());
    for (stream_text, img_indices) in page_streams {
        let content_id = w.reserve();
        w.stream(
            content_id,
            "/Filter /FlateDecode",
            &deflate(stream_text.as_bytes()),
        );
        let page_id = w.reserve();
        let mut xobjects = String::new();
        for idx in img_indices {
            xobjects.push_str(&format!("/Im{idx} {} 0 R ", img_obj_ids[idx]));
        }
        w.obj(
            page_id,
            format!(
                "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {page_w:.2} {page_h:.2}] /Resources << /Font << /F1 {font_id} 0 R >> /XObject << {xobjects}>> >> /Contents {content_id} 0 R >>"
            )
            .as_bytes(),
        );
        page_ids.push(page_id);
    }

    let kids: String = page_ids.iter().map(|id| format!("{id} 0 R ")).collect();
    w.obj(
        pages_id,
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", page_ids.len()).as_bytes(),
    );
    w.obj(
        catalog,
        format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").as_bytes(),
    );
    w.obj(
        info_id,
        format!(
            "<< /Title {} /Producer {} >>",
            pdf_utf16_string(&opts.title),
            pdf_utf16_string(&format!("SekhmetX {}", env!("CARGO_PKG_VERSION")))
        )
        .as_bytes(),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tile(caption: &str) -> FilmTile {
        let (w, h) = (16, 12);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                rgb.push((x * 15) as u8);
                rgb.push((y * 20) as u8);
                rgb.push(128);
            }
        }
        FilmTile {
            width: w,
            height: h,
            rgb,
            caption: caption.to_string(),
        }
    }

    #[test]
    fn film_composer_renders_valid_multipage_dark_and_light_pdfs() {
        let (face, _) = crate::report::pdf::report_faces();
        let tiles: Vec<FilmTile> = (1..=5)
            .map(|i| sample_tile(&format!("AXIAL CT · Img {i}")))
            .collect();
        let opts = FilmSheetOptions {
            title: "Test Film".into(),
            header_line: Some("DOE JANE · CT CHEST · 2026-12-23".into()),
            layout: FilmLayout::Grid2x2,
            page_size: FilmPageSize::Film14x17,
            landscape: true,
            dark_background: true,
            show_captions: true,
        };
        let bytes = render_film_pdf(&tiles, &opts, &face).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.7\n"));
        assert!(bytes.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Count 2"));
        assert!(text.contains("/Subtype /Image"));
        assert!(text.contains("/MediaBox [0 0 1224.00 1008.00]"));

        // White paper single-page A4 sheet.
        let light_opts = FilmSheetOptions {
            layout: FilmLayout::Grid3x3,
            page_size: FilmPageSize::A4,
            landscape: false,
            dark_background: false,
            ..Default::default()
        };
        let light_bytes = render_film_pdf(&tiles[..2], &light_opts, &face).unwrap();
        let light_text = String::from_utf8_lossy(&light_bytes);
        assert!(light_text.contains("/Count 1"));
    }

    #[test]
    fn film_composer_rejects_empty_tile_list() {
        let (face, _) = crate::report::pdf::report_faces();
        assert!(render_film_pdf(&[], &FilmSheetOptions::default(), &face).is_err());
    }
}

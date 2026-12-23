//! Interactive Film Sheet Composer modal (`0.9.50`).
//!
//! Lets the radiologist assemble viewport snapshots and marked Key Images into a
//! multi-page grid (`1×1`–`3×4`), reorder or label tiles, pick A4 / US Letter /
//! 14×17" film size and dark-film or white-paper background, and export a
//! print-ready PDF via `crate::report::film_composer`.

use eframe::egui::{self, Color32, ColorImage, RichText, TextureHandle, TextureOptions, Vec2};

use crate::report::film_composer::{
    render_film_pdf, FilmLayout, FilmPageSize, FilmSheetOptions, FilmTile,
};
use crate::ui::theme;

use super::{key_image_dir, key_image_stem, series_label, ViewerApp};

const FILM_TILE_MAX_PX: u32 = 1024;

pub(crate) struct FilmTileEntry {
    pub(crate) id: u64,
    pub(crate) tile: FilmTile,
    pub(crate) tex: Option<TextureHandle>,
}

pub(crate) struct FilmComposerState {
    pub(crate) open: bool,
    pub(crate) tiles: Vec<FilmTileEntry>,
    pub(crate) next_id: u64,
    pub(crate) layout: FilmLayout,
    pub(crate) page_size: FilmPageSize,
    pub(crate) landscape: bool,
    pub(crate) dark_background: bool,
    pub(crate) include_header: bool,
    pub(crate) show_captions: bool,
    pub(crate) header_text: String,
    pub(crate) status: Option<String>,
}

impl Default for FilmComposerState {
    fn default() -> Self {
        Self {
            open: false,
            tiles: Vec::new(),
            next_id: 1,
            layout: FilmLayout::Grid2x2,
            page_size: FilmPageSize::A4,
            landscape: false,
            dark_background: true,
            include_header: true,
            show_captions: true,
            header_text: String::new(),
            status: None,
        }
    }
}

fn rgba_to_film_tile(mut img: image::RgbaImage, caption: String) -> FilmTile {
    if img.width().max(img.height()) > FILM_TILE_MAX_PX {
        let scale = FILM_TILE_MAX_PX as f32 / img.width().max(img.height()) as f32;
        img = image::imageops::resize(
            &img,
            ((img.width() as f32 * scale).round() as u32).max(1),
            ((img.height() as f32 * scale).round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        );
    }
    let (width, height) = img.dimensions();
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8().into_raw();
    FilmTile {
        width,
        height,
        rgb,
        caption,
    }
}

impl ViewerApp {
    /// Opens the Film Sheet Composer and seeds its header from the active study.
    /// If the sheet is empty, automatically adds the active viewport so the sheet is ready immediately.
    pub(crate) fn open_film_composer(&mut self) {
        if let Some((si, _)) = self.viewports[self.active_viewport].selected
            && let Some(st) = self.study_at(si)
        {
            let name = st.patient_name.replace('^', " ");
            let mut parts = Vec::new();
            if !name.trim().is_empty() {
                parts.push(name.trim().to_string());
            }
            if !st.patient_id.trim().is_empty() {
                parts.push(format!("ID {}", st.patient_id.trim()));
            }
            if !st.description.trim().is_empty() {
                parts.push(st.description.trim().to_string());
            }
            if !st.date.trim().is_empty() {
                parts.push(st.date.trim().to_string());
            }
            self.film_composer.header_text = parts.join("  ·  ");
        }
        self.film_composer.open = true;
        self.film_composer.status = None;
        if self.film_composer.tiles.is_empty() {
            self.film_add_viewport(self.active_viewport);
        }
    }

    /// Captures the currently displayed slice of `vp_idx` (with its active window/level, invert,
    /// colour table, and sharpen filter) and appends it to the Film Sheet Composer.
    pub(crate) fn film_add_viewport(&mut self, vp_idx: usize) -> bool {
        let Some(frame) = self.viewport_frame(vp_idx).cloned() else {
            return false;
        };
        let vp = &self.viewports[vp_idx];
        let win = self.effective_window(vp_idx, &frame);
        let (w, h, px) = crate::export::render_frame_rgba(
            &frame,
            win,
            vp.effective_invert(),
            &vp.clut_name,
            vp.convolution_idx,
        );
        let Some(img) = image::RgbaImage::from_raw(w, h, px) else {
            return false;
        };
        let caption = match self.viewport_series(vp_idx) {
            Some(se) => format!(
                "{} · {}/{} · WL {:.0}/{:.0}",
                series_label(se),
                vp.slice + 1,
                se.slices.len(),
                win.level,
                win.width
            ),
            None => format!("Viewport {}", vp_idx + 1),
        };
        let tile = rgba_to_film_tile(img, caption);
        let id = self.film_composer.next_id;
        self.film_composer.next_id += 1;
        self.film_composer.tiles.push(FilmTileEntry {
            id,
            tile,
            tex: None,
        });
        true
    }

    fn film_add_all_visible_viewports(&mut self) -> usize {
        let cell_count = self.tiling.cell_count();
        let mut added = 0usize;
        for vp_idx in 0..cell_count {
            if self.film_add_viewport(vp_idx) {
                added += 1;
            }
        }
        added
    }

    fn film_add_study_key_images(&mut self) -> usize {
        let Some((si, _)) = self.viewports[self.active_viewport].selected else {
            return 0;
        };
        let Some(study) = self.study_at(si).cloned() else {
            return 0;
        };
        let vp = &self.viewports[self.active_viewport];
        let invert = vp.effective_invert();
        let clut = vp.clut_name.clone();
        let conv = vp.convolution_idx;
        let vp_win = vp.window;
        let snap_dir = key_image_dir();
        let mut added = 0usize;

        for se in &study.series {
            for (idx, sl) in se.slices.iter().enumerate() {
                if !self.key_images.contains(&(sl.path.clone(), sl.frame)) {
                    continue;
                }
                let snap = snap_dir.join(format!("{}.png", key_image_stem(&sl.path, sl.frame)));
                let rgba = image::open(&snap)
                    .ok()
                    .map(|im| im.to_rgba8())
                    .or_else(|| {
                        let f = crate::frame::load_frame(&sl.path, sl.frame).ok()?;
                        let w = match vp_win {
                            Some(req) => f.requested(req).unwrap_or(f.full_window),
                            None => f.default_window(),
                        };
                        let (fw, fh, px) =
                            crate::export::render_frame_rgba(&f, w, invert, &clut, conv);
                        image::RgbaImage::from_raw(fw, fh, px)
                    });
                let Some(img) = rgba else {
                    continue;
                };
                let caption = format!(
                    "★ {} · {} {}",
                    series_label(se),
                    crate::i18n::l("Image", "Imagen"),
                    idx + 1
                );
                let tile = rgba_to_film_tile(img, caption);
                let id = self.film_composer.next_id;
                self.film_composer.next_id += 1;
                self.film_composer.tiles.push(FilmTileEntry {
                    id,
                    tile,
                    tex: None,
                });
                added += 1;
            }
        }
        added
    }

    fn export_film_sheet_pdf(&mut self) {
        if self.film_composer.tiles.is_empty() {
            self.film_composer.status = Some(
                crate::i18n::l(
                    "Add at least one image before exporting.",
                    "Añada al menos una imagen antes de exportar.",
                )
                .to_string(),
            );
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name("film_sheet.pdf")
            .save_file()
        else {
            return;
        };
        let tiles: Vec<FilmTile> = self
            .film_composer
            .tiles
            .iter()
            .map(|e| e.tile.clone())
            .collect();
        let header_line = if self.film_composer.include_header
            && !self.film_composer.header_text.trim().is_empty()
        {
            Some(self.film_composer.header_text.trim().to_string())
        } else {
            None
        };
        let opts = FilmSheetOptions {
            title: if let Some(ref h) = header_line {
                format!("Film Sheet — {h}")
            } else {
                "SekhmetX Film Sheet".into()
            },
            header_line,
            layout: self.film_composer.layout,
            page_size: self.film_composer.page_size,
            landscape: self.film_composer.landscape,
            dark_background: self.film_composer.dark_background,
            show_captions: self.film_composer.show_captions,
        };
        let (face, _) = crate::report::pdf::report_faces();
        let result = render_film_pdf(&tiles, &opts, &face)
            .and_then(|bytes| std::fs::write(&path, bytes).map_err(Into::into));
        match result {
            Ok(()) => {
                let pages = tiles.len().div_ceil(opts.layout.per_page());
                let msg = crate::i18n::lf(
                    "Saved film sheet PDF ({n} images, {p} page(s)): {path}",
                    "Hoja de película PDF guardada ({n} imágenes, {p} página(s)): {path}",
                    &[
                        ("n", &tiles.len()),
                        ("p", &pages),
                        ("path", &path.display()),
                    ],
                );
                self.film_composer.status = Some(msg.clone());
                self.message = Some(msg);
            }
            Err(e) => {
                self.film_composer.status = Some(crate::i18n::lf(
                    "Film PDF export failed: {e}",
                    "Error al exportar PDF de película: {e}",
                    &[("e", &e)],
                ));
            }
        }
    }

    pub(super) fn draw_film_composer(&mut self, ctx: &egui::Context) {
        if !self.film_composer.open {
            return;
        }
        let mut open = self.film_composer.open;
        let mut add_active = false;
        let mut add_visible = false;
        let mut add_keys = false;
        let mut clear_all = false;
        let mut do_export = false;
        let mut swap_pair: Option<(usize, usize)> = None;
        let mut remove_idx: Option<usize> = None;

        egui::Window::new(crate::i18n::l(
            "Film Sheet Composer (PDF)",
            "Compositor de Placas / Película (PDF)",
        ))
        .open(&mut open)
        .default_size([760.0, 560.0])
        .min_size([560.0, 420.0])
        .resizable(true)
        .show(ctx, |ui| {
            // Capture toolbar.
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(crate::i18n::l("+ Active Viewport", "+ Visor activo"))
                    .clicked()
                {
                    add_active = true;
                }
                if ui
                    .button(crate::i18n::l("+ All Visible Viewports", "+ Todos los visores"))
                    .clicked()
                {
                    add_visible = true;
                }
                if ui
                    .button(crate::i18n::l("+ Key Images", "+ Imágenes clave"))
                    .clicked()
                {
                    add_keys = true;
                }
                if !self.film_composer.tiles.is_empty()
                    && ui.button(crate::i18n::l("Clear", "Limpiar")).clicked()
                {
                    clear_all = true;
                }
            });
            ui.separator();

            // Sheet layout & page controls.
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(crate::i18n::l("Grid:", "Cuadrícula:"))
                        .size(12.0)
                        .color(theme::dim_text(ui)),
                );
                for layout in FilmLayout::ALL {
                    if ui
                        .selectable_label(self.film_composer.layout == layout, layout.label())
                        .clicked()
                    {
                        self.film_composer.layout = layout;
                    }
                }
                ui.separator();
                ui.label(
                    RichText::new(crate::i18n::l("Page:", "Página:"))
                        .size(12.0)
                        .color(theme::dim_text(ui)),
                );
                for ps in FilmPageSize::ALL {
                    if ui
                        .selectable_label(self.film_composer.page_size == ps, ps.label())
                        .clicked()
                    {
                        self.film_composer.page_size = ps;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.film_composer.landscape,
                    crate::i18n::l("Landscape", "Horizontal"),
                );
                ui.checkbox(
                    &mut self.film_composer.dark_background,
                    crate::i18n::l("Dark film background", "Fondo oscuro tipo placa"),
                );
                ui.checkbox(
                    &mut self.film_composer.show_captions,
                    crate::i18n::l("Tile captions", "Leyendas por imagen"),
                );
                ui.checkbox(
                    &mut self.film_composer.include_header,
                    crate::i18n::l("Header banner", "Encabezado"),
                );
            });
            if self.film_composer.include_header {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::l("Header:", "Encabezado:"))
                            .size(11.5)
                            .color(theme::dim_text(ui)),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.film_composer.header_text)
                            .desired_width(ui.available_width() - 8.0),
                    );
                });
            }
            ui.separator();

            let count = self.film_composer.tiles.len();
            let per_page = self.film_composer.layout.per_page();
            let pages = if count == 0 { 0 } else { count.div_ceil(per_page) };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(crate::i18n::lf(
                        "{n} image(s) · {p} page(s) at {grid}",
                        "{n} imagen(es) · {p} página(s) en {grid}",
                        &[
                            ("n", &count),
                            ("p", &pages),
                            ("grid", &self.film_composer.layout.label()),
                        ],
                    ))
                    .size(11.5)
                    .color(theme::dim_text(ui)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn = egui::Button::new(
                        RichText::new(crate::i18n::l("Export Film PDF…", "Exportar PDF de Placa…"))
                            .color(Color32::WHITE),
                    )
                    .fill(theme::accent());
                    if ui.add_enabled(count > 0, btn).clicked() {
                        do_export = true;
                    }
                });
            });
            if let Some(ref st) = self.film_composer.status {
                ui.label(RichText::new(st).size(11.5).color(theme::accent_bright()));
            }
            ui.add_space(4.0);

            // Interactive tile preview grid.
            if self.film_composer.tiles.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::l(
                            "Click \"+ Active Viewport\" or \"+ Key Images\" to populate this film sheet.",
                            "Haz clic en \"+ Visor activo\" o \"+ Imágenes clave\" para llenar la placa.",
                        ))
                        .color(theme::dim_text(ui)),
                    );
                });
            } else {
                let cols = self.film_composer.layout.cols();
                let total_tiles = self.film_composer.tiles.len();
                let dark_bg = self.film_composer.dark_background;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail_w = ui.available_width().max(260.0);
                        let card_w = ((avail_w - (cols as f32 - 1.0) * 8.0) / cols as f32).max(110.0);
                        let img_h = (card_w * 0.72).clamp(80.0, 210.0);
                        for row_start in (0..total_tiles).step_by(cols) {
                            let row_end = (row_start + cols).min(total_tiles);
                            ui.horizontal(|ui| {
                                for (offset, entry) in self.film_composer.tiles[row_start..row_end]
                                    .iter_mut()
                                    .enumerate()
                                {
                                    let idx = row_start + offset;
                                    if entry.tex.is_none() {
                                        let ci = ColorImage::from_rgb(
                                            [entry.tile.width as usize, entry.tile.height as usize],
                                            &entry.tile.rgb,
                                        );
                                        entry.tex = Some(ctx.load_texture(
                                            format!("film_tile_{}", entry.id),
                                            ci,
                                            TextureOptions::LINEAR,
                                        ));
                                    }
                                    let bg = if dark_bg {
                                        Color32::from_rgb(12, 13, 16)
                                    } else {
                                        Color32::from_rgb(245, 246, 248)
                                    };
                                    egui::Frame::new()
                                        .fill(bg)
                                        .stroke(egui::Stroke::new(
                                            1.0,
                                            ui.visuals().widgets.noninteractive.bg_stroke.color,
                                        ))
                                        .corner_radius(4)
                                        .inner_margin(egui::Margin::same(4))
                                        .show(ui, |ui| {
                                            ui.set_width(card_w - 10.0);
                                            ui.vertical(|ui| {
                                                let inner_w = card_w - 12.0;
                                                if let Some(ref tex) = entry.tex {
                                                    let aspect = entry.tile.width as f32
                                                        / entry.tile.height.max(1) as f32;
                                                    let (dw, dh) = if aspect > inner_w / img_h {
                                                        (inner_w, inner_w / aspect)
                                                    } else {
                                                        (img_h * aspect, img_h)
                                                    };
                                                    let (rect, _) = ui.allocate_exact_size(
                                                        Vec2::new(inner_w, img_h),
                                                        egui::Sense::hover(),
                                                    );
                                                    let img_rect = egui::Rect::from_center_size(
                                                        rect.center(),
                                                        Vec2::new(dw, dh),
                                                    );
                                                    ui.painter().image(
                                                        tex.id(),
                                                        img_rect,
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(0.0, 0.0),
                                                            egui::pos2(1.0, 1.0),
                                                        ),
                                                        Color32::WHITE,
                                                    );
                                                }
                                                ui.add_space(2.0);
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut entry.tile.caption,
                                                    )
                                                    .desired_width(inner_w)
                                                    .font(egui::FontId::proportional(10.5)),
                                                );
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(format!("#{}", idx + 1))
                                                            .size(10.5)
                                                            .color(theme::dim_text(ui)),
                                                    );
                                                    if idx > 0 && ui.small_button("◀").clicked() {
                                                        swap_pair = Some((idx - 1, idx));
                                                    }
                                                    if idx + 1 < total_tiles
                                                        && ui.small_button("▶").clicked()
                                                    {
                                                        swap_pair = Some((idx, idx + 1));
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if ui.small_button("✕").clicked() {
                                                                remove_idx = Some(idx);
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                        });
                                }
                            });
                            ui.add_space(6.0);
                        }
                    });
            }
        });

        self.film_composer.open = open;
        if add_active {
            if self.film_add_viewport(self.active_viewport) {
                self.film_composer.status = None;
            } else {
                self.film_composer.status = Some(
                    crate::i18n::l(
                        "No image loaded in the active viewport.",
                        "No hay imagen cargada en el visor activo.",
                    )
                    .to_string(),
                );
            }
        }
        if add_visible {
            let n = self.film_add_all_visible_viewports();
            self.film_composer.status = Some(crate::i18n::lf(
                "Added {n} viewport image(s) to film sheet.",
                "Se añadieron {n} imagen(es) de visores a la placa.",
                &[("n", &n)],
            ));
        }
        if add_keys {
            let n = self.film_add_study_key_images();
            self.film_composer.status = Some(if n == 0 {
                crate::i18n::l(
                    "No Key Images marked in the active study.",
                    "No hay imágenes clave marcadas en el estudio activo.",
                )
                .to_string()
            } else {
                crate::i18n::lf(
                    "Added {n} Key Image(s) to film sheet.",
                    "Se añadieron {n} imagen(es) clave a la placa.",
                    &[("n", &n)],
                )
            });
        }
        if clear_all {
            self.film_composer.tiles.clear();
            self.film_composer.status = None;
        }
        if let Some((a, b)) = swap_pair
            && a < self.film_composer.tiles.len()
            && b < self.film_composer.tiles.len()
        {
            self.film_composer.tiles.swap(a, b);
        }
        if let Some(idx) = remove_idx
            && idx < self.film_composer.tiles.len()
        {
            self.film_composer.tiles.remove(idx);
        }
        if do_export {
            self.export_film_sheet_pdf();
        }
    }
}

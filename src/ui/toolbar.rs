use eframe::egui::{self, pos2, vec2, Color32, Rect, Sense, Stroke};

use super::icons::{self, Icon};
use super::theme;
use crate::app::{Tool, ViewerApp};
use crate::imaging::clut::ColourTableBook;
use crate::imaging::convolution::FACTORY_CONVOLUTIONS;
use crate::imaging::Window;
use crate::navigation::{SliceSynchronization, ViewportTiling};
use crate::volume::{MprPlane3D, SlabMode};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolbarGroup {
    DatabaseOpen,
    Tiling,
    MouseTools,
    RoiTools,
    Presentation,
    ThreeDAndView,
    Cine,
}

const TOOLBAR_GROUPS: [ToolbarGroup; 7] = [
    ToolbarGroup::DatabaseOpen,
    ToolbarGroup::Tiling,
    ToolbarGroup::MouseTools,
    ToolbarGroup::RoiTools,
    ToolbarGroup::Presentation,
    ToolbarGroup::ThreeDAndView,
    ToolbarGroup::Cine,
];

/// Slab mode name in the interface language (MIP and MinIP are the same in both).
pub(crate) fn slab_label(mode: SlabMode, lang: crate::i18n::Lang) -> &'static str {
    match (mode, lang) {
        (SlabMode::Thin, crate::i18n::Lang::Es) => "Fino",
        (SlabMode::Mean, crate::i18n::Lang::Es) => "Media",
        _ => mode.label(),
    }
}

impl ToolbarGroup {
    fn index(self) -> usize {
        match self {
            Self::DatabaseOpen => 0,
            Self::Tiling => 1,
            Self::MouseTools => 2,
            Self::RoiTools => 3,
            Self::Presentation => 4,
            Self::ThreeDAndView => 5,
            Self::Cine => 6,
        }
    }

    fn default_width(self) -> f32 {
        match self {
            Self::DatabaseOpen => 196.0,
            Self::Tiling => 64.0,
            Self::MouseTools => 228.0,
            Self::RoiTools => 148.0,
            Self::Presentation => 286.0,
            Self::ThreeDAndView => 488.0,
            Self::Cine => 88.0,
        }
    }

    /// Groups whose buttons each carry their own caption (no shared caption underneath).
    fn self_captioned(self) -> bool {
        matches!(
            self,
            Self::DatabaseOpen
                | Self::Tiling
                | Self::Presentation
                | Self::ThreeDAndView
                | Self::Cine
        )
    }

    fn caption(self, tr: &crate::i18n::Strings) -> &'static str {
        match self {
            Self::DatabaseOpen => tr.grp_database,
            Self::Tiling => tr.grp_windows,
            Self::MouseTools => tr.grp_mouse,
            Self::RoiTools => tr.grp_roi,
            Self::Presentation => tr.grp_wl_clut,
            Self::ThreeDAndView => tr.grp_view_3d,
            Self::Cine => tr.grp_cine,
        }
    }
}

impl ViewerApp {
    fn is_group_visible(&self, group: ToolbarGroup) -> bool {
        if self.show_database_view {
            return matches!(group, ToolbarGroup::DatabaseOpen);
        }
        let vr_active = self.active_cell().vr_enabled;
        match group {
            ToolbarGroup::MouseTools | ToolbarGroup::RoiTools => !vr_active,
            ToolbarGroup::Cine => !vr_active && self.viewport_slice_count(self.active_viewport) > 1,
            ToolbarGroup::DatabaseOpen
            | ToolbarGroup::Tiling
            | ToolbarGroup::Presentation
            | ToolbarGroup::ThreeDAndView => true,
        }
    }

    pub(crate) fn toolbar(&mut self, ui: &mut egui::Ui) {
        let widths_id = ui.make_persistent_id("sekhmetx_toolbar_group_widths");
        let mut widths: [f32; 7] = ui
            .ctx()
            .data(|d| d.get_temp(widths_id))
            .unwrap_or_else(|| TOOLBAR_GROUPS.map(|g| g.default_width()));

        let avail_w = ui.available_width().max(120.0);
        let sep_w = 10.0;

        let visible_groups: Vec<ToolbarGroup> = TOOLBAR_GROUPS
            .iter()
            .copied()
            .filter(|&g| self.is_group_visible(g))
            .collect();

        // Partition visible toolbar groups into dynamic rows so nothing is hidden in an overflow menu.
        let mut rows: Vec<Vec<ToolbarGroup>> = Vec::new();
        let mut cur_row: Vec<ToolbarGroup> = Vec::new();
        let mut cur_w = 0.0f32;
        for group in visible_groups {
            let gw = widths[group.index()];
            let need_sep = if cur_row.is_empty() { 0.0 } else { sep_w };
            if !cur_row.is_empty() && cur_w + need_sep + gw > avail_w {
                rows.push(cur_row);
                cur_row = vec![group];
                cur_w = gw;
            } else {
                cur_w += need_sep + gw;
                cur_row.push(group);
            }
        }
        if !cur_row.is_empty() {
            rows.push(cur_row);
        }

        // Grouped toolbar rows with category captions.
        // If groups wrap onto >1 row, inline the scrubber/MPR strip onto the last row when there is room
        // so we don't waste a mostly-empty third row.
        let tr = crate::i18n::tr(self.lang);
        let mut scrubber_inlined = false;
        for (row_idx, row_groups) in rows.iter().enumerate() {
            if row_idx > 0 {
                ui.add_space(2.0);
            }
            let is_last_row = row_idx + 1 == rows.len();
            let row_est_w: f32 = row_groups
                .iter()
                .enumerate()
                .map(|(i, g)| widths[g.index()] + if i > 0 { sep_w } else { 0.0 })
                .sum();
            let inline_scrubber_here =
                !self.show_database_view && rows.len() > 1 && is_last_row && (avail_w - row_est_w) >= 260.0;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (i, &group) in row_groups.iter().enumerate() {
                    if i > 0 {
                        let (sep_rect, _) = ui.allocate_exact_size(vec2(6.0, 40.0), Sense::hover());
                        ui.painter().vline(
                            sep_rect.center().x,
                            sep_rect.y_range().shrink(5.0),
                            Stroke::new(1.0, theme::hairline(ui)),
                        );
                    }
                    let caption = group.caption(tr);
                    let resp = ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if group.self_captioned() {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                self.render_toolbar_group(ui, group);
                            });
                        } else {
                            let row_resp = ui.horizontal(|ui| {
                                ui.set_min_height(30.0);
                                ui.spacing_mut().item_spacing.x = 4.0;
                                self.render_toolbar_group(ui, group);
                            });
                            let group_w = row_resp.response.rect.width().max(48.0);
                            let (cap_rect, _) =
                                ui.allocate_exact_size(vec2(group_w, 12.0), Sense::hover());
                            ui.painter().text(
                                pos2(cap_rect.center().x, cap_rect.max.y - 1.0),
                                egui::Align2::CENTER_BOTTOM,
                                caption,
                                egui::FontId::proportional(10.5),
                                theme::caption_text(ui),
                            );
                        }
                    });
                    widths[group.index()] = resp.response.rect.width().clamp(24.0, 480.0);
                }

                if inline_scrubber_here {
                    let (sep_rect, _) = ui.allocate_exact_size(vec2(8.0, 48.0), Sense::hover());
                    ui.painter().vline(
                        sep_rect.center().x,
                        sep_rect.y_range().shrink(4.0),
                        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
                    );
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        self.render_scrubber_and_mpr_strip(ui);
                    });
                    scrubber_inlined = true;
                }
            });
        }

        ui.ctx().data_mut(|d| d.insert_temp(widths_id, widths));

        // Slim Slice Scrubber & Contextual MPR/VR Strip (hidden in Library view)
        if !self.show_database_view && !scrubber_inlined {
            self.render_scrubber_and_mpr_strip(ui);
        }
    }

    fn render_toolbar_group(&mut self, ui: &mut egui::Ui, group: ToolbarGroup) {
        let tr = crate::i18n::tr(self.lang);
        match group {
            ToolbarGroup::DatabaseOpen => {
                if !self.show_database_view {
                    let (back_lbl, back_hover) = (crate::i18n::l("Library", "Biblioteca"), crate::i18n::l("Return to Library and unload current study", "Volver a la Biblioteca y descargar el estudio actual"));
                    // A plain button: it is an action, not a toggle like the Sidebar beside it.
                    if icons::captioned_button(ui, Icon::Library, back_lbl, false, None, false)
                    .on_hover_text(back_hover)
                    .clicked()
                    {
                        self.return_to_library();
                    }
                    let side_lbl = crate::i18n::l("Sidebar", "Panel");
                    if icons::captioned_button(
                        ui,
                        Icon::Sidebar,
                        side_lbl,
                        self.show_browser,
                        None,
                        false,
                    )
                    .on_hover_text(tr.browser_hover)
                    .clicked()
                    {
                        self.show_browser = !self.show_browser;
                    }
                }
                let open_resp =
                    icons::captioned_button(ui, Icon::Folder, tr.open, false, None, true)
                        .on_hover_text(tr.open_hover);
                egui::Popup::menu(&open_resp).show(|ui| {
                    let (lbl_folder, lbl_files) = (crate::i18n::l("Open Folder…", "Abrir Carpeta…"), crate::i18n::l("Open Files / ZIP…", "Abrir Archivos / ZIP…"));
                    if ui.button(lbl_folder).clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.start_scan(vec![dir]);
                        }
                        ui.close();
                    }
                    if ui.button(lbl_files).clicked() {
                        if let Some(files) = rfd::FileDialog::new().pick_files() {
                            self.start_scan(files);
                        }
                        ui.close();
                    }
                    if ui
                        .button(crate::i18n::l(
                            "Open Study from URL (Ctrl+Shift+U)…",
                            "Abrir estudio desde URL (Ctrl+Mayús+U)…",
                        ))
                        .on_hover_text(crate::i18n::l(
                            "Download and open a DICOM .zip or .dcm directly from a web link, Google Drive, or Dropbox",
                            "Descargar y abrir un .zip o .dcm DICOM directamente desde un enlace web, Google Drive o Dropbox",
                        ))
                        .clicked()
                    {
                        self.show_open_url_modal = true;
                        ui.close();
                    }
                    if ui
                        .button(crate::i18n::l("Import Photos as DICOM…", "Importar fotos como DICOM…"))
                        .on_hover_text(crate::i18n::l(
                            "JPEG or PNG pictures (clinical photos, scanned films) become a DICOM series of a patient",
                            "Imágenes JPEG o PNG (fotos clínicas, películas escaneadas) se convierten en una serie DICOM de un paciente",
                        ))
                        .clicked()
                    {
                        self.open_photo_import();
                        ui.close();
                    }
                    ui.separator();
                    let lbl_horos = crate::i18n::l("Import Horos / OsiriX Library…", "Importar biblioteca de Horos / OsiriX…");
                    if ui
                        .button(lbl_horos)
                        .on_hover_text(crate::i18n::l(
                            "Choose the \"Horos Data\" folder: its images are opened where they are and its key images marked",
                            "Elija la carpeta \"Horos Data\": sus imágenes se abren donde están y se marcan sus imágenes clave",
                        ))
                        .clicked()
                    {
                        self.import_horos_library();
                        ui.close();
                    }
                });
            }
            ToolbarGroup::Tiling => {
                self.render_tiling_menu(ui);
            }
            ToolbarGroup::MouseTools => {
                let prev_tool = self.tool;
                icons::segmented(ui, |ui| {
                    for (tool, icon, hover) in [
                        (Tool::WindowLevel, Icon::WindowLevel, tr.wl_hover),
                        (Tool::Scroll, Icon::Scroll, tr.scroll_hover),
                        (Tool::Pan, Icon::Pan, tr.pan_hover),
                        (Tool::Zoom, Icon::Zoom, tr.zoom_hover),
                        (Tool::Rotate, Icon::Rotate, tr.rot_hover),
                        (Tool::Orbit3D, Icon::Orbit, tr.orbit_3d_hover),
                    ] {
                        if icons::tool_button(ui, icon, self.tool == tool)
                            .on_hover_text(hover)
                            .clicked()
                        {
                            self.tool = tool;
                        }
                    }
                });
                if self.tool != prev_tool {
                    self.drawing.clear();
                    self.angle_pending = None;
                    self.cobb_pending = None;
                }
            }
            ToolbarGroup::RoiTools => {
                let prev_tool = self.tool;
                let menu_icon = match self.tool {
                    Tool::Angle | Tool::CobbAngle => Icon::Angle,
                    Tool::Arrow => Icon::Length,
                    Tool::Polygon => Icon::Polygon,
                    Tool::OpenPolygon => Icon::OpenPolygon,
                    Tool::Pencil | Tool::Brush | Tool::Repulsor => Icon::Pencil,
                    Tool::BoneRemoval => Icon::Anatomy,
                    Tool::Point => Icon::Point,
                    Tool::CurvedPath => Icon::Curve,
                    _ => Icon::ChevronDown,
                };
                let menu_active = menu_icon != Icon::ChevronDown;
                let roi_resp = icons::segmented(ui, |ui| {
                    for (tool, icon, hover) in [
                        (Tool::Length, Icon::Length, tr.length_hover),
                        (Tool::Oval, Icon::Oval, tr.oval_hover),
                        (Tool::Rect, Icon::Rectangle, tr.rect_hover),
                    ] {
                        if icons::tool_button(ui, icon, self.tool == tool)
                            .on_hover_text(hover)
                            .clicked()
                        {
                            self.tool = tool;
                        }
                    }
                    icons::tool_button(ui, menu_icon, menu_active).on_hover_text(tr.roi_menu_hover)
                });
                egui::Popup::menu(&roi_resp).show(|ui| {
                    let items: [(Tool, &str, &str); 14] = [
                        (Tool::Length, tr.roi_length, "L"),
                        (Tool::Angle, tr.roi_angle, "—"),
                        (Tool::CobbAngle, tr.roi_cobb, "—"),
                        (Tool::Arrow, tr.roi_arrow, "Y"),
                        (Tool::Oval, tr.roi_oval, "E"),
                        (Tool::Rect, tr.roi_rect, "B"),
                        (Tool::Polygon, tr.roi_polygon, "G"),
                        (Tool::OpenPolygon, crate::i18n::l("Open polygon (length along a path)", "Polígono abierto (longitud de un trazado)"), "—"),
                        (Tool::Pencil, tr.roi_pencil, "F"),
                        (Tool::Brush, crate::i18n::l("Brush (painted mask)", "Pincel (máscara pintada)"), "[ / ]"),
                        (Tool::Repulsor, crate::i18n::l("Repulsor (push ROI contour)", "Repulsor (empujar contorno ROI)"), "[ / ]"),
                        (Tool::BoneRemoval, crate::i18n::l("Bone Removal (CT click)", "Eliminar hueso (clic en TC)"), "—"),
                        (Tool::Point, tr.roi_point, "T"),
                        (Tool::CurvedPath, tr.roi_curve, "U"),
                    ];
                    let font_id = egui::TextStyle::Button.resolve(ui.style());
                    let max_label_w = items
                        .iter()
                        .map(|(_, raw_label, _)| {
                            let clean = raw_label
                                .rfind(" (")
                                .map(|idx| &raw_label[..idx])
                                .unwrap_or(raw_label);
                            ui.painter()
                                .layout_no_wrap(
                                    format!("✓ {clean}"),
                                    font_id.clone(),
                                    Color32::WHITE,
                                )
                                .size()
                                .x
                        })
                        .fold(0.0f32, f32::max);
                    let menu_w = (max_label_w + 54.0).ceil();
                    ui.set_min_width(menu_w);
                    ui.set_max_width(menu_w);
                    for (target, raw_label, shortcut) in items {
                        // Strip trailing " (X)" from legacy label so shortcut sits cleanly right-aligned
                        let clean_label = raw_label
                            .rfind(" (")
                            .map(|idx| &raw_label[..idx])
                            .unwrap_or(raw_label);
                        let selected = self.tool == target;
                        let clicked = ui
                            .allocate_ui_with_layout(
                                vec2(menu_w, 20.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let prefix = if selected { "✓ " } else { "   " };
                                    let btn = ui.selectable_label(
                                        selected,
                                        format!("{prefix}{clean_label}"),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(shortcut)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme::dim_text(ui)),
                                            );
                                        },
                                    );
                                    btn.clicked()
                                },
                            )
                            .inner;
                        if clicked {
                            self.tool = target;
                            ui.close();
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::l("Brush px:", "Pincel px:"));
                        ui.add(
                            egui::DragValue::new(&mut self.brush_radius)
                                .range(1.0..=64.0)
                                .speed(0.5)
                                .fixed_decimals(0),
                        );
                        ui.checkbox(
                            &mut self.brush_erase,
                            crate::i18n::l("Erase", "Borrar"),
                        )
                        .on_hover_text(crate::i18n::l(
                            "Or hold Alt while dragging with the Brush tool",
                            "O mantén Alt mientras arrastras con el Pincel",
                        ));
                    });
                    ui.menu_button(
                        crate::i18n::l("Brush Operations", "Operaciones de pincel"),
                        |ui| {
                            if ui
                                .button(crate::i18n::l("Dilate mask (+2 px)", "Dilatar máscara (+2 px)"))
                                .clicked()
                            {
                                self.apply_brush_morphology(
                                    self.active_viewport,
                                    crate::roi::brush::BrushMorphology::Dilate,
                                    2,
                                );
                                ui.close();
                            }
                            if ui
                                .button(crate::i18n::l("Erode mask (-2 px)", "Erosionar máscara (-2 px)"))
                                .clicked()
                            {
                                self.apply_brush_morphology(
                                    self.active_viewport,
                                    crate::roi::brush::BrushMorphology::Erode,
                                    2,
                                );
                                ui.close();
                            }
                            if ui
                                .button(crate::i18n::l("Close holes (2 px)", "Cerrar huecos (2 px)"))
                                .clicked()
                            {
                                self.apply_brush_morphology(
                                    self.active_viewport,
                                    crate::roi::brush::BrushMorphology::Close,
                                    2,
                                );
                                ui.close();
                            }
                            if ui
                                .button(crate::i18n::l("Open / smooth (2 px)", "Abrir / suavizar (2 px)"))
                                .clicked()
                            {
                                self.apply_brush_morphology(
                                    self.active_viewport,
                                    crate::roi::brush::BrushMorphology::Open,
                                    2,
                                );
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .button(crate::i18n::l("Merge Brush ROIs", "Combinar ROI de pincel"))
                                .clicked()
                            {
                                self.merge_brushes_in_viewport(self.active_viewport);
                                ui.close();
                            }
                            if ui
                                .button(crate::i18n::l("Convert Brush to Polygon", "Convertir pincel a polígono"))
                                .clicked()
                            {
                                self.convert_brush_to_polygon(self.active_viewport);
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .button(crate::i18n::l("Export Brush ROIs as DICOM SEG…", "Exportar ROI de pincel como DICOM SEG…"))
                                .clicked()
                            {
                                self.export_brush_rois_as_dicom_seg(self.active_viewport);
                                ui.close();
                            }
                        },
                    );
                    if !self.bone_undo.is_empty() || !self.bone_redo.is_empty() {
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    !self.bone_undo.is_empty(),
                                    egui::Button::new(crate::i18n::l(
                                        "Undo Bone Removal",
                                        "Deshacer elim. ósea",
                                    )),
                                )
                                .clicked()
                            {
                                self.undo_bone_removal();
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    !self.bone_redo.is_empty(),
                                    egui::Button::new(crate::i18n::l(
                                        "Redo Bone Removal",
                                        "Rehacer elim. ósea",
                                    )),
                                )
                                .clicked()
                            {
                                self.redo_bone_removal();
                                ui.close();
                            }
                        });
                    }
                    if self
                        .viewport_measure_key(self.active_viewport)
                        .and_then(|k| self.measures.get(&k))
                        .is_some_and(|m| !m.is_empty())
                    {
                        ui.separator();
                        let vol_lbl = crate::i18n::l("Compute ROI Volume (cm³)", "Calcular Volumen ROI (cm³)");
                        if ui.button(vol_lbl).clicked() {
                            self.compute_active_series_roi_volume();
                            ui.close();
                        }
                        let undo_lbl = crate::i18n::l("Undo ROI (Ctrl+Z)", "Deshacer ROI (Ctrl+Z)");
                        let grow_lbl = crate::i18n::l("Grow Region (from Point ROI)", "Crecer Región (desde Punto)");
                        if ui.button(grow_lbl).clicked() {
                            self.grow_region_at_active_point();
                            ui.close();
                        }
                        let grow3d_lbl = crate::i18n::l("3D Lesion Volume (Grow from Point)…", "Volumen 3D de Lesión (Crecer)…");
                        if ui.button(grow3d_lbl).clicked() {
                            self.show_totalseg_modal = true;
                            ui.close();
                        }
                        let lm_lbl = crate::i18n::l("3D Landmarks (2D · MPR · 3D VR)…", "Marcadores 3D (2D · MPR · VR 3D)…");
                        if ui.button(lm_lbl).clicked() {
                            self.show_markups_modal = true;
                            ui.close();
                        }
                        let stamp_lbl = if self.spine_stamp.active {
                            crate::i18n::l("✓ Spine / Rib Auto-Stamp (Active)", "✓ Sellado automático columna/costillas (Activo)")
                        } else {
                            crate::i18n::l("Spine / Rib Auto-Stamp (C2–S1 · Ribs)…", "Sellado automático columna / costillas…")
                        };
                        if ui.button(stamp_lbl).clicked() {
                            self.spine_stamp.active = !self.spine_stamp.active;
                            if self.spine_stamp.active {
                                self.show_markups_modal = true;
                            }
                            ui.close();
                        }
                        if ui
                            .button(crate::i18n::l("Guided Measurements…", "Mediciones guiadas…"))
                            .clicked()
                        {
                            self.guided.open = true;
                            ui.close();
                        }
                        let interp_lbl = crate::i18n::l("Interpolate ROIs Between Slices", "Interpolar ROIs entre Cortes");
                        if ui.button(interp_lbl).clicked() {
                            self.interpolate_active_series_rois();
                            ui.close();
                        }
                        let csv_lbl = crate::i18n::l("Export ROIs (.csv)…", "Exportar ROIs (.csv)…");
                        if ui.button(csv_lbl).clicked() {
                            self.export_active_rois_csv();
                            ui.close();
                        }
                        let ca_lbl = crate::i18n::l("Agatston Calcium Score (≥ 130 HU)", "Puntaje de Calcio Agatston (≥ 130 HU)");
                        if ui.button(ca_lbl).clicked() {
                            self.compute_active_calcium_score();
                            ui.close();
                        }
                        let copy_roi_lbl = crate::i18n::l("Copy ROI(s)", "Copiar ROI(s)");
                        if ui.button(copy_roi_lbl).clicked() {
                            self.copy_active_rois(self.active_viewport);
                            ui.close();
                        }
                        let paste_roi_lbl = crate::i18n::l("Paste ROI(s)", "Pegar ROI(s)");
                        if ui
                            .add_enabled(self.roi_clipboard.is_some(), egui::Button::new(paste_roi_lbl))
                            .clicked()
                        {
                            self.paste_rois_to_viewport(self.active_viewport);
                            ui.close();
                        }
                        if ui
                            .add_enabled(self.roi_undo.can_undo(), egui::Button::new(undo_lbl))
                            .clicked()
                        {
                            self.undo_last_roi();
                            ui.close();
                        }
                        let redo_lbl = crate::i18n::l("Redo ROI (Ctrl+Y)", "Rehacer ROI (Ctrl+Y)");
                        let can_redo = self
                            .roi_undo
                            .can_redo(Self::measures_signature_of(&self.measures));
                        if ui
                            .add_enabled(can_redo, egui::Button::new(redo_lbl))
                            .clicked()
                        {
                            self.redo_last_roi();
                            ui.close();
                        }
                        let show_labels_lbl =
                            crate::i18n::l("Show ROI labels", "Mostrar etiquetas de ROI");
                        if ui
                            .checkbox(&mut self.show_roi_labels, show_labels_lbl)
                            .changed()
                            && let Some(ref db) = self.db
                        {
                            crate::settings::AppSettings::new(db)
                                .set_show_roi_labels(self.show_roi_labels);
                        }
                        if ui.button(tr.clear_rois).clicked() {
                            self.clear_rois_for_viewport(self.active_viewport);
                            ui.close();
                        }
                    }
                });
                if self.tool != prev_tool {
                    self.drawing.clear();
                    self.drawing_lps.clear();
                    self.angle_pending = None;
                }
            }
            ToolbarGroup::Presentation => {
                // OsiriX-style 2-row compact stack: WL/WW + CLUT on left, Filter + quick toggles on right
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;

                    // Row 1: WL/WW Presets + Filter
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add_sized(
                            [40.0, 18.0],
                            egui::Label::new(
                                egui::RichText::new("WL/WW").size(10.0).color(theme::dim_text(ui)),
                            ),
                        );
                        let active_win = self.active_cell().window;
                        let mut chosen_win: Option<Option<Window>> = None;
                        egui::ComboBox::from_id_salt("presets")
                            .selected_text(self.preset_label())
                            .width(106.0)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(active_win.is_none(), tr.preset_default)
                                    .clicked()
                                {
                                    chosen_win = Some(None);
                                }
                                if let Some(f) = self.viewport_frame(self.active_viewport) {
                                    let full = f.full_window;
                                    if ui
                                        .selectable_label(
                                            active_win == Some(full),
                                            format!(
                                                "~   {}   L {:.0} W {:.0}",
                                                tr.preset_full_dyn, full.level, full.width
                                            ),
                                        )
                                        .clicked()
                                    {
                                        chosen_win = Some(Some(full));
                                    }
                                }
                                if !self.custom_presets.is_empty() {
                                    ui.separator();
                                    for cp in &self.custom_presets {
                                        let w = Window::new(cp.level, cp.width);
                                        let text = format!(
                                            "★   {}   L {:.0} W {:.0}",
                                            cp.name, cp.level, cp.width
                                        );
                                        if ui.selectable_label(active_win == Some(w), text).clicked() {
                                            chosen_win = Some(Some(w));
                                        }
                                    }
                                }
                                ui.separator();
                                for (i, entry) in self.presets.hot_key_order().into_iter().enumerate() {
                                    let Some(w) = entry.window else { continue };
                                    let key = if i < 9 {
                                        format!("{}", i + 1)
                                    } else {
                                        " ".into()
                                    };
                                    let text =
                                        format!("{key}   {}   L {} W {}", entry.name, w.level, w.width);
                                    if ui.selectable_label(active_win == Some(w), text).clicked() {
                                        chosen_win = Some(Some(w));
                                    }
                                }
                            });
                        if let Some(w) = chosen_win {
                            self.set_active_window(w);
                        }

                        // Filter (2D / MPR only)
                        if !self.active_cell().vr_enabled {
                            let cur_conv = self.active_cell().convolution_idx;
                            let conv_label = cur_conv
                                .and_then(|i| FACTORY_CONVOLUTIONS.get(i))
                                .map(|k| k.name)
                                .unwrap_or(tr.filter_none);
                            let mut chosen_conv: Option<Option<usize>> = None;
                            egui::ComboBox::from_id_salt("conv_selector")
                                .selected_text(format!("{}: {conv_label}", tr.filter_prefix))
                                .width(96.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(cur_conv.is_none(), tr.filter_no_filter)
                                        .clicked()
                                    {
                                        chosen_conv = Some(None);
                                    }
                                    ui.separator();
                                    for (idx, k) in FACTORY_CONVOLUTIONS.iter().enumerate() {
                                        if ui
                                            .selectable_label(cur_conv == Some(idx), k.name)
                                            .clicked()
                                        {
                                            chosen_conv = Some(Some(idx));
                                        }
                                    }
                                });
                            if let Some(next_conv) = chosen_conv {
                                let vp = self.active_cell_mut();
                                vp.convolution_idx = next_conv;
                                vp.conv_cached = None;
                            }
                        }
                    });

                    // Row 2: CLUT + quick Invert / Overlays / Ref lines pills
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add_sized(
                            [40.0, 18.0],
                            egui::Label::new(
                                egui::RichText::new("CLUT").size(10.0).color(theme::dim_text(ui)),
                            ),
                        );
                        let current_clut_name = self.active_cell().clut_name.clone();
                        let mut chosen_clut: Option<String> = None;
                        egui::ComboBox::from_id_salt("clut_selector")
                            .selected_text(ColourTableBook::display_name(&current_clut_name))
                            .width(106.0)
                            .show_ui(ui, |ui| {
                                for name in ColourTableBook::menu_names() {
                                    if ui
                                        .selectable_label(current_clut_name == name, ColourTableBook::display_name(name))
                                        .clicked()
                                    {
                                        chosen_clut = Some(name.to_string());
                                    }
                                }
                            });
                        if let Some(name) = chosen_clut {
                            self.active_cell_mut().clut_name = name;
                        }

                        ui.spacing_mut().item_spacing.x = 2.0;
                        let inverted = self.active_cell().invert;
                        if icons::small_tool_button(ui, Icon::Invert, inverted)
                            .on_hover_text(tr.invert)
                            .clicked()
                        {
                            self.active_cell_mut().invert = !inverted;
                        }
                        if !self.active_cell().vr_enabled
                            && icons::small_tool_button(ui, Icon::RefLines, self.show_reference_lines)
                                .on_hover_text(tr.ref_lines)
                                .clicked()
                        {
                            self.show_reference_lines = !self.show_reference_lines;
                        }
                        let overlay_tip = format!(
                            "{}: {} ({})",
                            tr.overlays,
                            self.annotation_level.label(),
                            crate::i18n::l("click to cycle", "clic para cambiar"),
                        );
                        if icons::small_tool_button(ui, Icon::Overlay, self.show_annotations)
                            .on_hover_text(overlay_tip)
                            .clicked()
                        {
                            self.cycle_annotation_level();
                        }
                    });
                });
            }
            ToolbarGroup::ThreeDAndView => {
                let has_series = self.active_cell().selected.is_some();
                ui.add_enabled_ui(has_series || self.ortho_mpr_active, |ui| {
                    let ortho_on = !self.ortho_mpr_active;
                    if icons::captioned_button(
                        ui,
                        Icon::Ortho,
                        tr.ortho_mpr,
                        self.ortho_mpr_active,
                        None,
                        false,
                    )
                    .on_hover_text(tr.ortho_mpr_hover)
                    .clicked()
                    {
                        if ortho_on {
                            self.request_mpr_mode(self.active_viewport, true);
                        } else if self.ortho_mpr_active {
                            self.toggle_orthogonal_mpr();
                        }
                    }
                });
                ui.add_enabled_ui(has_series, |ui| {
                    let mpr_on = !self.active_cell().mpr_enabled;
                    if icons::captioned_button(ui, Icon::Cube, "3D MPR", !mpr_on, None, false)
                        .on_hover_text(tr.mpr_3d_hover)
                        .clicked()
                    {
                        let vp_idx = self.active_viewport;
                        if mpr_on {
                            self.viewports[vp_idx].vr_enabled = false;
                            self.request_mpr_mode(vp_idx, false);
                        } else {
                            self.disable_viewport_mpr(vp_idx);
                            if self.pending_mpr_activate.is_some_and(|(v, _, o)| v == vp_idx && !o)
                            {
                                self.pending_mpr_activate = None;
                            }
                        }
                    }
                });

                let has_vol = self.viewport_volume(self.active_viewport).is_some();
                ui.add_enabled_ui(has_vol && !self.ortho_mpr_active, |ui| {
                    let vr_on = !self.active_cell().vr_enabled;
                    let (vr_lbl, vr_hover) = (crate::i18n::l("3D VR", "VR 3D"), crate::i18n::l("3D volume rendering (ray-casting and 3D MIP)", "Renderizado de volumen 3D (ray-casting y MIP 3D)"));
                    if icons::captioned_button(ui, Icon::Volume, vr_lbl, !vr_on, None, false)
                        .on_hover_text(vr_hover)
                        .clicked()
                    {
                        let vp_idx = self.active_viewport;
                        self.viewports[vp_idx].vr_enabled = vr_on;
                        if vr_on {
                            self.disable_viewport_mpr(vp_idx);
                        }
                    }
                });

                // Dedicated Angiography Mode popover (Contrast CT bone removal & MR vessel isolation)
                ui.add_enabled_ui(has_vol && !self.ortho_mpr_active, |ui| {
                    let vp_idx = self.active_viewport;
                    let es = self.lang == crate::i18n::Lang::Es;
                    let angio_busy = self.angio_rx.is_some();
                    let angio_active = angio_busy || !self.bone_undo.is_empty();
                    let (angio_lbl, angio_hover) = (
                        crate::i18n::l("Angio (Beta)", "Angio (Beta)"),
                        crate::i18n::l(
                            "Angio Mode (Beta): automatic bone removal for contrast CTA (Brain, Neck, Abdomen/Pelvis, General) and vessel isolation for MRA (TOF / CE-MRA)",
                            "Modo Angio (Beta): eliminación ósea automática para AngioTC con contraste (Cerebro, Cuello, Abdomen/Pelvis, General) y aislamiento vascular para AngioRM (TOF / CE-MRA)",
                        ),
                    );
                    let angio_resp = icons::captioned_button(
                        ui,
                        Icon::Angio,
                        angio_lbl,
                        angio_active,
                        None,
                        true,
                    )
                    .on_hover_text(angio_hover);
                    egui::Popup::menu(&angio_resp).show(|ui| {
                        ui.set_min_width(290.0);
                        self.sync_angio_suggested_profile(vp_idx);
                        let mod_str = self
                            .viewport_series(vp_idx)
                            .map(|s| s.modality.trim().to_ascii_uppercase())
                            .unwrap_or_default();

                        ui.horizontal(|ui| {
                            ui.strong(crate::i18n::l(
                                "Angio Mode (CTA & MRA)",
                                "Modo Angio (AngioTC y AngioRM)",
                            ));
                            ui.label(
                                egui::RichText::new("BETA")
                                    .small()
                                    .strong()
                                    .color(theme::warn_color(ui)),
                            );
                            if !mod_str.is_empty() {
                                ui.label(
                                    egui::RichText::new(format!("[{mod_str}]"))
                                        .small()
                                        .color(theme::dim_text(ui)),
                                );
                            }
                        });
                        ui.label(
                            egui::RichText::new(crate::i18n::l(
                                "Removes bone on contrast CT or fat/background on MRI, leaving arterial vessels clear in 3D MIP, 3D VR, and MPR.",
                                "Elimina el hueso en TC con contraste o la grasa/fondo en RM, dejando claras las arterias en MIP 3D, VR 3D y MPR.",
                            ))
                            .small()
                            .color(theme::dim_text(ui)),
                        );
                        ui.add_space(4.0);

                        // Regional / modality profile selector
                        ui.label(
                            egui::RichText::new(crate::i18n::l("Anatomical Region / Mode:", "Región Anatómica / Modo:"))
                                .small()
                                .strong(),
                        );
                        for prof in crate::imaging::angio::AngioProfile::ALL {
                            if (mod_str == "CT" && prof.is_mr()) || (mod_str == "MR" && prof.is_ct()) {
                                continue;
                            }
                            let selected = self.angio_opts.profile == prof;
                            if ui
                                .selectable_label(selected, prof.label(es))
                                .on_hover_text(prof.short_desc(es))
                                .clicked()
                            {
                                self.angio_opts.profile = prof;
                            }
                        }
                        ui.label(
                            egui::RichText::new(self.angio_opts.profile.short_desc(es))
                                .small()
                                .color(theme::dim_text(ui)),
                        );
                        ui.separator();

                        // Target view selector
                        ui.horizontal(|ui| {
                            ui.label(crate::i18n::l("Display:", "Vista:"));
                            egui::ComboBox::from_id_salt("angio_display_mode_combo")
                                .selected_text(self.angio_display_mode.label(es))
                                .width(190.0)
                                .show_ui(ui, |ui| {
                                    for m in crate::imaging::angio::AngioDisplayMode::ALL {
                                        ui.selectable_value(
                                            &mut self.angio_display_mode,
                                            m,
                                            m.label(es),
                                        );
                                    }
                                });
                        });

                        // Aggressiveness / sensitivity tuning
                        ui.horizontal(|ui| {
                            ui.label(crate::i18n::l("Cleanup:", "Limpieza:"));
                            ui.add(
                                egui::Slider::new(&mut self.angio_opts.aggressiveness, -1.0..=1.0)
                                    .fixed_decimals(2),
                            )
                            .on_hover_text(crate::i18n::l(
                                "-1.0 Conservative (extra vessel safety) · 0.0 Standard · +1.0 Aggressive bone/background cleanup",
                                "-1.0 Conservador (más protección vascular) · 0.0 Estándar · +1.0 Limpieza ósea/fondo más agresiva",
                            ));
                        });

                        if self.angio_opts.profile.is_ct() {
                            ui.checkbox(
                                &mut self.angio_opts.preserve_calcifications,
                                crate::i18n::l(
                                    "Preserve small arterial calcifications",
                                    "Conservar calcificaciones arteriales pequeñas",
                                ),
                            );
                        } else {
                            ui.checkbox(
                                &mut self.angio_opts.strip_mr_fat_rind,
                                crate::i18n::l(
                                    "Strip outer scalp / subcutaneous fat rind",
                                    "Eliminar grasa pericraneal / subcutánea",
                                ),
                            );
                        }

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add_enabled_ui(!angio_busy && self.bone_removal_rx.is_none(), |ui| {
                                let run_txt = if angio_busy {
                                    crate::i18n::l("Isolating vessels…", "Aislando vasos…")
                                } else {
                                    crate::i18n::l("Apply Angio Mode", "Aplicar Modo Angio")
                                };
                                if ui
                                    .add(
                                        egui::Button::new(egui::RichText::new(run_txt).strong())
                                            .fill(theme::accent()),
                                    )
                                    .clicked()
                                {
                                    self.start_angio_mode(vp_idx);
                                }
                            });
                            if !self.bone_undo.is_empty()
                                && ui
                                    .button(crate::i18n::l("Restore Bone / Undo", "Restaurar Hueso / Deshacer"))
                                    .clicked()
                            {
                                self.undo_bone_removal();
                            }
                        });

                        if self.angio_opts.profile.is_ct()
                            && let Some((si, active_ri)) = self.viewports[vp_idx].selected
                        {
                            let (suggested_pre, pre_candidates): (
                                Option<usize>,
                                Vec<(usize, String)>,
                            ) = self
                                .study_at(si)
                                .map(|st| {
                                    let suggested =
                                        crate::imaging::angio::suggest_pre_contrast_series(
                                            st, active_ri,
                                        );
                                    let list = st
                                        .series
                                        .iter()
                                        .enumerate()
                                        .filter(|&(ri, s)| {
                                            ri != active_ri
                                                && s.modality.eq_ignore_ascii_case("CT")
                                                && s.slices.len() >= 8
                                        })
                                        .map(|(ri, s)| {
                                            (
                                                ri,
                                                format!(
                                                    "#{} {} ({} sl)",
                                                    s.number,
                                                    if s.description.is_empty() {
                                                        "CT"
                                                    } else {
                                                        &s.description
                                                    },
                                                    s.slices.len()
                                                ),
                                            )
                                        })
                                        .collect();
                                    (suggested, list)
                                })
                                .unwrap_or((None, Vec::new()));
                            if self.angio_pre_series.is_none()
                                || self.angio_pre_series == Some(active_ri)
                            {
                                self.angio_pre_series = suggested_pre;
                            }
                            if !pre_candidates.is_empty() {
                                ui.separator();
                                ui.label(
                                    egui::RichText::new(crate::i18n::l(
                                        "3D Digital Subtraction CTA (Pre − Post)",
                                        "AngioTC por Sustracción Digital 3D (Pre − Post)",
                                    ))
                                    .small()
                                    .strong(),
                                );
                                let sel_lbl = self
                                    .angio_pre_series
                                    .and_then(|pri| {
                                        pre_candidates.iter().find(|(i, _)| *i == pri)
                                    })
                                    .map(|(_, l)| l.clone())
                                    .unwrap_or_else(|| {
                                        crate::i18n::l("Select pre-contrast…", "Elegir sin contraste…")
                                            .to_string()
                                    });
                                egui::ComboBox::from_id_salt("angio_pre_series_combo")
                                    .selected_text(sel_lbl)
                                    .width(240.0)
                                    .show_ui(ui, |ui| {
                                        for (ri, lbl) in &pre_candidates {
                                            ui.selectable_value(
                                                &mut self.angio_pre_series,
                                                Some(*ri),
                                                lbl,
                                            );
                                        }
                                    });
                                if let Some(pre_ri) = self.angio_pre_series {
                                    ui.add_enabled_ui(
                                        !angio_busy && self.bone_removal_rx.is_none(),
                                        |ui| {
                                            if ui
                                                .button(crate::i18n::l(
                                                    "Run 3D Subtraction (Pre − Post)",
                                                    "Ejecutar Sustracción 3D (Pre − Post)",
                                                ))
                                                .clicked()
                                            {
                                                self.start_subtraction_cta(vp_idx, pre_ri);
                                            }
                                        },
                                    );
                                }
                            }
                        }

                        if angio_busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    egui::RichText::new(crate::i18n::l(
                                        "Processing 3D volume…",
                                        "Procesando volumen 3D…",
                                    ))
                                    .small(),
                                );
                            });
                        } else if let Some(ref note) = self.angio_last_notice {
                            ui.add_space(3.0);
                            ui.label(
                                egui::RichText::new(note)
                                    .small()
                                    .color(theme::ok_color(ui)),
                            );
                        }

                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(crate::i18n::l("Quick view:", "Vista rápida:"))
                                    .small()
                                    .color(theme::dim_text(ui)),
                            );
                            let prof = self.angio_opts.profile;
                            let win = self.viewports[vp_idx]
                                .window
                                .unwrap_or_else(|| prof.default_window());
                            if ui.small_button("3D MIP").clicked() {
                                self.angio_display_mode = crate::imaging::angio::AngioDisplayMode::Mip3D;
                                self.apply_angio_view_mode(vp_idx, self.angio_display_mode, prof, win);
                                ui.close();
                            }
                            if ui.small_button("3D VR").clicked() {
                                self.angio_display_mode = crate::imaging::angio::AngioDisplayMode::Vr3D;
                                self.apply_angio_view_mode(vp_idx, self.angio_display_mode, prof, win);
                                ui.close();
                            }
                            if ui.small_button(crate::i18n::l("Thick MIP", "MIP Grueso")).clicked() {
                                self.angio_display_mode =
                                    crate::imaging::angio::AngioDisplayMode::ThickSlabMprMip;
                                self.apply_angio_view_mode(vp_idx, self.angio_display_mode, prof, win);
                                ui.close();
                            }
                        });
                    });
                });

                // TotalSegmentator / AI Anatomy Study Mode button right beside 3D MPR & 3D VR
                ui.add_enabled_ui(has_series && !self.ortho_mpr_active, |ui| {
                    let seg_active = self.show_totalseg_modal
                        || (self.anatomy_visible && self.anatomy_overlay.is_some());
                    let (seg_lbl, seg_hover) = (
                        crate::i18n::l("AI Models", "Modelos IA"),
                        crate::i18n::l(
                            "Local AI Models (TotalSegmentator, SynthSeg, MedSAM2, autoPET, BraTS) & Anatomy Study Mode",
                            "Modelos IA Locales (TotalSegmentator, SynthSeg, MedSAM2, autoPET, BraTS) y Modo Estudio Anatómico",
                        ),
                    );
                    if icons::captioned_button(ui, Icon::Anatomy, seg_lbl, seg_active, None, false)
                        .on_hover_text(seg_hover)
                        .clicked()
                    {
                        self.show_totalseg_modal = !self.show_totalseg_modal;
                    }
                });

                ui.add_enabled_ui(has_vol && !self.ortho_mpr_active, |ui| {

                    // PET-CT / Multi-modality 2D Fusion popover
                    let fusion_active = self.active_cell().fusion.enabled;
                    let fusion_resp = icons::captioned_button(
                        ui,
                        Icon::Fusion,
                        tr.fusion_btn,
                        fusion_active,
                        None,
                        true,
                    )
                    .on_hover_text(tr.fusion_hover);
                    egui::Popup::menu(&fusion_resp).show(|ui| {
                        ui.set_min_width(240.0);
                        let vp_idx = self.active_viewport;
                        let mut enabled = self.viewports[vp_idx].fusion.enabled;
                        if ui.checkbox(&mut enabled, tr.fusion_enable).changed() {
                            self.viewports[vp_idx].fusion.enabled = enabled;
                            if enabled && self.viewports[vp_idx].fusion.series.is_none() {
                                self.viewports[vp_idx].fusion.series =
                                    self.auto_pick_fusion_series(vp_idx);
                            }
                            if self.ortho_mpr_active {
                                let ser = self.viewports[vp_idx].fusion.series;
                                let blend = self.viewports[vp_idx].fusion.blend;
                                let clut = self.viewports[vp_idx].fusion.clut_name.clone();
                                for i in 0..3.min(self.viewports.len()) {
                                    self.viewports[i].fusion.enabled = enabled;
                                    self.viewports[i].fusion.series = ser;
                                    self.viewports[i].fusion.blend = blend;
                                    self.viewports[i].fusion.clut_name = clut.clone();
                                    self.viewports[i].fusion.resliced = None;
                                }
                            }
                        }
                        ui.separator();

                        // Overlay series selector (other series in the active study)
                        let candidates = self.fusion_candidate_series(vp_idx);

                        if candidates.is_empty() {
                            ui.label(
                                egui::RichText::new(tr.fusion_no_series)
                                    .small()
                                    .color(theme::TEXT_DIM),
                            );
                        } else {
                            let cur_sel = self.viewports[vp_idx].fusion.series;
                            let cur_label = cur_sel
                                .and_then(|k| {
                                    candidates.iter().find(|(ck, _)| *ck == k).map(|(_, l)| l.as_str())
                                })
                                .unwrap_or("—");
                            ui.label(
                                egui::RichText::new(tr.fusion_series)
                                    .small()
                                    .color(theme::TEXT_DIM),
                            );
                            egui::ComboBox::from_id_salt("fusion_series_combo")
                                .selected_text(cur_label)
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    for (key, lbl) in &candidates {
                                        if ui.selectable_label(cur_sel == Some(*key), lbl).clicked() {
                                            let f = &mut self.viewports[vp_idx].fusion;
                                            f.series = Some(*key);
                                            f.enabled = true;
                                            f.window = None;
                                            f.tex_key = None;
                                        }
                                    }
                                });
                        }

                        ui.add_space(4.0);
                        // Opacity (0..100%)
                        let mut pct = (self.viewports[vp_idx].fusion.blend.blend_fraction() * 100.0)
                            .round() as f32;
                        ui.horizontal(|ui| {
                            ui.label(tr.fusion_opacity);
                            if ui
                                .add(
                                    egui::Slider::new(&mut pct, 0.0..=100.0)
                                        .suffix("%")
                                        .fixed_decimals(0),
                                )
                                .changed()
                            {
                                self.viewports[vp_idx]
                                    .fusion
                                    .blend
                                    .set_blend_fraction(pct as f64 / 100.0);
                            }
                        });

                        // Alpha ramp mode (IsiX ViewTransform.alphaTable modes 0..=5)
                        let mode_names: [&str; 6] = [crate::i18n::l("Linear", "Lineal"), crate::i18n::l("High-Low-High", "Alto-Bajo-Alto"), crate::i18n::l("Low-High-Low", "Bajo-Alto-Bajo"), crate::i18n::l("Logarithmic", "Logarítmica"), crate::i18n::l("Inverse Log", "Log. inversa"), crate::i18n::l("Flat", "Plana")];
                        let cur_mode = self.viewports[vp_idx].fusion.blend.mode.clamp(0, 5) as usize;
                        ui.horizontal(|ui| {
                            ui.label(tr.fusion_mode);
                            egui::ComboBox::from_id_salt("fusion_mode_combo")
                                .selected_text(mode_names[cur_mode])
                                .show_ui(ui, |ui| {
                                    for (m_idx, &m_name) in mode_names.iter().enumerate() {
                                        if ui
                                            .selectable_label(cur_mode == m_idx, m_name)
                                            .clicked()
                                        {
                                            self.viewports[vp_idx].fusion.blend.mode = m_idx as i32;
                                        }
                                    }
                                });
                        });

                        // Fusion CLUT quick selector
                        const FUSION_CLUTS: &[&str] = &[
                            "PET",
                            "HotIron",
                            "GEcolor",
                            "Spectrum",
                            "NIH",
                            "Rainbow3",
                            "BlackBody",
                            "Flow",
                        ];
                        let cur_clut = self.viewports[vp_idx].fusion.clut_name.clone();
                        ui.horizontal(|ui| {
                            ui.label(tr.fusion_clut);
                            egui::ComboBox::from_id_salt("fusion_clut_combo")
                                .selected_text(ColourTableBook::display_name(&cur_clut))
                                .show_ui(ui, |ui| {
                                    for &cname in FUSION_CLUTS {
                                        if ui.selectable_label(cur_clut == cname, ColourTableBook::display_name(cname)).clicked() {
                                            self.viewports[vp_idx].fusion.clut_name =
                                                cname.to_string();
                                        }
                                    }
                                });
                        });
                    });
                });

                let view_resp = icons::captioned_button(ui, Icon::Eye, tr.view, false, None, true)
                    .on_hover_text(tr.view_hover);
                egui::Popup::menu(&view_resp).show(|ui| {
                    ui.checkbox(&mut self.active_cell_mut().invert, tr.invert);
                    ui.separator();
                    if ui.button(tr.rotate_ccw).clicked() {
                        let vp_idx = self.active_viewport;
                        let next_rot = (self.viewports[vp_idx].rotation - 90.0).rem_euclid(360.0);
                        self.viewports[vp_idx].rotation = next_rot;
                        self.sync_rotation_from(vp_idx, -90.0);
                        ui.close();
                    }
                    if ui.button(tr.rotate_cw).clicked() {
                        let vp_idx = self.active_viewport;
                        let next_rot = (self.viewports[vp_idx].rotation + 90.0).rem_euclid(360.0);
                        self.viewports[vp_idx].rotation = next_rot;
                        self.sync_rotation_from(vp_idx, 90.0);
                        ui.close();
                    }
                    let mut x_flip = self.active_cell().x_flipped;
                    if ui.checkbox(&mut x_flip, tr.flip_h).changed() {
                        self.active_cell_mut().x_flipped = x_flip;
                    }
                    let mut y_flip = self.active_cell().y_flipped;
                    if ui.checkbox(&mut y_flip, tr.flip_v).changed() {
                        self.active_cell_mut().y_flipped = y_flip;
                    }
                    ui.separator();
                    ui.checkbox(&mut self.show_reference_lines, tr.ref_lines);
                    ui.menu_button(
                        format!("{}: {}", tr.overlays, self.annotation_level.label()),
                        |ui| {
                            for lvl in crate::app::AnnotationLevel::ALL {
                                if ui
                                    .selectable_label(self.annotation_level == lvl, lvl.label())
                                    .clicked()
                                {
                                    self.set_annotation_level(lvl);
                                    ui.close();
                                }
                            }
                        },
                    );
                    if ui
                        .checkbox(&mut self.gpu_bilinear, tr.smooth_interp)
                        .changed()
                        && let Some(ref db) = self.db {
                            let _ = db.set_setting(
                                "gpu_bilinear",
                                if self.gpu_bilinear { "1" } else { "0" },
                            );
                        }
                    ui.separator();
                    ui.label(tr.sync_label);
                    for mode in [
                        SliceSynchronization::Absolute,
                        SliceSynchronization::Location,
                        SliceSynchronization::Relative,
                        SliceSynchronization::Off,
                    ] {
                        ui.selectable_value(&mut self.sync_mode, mode, mode.label());
                    }
                    ui.separator();
                    ui.menu_button(tr.export_menu, |ui| {
                        if ui.button(tr.export_png).clicked() {
                            self.export_active_png();
                            ui.close();
                        }
                        if ui
                            .button(crate::i18n::l(
                                "Export Image as DICOM (16-bit)…",
                                "Exportar imagen como DICOM (16 bits)…",
                            ))
                            .clicked()
                        {
                            self.export_active_dicom();
                            ui.close();
                        }
                        if ui.button(tr.export_series_png).clicked() {
                            self.export_active_series_png();
                            ui.close();
                        }
                        if ui.button(tr.export_series_gif).clicked() {
                            self.export_active_series_gif();
                            ui.close();
                        }
                        let vid_lbl = crate::i18n::l("Export Series (MP4 / AVI Video)…", "Exportar Serie (Video MP4 / AVI)…");
                        if ui.button(vid_lbl).clicked() {
                            self.export_active_series_video();
                            ui.close();
                        }
                        if ui.button(tr.export_anon_dicom).clicked() {
                            self.export_active_anonymized_dicom();
                            ui.close();
                        }
                        if ui.button(crate::i18n::l("Export as Teaching Case…", "Exportar como caso docente…")).clicked() {
                            self.open_teaching_export();
                            ui.close();
                        }
                        if ui
                            .button(crate::i18n::l("Export Study for CD / USB (DICOMDIR)…", "Exportar estudio para CD / USB (DICOMDIR)…"))
                            .on_hover_text(crate::i18n::l(
                                "Copies the study into a folder with a DICOMDIR index, the layout other viewers and CD players expect",
                                "Copia el estudio en una carpeta con un índice DICOMDIR, la estructura que esperan otros visores y los CD",
                            ))
                            .clicked()
                        {
                            self.export_study_dicomdir();
                            ui.close();
                        }
                            ui.menu_button(crate::i18n::l("Share Study (with a page to open first)", "Compartir estudio (con una página para abrir primero)"), |ui| {
                                if ui.button(crate::i18n::l("As a Folder…", "Como carpeta…")).clicked() {
                                    self.export_share_package(false);
                                    ui.close();
                                }
                                if ui.button(crate::i18n::l("As a Zip File…", "Como archivo zip…")).clicked() {
                                    self.export_share_package(true);
                                    ui.close();
                                }
                            });
                        let stl_lbl = crate::i18n::l("Export 3D Surface (.stl, .3mf, .glb, .obj, .ply)", "Exportar Superficie 3D (.stl, .3mf, .glb, .obj, .ply)");
                        ui.menu_button(stl_lbl, |ui| {
                            // Fewer triangles make smaller files for printing and sharing (from Ruthos).
                            for detail in crate::imaging::decimate::Detail::ALL {
                                if ui.button(format!("{}…", detail.label())).clicked() {
                                    self.export_active_3d_stl(detail);
                                    ui.close();
                                }
                            }
                        });
                        let slides_lbl = crate::i18n::l("Export Interactive Slides (.html)…", "Exportar Diapositivas Interactivas (.html)…");
                        if ui.button(slides_lbl).clicked() {
                            let vp_idx = self.active_viewport;
                            let cur = self.viewports[vp_idx].slice;
                            let n = self
                                .viewport_series(vp_idx)
                                .map(|s| s.slices.len())
                                .unwrap_or(1);
                            self.slides_range_start = cur.saturating_sub(15);
                            self.slides_range_end = (cur + 15).min(n.saturating_sub(1));
                            if self.slides_title.is_empty()
                                && let Some(s) = self.viewport_series(vp_idx)
                            {
                                self.slides_title = s.description.clone();
                            }
                            self.show_slides_modal = true;
                            ui.close();
                        }
                        let report_lbl = crate::i18n::l("Write Report (PDF)…", "Escribir Informe (PDF)…");
                        if ui.button(report_lbl).clicked() {
                            self.open_report_editor();
                            ui.close();
                        }
                        let film_lbl = crate::i18n::l("Film Sheet Composer (PDF)…", "Compositor de Placas (PDF)…");
                        if ui.button(film_lbl).clicked() {
                            self.open_film_composer();
                            ui.close();
                        }
                        if ui.button(crate::i18n::l("Save Measurements to Study (DICOM SR)", "Guardar mediciones en el estudio (DICOM SR)")).on_hover_text(crate::i18n::l("Writes the measurements and key images as DICOM documents into the study's folder, so they go with it to a PACS or another viewer", "Escribe las mediciones y las imágenes clave como documentos DICOM en la carpeta del estudio, para que viajen con él a un PACS u otro visor")).clicked() {
                            self.save_measurements_to_study();
                            ui.close();
                        }
                        if ui.button(crate::i18n::l("Load Measurements from the Study's Reports", "Cargar mediciones de los informes del estudio")).clicked() {
                            self.load_measurements_from_reports();
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .button(crate::i18n::l(
                                "Export ROIs as DICOM RTSTRUCT (.dcm)…",
                                "Exportar ROIs como DICOM RTSTRUCT (.dcm)…",
                            ))
                            .clicked()
                        {
                            self.export_active_rtstruct();
                            ui.close();
                        }
                        if ui
                            .button(crate::i18n::l(
                                "Import DICOM RTSTRUCT (.dcm)…",
                                "Importar DICOM RTSTRUCT (.dcm)…",
                            ))
                            .clicked()
                        {
                            self.import_rtstruct_to_active_series();
                            ui.close();
                        }
                    });
                    let sub_lbl = crate::i18n::l("Subtract Series (Mask)", "Sustraer Serie (Máscara)");
                    if ui.button(sub_lbl).clicked() {
                        self.subtract_active_series();
                        ui.close();
                    }
                    let mc_lbl = crate::i18n::l(
                        "Motion Correction (Align Stack)",
                        "Corrección de Movimiento (Alinear Serie)",
                    );
                    if ui.button(mc_lbl).clicked() {
                        self.motion_correct_active_series();
                        ui.close();
                    }
                    if let Some((num_phases, cur_phase, _)) = self.active_series_4d_phases() {
                        ui.separator();
                        ui.horizontal(|ui| {
                            let lbl = crate::i18n::lf("4D Phase {v0}/{num_phases}", "Fase 4D {v0}/{num_phases}", &[("v0", &(cur_phase + 1)), ("num_phases", &num_phases)]);
                            ui.label(lbl);
                            if ui.small_button("◀").clicked() {
                                self.step_active_4d_phase(-1);
                            }
                            if ui.small_button("▶").clicked() {
                                self.step_active_4d_phase(1);
                            }
                        });
                    }
                    if let Some((si, ri)) = self.active_cell().selected
                        && self
                            .viewport_series(self.active_viewport)
                            .is_some_and(|s| s.modality.eq_ignore_ascii_case("MR") && s.slices.len() >= 2)
                    {
                        let split_lbl = crate::i18n::l("Split DWI by b-value", "Separar DWI por valor b");
                        if ui.button(split_lbl).clicked() {
                            self.split_dwi_series(si, ri);
                            ui.close();
                        }
                        let (adc_lbl, t2_lbl) = (crate::i18n::l("Generate ADC Map", "Generar Mapa ADC"), crate::i18n::l("Generate T2 Map", "Generar Mapa T2"));
                        if ui.button(adc_lbl).clicked() {
                            self.generate_mr_map(si, ri, true);
                            ui.close();
                        }
                        if ui.button(t2_lbl).clicked() {
                            self.generate_mr_map(si, ri, false);
                            ui.close();
                        }
                    }
                    if let Some((si, _)) = self.active_cell().selected {
                        let has_smart = self
                            .study_at(si)
                            .and_then(crate::imaging::smart_hanging::plan_smart_hanging)
                            .is_some();
                        if has_smart {
                            ui.separator();
                            if ui
                                .button(crate::i18n::l(
                                    "Smart Hanging (Auto-Arrange Phases / Sequences)",
                                    "Colgamiento Inteligente (Auto-ordenar Fases / Secuencias)",
                                ))
                                .clicked()
                            {
                                self.apply_smart_hanging_for_study(si);
                                ui.close();
                            }
                        }
                    }
                    if let Some((si, _)) = self.active_cell().selected
                        && self.viewport_series(self.active_viewport).is_some_and(|s| {
                            s.modality.eq_ignore_ascii_case("MG")
                                || s.modality.eq_ignore_ascii_case("BTO")
                        })
                    {
                        ui.separator();
                        if ui
                            .button(crate::i18n::l(
                                "Mammography 4-View Hanging (2D)",
                                "Colgamiento Mamográfico 4 Vistas (2D)",
                            ))
                            .clicked()
                        {
                            self.apply_mammography_hanging_for_study(si, false);
                            ui.close();
                        }
                        if ui
                            .button(crate::i18n::l(
                                "Tomosynthesis 4-View Hanging (DBT)",
                                "Colgamiento Tomosíntesis 4 Vistas (DBT)",
                            ))
                            .clicked()
                        {
                            self.apply_mammography_hanging_for_study(si, true);
                            ui.close();
                        }
                        if ui
                            .button(crate::i18n::l(
                                "Estimate Breast Density (ACR A–D)",
                                "Estimar Densidad Mamaria (ACR A–D)",
                            ))
                            .clicked()
                        {
                            self.estimate_active_breast_density();
                            ui.close();
                        }
                    }
                    ui.separator();
                    let pacs_lbl = crate::i18n::l("PACS / DICOMweb Query & Retrieve…", "Consultar y Descargar PACS / DICOMweb…");
                    if ui.button(pacs_lbl).clicked() {
                        self.show_pacs_modal = true;
                        ui.close();
                    }
                    let multi_lbl = if self.show_detached_library {
                        crate::i18n::l("Close Second Library Window", "Cerrar Ventana de Biblioteca")
                    } else {
                        crate::i18n::l("Detach Library Window (Multi-Monitor)", "Ventana de Biblioteca Separada (Multi-Monitor)")
                    };
                    if ui.button(multi_lbl).clicked() {
                        self.show_detached_library = !self.show_detached_library;
                        ui.close();
                    }
                    if let Some((si, _)) = self.active_cell().selected
                        && self.study_zip_origin(si).is_some()
                    {
                        let rzip_lbl = crate::i18n::l("Rename Study .zip File…", "Renombrar archivo .zip del estudio…");
                        if ui.button(rzip_lbl).clicked() {
                            self.open_rename_zip_for_study(si);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button(tr.reset_viewport).clicked() {
                        let vp = self.active_cell_mut();
                        vp.reset_view();
                        vp.reset_clut();
                        vp.invert = false;
                        vp.mpr_enabled = false;
                        vp.mpr_plane = None;
                        vp.mpr_cached = None;
                        self.set_active_window(None);
                        ui.close();
                    }
                });
                let (meta_lbl, meta_hover) = (crate::i18n::l("Meta-Data", "Metadatos"), crate::i18n::l("Show the DICOM meta-data inspector beside the image", "Mostrar el inspector de metadatos DICOM junto a la imagen"));
                ui.add_enabled_ui(!self.show_database_view && has_series, |ui| {
                    if icons::captioned_button(
                        ui,
                        Icon::Info,
                        meta_lbl,
                        self.show_metadata_inspector,
                        None,
                        false,
                    )
                    .on_hover_text(meta_hover)
                    .clicked()
                    {
                        self.show_metadata_inspector = !self.show_metadata_inspector;
                    }
                });
            }
            ToolbarGroup::Cine => {
                let (icon, lbl) = if self.playing {
                    (Icon::Pause, tr.grp_cine)
                } else {
                    (Icon::Play, tr.grp_cine)
                };
                if icons::captioned_button(ui, icon, lbl, self.playing, None, false)
                    .on_hover_text(tr.cine_hover)
                    .clicked()
                {
                    self.playing = !self.playing;
                }
                ui.vertical(|ui| {
                    ui.add_space(5.0);
                    ui.add(
                        egui::DragValue::new(&mut self.fps)
                            .range(1.0..=60.0)
                            .speed(0.25)
                            .fixed_decimals(0)
                            .suffix(" fps"),
                    )
                    .on_hover_text(tr.cine_speed_hover);
                    // Loop trim (from Ruthos): play and export only part of the series.
                    let trim = self.viewport_loop_trim(self.active_viewport);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let small = |t: &str| egui::Button::new(egui::RichText::new(t).size(10.0)).small();
                        if ui
                            .add(small(crate::i18n::l("Start", "Inicio")))
                            .on_hover_text(crate::i18n::l(
                                "Loop starts at this image: cine and movie export play only the trimmed part",
                                "El bucle empieza en esta imagen: el cine y la exportación de vídeo reproducen solo la parte recortada",
                            ))
                            .clicked()
                        {
                            self.set_loop_trim_here(Some(true));
                        }
                        if ui
                            .add(small(crate::i18n::l("End", "Fin")))
                            .on_hover_text(crate::i18n::l("Loop ends at this image", "El bucle termina en esta imagen"))
                            .clicked()
                        {
                            self.set_loop_trim_here(Some(false));
                        }
                        if trim.is_some()
                            && ui
                                .add(small("✕"))
                                .on_hover_text(crate::i18n::l("Play the whole series again", "Reproducir de nuevo toda la serie"))
                                .clicked()
                        {
                            self.set_loop_trim_here(None);
                        }
                        let bounce_btn = egui::Button::new(egui::RichText::new("⇄").size(10.5))
                            .small()
                            .selected(self.cine_bounce);
                        if ui
                            .add(bounce_btn)
                            .on_hover_text(crate::i18n::l(
                                "Bounce (ping-pong) cine playback",
                                "Reproducción cine ida y vuelta (rebote)",
                            ))
                            .clicked()
                        {
                            self.cine_bounce = !self.cine_bounce;
                            self.cine_forward = true;
                        }
                        if ui
                            .add(small(crate::i18n::l("Runs", "Corridas")))
                            .on_hover_text(crate::i18n::l(
                                "Runs Grid Overview: tile multi-frame angiogram / ultrasound runs side by side and play together",
                                "Vista en cuadrícula de corridas: coloca las series dinámicas juntas y las reproduce a la vez",
                            ))
                            .clicked()
                        {
                            self.open_cine_runs_grid();
                        }
                    });
                    if let Some(t) = trim {
                        ui.label(
                            egui::RichText::new(format!("{} {}–{}", crate::i18n::l("Loop", "Bucle"), t.first + 1, t.last + 1))
                                .size(10.0)
                                .color(theme::accent()),
                        );
                    }
                });
            }
        }
    }

    fn render_tiling_menu(&mut self, ui: &mut egui::Ui) {
        let mut new_tiling = None;
        let cur_rows = self.tiling.rows;
        let cur_cols = self.tiling.columns;
        let tiling_resp = icons::captioned_button(
            ui,
            Icon::Grid,
            &self.tiling.label(),
            false,
            None,
            true,
        )
        .on_hover_text(crate::i18n::tr(self.lang).tiling_hover);
        egui::Popup::menu(&tiling_resp).show(|ui| {
            ui.set_min_width(132.0);
            let grid_max = 4usize;
            let cell_size = 24.0;
            let gap = 4.0;
            let total_side = grid_max as f32 * cell_size + (grid_max - 1) as f32 * gap;
            let (grid_rect, _) =
                ui.allocate_exact_size(vec2(total_side, total_side), Sense::hover());

            let pointer_pos = ui.input(|i| i.pointer.hover_pos());
            let clicked = ui.input(|i| i.pointer.primary_clicked());
            let mut hovered_rc: Option<(usize, usize)> = None;

            for r in 0..grid_max {
                for c in 0..grid_max {
                    let min = pos2(
                        grid_rect.min.x + c as f32 * (cell_size + gap),
                        grid_rect.min.y + r as f32 * (cell_size + gap),
                    );
                    let cell_rect = Rect::from_min_size(min, vec2(cell_size, cell_size));
                    if pointer_pos.is_some_and(|p| cell_rect.expand(gap * 0.5).contains(p)) {
                        hovered_rc = Some((r, c));
                    }
                }
            }
            self.tiling_hover = hovered_rc;

            let (active_r, active_c) =
                hovered_rc.unwrap_or((cur_rows.saturating_sub(1), cur_cols.saturating_sub(1)));

            let dark = theme::is_dark(ui);
            let idle_fill = if dark { Color32::from_gray(42) } else { Color32::from_gray(212) };
            let idle_stroke = ui.visuals().widgets.noninteractive.bg_stroke.color;
            let painter = ui.painter();
            for r in 0..grid_max {
                for c in 0..grid_max {
                    let min = pos2(
                        grid_rect.min.x + c as f32 * (cell_size + gap),
                        grid_rect.min.y + r as f32 * (cell_size + gap),
                    );
                    let cell_rect = Rect::from_min_size(min, vec2(cell_size, cell_size));
                    let in_selection = r <= active_r && c <= active_c;
                    let in_current = r < cur_rows && c < cur_cols;

                    let fill = if in_selection {
                        if hovered_rc.is_some() {
                            theme::accent_bright()
                        } else {
                            theme::accent()
                        }
                    } else if in_current {
                        theme::accent().gamma_multiply(0.45)
                    } else {
                        idle_fill
                    };

                    let stroke = if in_selection {
                        Stroke::new(1.5, theme::accent_bright())
                    } else if in_current {
                        Stroke::new(1.0, theme::accent())
                    } else {
                        Stroke::new(1.0, idle_stroke)
                    };

                    painter.rect_filled(cell_rect, 3.0, fill);
                    painter.rect_stroke(cell_rect, 3.0, stroke, egui::StrokeKind::Inside);
                }
            }

            ui.add_space(4.0);
            let tr = crate::i18n::tr(self.lang);
            let disp_r = active_r + 1;
            let disp_c = active_c + 1;
            let count = disp_r * disp_c;
            let vp_word = if count == 1 {
                tr.viewport_singular
            } else {
                tr.viewport_plural
            };
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(format!("{disp_r} × {disp_c}  ({count} {vp_word})"))
                        .strong()
                        .color(theme::accent()),
                );
            });

            if clicked
                && let Some((hr, hc)) = hovered_rc {
                    new_tiling = Some(ViewportTiling::new(hr + 1, hc + 1));
                    ui.close();
                }
        });
        if let Some(t) = new_tiling {
            self.ortho_mpr_active = false;
            self.ortho_crosshair_lps = None;
            self.set_tiling(t);
        }
    }

    fn render_scrubber_and_mpr_strip(&mut self, ui: &mut egui::Ui) {
        let tr = crate::i18n::tr(self.lang);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            let series_count = self.all_series_pairs().len();
            if series_count > 1 {
                if icons::small_tool_button(ui, Icon::SeriesPrevious, false)
                    .on_hover_text(tr.prev_series)
                    .clicked()
                {
                    self.step_active_series(-1);
                }
                if icons::small_tool_button(ui, Icon::SeriesNext, false)
                    .on_hover_text(tr.next_series)
                    .clicked()
                {
                    self.step_active_series(1);
                }
            }

            let vp_idx = self.active_viewport;
            let vr_active = self.viewports[vp_idx].vr_enabled;
            let slice_count = self.viewport_slice_count(vp_idx);
            if !vr_active && slice_count > 1 {
                if icons::small_tool_button(ui, Icon::First, false)
                    .on_hover_text(tr.first_slice)
                    .clicked()
                {
                    self.set_viewport_slice(vp_idx, 0, true);
                }
                if icons::small_tool_button(ui, Icon::Previous, false)
                    .on_hover_text(tr.prev_slice)
                    .clicked()
                {
                    self.step_viewport_slice(vp_idx, -1);
                }
                let max_s = slice_count.max(1);
                let mut cur_1based = (self.viewports[vp_idx].slice + 1).clamp(1, max_s);
                let slider_resp = ui
                    .add(
                        egui::Slider::new(&mut cur_1based, 1..=max_s)
                            .show_value(false)
                            .trailing_fill(true),
                    )
                    .on_hover_text(format!("{} {cur_1based} / {slice_count}", tr.slice_word));
                if slider_resp.changed() {
                    self.set_viewport_slice(vp_idx, cur_1based as isize - 1, true);
                }
                ui.monospace(format!("{cur_1based}/{slice_count}"));
                if icons::small_tool_button(ui, Icon::Next, false)
                    .on_hover_text(tr.next_slice)
                    .clicked()
                {
                    self.step_viewport_slice(vp_idx, 1);
                }
                if icons::small_tool_button(ui, Icon::Last, false)
                    .on_hover_text(tr.last_slice)
                    .clicked()
                {
                    self.set_viewport_slice(vp_idx, isize::MAX, true);
                }
            }
            if !vr_active && self.viewports[vp_idx].selected.is_some() {
                let is_key = self.is_viewport_key_image(vp_idx);
                let star_txt = if is_key {
                    egui::RichText::new("★").color(theme::star_color(ui)).strong()
                } else {
                    egui::RichText::new("☆").color(theme::dim_text(ui))
                };
                let star_tip = crate::i18n::l("Toggle Key Image (K)", "Marcar/desmarcar imagen clave (K)");
                if ui.small_button(star_txt).on_hover_text(star_tip).clicked() {
                    self.toggle_viewport_key_image(vp_idx);
                }
                let key_count = self.series_key_image_indices(vp_idx).len();
                if key_count > 0 {
                    let jump_tip = crate::i18n::l("Jump to next Key Image in this series", "Ir a la siguiente imagen clave de esta serie");
                    if ui
                        .small_button(
                            egui::RichText::new(format!("★ {key_count}"))
                                .color(theme::star_color(ui)),
                        )
                        .on_hover_text(jump_tip)
                        .clicked()
                    {
                        self.step_key_image(vp_idx, 1);
                    }
                    let (only_lbl, only_tip) = (crate::i18n::l("★ Only", "★ Solo"), crate::i18n::l("When scrolling/stepping, scrub through Key Images only", "Al desplazarse, recorrer solo las imágenes clave de esta serie"));
                    if ui
                        .toggle_value(&mut self.key_images_only, only_lbl)
                        .on_hover_text(only_tip)
                        .changed()
                        && self.key_images_only
                        && !self.is_viewport_key_image(vp_idx)
                    {
                        self.step_key_image(vp_idx, 1);
                    }
                }
            }

            if self.active_cell().mpr_enabled || self.can_switch_viewport_planes(vp_idx) {
                ui.separator();
                let shown = self.viewport_display_plane(vp_idx);
                for (plane, lbl, hover) in [
                    (crate::dicom_index::DominantPlane::Axial, "Ax", tr.ax_hover),
                    (crate::dicom_index::DominantPlane::Coronal, "Cor", tr.cor_hover),
                    (crate::dicom_index::DominantPlane::Sagittal, "Sag", tr.sag_hover),
                ] {
                    if ui
                        .add(egui::Button::new(lbl).small().selected(shown == plane))
                        .on_hover_text(hover)
                        .clicked()
                    {
                        self.switch_viewport_to_plane(vp_idx, plane);
                    }
                }
            }
            if self.active_cell().mpr_enabled {
                if ui
                    .small_button("Nat")
                    .on_hover_text(tr.nat_hover)
                    .clicked()
                    && let Some(vol) = self.viewport_volume(vp_idx).cloned() {
                        self.set_viewport_mpr_plane(
                            vp_idx,
                            MprPlane3D::from_volume_native(&vol),
                            true,
                        );
                    }
                if let Some(mut plane) = self.effective_mpr_plane(vp_idx) {
                    let mut changed = false;
                    egui::ComboBox::from_id_salt("mpr_slab_mode")
                        .selected_text(format!("{} {}", tr.slab_prefix, slab_label(plane.slab_mode, self.lang)))
                        .width(82.0)
                        .show_ui(ui, |ui| {
                            for m in [
                                SlabMode::Thin,
                                SlabMode::Mip,
                                SlabMode::MinIp,
                                SlabMode::Mean,
                            ] {
                                if ui.selectable_value(&mut plane.slab_mode, m, slab_label(m, self.lang)).changed()
                                {
                                    changed = true;
                                }
                            }
                        });
                    if plane.slab_mode != SlabMode::Thin {
                        // Two-stage slab thickness scale: 0..75% of track is fine exponential
                        // control up to the 50 mm main stop (with magnetic detent + track notch);
                        // 75..100% steps cleanly through extra thick stops up to full volume.
                        let (thin_end, vol_max) = self
                            .viewport_volume(vp_idx)
                            .map(|v| {
                                let thin = v
                                    .spacing
                                    .iter()
                                    .copied()
                                    .fold(f64::INFINITY, f64::min);
                                let thin = if thin.is_finite() && thin > 0.0 {
                                    thin.min(1.0)
                                } else {
                                    1.0
                                };
                                let sides = [
                                    v.width as f64 * v.spacing[0],
                                    v.height as f64 * v.spacing[1],
                                    v.depth as f64 * v.spacing[2],
                                ];
                                let vmax = crate::imaging::slab_scale::SlabSliderScale::volume_maximum(
                                    &sides, 200.0,
                                )
                                .max(100.0);
                                (thin, vmax)
                            })
                            .unwrap_or((1.0, 200.0));
                        let scale = crate::imaging::slab_scale::TwoStageSlabScale::new(
                            thin_end,
                            crate::imaging::slab_scale::TwoStageSlabScale::DEFAULT_MAIN_STOP,
                            vol_max,
                        );
                        let mut position = scale.position(plane.slab_thickness_mm);
                        let slider_resp = ui
                            .add(
                                egui::Slider::new(&mut position, 0.0..=1.0)
                                    .show_value(false)
                                    .trailing_fill(true),
                            )
                            .on_hover_text(crate::i18n::l(
                                "Slab thickness — main stop at 50 mm, drag further for extra stops up to full volume",
                                "Grosor del bloque — tope principal en 50 mm, arrastra más allá para pasos extra hasta el volumen completo",
                            ));
                        // Paint a crisp notch on the slider track marking the 50 mm main stop.
                        if scale.split_pos < 0.999 {
                            let rect = slider_resp.rect;
                            let pad = rect.height() * 0.5;
                            let track_w = (rect.width() - 2.0 * pad).max(1.0);
                            let notch_x = rect.left() + pad + track_w * scale.split_pos as f32;
                            ui.painter().line_segment(
                                [
                                    egui::pos2(notch_x, rect.top() + 2.0),
                                    egui::pos2(notch_x, rect.bottom() - 2.0),
                                ],
                                egui::Stroke::new(1.5, theme::accent_bright()),
                            );
                        }
                        if slider_resp.changed() {
                            plane.slab_thickness_mm = scale.thickness_at(position);
                            changed = true;
                        }
                        let mut typed = plane.slab_thickness_mm;
                        let drag_speed = if typed > scale.main_stop { 1.0 } else { 0.2 };
                        if ui
                            .add(
                                egui::DragValue::new(&mut typed)
                                    .range(scale.minimum..=scale.maximum)
                                    .speed(drag_speed)
                                    .fixed_decimals(1)
                                    .suffix(" mm"),
                            )
                            .changed()
                        {
                            plane.slab_thickness_mm = typed.clamp(scale.minimum, scale.maximum);
                            changed = true;
                        }
                        // Quick stops menu: standard stops, highlighted 50 mm main stop, and extra stops > 50 mm.
                        ui.menu_button("▾", |ui| {
                            ui.set_min_width(116.0);
                            for &mm in &[5.0, 10.0, 20.0, 30.0] {
                                if mm >= scale.minimum && mm < scale.main_stop {
                                    let active = (plane.slab_thickness_mm - mm).abs() < 0.5;
                                    if ui.selectable_label(active, format!("{mm:.0} mm")).clicked() {
                                        plane.slab_thickness_mm = mm;
                                        changed = true;
                                        ui.close();
                                    }
                                }
                            }
                            ui.separator();
                            let at_main = (plane.slab_thickness_mm - scale.main_stop).abs() < 0.5;
                            let main_lbl = egui::RichText::new(format!(
                                "{:.0} mm ({})",
                                scale.main_stop,
                                crate::i18n::l("Main", "Principal")
                            ))
                            .strong();
                            if ui.selectable_label(at_main, main_lbl).clicked() {
                                plane.slab_thickness_mm = scale.main_stop;
                                changed = true;
                                ui.close();
                            }
                            if !scale.extra_stops().is_empty() {
                                ui.separator();
                                ui.label(
                                    egui::RichText::new(crate::i18n::l("Extra (>50 mm)", "Extra (>50 mm)"))
                                        .small()
                                        .weak(),
                                );
                                let last_idx = scale.extra_stops().len() - 1;
                                for (idx, &mm) in scale.extra_stops().iter().enumerate() {
                                    let active = (plane.slab_thickness_mm - mm).abs() < 0.5;
                                    let label = if idx == last_idx {
                                        format!(
                                            "{} ({mm:.0} mm)",
                                            crate::i18n::l("Full", "Completo")
                                        )
                                    } else {
                                        format!("{mm:.0} mm")
                                    };
                                    if ui.selectable_label(active, label).clicked() {
                                        plane.slab_thickness_mm = mm;
                                        changed = true;
                                        ui.close();
                                    }
                                }
                            }
                        })
                        .response
                        .on_hover_text(crate::i18n::l(
                            "Slab thickness stops (50 mm main + extra thick stops)",
                            "Pasos de grosor (tope principal 50 mm + pasos extra)",
                        ));
                    }
                    if changed {
                        self.set_viewport_mpr_plane(vp_idx, plane, true);
                    }
                }
                let sib_count = self.viewport_sibling_volumes(vp_idx).len();
                if sib_count > 0 {
                    if ui
                        .checkbox(&mut self.blend_siblings, tr.blend_siblings)
                        .on_hover_text(tr.blend_siblings_hover)
                        .changed()
                    {
                        for vp in &mut self.viewports {
                            vp.mpr_cached = None;
                        }
                    }
                    if self.blend_siblings {
                        ui.colored_label(
                            theme::warn_color(ui),
                            format!(
                                "{} {} {}",
                                tr.blended_from,
                                sib_count + 1,
                                tr.roi_stats_disabled
                            ),
                        );
                    }
                }
            }

            let es = self.lang == crate::i18n::Lang::Es;
            if self.active_cell().vr_enabled {
                ui.separator();
                let vp_idx = self.active_viewport;
                ui.selectable_value(&mut self.viewports[vp_idx].vr_mip, false, "VR")
                    .on_hover_text(crate::i18n::l("Volume rendering (shaded, semi-transparent)", "Renderizado de volumen (sombreado, semitransparente)"));
                ui.selectable_value(&mut self.viewports[vp_idx].vr_mip, true, "MIP")
                    .on_hover_text(crate::i18n::l("3D maximum intensity projection", "Proyección de máxima intensidad 3D"));
                if !self.viewports[vp_idx].vr_mip {
                    ui.separator();
                    let cur_preset = self.viewports[vp_idx].vr_preset;
                    let mut chosen_preset = None;
                    let cur_horos = self.viewports[vp_idx].vr_horos;
                    let mut chosen_horos = None;
                    egui::ComboBox::from_id_salt("vr_preset_selector")
                        .selected_text(cur_horos.unwrap_or(cur_preset.label()))
                        .width(136.0)
                        .height(520.0)
                        .show_ui(ui, |ui| {
                            for preset in crate::imaging::vr_presets::VrPreset::ALL {
                                if ui
                                    .selectable_label(cur_horos.is_none() && cur_preset == preset, preset.label())
                                    .clicked()
                                {
                                    chosen_preset = Some(preset);
                                }
                            }
                            // Horos's own presets, in its groups (from Ruthos).
                            let mut group = "";
                            for hp in crate::imaging::horos_vr_presets::HOROS_VR_PRESETS {
                                if hp.group != group {
                                    group = hp.group;
                                    ui.separator();
                                    ui.label(egui::RichText::new(format!("Horos · {group}")).size(10.0).color(theme::dim_text(ui)));
                                }
                                if ui.selectable_label(cur_horos == Some(hp.name), hp.name).clicked() {
                                    chosen_horos = Some(hp);
                                }
                            }
                        });
                    if let Some(hp) = chosen_horos {
                        let (window, stops) = hp.window_and_stops();
                        let vp = &mut self.viewports[vp_idx];
                        vp.vr_horos = Some(hp.name);
                        vp.window = Some(window);
                        vp.vr_shift = 0.0;
                        vp.vr_custom_stops = stops;
                    }
                    if let Some(p) = chosen_preset {
                        self.viewports[vp_idx].vr_horos = None;
                        self.viewports[vp_idx].vr_preset = p;
                        self.viewports[vp_idx].window = Some(p.default_window());
                        self.viewports[vp_idx].vr_shift = 0.0;
                        self.viewports[vp_idx].vr_custom_stops = p.default_stops();
                    }
                    ui.add(
                        egui::Slider::new(&mut self.viewports[vp_idx].vr_shift, -800.0..=800.0)
                            .text(crate::i18n::l("Shift", "Despl."))
                            .suffix(" HU")
                            .fixed_decimals(0),
                    )
                    .on_hover_text(crate::i18n::l("Shift the entire preset transfer function up/down in HU (3D Slicer style) to peel soft tissue or table", "Desplaza toda la curva del preset en HU (al estilo 3D Slicer) para limpiar tejidos o mesa"));
                    if self.viewports[vp_idx].vr_shift.abs() > 0.5
                        && ui
                            .small_button("0")
                            .on_hover_text(crate::i18n::l("Reset Shift", "Restablecer desplazamiento"))
                            .clicked()
                    {
                        self.viewports[vp_idx].vr_shift = 0.0;
                    }
                    icons::toggle_button(ui, &mut self.show_vr_tf_editor, crate::i18n::l("Curve", "Curva"))
                        .on_hover_text(crate::i18n::l("Histogram and transfer-function curve editor", "Histograma y editor de la curva de transferencia"));
                    icons::toggle_button(ui, &mut self.viewports[vp_idx].vr_shading, crate::i18n::l("Shading", "Sombreado"))
                        .on_hover_text(crate::i18n::l("Light the surface from its gradient", "Iluminar la superficie según su gradiente"));
                    if icons::toggle_button(
                        ui,
                        &mut self.viewports[vp_idx].vr_cinematic,
                        crate::i18n::l("Cinematic", "Cinemático"),
                    )
                    .on_hover_text(crate::i18n::l(
                        "Progressive single-scattering volumetric shadows (refines up to 64 samples when still)",
                        "Sombras volumétricas progresivas de dispersión simple (refina hasta 64 muestras en reposo)",
                    ))
                    .changed()
                    {
                        self.viewports[vp_idx].vr_cinematic_sample = 0;
                        self.viewports[vp_idx].vr_cinematic_scene_key = 0;
                    }
                    if self.viewports[vp_idx].vr_shading {
                        ui.menu_button(crate::i18n::l("Light ▾", "Luz ▾"), |ui| {
                            ui.set_min_width(180.0);
                            ui.add(
                                egui::Slider::new(
                                    &mut self.viewports[vp_idx].vr_ambient,
                                    0.0..=1.0,
                                )
                                .text(crate::i18n::l("Ambient", "Ambiente"))
                                .fixed_decimals(2),
                            );
                            ui.add(
                                egui::Slider::new(
                                    &mut self.viewports[vp_idx].vr_diffuse,
                                    0.0..=1.5,
                                )
                                .text(crate::i18n::l("Diffuse", "Difusa"))
                                .fixed_decimals(2),
                            );
                            ui.add(
                                egui::Slider::new(
                                    &mut self.viewports[vp_idx].vr_specular,
                                    0.0..=1.0,
                                )
                                .text(crate::i18n::l("Specular", "Especular"))
                                .fixed_decimals(2),
                            );
                            if ui.button(crate::i18n::l("Reset lighting", "Restablecer luz")).clicked() {
                                self.viewports[vp_idx].vr_ambient = 0.28;
                                self.viewports[vp_idx].vr_diffuse = 0.72;
                                self.viewports[vp_idx].vr_specular = 0.35;
                            }
                        })
                        .response
                        .on_hover_text(crate::i18n::l("Adjust ambient, diffuse and specular light", "Ajustar luz ambiente, difusa y especular"));
                    }
                }
                ui.separator();
                if ui.small_button(crate::i18n::l("Front", "Frente")).clicked() {
                    self.viewports[vp_idx].vr_yaw = 0.0;
                    self.viewports[vp_idx].vr_pitch = 0.0;
                }
                if ui.small_button(crate::i18n::l("Left", "Izquierda")).clicked() {
                    self.viewports[vp_idx].vr_yaw = std::f32::consts::FRAC_PI_2;
                    self.viewports[vp_idx].vr_pitch = 0.0;
                }
                if ui.small_button(crate::i18n::l("Top", "Arriba")).clicked() {
                    self.viewports[vp_idx].vr_yaw = 0.0;
                    self.viewports[vp_idx].vr_pitch = 1.45;
                }
                ui.separator();
                ui.menu_button(crate::i18n::l("Clip ▾", "Recorte ▾"), |ui| {
                    ui.set_min_width(210.0);
                    let vp = &mut self.viewports[vp_idx];
                    for (axis, name) in [(0usize, "X"), (1, "Y"), (2, "Z")] {
                        ui.add(
                            egui::Slider::new(&mut vp.vr_clip_min[axis], 0.0..=0.95)
                                .text(format!("{name} Min"))
                                .fixed_decimals(2),
                        );
                        if vp.vr_clip_max[axis] < vp.vr_clip_min[axis] + 0.02 {
                            vp.vr_clip_max[axis] = (vp.vr_clip_min[axis] + 0.02).min(1.0);
                        }
                        ui.add(
                            egui::Slider::new(&mut vp.vr_clip_max[axis], 0.05..=1.0)
                                .text(format!("{name} Max"))
                                .fixed_decimals(2),
                        );
                        if vp.vr_clip_min[axis] > vp.vr_clip_max[axis] - 0.02 {
                            vp.vr_clip_min[axis] = (vp.vr_clip_max[axis] - 0.02).max(0.0);
                        }
                    }
                    if ui.button(crate::i18n::l("Reset clip", "Restablecer recorte")).clicked() {
                        vp.vr_clip_min = [0.0, 0.0, 0.0];
                        vp.vr_clip_max = [1.0, 1.0, 1.0];
                    }
                })
                .response
                .on_hover_text(crate::i18n::l("Crop the volume along X, Y and Z", "Recortar el volumen en X, Y y Z"));
                let crop_lbl = crate::i18n::l("Crop Box", "Caja de recorte");
                if ui
                    .selectable_label(self.vr_crop_handles, crop_lbl)
                    .on_hover_text(crate::i18n::l(
                        "Show draggable 3D crop box handles directly on the volume",
                        "Mostrar asas arrastrables de la caja de recorte 3D sobre el volumen",
                    ))
                    .clicked()
                {
                    self.vr_crop_handles = !self.vr_crop_handles;
                    if !self.vr_crop_handles {
                        self.vr_crop_drag = None;
                    }
                }
                {
                    use crate::sculpt::CutSide;
                    let label = match (self.sculpt_mode, es) {
                        (Some(_), true) => "Tijeras (activas) ▾",
                        (Some(_), false) => "Scissors (on) ▾",
                        (None, true) => "Tijeras ▾",
                        (None, false) => "Scissors ▾",
                    };
                    ui.menu_button(label, |ui| {
                        ui.set_min_width(240.0);
                        for (side, en, sp) in [
                            (Some(CutSide::Inside), "Cut inside the loop", "Cortar dentro del lazo"),
                            (Some(CutSide::Outside), "Keep only inside the loop", "Conservar solo dentro del lazo"),
                            (None, "Off (drag rotates)", "Apagadas (arrastrar gira)"),
                        ] {
                            if ui.selectable_label(self.sculpt_mode == side, if es { sp } else { en }).clicked() {
                                self.sculpt_mode = side;
                                self.sculpt_lasso.clear();
                                ui.close();
                            }
                        }
                        ui.separator();
                        let mut do_keep_largest = false;
                        if ui
                            .button(crate::i18n::l("Remove Table (Keep Largest Island)", "Quitar mesa (Mantener mayor isla)"))
                            .on_hover_text(crate::i18n::l("Automatically strips disconnected CT table, headrest, and floating artifacts while keeping the patient", "Elimina automáticamente soportes de cabeza, camilla y artefactos desconectados del cuerpo"))
                            .clicked()
                        {
                            do_keep_largest = true;
                            ui.close();
                        }
                        ui.separator();
                        let vp = &mut self.viewports[vp_idx];
                        if ui
                            .add_enabled(!vp.vr_sculpt_undo.is_empty(), egui::Button::new(crate::i18n::l("Undo last cut", "Deshacer último corte")))
                            .clicked()
                        {
                            vp.vr_sculpt = vp.vr_sculpt_undo.pop();
                        }
                        if ui
                            .add_enabled(vp.vr_sculpt.is_some(), egui::Button::new(crate::i18n::l("Restore everything", "Restaurar todo")))
                            .clicked()
                        {
                            vp.vr_sculpt = None;
                            vp.vr_sculpt_undo.clear();
                        }
                        if let Some(m) = &vp.vr_sculpt {
                            let pct = 100.0 * m.cut_count() as f32 / m.data.len().max(1) as f32;
                            ui.label(
                                egui::RichText::new(crate::i18n::lf("{pct} % cut away", "{pct} % recortado", &[("pct", &format!("{:.0}", pct))]))
                                    .small(),
                            );
                        }
                        if do_keep_largest {
                            self.apply_keep_largest_island(vp_idx);
                        }
                    })
                    .response
                    .on_hover_text(crate::i18n::l("Draw a loop on the 3D view to remove what it covers, through the whole depth (Esc leaves)", "Dibuje un lazo sobre la vista 3D para quitar lo que cubre, en toda la profundidad (Esc sale)"));
                }
                ui.menu_button(crate::i18n::l("Background ▾", "Fondo ▾"), |ui| {
                    ui.set_min_width(160.0);
                    let vp = &mut self.viewports[vp_idx];
                    for (name, rgb) in [
                        (crate::i18n::l("Black", "Negro"), [0.02f32, 0.02, 0.03]),
                        (crate::i18n::l("Dark slate", "Pizarra oscuro"), [0.09, 0.11, 0.14]),
                        (crate::i18n::l("Deep navy", "Azul marino"), [0.04, 0.08, 0.18]),
                        (crate::i18n::l("White", "Blanco"), [0.95, 0.96, 0.98]),
                    ] {
                        if ui.button(name).clicked() {
                            vp.vr_bg_color = rgb;
                            ui.close();
                        }
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::l("Custom:", "Personalizado:"));
                        ui.color_edit_button_rgb(&mut vp.vr_bg_color);
                    });
                })
                .response
                .on_hover_text(crate::i18n::l("Background colour of the 3D view", "Color de fondo de la vista 3D"));
            }

            let cell_count = self.tiling.cell_count();
            if cell_count > 1 && !self.ortho_mpr_active {
                ui.separator();
                let (lbl_zoom, lbl_wl, lbl_cut) = (crate::i18n::l("Zoom", "Zoom"), crate::i18n::l("WL/WW", "NV/AV"), crate::i18n::l("Cut", "Corte"));
                ui.label(
                    egui::RichText::new(crate::i18n::l("Link", "Vincular"))
                        .size(10.5)
                        .color(theme::dim_text(ui)),
                );
                if icons::toggle_button(ui, &mut self.link_zoom, lbl_zoom)
                    .on_hover_text(crate::i18n::l("Link zoom and pan across linked viewports", "Vincular zoom y desplazamiento entre visores vinculados"))
                    .changed()
                {
                    self.ensure_default_link_pair();
                    if self.link_zoom {
                        self.align_linked_to(self.active_viewport, true, false, false);
                    }
                }
                if self.link_zoom {
                    let (lbl_same, lbl_rel, h_same, h_rel) = (crate::i18n::l("= mm", "= mm"), crate::i18n::l("Rel", "Rel"), crate::i18n::l("Same physical size (match mm/px across viewports)", "Mismo tamaño físico (igualar mm/px entre visores)"), crate::i18n::l("Preserve current zoom ratio at moment of link", "Conservar el zoom actual de cada visor al vincular"));
                    if ui
                        .selectable_label(self.link_zoom_same_size, lbl_same)
                        .on_hover_text(h_same)
                        .clicked()
                    {
                        self.link_zoom_same_size = true;
                        self.apply_same_size_zoom_from(self.active_viewport);
                    }
                    if ui
                        .selectable_label(!self.link_zoom_same_size, lbl_rel)
                        .on_hover_text(h_rel)
                        .clicked()
                    {
                        self.link_zoom_same_size = false;
                    }
                }
                if icons::toggle_button(ui, &mut self.link_wl, lbl_wl)
                    .on_hover_text(crate::i18n::l("Link window level / width: the other viewports take the active viewport's window", "Vincular nivel / ancho de ventana: los demás visores toman la ventana del visor activo"))
                    .changed()
                {
                    self.ensure_default_link_pair();
                    if self.link_wl {
                        self.align_linked_to(self.active_viewport, false, true, false);
                    }
                }
                if icons::toggle_button(ui, &mut self.link_cut, lbl_cut)
                    .on_hover_text(crate::i18n::l("Link the cut: the other viewports take the active viewport's plane, position and rotation. Ctrl+drag (Cmd on Mac) moves or turns one viewport alone, and it stays linked with that difference.", "Vincular el corte: los demás visores toman el plano, la posición y la rotación del visor activo. Ctrl+arrastrar (Cmd en Mac) mueve o gira un solo visor y queda vinculado con esa diferencia."))
                    .changed()
                {
                    self.ensure_default_link_pair();
                    if self.link_cut {
                        self.align_linked_to(self.active_viewport, false, false, true);
                    }
                }
                if cell_count > 2 {
                    ui.separator();
                    let active_g = self.viewports[self.active_viewport].link_group;
                    ui.label(
                        egui::RichText::new(crate::i18n::l("Group", "Grupo"))
                            .size(10.5)
                            .color(theme::dim_text(ui)),
                    );
                    if ui
                        .selectable_label(active_g == 0, "○")
                        .on_hover_text(crate::i18n::l("Unlink active viewport", "Desvincular el visor activo"))
                        .clicked()
                    {
                        self.viewports[self.active_viewport].link_group = 0;
                    }
                    for g in 1u8..=4 {
                        let col = Self::link_group_color(g);
                        let txt = egui::RichText::new(format!("{g}")).strong().color(col);
                        if ui
                            .selectable_label(active_g == g, txt)
                            .on_hover_text(crate::i18n::lf("Assign active viewport to link group {g}", "Asignar el visor activo al grupo {g}", &[("g", &g)]))
                            .clicked()
                        {
                            self.viewports[self.active_viewport].link_group = g;
                        }
                    }
                }
                ui.separator();
                let loaded_vps: Vec<usize> = (0..cell_count)
                    .filter(|&i| self.viewports[i].selected.is_some())
                    .collect();
                let linked_count = loaded_vps
                    .iter()
                    .filter(|&&i| self.is_viewport_linked(i))
                    .count();
                if self.compare_pick_mode
                    && (loaded_vps.len() < 2 || ui.input(|i| i.key_pressed(egui::Key::Escape)))
                {
                    self.compare_pick_mode = false;
                }
                ui.add_enabled_ui(loaded_vps.len() >= 2, |ui| {
                    if loaded_vps.len() <= 2 {
                        // Most common case (1×2): single 1-click toggle button!
                        let comparing = linked_count >= 2;
                        let lbl = if comparing {
                            crate::i18n::l("✓ Comparing", "✓ Comparando")
                        } else {
                            crate::i18n::l("🔗 Compare", "🔗 Comparar")
                        };
                        let btn = if comparing {
                            egui::Button::new(egui::RichText::new(lbl).color(Color32::WHITE))
                                .fill(theme::accent())
                        } else {
                            egui::Button::new(lbl)
                        };
                        if ui
                            .add(btn)
                            .on_hover_text(crate::i18n::l(
                                "One-click side-by-side comparison (Zoom = mm, Cut & XYZ plane alignment). Click again to unlink.",
                                "Comparación lado a lado en un clic (Zoom = mm, Corte y planos XYZ). Haz clic de nuevo para desvincular.",
                            ))
                            .clicked()
                        {
                            if comparing {
                                self.stop_compare();
                            } else {
                                self.compare_all_visible_viewports();
                            }
                        }
                    } else {
                        // 3+ viewports: interactive click-to-pick mode + 1-click Compare All!
                        let pick_lbl = if self.compare_pick_mode {
                            crate::i18n::l("✓ Done picking", "✓ Listo")
                        } else if linked_count >= 2 {
                            crate::i18n::l("🔗 Pick compare", "🔗 Elegir visores")
                        } else {
                            crate::i18n::l("🔗 Compare…", "🔗 Comparar…")
                        };
                        let pick_btn = if self.compare_pick_mode {
                            egui::Button::new(egui::RichText::new(pick_lbl).strong().color(Color32::WHITE))
                                .fill(theme::accent())
                        } else {
                            egui::Button::new(pick_lbl)
                        };
                        if ui
                            .add(pick_btn)
                            .on_hover_text(crate::i18n::l(
                                "Click this button, then click the viewports you want to compare together. Press Done or Esc when finished.",
                                "Pulsa este botón y luego haz clic en los visores que quieres comparar juntos. Pulsa Listo o Esc al terminar.",
                            ))
                            .clicked()
                        {
                            self.compare_pick_mode = !self.compare_pick_mode;
                            if self.compare_pick_mode {
                                self.message = Some(
                                    crate::i18n::l(
                                        "Click any viewports to link or unlink them for comparison (Esc when done)",
                                        "Haz clic en los visores que quieras vincular o desvincular para comparar (Esc al terminar)",
                                    )
                                    .into(),
                                );
                            }
                        }
                        if !self.compare_pick_mode {
                            let all_lbl = if linked_count == loaded_vps.len() {
                                crate::i18n::l("Unlink all", "Desvincular")
                            } else {
                                crate::i18n::l("Compare all", "Comparar todos")
                            };
                            if ui
                                .small_button(all_lbl)
                                .on_hover_text(crate::i18n::l(
                                    "Link and align every loaded viewport at once (or unlink all)",
                                    "Vincular y alinear todos los visores cargados a la vez (o desvincular)",
                                ))
                                .clicked()
                            {
                                if linked_count == loaded_vps.len() {
                                    self.stop_compare();
                                } else {
                                    self.compare_all_visible_viewports();
                                }
                            }
                        }
                    }
                });
                if ui
                    .small_button(tr.lock_3d_sync)
                    .on_hover_text(tr.lock_3d_sync_hover)
                    .clicked()
                {
                    self.lock_current_3d_alignment();
                }
            }
        });
    }
}

use super::*;

/// Creates a movable, resizable, vertically scrollable window dynamically clamped to the
/// active app viewport so it never clips off-screen on smaller or unmaximized windows.
fn responsive_window<'a>(
    title: impl Into<egui::WidgetText>,
    ctx: &egui::Context,
    preferred_w: f32,
    preferred_h: f32,
) -> egui::Window<'a> {
    let screen = ctx.content_rect();
    let max_w = (screen.width() - 24.0).max(320.0);
    let max_h = (screen.height() - 40.0).max(240.0);
    let def_w = preferred_w.min(max_w);
    let def_h = preferred_h.min(max_h);
    let pos = egui::pos2(
        (screen.center().x - def_w * 0.5).max(screen.min.x + 12.0),
        (screen.center().y - def_h * 0.5).max(screen.min.y + 12.0),
    );
    egui::Window::new(title)
        .collapsible(true)
        .resizable(true)
        .vscroll(true)
        .default_pos(pos)
        .default_size(vec2(def_w, def_h))
        .min_width(300.0_f32.min(max_w))
        .min_height(200.0_f32.min(max_h))
        .max_size(vec2(max_w, max_h))
        .constrain_to(screen)
}

impl ViewerApp {
    /// Modal confirmation dialog when the user forces 3D / Orthogonal MPR on a non-3D-capable series.
    pub(super) fn draw_force_mpr_modal(&mut self, ctx: &egui::Context) {
        let Some(req) = self.pending_force_mpr else {
            return;
        };
        let tr = crate::i18n::tr(self.lang);
        let mut open = true;
        let mut decision: Option<bool> = None;

        egui::Window::new(tr.force_3d_title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(egui::RichText::new(tr.force_3d_headline).strong());
                ui.add_space(6.0);
                if let Some(err) = self.volume_errors.get(&req.key) {
                    ui.colored_label(crate::ui::theme::warn_color(ui), err.reason());
                    ui.add_space(6.0);
                }
                ui.label(tr.force_3d_body);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(egui::RichText::new(tr.force_3d_yes).strong())
                        .clicked()
                    {
                        decision = Some(true);
                    }
                    if ui.button(tr.force_3d_no).clicked() {
                        decision = Some(false);
                    }
                });
            });

        if !open && decision.is_none() {
            decision = Some(false);
        }

        if let Some(yes) = decision {
            self.pending_force_mpr = None;
            if yes {
                self.forced_mpr_series.insert(req.key);
                self.viewports[req.vp_idx].selected = Some(req.key);
                self.pending_mpr_activate = Some((req.vp_idx, req.key, req.ortho));
            }
        }
    }

    pub(crate) fn start_update_check(&mut self, open_modal: bool, ctx: &egui::Context) {
        if open_modal {
            self.show_update_modal = true;
        }
        if self.update_rx.is_some() || self.install_rx.is_some() {
            return;
        }
        self.update_status = crate::updater::UpdateStatus::Checking;
        let ctx_clone = ctx.clone();
        self.update_rx = Some(crate::updater::spawn_check(move || {
            ctx_clone.request_repaint();
        }));
    }

    pub(super) fn draw_update_modal(&mut self, ctx: &egui::Context) {
        if !self.show_update_modal {
            return;
        }
        let tr = crate::i18n::tr(self.lang);
        let mut open = true;
        let status = self.update_status.clone();
        let mut action_check = false;
        let mut action_install: Option<(String, Option<String>, Option<String>, String)> = None;
        let mut action_restart = false;

        egui::Window::new(tr.updates_title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.set_max_width(460.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{}: v{}",
                        tr.current_version,
                        env!("CARGO_PKG_VERSION")
                    ))
                    .monospace()
                    .color(crate::ui::theme::dim_text(ui)),
                );
                ui.add_space(6.0);

                match &status {
                    crate::updater::UpdateStatus::Idle
                    | crate::updater::UpdateStatus::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr.checking_updates);
                        });
                    }
                    crate::updater::UpdateStatus::UpToDate(v) => {
                        ui.label(
                            egui::RichText::new(format!("{} (v{v}).", tr.up_to_date))
                                .strong()
                                .color(crate::ui::theme::ok_color(ui)),
                        );
                        ui.add_space(8.0);
                        if ui.button(tr.check_again).clicked() {
                            action_check = true;
                        }
                    }
                    crate::updater::UpdateStatus::Available(info) => {
                        ui.label(
                            egui::RichText::new(format!("{}: {}", tr.new_version, info.tag_name))
                                .strong()
                                .color(crate::ui::theme::accent()),
                        );
                        if !info.notes.trim().is_empty() {
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .max_height(160.0)
                                .show(ui, |ui| {
                                    ui.label(info.notes.trim());
                                });
                        }
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if let Some(url) = &info.download_url
                                && ui
                                    .button(egui::RichText::new(tr.download_install).strong())
                                    .clicked()
                                {
                                    action_install = Some((
                                        url.clone(),
                                        info.asset_name.clone(),
                                        info.sha256sums_url.clone(),
                                        info.tag_name.clone(),
                                    ));
                                }
                            ui.hyperlink_to(tr.open_github, &info.html_url);
                        });
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(crate::i18n::l("Note: Release binaries are unsigned; integrity is verified via SHA256SUMS.", "Nota: los ejecutables publicados no están firmados; su integridad se verifica con SHA256SUMS."))
                            .small()
                            .color(crate::ui::theme::dim_text(ui)),
                        );
                    }
                    crate::updater::UpdateStatus::Installing => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr.installing_update);
                        });
                    }
                    crate::updater::UpdateStatus::Installed(tag) => {
                        ui.label(
                            egui::RichText::new(crate::i18n::lf("SekhmetX {tag} installed! Restart to launch the new version.", "SekhmetX {tag} instalado. Reinicie para abrir la nueva versión.", &[("tag", &tag)]))
                            .strong()
                            .color(crate::ui::theme::ok_color(ui)),
                        );
                        ui.add_space(10.0);
                        if ui
                            .button(egui::RichText::new(tr.restart_sekhmetx).strong())
                            .clicked()
                        {
                            action_restart = true;
                        }
                    }
                    crate::updater::UpdateStatus::Error(err) => {
                        ui.label(
                            egui::RichText::new(crate::i18n::lf("Update check failed: {err}", "No se pudo buscar actualizaciones: {err}", &[("err", &err)]))
                            .color(crate::ui::theme::error_color(ui)),
                        );
                        ui.add_space(8.0);
                        if ui.button(tr.retry).clicked() {
                            action_check = true;
                        }
                    }
                }
                ui.add_space(8.0);
                ui.separator();
                if ui
                    .checkbox(
                        &mut self.check_updates_on_startup,
                        crate::i18n::l("Check for updates on startup", "Buscar actualizaciones al iniciar"),
                    )
                    .changed()
                    && let Some(ref db) = self.db {
                        crate::settings::AppSettings::new(db).set_check_updates_on_startup(self.check_updates_on_startup);
                    }
            });

        if !open {
            self.show_update_modal = false;
        }
        if action_check {
            self.start_update_check(true, ctx);
        }
        if let Some((url, asset_name, sha256sums_url, tag)) = action_install {
            self.update_status = crate::updater::UpdateStatus::Installing;
            let ctx_clone = ctx.clone();
            self.install_rx = Some(crate::updater::spawn_install(
                url,
                asset_name,
                sha256sums_url,
                tag,
                move || {
                    ctx_clone.request_repaint();
                },
            ));
        }
        if action_restart
            && let Err(e) = crate::updater::restart_application() {
                self.update_status = crate::updater::UpdateStatus::Error(format!("{e:#}"));
            }
    }

    pub(super) fn draw_crash_modal(&mut self, ctx: &egui::Context) {
        if !self.show_crash_modal {
            return;
        }
        let mut open = true;
        let title = crate::i18n::l("Previous Crash Log", "Registro de Fallo Anterior");
        responsive_window(title, ctx, 540.0, 440.0)
            .open(&mut open)
            .show(ctx, |ui| {
                let desc = crate::i18n::l("SekhmetX closed unexpectedly on the previous run. Save the crash log to inspect or share it; it will be deleted automatically afterward.", "SekhmetX se cerró inesperadamente en la sesión anterior. Puede guardar el registro para diagnosticarlo; luego se eliminará automáticamente.");
                ui.label(desc);
                ui.add_space(6.0);
                if let Some(log_text) = crate::crash_log::read_log() {
                    let scrubbed = crate::crash_log::prepared_public_report(&log_text);
                    egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                        ui.monospace(scrubbed);
                    });
                    ui.add_space(4.0);
                    let pub_warn = crate::i18n::l("Notice: submitting on GitHub makes the exact text above public.", "Aviso: si envía el reporte en GitHub, el texto de arriba será público.");
                    ui.colored_label(crate::ui::theme::warn_color(ui), pub_warn);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let tr = crate::i18n::tr(self.lang);
                    if self.crash_report_opt_in && ui.button(tr.crash_report_github).clicked() {
                        if let Some(text) = crate::crash_log::read_log() {
                            let url = crate::crash_log::github_issue_url(&text);
                            ctx.open_url(egui::OpenUrl::new_tab(url));
                        }
                        crate::crash_log::delete_log();
                        self.previous_crash_pending = false;
                        self.show_crash_modal = false;
                    }
                    let save_lbl = crate::i18n::l("Save Crash Log & Delete…", "Guardar Registro y Eliminar…");
                    if ui.button(save_lbl).clicked()
                        && let Some(dest) = rfd::FileDialog::new()
                            .set_file_name("sekhmetx-crash.log")
                            .save_file()
                        {
                            if let Some(text) = crate::crash_log::read_log() {
                                let _ = std::fs::write(dest, text);
                            }
                            crate::crash_log::delete_log();
                            self.previous_crash_pending = false;
                            self.show_crash_modal = false;
                        }
                    let dismiss_lbl = crate::i18n::l("Dismiss & Delete", "Descartar y Eliminar");
                    if ui.button(dismiss_lbl).clicked() {
                        crate::crash_log::delete_log();
                        self.previous_crash_pending = false;
                        self.show_crash_modal = false;
                    }
                });
            });
        if !open {
            self.show_crash_modal = false;
        }
    }

    pub(super) fn draw_settings_modal(&mut self, ctx: &egui::Context) {
        if !self.show_settings_modal {
            return;
        }
        let tr = crate::i18n::tr(self.lang);
        let mut open = true;
        responsive_window(tr.settings_title, ctx, 580.0, 640.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr.settings_language);
                    self.language_picker(ui);
                });

                ui.horizontal(|ui| {
                    let (theme_lbl, lbl_dark, lbl_light, lbl_sys) = (crate::i18n::l("Theme:", "Tema:"), crate::i18n::l("Dark", "Oscuro"), crate::i18n::l("Light", "Claro"), crate::i18n::l("System", "Sistema"));
                    ui.label(theme_lbl);
                    for (mode, lbl) in [
                        (super::ThemeMode::Dark, lbl_dark),
                        (super::ThemeMode::Oled, "OLED"),
                        (super::ThemeMode::Light, lbl_light),
                        (super::ThemeMode::System, lbl_sys),
                    ] {
                        if crate::ui::icons::choice(ui, self.theme_mode == mode, lbl).clicked() {
                            self.theme_mode = mode;
                            mode.apply(ctx);
                            if let Some(ref db) = self.db {
                                let _ = db.set_setting("theme_mode", mode.as_str());
                            }
                        }
                    }
                });
                self.draw_accent_settings(ui, ctx);

                crate::ui::icons::section_title(ui, tr.settings_studies_folder);
                ui.horizontal(|ui| {
                    let cur = crate::db::managed_studies_dir();
                    crate::ui::icons::path_box(ui, &cur.display().to_string());
                    if ui.button(tr.choose_folder).clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        self.select_studies_folder(dir);
                    }
                    if ui.button(tr.settings_reset_default).clicked() {
                        if let Some(ref db) = self.db {
                            crate::settings::AppSettings::new(db).set_custom_studies_dir(None);
                        }
                        crate::db::set_custom_studies_dir(None);
                    }
                });

                crate::ui::icons::section_title(
                    ui,
                    crate::i18n::l(
                        "Additional Library Storage Locations",
                        "Ubicaciones Adicionales de Biblioteca",
                    ),
                );
                let mut remove_storage_idx: Option<usize> = None;
                for (idx, dir) in self.extra_storage_dirs.iter().enumerate() {
                    ui.horizontal(|ui| {
                        crate::ui::icons::path_box(ui, &dir.display().to_string());
                        if ui.small_button("✕").clicked() {
                            remove_storage_idx = Some(idx);
                        }
                    });
                }
                if let Some(idx) = remove_storage_idx {
                    self.extra_storage_dirs.remove(idx);
                    if let Some(ref db) = self.db {
                        crate::settings::AppSettings::new(db)
                            .set_extra_storage_dirs(&self.extra_storage_dirs);
                    }
                }
                ui.horizontal(|ui| {
                    if ui
                        .button(crate::i18n::l("+ Add Storage Folder…", "+ Añadir carpeta…"))
                        .clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        if !self.extra_storage_dirs.contains(&dir) {
                            self.extra_storage_dirs.push(dir.clone());
                            if let Some(ref db) = self.db {
                                crate::settings::AppSettings::new(db)
                                    .set_extra_storage_dirs(&self.extra_storage_dirs);
                            }
                        }
                        self.start_scan(vec![dir]);
                    }
                    if !self.extra_storage_dirs.is_empty()
                        && ui
                            .button(crate::i18n::l(
                                "Rescan Extra Locations",
                                "Reescanear ubicaciones",
                            ))
                            .clicked()
                    {
                        let dirs: Vec<PathBuf> = self
                            .extra_storage_dirs
                            .iter()
                            .filter(|p| p.exists())
                            .cloned()
                            .collect();
                        if !dirs.is_empty() {
                            self.start_scan(dirs);
                        }
                    }
                });

                crate::ui::icons::section_title(ui, tr.settings_on_open);
                ui.horizontal(|ui| {
                    ui.label(tr.settings_add_to_db);
                    for (policy, label) in [
                        (crate::db::CopyToLibraryPolicy::Ask, tr.settings_policy_ask),
                        (crate::db::CopyToLibraryPolicy::Always, tr.settings_policy_always),
                        (crate::db::CopyToLibraryPolicy::Never, tr.settings_policy_never),
                    ] {
                        if crate::ui::icons::choice(ui, self.copy_policy == policy, label).clicked() {
                            self.set_copy_policy(policy);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr.settings_storage_format);
                    if crate::ui::icons::choice(ui, !self.study_storage_zip, tr.settings_format_unzip)
                        .clicked()
                    {
                        self.study_storage_zip = false;
                        if let Some(ref db) = self.db {
                            crate::settings::AppSettings::new(db).set_study_storage_zip(false);
                        }
                    }
                    if crate::ui::icons::choice(ui, self.study_storage_zip, tr.settings_format_zip)
                        .clicked()
                    {
                        self.study_storage_zip = true;
                        if let Some(ref db) = self.db {
                            crate::settings::AppSettings::new(db).set_study_storage_zip(true);
                        }
                    }
                });

                ui.separator();
                let auto_zip_lbl = crate::i18n::l("Auto-rename opened .zip files (Patient - ID - Study - Date.zip)", "Renombrar automáticamente archivos .zip al abrirlos (Paciente - ID - Estudio - Fecha.zip)");
                if ui.checkbox(&mut self.auto_rename_zips, auto_zip_lbl).changed()
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db)
                        .set_auto_rename_zips(self.auto_rename_zips);
                }
                let loupe_lbl = crate::i18n::l(
                    "Magnifier while placing measurements (hold Alt to preview it)",
                    "Lupa al colocar mediciones (mantenga Alt para verla)",
                );
                if ui.checkbox(&mut self.loupe_enabled, loupe_lbl).changed()
                    && let Some(ref db) = self.db
                {
                    let _ = db.set_setting("loupe", if self.loupe_enabled { "1" } else { "0" });
                }
                // Ruthos's magnification estimate (off by default: values then differ from Horos).
                let mut magnif = crate::scale_basis::magnification_correction();
                if ui
                    .checkbox(
                        &mut magnif,
                        crate::i18n::l(
                            "Correct radiograph lengths for magnification (estimated)",
                            "Corregir longitudes en radiografías por magnificación (estimada)",
                        ),
                    )
                    .on_hover_text(crate::i18n::l(
                        "On radiographs that state their Estimated Radiographic Magnification Factor, lengths are divided by it, giving the size in the patient rather than at the detector; values are marked ≈ and differ from Horos's",
                        "En radiografías que indican su factor de magnificación radiográfica estimada, las longitudes se dividen por él, dando el tamaño en el paciente y no en el detector; los valores se marcan con ≈ y difieren de los de Horos",
                    ))
                    .changed()
                {
                    crate::scale_basis::set_magnification_correction(magnif);
                    if let Some(ref db) = self.db {
                        let _ = db.set_setting("magnification_correction", if magnif { "1" } else { "0" });
                    }
                    // Images are read again with the new spacing.
                    self.cache.clear();
                    self.loader.reset();
                }
                let prec_meas_lbl = crate::i18n::l(
                    "Precise mouse for measurements (reduced sensitivity)",
                    "Ratón preciso para mediciones (sensibilidad reducida)",
                );
                if ui
                    .checkbox(&mut self.precise_mouse_for_measuring, prec_meas_lbl)
                    .changed()
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db)
                        .set_precise_mouse_for_measuring(self.precise_mouse_for_measuring);
                }
                let prec_zoom_lbl = crate::i18n::l(
                    "Precise mouse for zoom (reduced sensitivity)",
                    "Ratón preciso para zoom (sensibilidad reducida)",
                );
                if ui
                    .checkbox(&mut self.precise_mouse_for_zoom, prec_zoom_lbl)
                    .changed()
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db)
                        .set_precise_mouse_for_zoom(self.precise_mouse_for_zoom);
                }
                let show_roi_lbl = crate::i18n::l(
                    "Show ROI labels on images",
                    "Mostrar etiquetas de ROI en las imágenes",
                );
                if ui.checkbox(&mut self.show_roi_labels, show_roi_lbl).changed()
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db)
                        .set_show_roi_labels(self.show_roi_labels);
                }
                if self.show_roi_labels {
                    let only_sel_lbl = crate::i18n::l(
                        "Only show label of selected ROI",
                        "Mostrar etiqueta solo del ROI seleccionado",
                    );
                    if ui
                        .checkbox(&mut self.roi_labels_only_when_selected, only_sel_lbl)
                        .changed()
                        && let Some(ref db) = self.db
                    {
                        crate::settings::AppSettings::new(db)
                            .set_roi_labels_only_when_selected(self.roi_labels_only_when_selected);
                    }
                }
                let prev_lbl = crate::i18n::l(
                    "Show \"Previous\" badge on older studies",
                    "Mostrar aviso \"Previo\" en estudios anteriores",
                );
                if ui
                    .checkbox(&mut self.show_previous_exam_label, prev_lbl)
                    .changed()
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db)
                        .set_show_previous_exam_label(self.show_previous_exam_label);
                }
                let prev_lone_lbl = crate::i18n::l(
                    "Colour single viewport when showing a previous study",
                    "Colorear el visor único al mostrar un estudio previo",
                );
                if ui
                    .checkbox(&mut self.previous_exam_colours_lone_window, prev_lone_lbl)
                    .changed()
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db)
                        .set_previous_exam_colours_lone_window(
                            self.previous_exam_colours_lone_window,
                        );
                }
                ui.separator();
                self.draw_watch_settings(ui);
                ui.add_space(4.0);
                ui.separator();
                ui.label(
                    egui::RichText::new(crate::i18n::l("Custom Window / Level Presets", "Preajustes personalizados de Ventana / Nivel"))
                    .strong(),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_preset_name)
                            .desired_width(110.0)
                            .hint_text(crate::i18n::l("Name", "Nombre")),
                    );
                    ui.label("WL:");
                    ui.add(egui::DragValue::new(&mut self.new_preset_wl).speed(1.0));
                    ui.label("WW:");
                    ui.add(egui::DragValue::new(&mut self.new_preset_ww).speed(1.0).range(1.0..=100_000.0));
                    if ui.small_button(crate::i18n::l("Add", "Agregar")).clicked() {
                        let name = self.new_preset_name.trim().to_string();
                        if !name.is_empty() && self.new_preset_ww > 0.0 {
                            self.custom_presets.push(crate::settings::CustomPreset {
                                name,
                                level: self.new_preset_wl,
                                width: self.new_preset_ww,
                            });
                            self.new_preset_name.clear();
                            if let Some(ref db) = self.db {
                                crate::settings::AppSettings::new(db)
                                    .set_custom_presets(&self.custom_presets);
                            }
                        }
                    }
                });
                let mut remove_idx: Option<usize> = None;
                for (pi, cp) in self.custom_presets.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("★ {}  (WL {:.0} / WW {:.0})", cp.name, cp.level, cp.width));
                        if ui.small_button("×").clicked() {
                            remove_idx = Some(pi);
                        }
                    });
                }
                if let Some(ri) = remove_idx {
                    self.custom_presets.remove(ri);
                    if let Some(ref db) = self.db {
                        crate::settings::AppSettings::new(db)
                            .set_custom_presets(&self.custom_presets);
                    }
                }

                ui.separator();
                ui.label(
                    egui::RichText::new(crate::i18n::l("Hanging Protocols (layout by modality)", "Protocolos de Colgado (diseño por modalidad)"))
                    .strong(),
                );
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("hp_mod_combo")
                        .selected_text(&self.new_hp_modality)
                        .width(64.0)
                        .show_ui(ui, |ui| {
                            for m in ["CT", "MR", "PT", "US", "DX", "CR"] {
                                ui.selectable_value(&mut self.new_hp_modality, m.to_string(), m);
                            }
                        });
                    ui.add(egui::DragValue::new(&mut self.new_hp_rows).range(1..=4).prefix("R:"));
                    ui.add(egui::DragValue::new(&mut self.new_hp_cols).range(1..=4).prefix("C:"));
                    ui.checkbox(&mut self.new_hp_auto_mpr, "MPR");
                    if ui.small_button(crate::i18n::l("Add", "Agregar")).clicked() {
                        let proto = crate::settings::HangingProtocol {
                            modality: self.new_hp_modality.clone(),
                            rows: self.new_hp_rows,
                            cols: self.new_hp_cols,
                            auto_mpr: self.new_hp_auto_mpr,
                        };
                        self.hanging_protocols.retain(|p| p.modality != proto.modality);
                        self.hanging_protocols.push(proto);
                        if let Some(ref db) = self.db {
                            crate::settings::AppSettings::new(db)
                                .set_hanging_protocols(&self.hanging_protocols);
                        }
                    }
                });
                let mut remove_hp: Option<usize> = None;
                for (hi, hp) in self.hanging_protocols.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{}: {}×{}{}",
                            hp.modality,
                            hp.rows,
                            hp.cols,
                            if hp.auto_mpr { " · MPR" } else { "" }
                        ));
                        if ui.small_button("×").clicked() {
                            remove_hp = Some(hi);
                        }
                    });
                }
                if let Some(hi) = remove_hp {
                    self.hanging_protocols.remove(hi);
                    if let Some(ref db) = self.db {
                        crate::settings::AppSettings::new(db)
                            .set_hanging_protocols(&self.hanging_protocols);
                    }
                }
                if ui
                    .checkbox(
                        &mut self.smart_hanging_enabled,
                        crate::i18n::l(
                            "Smart Hanging: auto-arrange multi-phase CT, Brain MR, & CT kernels",
                            "Colgamiento Inteligente: auto-ordenar TC multifase, RM cerebro y filtros TC",
                        ),
                    )
                    .changed()
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db)
                        .set_smart_hanging_enabled(self.smart_hanging_enabled);
                }

                let es_s = self.lang == crate::i18n::Lang::Es;
                ui.collapsing(
                    crate::i18n::l("Report template (Key Images)", "Plantilla de informe (Key Images)"),
                    |ui| {
                        let resp = ui.add(
                            egui::TextEdit::multiline(&mut self.report_template)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY)
                                .hint_text(crate::i18n::l("CLINICAL HISTORY:\nTECHNIQUE:\nFINDINGS:\nIMPRESSION:", "ANTECEDENTES:\nTÉCNICA:\nHALLAZGOS:\nIMPRESIÓN:")),
                        );
                        if resp.changed()
                            && let Some(ref db) = self.db
                        {
                            crate::settings::AppSettings::new(db)
                                .set_report_template(&self.report_template);
                        }
                        if ui
                            .small_button(crate::i18n::l("Insert standard template", "Insertar plantilla estándar"))
                            .clicked()
                        {
                            self.report_template = crate::i18n::l("CLINICAL HISTORY:\n\nTECHNIQUE:\n\nFINDINGS:\n\nIMPRESSION:\n", "ANTECEDENTES:\n\nTÉCNICA:\n\nHALLAZGOS:\n\nIMPRESIÓN:\n").to_string();
                            if let Some(ref db) = self.db {
                                crate::settings::AppSettings::new(db)
                                    .set_report_template(&self.report_template);
                            }
                        }
                    },
                );

                ui.collapsing(
                    crate::i18n::l("Custom keyboard shortcuts", "Atajos de teclado personalizados"),
                    |ui| {
                        let mut changed = false;
                        for (id, lbl_en, lbl_es, def_key) in [
                            ("wl", "Window / Level", "Ventana / Nivel", "W"),
                            ("scroll", "Scroll", "Desplazar", "Z"),
                            ("pan", "Pan", "Mover", "X"),
                            ("zoom", "Zoom", "Zoom", "Q"),
                            ("length", "Length ROI", "Medir longitud", "L"),
                            ("oval", "Oval ROI", "ROI ovalada", "E"),
                            ("reset", "Reset View", "Restablecer vista", "R"),
                            ("key_image", "Toggle Key Image", "Marcar imagen clave", "K"),
                            ("pacs", "PACS / DICOMweb", "PACS / DICOMweb", "N"),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(if es_s { lbl_es } else { lbl_en });
                                let mut val = self
                                    .custom_shortcuts
                                    .get(id)
                                    .cloned()
                                    .unwrap_or_default();
                                let edit = ui.add(
                                    egui::TextEdit::singleline(&mut val)
                                        .desired_width(48.0)
                                        .hint_text(def_key),
                                );
                                if edit.changed() {
                                    let trimmed = val.trim().to_ascii_uppercase();
                                    if trimmed.is_empty() {
                                        self.custom_shortcuts.remove(id);
                                    } else {
                                        self.custom_shortcuts.insert(id.to_string(), trimmed);
                                    }
                                    changed = true;
                                }
                            });
                        }
                        if ui
                            .small_button(crate::i18n::l("Reset default shortcuts", "Restablecer atajos por defecto"))
                            .clicked()
                        {
                            self.custom_shortcuts.clear();
                            changed = true;
                        }
                        if changed
                            && let Some(ref db) = self.db
                        {
                            crate::settings::AppSettings::new(db)
                                .set_custom_shortcuts(&self.custom_shortcuts);
                        }
                    },
                );

                ui.collapsing(
                    crate::i18n::l(
                        "Mouse Buttons & PACS Profiles",
                        "Botones del ratón y perfiles PACS",
                    ),
                    |ui| {
                        ui.small(crate::i18n::l(
                            "Switch mouse bindings to match your hospital PACS workstation. ROI drawing tools always keep Left-drag.",
                            "Cambia los botones del ratón para igualar tu estación PACS. Las herramientas de ROI siempre mantienen el arrastre izquierdo.",
                        ));
                        let mut mouse_changed = false;
                        ui.horizontal_wrapped(|ui| {
                            for preset in crate::settings::MousePreset::BUILTIN {
                                if crate::ui::icons::choice(
                                    ui,
                                    self.mouse_bindings.preset == preset,
                                    preset.label(),
                                )
                                .clicked()
                                {
                                    let inv = self.mouse_bindings.invert_wheel;
                                    self.mouse_bindings =
                                        crate::settings::MouseBindings::from_preset(preset);
                                    self.mouse_bindings.invert_wheel = inv;
                                    mouse_changed = true;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        let mut draw_btn_combo =
                            |ui: &mut egui::Ui,
                             id_salt: &str,
                             label: &str,
                             val: &mut crate::settings::MouseButtonAction| {
                                ui.horizontal(|ui| {
                                    ui.label(label);
                                    let before = *val;
                                    egui::ComboBox::from_id_salt(id_salt)
                                        .selected_text(val.label())
                                        .width(170.0)
                                        .show_ui(ui, |ui| {
                                            for opt in crate::settings::MouseButtonAction::ALL {
                                                ui.selectable_value(val, opt, opt.label());
                                            }
                                        });
                                    if *val != before {
                                        mouse_changed = true;
                                    }
                                });
                            };
                        let mut left = self.mouse_bindings.left_drag;
                        let mut right = self.mouse_bindings.right_drag;
                        let mut middle = self.mouse_bindings.middle_drag;
                        let mut side_back = self.mouse_bindings.side_back_drag;
                        let mut side_fwd = self.mouse_bindings.side_forward_drag;
                        draw_btn_combo(
                            ui,
                            "mouse_left_drag",
                            crate::i18n::l("Left drag:", "Arrastre izq.:"),
                            &mut left,
                        );
                        draw_btn_combo(
                            ui,
                            "mouse_right_drag",
                            crate::i18n::l("Right drag:", "Arrastre der.:"),
                            &mut right,
                        );
                        draw_btn_combo(
                            ui,
                            "mouse_middle_drag",
                            crate::i18n::l("Middle drag:", "Arrastre central:"),
                            &mut middle,
                        );
                        draw_btn_combo(
                            ui,
                            "mouse_side_back",
                            crate::i18n::l("Side Back (Btn 4):", "Botón lateral atrás:"),
                            &mut side_back,
                        );
                        draw_btn_combo(
                            ui,
                            "mouse_side_fwd",
                            crate::i18n::l("Side Forward (Btn 5):", "Botón lateral adelante:"),
                            &mut side_fwd,
                        );
                        if left != self.mouse_bindings.left_drag
                            || right != self.mouse_bindings.right_drag
                            || middle != self.mouse_bindings.middle_drag
                            || side_back != self.mouse_bindings.side_back_drag
                            || side_fwd != self.mouse_bindings.side_forward_drag
                        {
                            self.mouse_bindings.left_drag = left;
                            self.mouse_bindings.right_drag = right;
                            self.mouse_bindings.middle_drag = middle;
                            self.mouse_bindings.side_back_drag = side_back;
                            self.mouse_bindings.side_forward_drag = side_fwd;
                            self.mouse_bindings.preset = crate::settings::MousePreset::Custom;
                        }
                        ui.horizontal(|ui| {
                            ui.label(crate::i18n::l("Scroll wheel:", "Rueda del ratón:"));
                            let before = self.mouse_bindings.wheel;
                            egui::ComboBox::from_id_salt("mouse_wheel_act")
                                .selected_text(self.mouse_bindings.wheel.label())
                                .width(170.0)
                                .show_ui(ui, |ui| {
                                    for opt in crate::settings::ScrollWheelAction::ALL {
                                        ui.selectable_value(
                                            &mut self.mouse_bindings.wheel,
                                            opt,
                                            opt.label(),
                                        );
                                    }
                                });
                            if self.mouse_bindings.wheel != before {
                                self.mouse_bindings.preset = crate::settings::MousePreset::Custom;
                                mouse_changed = true;
                            }
                        });
                        if ui
                            .checkbox(
                                &mut self.mouse_bindings.invert_wheel,
                                crate::i18n::l(
                                    "Invert scroll wheel direction",
                                    "Invertir dirección de la rueda",
                                ),
                            )
                            .changed()
                        {
                            mouse_changed = true;
                        }
                        if mouse_changed
                            && let Some(ref db) = self.db
                        {
                            crate::settings::AppSettings::new(db)
                                .set_mouse_bindings(&self.mouse_bindings);
                        }
                    },
                );

                ui.collapsing(
                    crate::i18n::l(
                        "Automatic Prior-Study Prefetch (PACS / DICOMweb)",
                        "Precarga Automática de Estudios Previos (PACS / DICOMweb)",
                    ),
                    |ui| {
                        ui.small(crate::i18n::l(
                            "When opening a study, automatically check configured PACS / DICOMweb servers for this patient's prior exams.",
                            "Al abrir un estudio, busca automáticamente estudios previos del paciente en los servidores PACS / DICOMweb configurados.",
                        ));
                        let mut pf_changed = false;
                        pf_changed |= ui
                            .checkbox(
                                &mut self.pacs_prefetch.enabled,
                                crate::i18n::l(
                                    "Auto-query PACS / DICOMweb for prior studies",
                                    "Buscar automáticamente estudios previos en PACS / DICOMweb",
                                ),
                            )
                            .changed();
                        ui.add_enabled_ui(self.pacs_prefetch.enabled, |ui| {
                            pf_changed |= ui
                                .checkbox(
                                    &mut self.pacs_prefetch.auto_retrieve,
                                    crate::i18n::l(
                                        "Automatically retrieve priors into local library",
                                        "Descargar automáticamente previos a la biblioteca local",
                                    ),
                                )
                                .changed();
                            pf_changed |= ui
                                .checkbox(
                                    &mut self.pacs_prefetch.same_modality_only,
                                    crate::i18n::l(
                                        "Match same modality only (e.g. CT with CT)",
                                        "Solo misma modalidad (p. ej. TC con TC)",
                                    ),
                                )
                                .changed();
                            ui.horizontal(|ui| {
                                ui.label(crate::i18n::l(
                                    "Max priors to prefetch:",
                                    "Máx. estudios previos:",
                                ));
                                pf_changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut self.pacs_prefetch.max_priors)
                                            .range(1..=10),
                                    )
                                    .changed();
                            });
                        });
                        if pf_changed
                            && let Some(ref db) = self.db
                        {
                            crate::settings::AppSettings::new(db)
                                .set_pacs_prefetch(&self.pacs_prefetch);
                        }
                    },
                );

                let (upd_hdr, lbl_auto, lbl_manual, lbl_check_now) = (crate::i18n::l("Updates", "Actualizaciones"), crate::i18n::l("Check on startup", "Buscar al iniciar"), crate::i18n::l("Manual only", "Solo manual"), crate::i18n::l("Check now", "Buscar ahora"));
                crate::ui::icons::section_title(ui, upd_hdr);
                ui.horizontal(|ui| {
                    if crate::ui::icons::choice(ui, self.check_updates_on_startup, lbl_auto)
                        .clicked()
                    {
                        self.check_updates_on_startup = true;
                        if let Some(ref db) = self.db {
                            crate::settings::AppSettings::new(db).set_check_updates_on_startup(true);
                        }
                    }
                    if crate::ui::icons::choice(ui, !self.check_updates_on_startup, lbl_manual)
                        .clicked()
                    {
                        self.check_updates_on_startup = false;
                        if let Some(ref db) = self.db {
                            crate::settings::AppSettings::new(db).set_check_updates_on_startup(false);
                        }
                    }
                    ui.separator();
                    let checking_or_installing = matches!(
                        self.update_status,
                        crate::updater::UpdateStatus::Checking
                            | crate::updater::UpdateStatus::Installing
                    );
                    if ui
                        .add_enabled(!checking_or_installing, egui::Button::new(lbl_check_now))
                        .clicked()
                    {
                        self.show_update_modal = true;
                        self.start_update_check(true, ctx);
                    }
                });
                match &self.update_status {
                    crate::updater::UpdateStatus::Available(info) => {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                crate::ui::theme::ok_color(ui),
                                crate::i18n::lf("{v0} available", "{v0} disponible", &[("v0", &info.tag_name)]),
                            );
                            if ui
                                .small_button(crate::i18n::l("Install…", "Instalar…"))
                                .clicked()
                            {
                                self.show_update_modal = true;
                            }
                        });
                    }
                    crate::updater::UpdateStatus::Installed(tag) => {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                crate::ui::theme::ok_color(ui),
                                crate::i18n::lf("{tag} installed", "{tag} instalada", &[("tag", &tag)]),
                            );
                            if ui
                                .small_button(crate::i18n::l("Restart…", "Reiniciar…"))
                                .clicked()
                            {
                                self.show_update_modal = true;
                            }
                        });
                    }
                    crate::updater::UpdateStatus::UpToDate(tag) => {
                        ui.small(crate::i18n::lf("Up to date: v{v0} ({tag})", "Al día: v{v0} ({tag})", &[("v0", &env!("CARGO_PKG_VERSION")), ("tag", &tag)]));
                    }
                    crate::updater::UpdateStatus::Checking => {
                        ui.small(crate::i18n::l("Checking GitHub for updates…", "Buscando actualizaciones en GitHub…"));
                    }
                    crate::updater::UpdateStatus::Installing => {
                        ui.small(crate::i18n::l("Downloading and installing update…", "Descargando e instalando la actualización…"));
                    }
                    crate::updater::UpdateStatus::Error(err) => {
                        ui.colored_label(crate::ui::theme::error_color(ui), err);
                    }
                    crate::updater::UpdateStatus::Idle => {
                        ui.small(format!("v{}", env!("CARGO_PKG_VERSION")));
                    }
                }
                ui.add_space(4.0);

                let crash_opt_lbl = crate::i18n::l("Enable crash reporting (user-reviewed before submit)", "Permitir reportes de fallos (revisados antes de enviar)");
                if ui
                    .checkbox(&mut self.crash_report_opt_in, crash_opt_lbl)
                    .changed()
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db)
                        .set_crash_report_opt_in(self.crash_report_opt_in);
                }

                let data_lbl = crate::i18n::l("Local data (database and logs)", "Datos locales (base de datos y registros)");
                crate::ui::icons::section_title(ui, data_lbl);
                let data_dir = crate::crash_log::app_data_dir();
                crate::ui::icons::path_box(ui, &data_dir.display().to_string());
                ui.horizontal(|ui| {
                    let open_lbl = crate::i18n::l("Open folder", "Abrir carpeta");
                    if ui.button(open_lbl).clicked() {
                        open_in_file_manager(&data_dir);
                    }
                    let del_lbl = crate::i18n::l("Delete all local data…", "Eliminar todos los datos locales…");
                    if ui.button(del_lbl).clicked() {
                        self.confirm_delete_local_data = true;
                    }
                    let notice_lbl = crate::i18n::l("Safety & privacy notice…", "Aviso de seguridad y privacidad…");
                    if ui.button(notice_lbl).clicked() {
                        self.show_first_run_notice = true;
                    }
                });
                if self.confirm_delete_local_data {
                    ui.add_space(4.0);
                    let confirm_msg = crate::i18n::l("Delete the database, managed studies and logs?", "¿Eliminar la base de datos, los estudios administrados y los registros?");
                    ui.colored_label(crate::ui::theme::error_color(ui), confirm_msg);
                    ui.horizontal(|ui| {
                        let yes_lbl = crate::i18n::l("Confirm delete", "Confirmar eliminación");
                        if ui.button(yes_lbl).clicked() {
                            self.confirm_delete_local_data = false;
                            let _ = self.db.take();
                            self.index = None;
                            if data_dir.exists() {
                                let _ = trash::delete(&data_dir);
                            }
                            let _ = std::fs::create_dir_all(&data_dir);
                            self.db = crate::db::Database::open_default().ok();
                        }
                        let cancel_lbl = crate::i18n::l("Cancel", "Cancelar");
                        if ui.button(cancel_lbl).clicked() {
                            self.confirm_delete_local_data = false;
                        }
                    });
                }
                // A faint "⋯" in the corner, for whoever is looking for it: opens the
                // folder with the settings, library database and log.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let tip = crate::i18n::l("Open the program's data folder (settings, library and log)", "Abrir la carpeta de datos del programa (ajustes, biblioteca y registro)");
                    let dots = egui::RichText::new("⋯")
                        .size(10.0)
                        .color(crate::ui::theme::dim_text(ui).gamma_multiply(0.6));
                    if ui
                        .add(egui::Label::new(dots).sense(egui::Sense::click()))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        open_in_file_manager(&data_dir);
                    }
                });
            });
        if !open {
            self.show_settings_modal = false;
            self.confirm_delete_local_data = false;
        }
    }

    /// Settings → accent colour swatches, custom colour and optional toolbar tint.
    fn draw_accent_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use crate::ui::theme;
        let es = self.lang == crate::i18n::Lang::Es;
        let current = theme::accent();
        let mut chosen: Option<Color32> = None;
        let mut tint = theme::tint_chrome();
        ui.horizontal(|ui| {
            ui.label(crate::i18n::l("Accent colour:", "Color de acento:"));
            for (en, es_name, color) in theme::ACCENT_PRESETS {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                let selected = current == color;
                ui.painter().circle_filled(rect.center(), 8.0, color);
                if selected {
                    ui.painter().circle_stroke(
                        rect.center(),
                        10.0,
                        egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
                    );
                } else if resp.hovered() {
                    ui.painter().circle_stroke(
                        rect.center(),
                        10.0,
                        egui::Stroke::new(1.0, ui.visuals().text_color()),
                    );
                }
                if resp.on_hover_text(if es { es_name } else { en }).clicked() {
                    chosen = Some(color);
                }
            }
            ui.add_space(6.0);
            let mut custom = current;
            if ui
                .color_edit_button_srgba(&mut custom)
                .on_hover_text(crate::i18n::l("Custom colour", "Color personalizado"))
                .changed()
            {
                chosen = Some(Color32::from_rgb(custom.r(), custom.g(), custom.b()));
            }
            if current != theme::DEFAULT_ACCENT
                && ui
                    .small_button(crate::i18n::l("Reset", "Restablecer"))
                    .clicked()
            {
                chosen = Some(theme::DEFAULT_ACCENT);
            }
        });
        let tint_changed = ui
            .checkbox(
                &mut tint,
                crate::i18n::l("Tint the toolbar and status bar with the accent colour", "Teñir la barra de herramientas y la barra de estado con el color de acento"),
            )
            .changed();
        if chosen.is_some() || tint_changed {
            let color = chosen.unwrap_or(current);
            theme::set_accent(ctx, color, tint);
            if let Some(ref db) = self.db {
                let _ = db.set_setting("accent_color", &theme::to_hex(color));
                let _ = db.set_setting("tint_chrome", if tint { "1" } else { "0" });
            }
        }
    }

    fn select_studies_folder(&mut self, dir: std::path::PathBuf) {
        if let Some(ref db) = self.db {
            crate::settings::AppSettings::new(db).set_custom_studies_dir(Some(&dir));
        }
        crate::db::set_custom_studies_dir(Some(dir.clone()));
        if dir.is_dir()
            && std::fs::read_dir(&dir)
                .ok()
                .and_then(|mut it| it.next())
                .is_some()
        {
            self.start_scan(vec![dir]);
        }
    }

    pub(super) fn draw_first_run_notice_modal(&mut self, ctx: &egui::Context) {
        if !self.show_first_run_notice {
            return;
        }
        let title = crate::i18n::l("Important Notice — SekhmetX", "Aviso importante — SekhmetX");
        let data_dir = crate::crash_log::app_data_dir();
        responsive_window(title, ctx, 520.0, 440.0)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(if self.lang == crate::i18n::Lang::En {
                        "Language:".to_string()
                    } else {
                        format!("{} / Language:", crate::i18n::l("Language", "Idioma"))
                    });
                    self.language_picker(ui);
                });

                ui.horizontal(|ui| {
                    let (theme_lbl, lbl_dark, lbl_light, lbl_sys) = (crate::i18n::l("Theme:", "Tema:"), crate::i18n::l("Dark", "Oscuro"), crate::i18n::l("Light", "Claro"), crate::i18n::l("System", "Sistema"));
                    ui.label(theme_lbl);
                    for (mode, lbl) in [
                        (super::ThemeMode::Dark, lbl_dark),
                        (super::ThemeMode::Oled, "OLED"),
                        (super::ThemeMode::Light, lbl_light),
                        (super::ThemeMode::System, lbl_sys),
                    ] {
                        if crate::ui::icons::choice(ui, self.theme_mode == mode, lbl).clicked() {
                            self.theme_mode = mode;
                            mode.apply(ctx);
                            if let Some(ref db) = self.db {
                                let _ = db.set_setting("theme_mode", mode.as_str());
                            }
                        }
                    }
                });
                ui.separator();
                let bullets: &[&str] = match self.lang {
                    crate::i18n::Lang::Es => &[
                        "• SekhmetX NO es un dispositivo médico certificado ni sustituye la evaluación diagnóstica clínica.",
                        "• Los reportes de fallos enviados a GitHub son públicos (revise la vista previa antes de enviar).",
                    ],
                    _ => &[
                        "• SekhmetX is NOT a certified medical device and is not intended for primary diagnostic use.",
                        "• Crash reports submitted to GitHub are public (review the scrubbed preview before submitting).",
                    ],
                };
                for b in bullets {
                    ui.label(*b);
                    ui.add_space(4.0);
                }
                let loc_lbl = crate::i18n::l("• Local patient data is stored at:", "• Los datos locales de pacientes se guardan en:");
                ui.label(loc_lbl);
                crate::ui::icons::path_box(ui, &data_dir.display().to_string());
                ui.add_space(6.0);
                let studies_lbl = crate::i18n::l("• Studies library folder (where your studies are kept):", "• Carpeta de la biblioteca de estudios (donde se guardan sus estudios):");
                ui.label(studies_lbl);
                let tr = crate::i18n::tr(self.lang);
                ui.horizontal(|ui| {
                    let cur_studies = crate::db::managed_studies_dir();
                    crate::ui::icons::path_box(ui, &cur_studies.display().to_string());
                    if ui.button(tr.choose_folder).clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        self.select_studies_folder(dir);
                    }
                });
                ui.add_space(8.0);
                let ack_lbl = crate::i18n::l("I understand", "Entendido");
                if ui.button(ack_lbl).clicked() {
                    if let Some(ref db) = self.db {
                        crate::settings::AppSettings::new(db).set_first_run_notice_ack(true);
                    }
                    self.show_first_run_notice = false;
                }
            });
    }

    /// Stage 4: Interactive Histogram & Draggable 1D Transfer-Function Curve Editor for 3D VR.
    pub(super) fn draw_vr_tf_editor(&mut self, ctx: &egui::Context) {
        if self.show_database_view
            || !self.show_vr_tf_editor
            || !self.active_cell().vr_enabled
            || self.active_cell().vr_mip
        {
            return;
        }
        let vp_idx = self.active_viewport;
        let Some(vol) = self.viewport_volume(vp_idx).cloned() else {
            return;
        };
        let fallback_win = Window::new(300.0, 1200.0);
        let win = self.viewports[vp_idx]
            .window
            .or_else(|| self.viewport_frame(vp_idx).map(|f| self.effective_window(vp_idx, f)))
            .unwrap_or(fallback_win);
        let low = win.low();
        let high = win.high();
        let span = (high - low).max(1.0);

        // Compute/reuse 128-bin log-scaled HU histogram for [low, high]
        const BINS: usize = 128;
        let cache_hit = self.vr_histogram_cache.as_ref().is_some_and(|(id, lb, hb, _)| {
            *id == vol.gpu_id && *lb == low.to_bits() && *hb == high.to_bits()
        });
        if !cache_hit {
            let mut counts = vec![0u64; BINS];
            let step = (vol.voxels.len() / 450_000).max(1);
            for &q in vol.voxels.iter().step_by(step) {
                let hu = q as f32 * vol.voxel_scale + vol.voxel_offset;
                let t = (hu - low) / span;
                if (0.0..=1.0).contains(&t) {
                    let b = ((t * (BINS - 1) as f32).round() as usize).min(BINS - 1);
                    counts[b] += 1;
                }
            }
            let max_c = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
            let log_max = (1.0 + max_c).ln().max(1e-5);
            let norm_bins: Vec<f32> = counts
                .into_iter()
                .map(|c| ((1.0 + c as f32).ln() / log_max).clamp(0.0, 1.0))
                .collect();
            self.vr_histogram_cache = Some((vol.gpu_id, low.to_bits(), high.to_bits(), norm_bins));
        }

        let mut open = self.show_vr_tf_editor;
        let title = crate::i18n::l("3D transfer function editor (1D LUT)", "Función de transferencia 3D (LUT 1D)");
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            .default_width(384.0)
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-14.0, -34.0))
            .show(ctx, |ui| {
                // Quick preset strip
                ui.horizontal_wrapped(|ui| {
                    for preset in crate::imaging::vr_presets::VrPreset::ALL {
                        let sel = self.viewports[vp_idx].vr_preset == preset;
                        if ui.selectable_label(sel, preset.label()).clicked() {
                            self.viewports[vp_idx].vr_preset = preset;
                            self.viewports[vp_idx].vr_horos = None;
                            self.viewports[vp_idx].window = Some(preset.default_window());
                            self.viewports[vp_idx].vr_custom_stops = preset.default_stops();
                            self.vr_tf_selected_stop = 0;
                        }
                    }
                });
                ui.add_space(4.0);

                let canvas_size = vec2(360.0, 140.0);
                let (rect, resp) = ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 4.0, Color32::from_rgb(14, 17, 22));

                // Subtle grid
                for frac in [0.25f32, 0.5, 0.75] {
                    let y = rect.bottom() - frac * rect.height();
                    painter.line_segment(
                        [pos2(rect.left(), y), pos2(rect.right(), y)],
                        Stroke::new(1.0, Color32::from_gray(32)),
                    );
                    let x = rect.left() + frac * rect.width();
                    painter.line_segment(
                        [pos2(x, rect.top()), pos2(x, rect.bottom())],
                        Stroke::new(1.0, Color32::from_gray(32)),
                    );
                }

                // Draw cached log-scaled HU histogram
                if let Some((_, _, _, ref bins)) = self.vr_histogram_cache {
                    let bw = rect.width() / BINS as f32;
                    for (i, &h) in bins.iter().enumerate() {
                        if h <= 0.005 {
                            continue;
                        }
                        let x0 = rect.left() + i as f32 * bw;
                        let bar_h = h * rect.height() * 0.92;
                        let bar_rect = Rect::from_min_max(
                            pos2(x0, rect.bottom() - bar_h),
                            pos2(x0 + bw.max(1.0), rect.bottom()),
                        );
                        painter.rect_filled(
                            bar_rect,
                            0.0,
                            Color32::from_rgba_unmultiplied(70, 155, 220, 80),
                        );
                    }
                }

                let clut = self.active_clut_table(vp_idx);
                if self.viewports[vp_idx].vr_custom_stops.len() < 2 {
                    self.viewports[vp_idx].vr_custom_stops =
                        self.viewports[vp_idx].vr_preset.default_stops();
                }
                let stops = &mut self.viewports[vp_idx].vr_custom_stops;
                if self.vr_tf_selected_stop >= stops.len() {
                    self.vr_tf_selected_stop = stops.len() - 1;
                }

                let to_screen = |t: f32, a: f32| -> Pos2 {
                    pos2(
                        rect.left() + t.clamp(0.0, 1.0) * rect.width(),
                        rect.bottom() - a.clamp(0.0, 1.0) * rect.height(),
                    )
                };
                let from_screen = |p: Pos2| -> (f32, f32) {
                    let t = ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                    let a = ((rect.bottom() - p.y) / rect.height().max(1.0)).clamp(0.0, 1.0);
                    (t, a)
                };

                // Pointer interaction: select/drag stop, double-click to add, right-click to remove
                if resp.drag_started()
                    && let Some(pos) = resp.interact_pointer_pos()
                    && let Some((idx, _)) = stops
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (i, to_screen(s.t, s.a).distance(pos)))
                        .filter(|&(_, d)| d <= 14.0)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                {
                    self.vr_tf_selected_stop = idx;
                }
                if resp.dragged_by(egui::PointerButton::Primary)
                    && let Some(pos) = resp.interact_pointer_pos()
                {
                    let idx = self.vr_tf_selected_stop;
                    let (t_raw, a_raw) = from_screen(pos);
                    let len = stops.len();
                    if idx == 0 {
                        stops[idx].t = 0.0;
                    } else if idx + 1 == len {
                        stops[idx].t = 1.0;
                    } else {
                        let min_t = stops[idx - 1].t + 0.01;
                        let max_t = stops[idx + 1].t - 0.01;
                        stops[idx].t = t_raw.clamp(min_t, max_t.max(min_t));
                    }
                    stops[idx].a = a_raw;
                } else if resp.clicked()
                    && let Some(pos) = resp.interact_pointer_pos()
                    && let Some((idx, _)) = stops
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (i, to_screen(s.t, s.a).distance(pos)))
                        .filter(|&(_, d)| d <= 12.0)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                {
                    self.vr_tf_selected_stop = idx;
                }
                if resp.double_clicked()
                    && let Some(pos) = resp.interact_pointer_pos()
                {
                    let (t_new, a_new) = from_screen(pos);
                    let ins = stops.partition_point(|s| s.t < t_new).clamp(1, stops.len() - 1);
                    let s0 = stops[ins - 1];
                    let s1 = stops[ins];
                    let f = ((t_new - s0.t) / (s1.t - s0.t).max(1e-5)).clamp(0.0, 1.0);
                    stops.insert(
                        ins,
                        crate::imaging::vr_presets::TfStop {
                            t: t_new,
                            r: s0.r + (s1.r - s0.r) * f,
                            g: s0.g + (s1.g - s0.g) * f,
                            b: s0.b + (s1.b - s0.b) * f,
                            a: a_new,
                        },
                    );
                    self.vr_tf_selected_stop = ins;
                }
                if resp.secondary_clicked()
                    && stops.len() > 2
                    && let Some(pos) = resp.interact_pointer_pos()
                    && let Some((idx, _)) = stops
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| i > 0 && i + 1 < stops.len())
                        .map(|(i, s)| (i, to_screen(s.t, s.a).distance(pos)))
                        .filter(|&(_, d)| d <= 12.0)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                {
                    stops.remove(idx);
                    self.vr_tf_selected_stop = self.vr_tf_selected_stop.min(stops.len() - 1);
                }

                // Draw opacity curve polyline
                let pts: Vec<Pos2> = stops.iter().map(|s| to_screen(s.t, s.a)).collect();
                for w in pts.windows(2) {
                    painter.line_segment([w[0], w[1]], Stroke::new(2.0, Color32::from_gray(235)));
                }

                // Draw control points
                for (i, s) in stops.iter().enumerate() {
                    let c = to_screen(s.t, s.a);
                    let fill = Color32::from_rgb(
                        (s.r * 255.0).round() as u8,
                        (s.g * 255.0).round() as u8,
                        (s.b * 255.0).round() as u8,
                    );
                    let selected = i == self.vr_tf_selected_stop;
                    painter.circle_filled(c, if selected { 6.5 } else { 5.0 }, fill);
                    painter.circle_stroke(
                        c,
                        if selected { 6.5 } else { 5.0 },
                        Stroke::new(
                            if selected { 2.0 } else { 1.2 },
                            if selected {
                                Color32::from_rgb(255, 205, 75)
                            } else {
                                Color32::WHITE
                            },
                        ),
                    );
                }
                painter.rect_stroke(
                    rect,
                    4.0,
                    Stroke::new(1.0, Color32::from_gray(65)),
                    egui::StrokeKind::Inside,
                );

                // Color gradient ramp bar directly under the curve
                ui.add_space(3.0);
                let (ramp_rect, _) =
                    ui.allocate_exact_size(vec2(360.0, 14.0), egui::Sense::hover());
                let ramp_painter = ui.painter_at(ramp_rect);
                let lut = crate::imaging::vr_presets::build_lut_from_stops(stops, clut.as_ref());
                let seg_w = ramp_rect.width() / 64.0;
                for i in 0..64 {
                    let idx = (i * 4).min(255) * 4;
                    let col = Color32::from_rgb(lut[idx], lut[idx + 1], lut[idx + 2]);
                    let r = Rect::from_min_max(
                        pos2(ramp_rect.left() + i as f32 * seg_w, ramp_rect.top()),
                        pos2(ramp_rect.left() + (i + 1) as f32 * seg_w + 0.5, ramp_rect.bottom()),
                    );
                    ramp_painter.rect_filled(r, 0.0, col);
                }
                ramp_painter.rect_stroke(
                    ramp_rect,
                    2.0,
                    Stroke::new(1.0, Color32::from_gray(65)),
                    egui::StrokeKind::Inside,
                );

                // Selected stop inspector
                ui.add_space(4.0);
                let sel_idx = self.vr_tf_selected_stop.min(stops.len() - 1);
                let hu = low + stops[sel_idx].t * span;
                let alpha_pct = stops[sel_idx].a * 100.0;
                let mut rgb = [stops[sel_idx].r, stops[sel_idx].g, stops[sel_idx].b];
                ui.horizontal(|ui| {
                    if ui.color_edit_button_rgb(&mut rgb).changed() {
                        stops[sel_idx].r = rgb[0];
                        stops[sel_idx].g = rgb[1];
                        stops[sel_idx].b = rgb[2];
                    }
                    ui.monospace(format!("HU: {hu:.0}  α: {alpha_pct:.0}%"));
                    if sel_idx > 0
                        && sel_idx + 1 < stops.len()
                        && crate::ui::icons::small_tool_button(ui, crate::ui::icons::Icon::Trash, false)
                            .on_hover_text(crate::i18n::l("Remove stop", "Quitar punto"))
                            .clicked()
                    {
                        stops.remove(sel_idx);
                        self.vr_tf_selected_stop = sel_idx.saturating_sub(1);
                    }
                });
                let hint = crate::i18n::l("Drag point · Double-click to add · Right-click to remove", "Arrastrar punto · Doble clic para agregar · Clic derecho para quitar");
                ui.small(egui::RichText::new(hint).color(crate::ui::theme::dim_text(ui)));
            });
        self.show_vr_tf_editor = open;
    }

    pub(super) fn draw_calibrate_modal(&mut self, ctx: &egui::Context) {
        if !self.show_calibrate_modal {
            return;
        }
        let mut open = self.show_calibrate_modal;
        let mut should_close = false;
        let title = crate::i18n::l("Calibrate Pixel Spacing", "Calibrar espaciado de píxeles");
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let measured_lbl = crate::i18n::lf("Measured length: {v0} px", "Longitud medida: {v0} px", &[("v0", &format!("{:.1}", self.calibrate_last_len_px))]);
                ui.label(measured_lbl);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let known_lbl = crate::i18n::l("Known length (mm):", "Longitud conocida (mm):");
                    ui.label(known_lbl);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.calibrate_known_mm).desired_width(90.0),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(crate::i18n::l("Presets:", "Preajustes:"))
                            .small()
                            .color(crate::ui::theme::dim_text(ui)),
                    );
                    for &(label, mm) in &[
                        ("5F (1.67)", "1.67"),
                        ("6F (2.00)", "2.00"),
                        ("7F (2.33)", "2.33"),
                        ("8F (2.67)", "2.67"),
                        ("25 mm", "25.0"),
                        ("100 mm", "100.0"),
                    ] {
                        if ui.small_button(label).clicked() {
                            self.calibrate_known_mm = mm.to_string();
                        }
                    }
                });
                let parsed_mm = self
                    .calibrate_known_mm
                    .trim()
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .filter(|&v| v > 0.0 && v.is_finite());
                if let Some(mm) = parsed_mm
                    && self.calibrate_last_len_px > 0.0
                {
                    let sp = mm / self.calibrate_last_len_px;
                    ui.small(
                        egui::RichText::new(format!("-> {:.4} mm/px", sp))
                            .color(crate::ui::theme::dim_text(ui)),
                    );
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let apply_lbl = crate::i18n::l("Apply", "Aplicar");
                    let cancel_lbl = crate::i18n::l("Cancel", "Cancelar");
                    let valid = parsed_mm.is_some() && self.calibrate_last_len_px > 0.0;
                    if ui
                        .add_enabled(valid, egui::Button::new(apply_lbl))
                        .clicked()
                        && let Some(mm) = parsed_mm
                    {
                        let sp = mm / self.calibrate_last_len_px;
                        if let Some(sel) = self.active_cell().selected {
                            self.series_spacing_override.insert(sel, (sp, sp));
                        }
                        should_close = true;
                    }
                    if ui.button(cancel_lbl).clicked() {
                        should_close = true;
                    }
                });
            });
        self.show_calibrate_modal = open && !should_close;
    }

    pub(super) fn draw_arrow_edit_modal(&mut self, ctx: &egui::Context) {
        let Some((sp, sfr, idx)) = self.arrow_edit_target.clone() else {
            return;
        };
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        let title = crate::i18n::l("Arrow Annotation Text", "Texto de flecha");
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.arrow_edit_text).desired_width(220.0),
                );
                resp.request_focus();
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    save = true;
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let save_lbl = crate::i18n::l("Save", "Guardar");
                    let cancel_lbl = crate::i18n::l("Cancel", "Cancelar");
                    if ui.button(save_lbl).clicked() {
                        save = true;
                    }
                    if ui.button(cancel_lbl).clicked() {
                        cancel = true;
                    }
                });
            });
        if save {
            let k = (sp, sfr);
            if let Some(list) = self.measures.get_mut(&k)
                && let Some(crate::app::Measure::Arrow { text, .. }) = list.get_mut(idx)
            {
                let trimmed = self.arrow_edit_text.trim();
                *text = if trimmed.is_empty() {
                    "Note".to_string()
                } else {
                    trimmed.to_string()
                };
            }
            self.persist_measures_for(&k);
            self.arrow_edit_target = None;
        } else if !open || cancel {
            self.arrow_edit_target = None;
        }
    }

    pub(super) fn draw_roi_histogram_modal(&mut self, ctx: &egui::Context) {
        if !self.show_roi_histogram || self.show_database_view {
            return;
        }
        let vp_idx = self.active_viewport;
        let mut open = self.show_roi_histogram;
        let title = crate::i18n::l("ROI Histogram / Profile", "Histograma / Perfil ROI");
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(true)
            .resizable(true)
            .default_size(egui::vec2(300.0, 170.0))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-14.0, -34.0))
            .show(ctx, |ui| {
                let Some(k) = self.viewport_measure_key(vp_idx) else {
                    ui.small(crate::i18n::l("No active slice.", "No hay imagen activa."));
                    return;
                };
                let Some(frame) = self.viewport_frame(vp_idx) else {
                    ui.small(crate::i18n::l("Frame not loaded.", "Imagen aún no cargada."));
                    return;
                };
                let list = self.measures.get(&k);
                let target = list.and_then(|v| {
                    if let Some((ref sp, sfr, idx)) = self.selected_roi
                        && *sp == k.0
                        && sfr == k.1
                        && let Some(m) = v.get(idx)
                    {
                        return Some(m);
                    }
                    v.iter().rev().find(|m| {
                        matches!(
                            m,
                            crate::app::Measure::Length(_, _)
                                | crate::app::Measure::Oval(_, _)
                                | crate::app::Measure::Rect(_, _)
                                | crate::app::Measure::Polygon(_)
                                | crate::app::Measure::Pencil(_)
                        )
                    })
                });
                let Some(m) = target else {
                    let hint = crate::i18n::l("Select or draw a Length or Area ROI.", "Selecciona o dibuja un ROI de longitud o área.");
                    ui.small(hint);
                    return;
                };

                let unit = frame.value_unit;
                match m {
                    crate::app::Measure::Length(a, b) => {
                        let samples = crate::roi::sample_line_profile(
                            frame,
                            crate::roi::RoiPoint::new(a.x as f64, a.y as f64),
                            crate::roi::RoiPoint::new(b.x as f64, b.y as f64),
                            96,
                        );
                        if samples.len() < 2 {
                            ui.small(crate::i18n::l("No samples.", "Sin muestras."));
                            return;
                        }
                        let (min_v, max_v, mean_v) = summarize_samples(&samples);
                        ui.small(format!(
                            "Line Profile  Min: {min_v:.1}  Mean: {mean_v:.1}  Max: {max_v:.1} {unit}"
                        ));
                        let desired = egui::vec2(ui.available_width().max(180.0), 92.0);
                        let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
                        let p = ui.painter_at(rect);
                        p.rect_filled(rect, 4.0, Color32::from_gray(22));
                        let span = (max_v - min_v).max(1e-3);
                        let pts: Vec<Pos2> = samples
                            .iter()
                            .enumerate()
                            .map(|(i, &v)| {
                                let tx = i as f32 / (samples.len() - 1) as f32;
                                let ty = (v - min_v) / span;
                                egui::pos2(
                                    rect.left() + 4.0 + tx * (rect.width() - 8.0),
                                    rect.bottom() - 4.0 - ty * (rect.height() - 8.0),
                                )
                            })
                            .collect();
                        p.add(egui::Shape::line(
                            pts,
                            Stroke::new(1.5, Color32::from_rgb(80, 220, 140)),
                        ));
                    }
                    crate::app::Measure::Oval(a, b)
                    | crate::app::Measure::Rect(a, b) => {
                        let is_oval = matches!(m, crate::app::Measure::Oval(_, _));
                        let r = crate::roi::RoiBoundingBox::rect(
                            crate::roi::RoiPoint::new(a.x as f64, a.y as f64),
                            crate::roi::RoiPoint::new(b.x as f64, b.y as f64),
                            is_oval,
                        );
                        let outline = if is_oval {
                            crate::roi::RoiPlanarGeometry::outline_of_oval(r, 64)
                        } else {
                            crate::roi::RoiPlanarGeometry::outline_of_rectangle(r).to_vec()
                        };
                        draw_histogram_bars(ui, frame, &outline, unit);
                    }
                    crate::app::Measure::Polygon(pts) => {
                        let outline: Vec<crate::roi::RoiPoint> = pts
                            .iter()
                            .map(|p| crate::roi::RoiPoint::new(p.x as f64, p.y as f64))
                            .collect();
                        draw_histogram_bars(ui, frame, &outline, unit);
                    }
                    crate::app::Measure::Pencil(pts) => {
                        let raw: Vec<crate::roi::RoiPoint> = pts
                            .iter()
                            .map(|p| crate::roi::RoiPoint::new(p.x as f64, p.y as f64))
                            .collect();
                        let (smoothed, _) = crate::roi::RoiSpline::smooth(&raw, 1.5);
                        let outline = if smoothed.len() >= 3 { &smoothed } else { &raw };
                        draw_histogram_bars(ui, frame, outline, unit);
                    }
                    _ => {
                        ui.small(crate::i18n::l("Histogram available for Length / Area ROIs.", "Histograma disponible para ROI de longitud o de área."));
                    }
                }
            });
        self.show_roi_histogram = open;
    }

    pub(super) fn draw_remove_study_modal(&mut self, ctx: &egui::Context) {
        if self.pending_remove_studies.is_empty() {
            return;
        }
        let has_peers = self.pending_remove_patient_peers.len() >= 2;
        let mut open = true;
        let mut action: Option<bool> = None; // Some(false) = library only, Some(true) = also delete files
        let mut cancel = false;

        let active_uids: Vec<String> = if has_peers {
            self.pending_remove_patient_peers
                .iter()
                .filter(|p| p.checked)
                .map(|p| p.uid.clone())
                .collect()
        } else {
            self.pending_remove_studies
                .iter()
                .map(|(u, _)| u.clone())
                .collect()
        };
        let count = active_uids.len();
        let title = if count <= 1 {
            crate::i18n::l("Remove Study", "Eliminar estudio").to_string()
        } else {
            crate::i18n::lf(
                "Remove {count} Studies",
                "Eliminar {count} estudios",
                &[("count", &count)],
            )
        };
        let pref_h = if has_peers { 340.0 } else { 220.0 };
        responsive_window(title, ctx, 480.0, pref_h)
            .open(&mut open)
            .show(ctx, |ui| {
                if has_peers {
                    let total_peers = self.pending_remove_patient_peers.len();
                    let patient_header = self.pending_remove_studies[0].1.clone();
                    ui.label(egui::RichText::new(patient_header).strong());
                    ui.add_space(4.0);
                    if total_peers == 2 {
                        ui.label(crate::i18n::l(
                            "This patient also has a prior/other study locally. Which study do you want to remove?",
                            "Este paciente también tiene otro estudio previo local. ¿Cuál estudio deseas eliminar?",
                        ));
                        ui.add_space(4.0);
                        let only_this = self
                            .pending_remove_patient_peers
                            .iter()
                            .all(|p| p.checked == p.is_target);
                        let both = self
                            .pending_remove_patient_peers
                            .iter()
                            .all(|p| p.checked);
                        let only_other = self
                            .pending_remove_patient_peers
                            .iter()
                            .all(|p| p.checked != p.is_target);
                        ui.horizontal_wrapped(|ui| {
                            if crate::ui::icons::choice(
                                ui,
                                only_this,
                                crate::i18n::l("Only this study", "Solo este estudio"),
                            )
                            .clicked()
                            {
                                for p in &mut self.pending_remove_patient_peers {
                                    p.checked = p.is_target;
                                }
                            }
                            if crate::ui::icons::choice(
                                ui,
                                both,
                                crate::i18n::l("Both studies (this + prior)", "Ambos estudios (este + previo)"),
                            )
                            .clicked()
                            {
                                for p in &mut self.pending_remove_patient_peers {
                                    p.checked = true;
                                }
                            }
                            if crate::ui::icons::choice(
                                ui,
                                only_other,
                                crate::i18n::l("Only the prior/other study", "Solo el estudio previo/otro"),
                            )
                            .clicked()
                            {
                                for p in &mut self.pending_remove_patient_peers {
                                    p.checked = !p.is_target;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        for p in &self.pending_remove_patient_peers {
                            let tag = if p.is_target {
                                crate::i18n::l(" (selected)", " (seleccionado)")
                            } else {
                                crate::i18n::l(" (prior/other)", " (previo/otro)")
                            };
                            let mark = if p.checked { "☑" } else { "☐" };
                            ui.small(format!("{mark} {}{tag}", p.label));
                        }
                    } else {
                        ui.label(crate::i18n::lf(
                            "This patient has {n} studies locally. Select which ones to remove:",
                            "Este paciente tiene {n} estudios locales. Selecciona cuáles deseas eliminar:",
                            &[("n", &total_peers)],
                        ));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .small_button(crate::i18n::l("Only this study", "Solo este estudio"))
                                .clicked()
                            {
                                for p in &mut self.pending_remove_patient_peers {
                                    p.checked = p.is_target;
                                }
                            }
                            if ui
                                .small_button(crate::i18n::l("Select all", "Seleccionar todos"))
                                .clicked()
                            {
                                for p in &mut self.pending_remove_patient_peers {
                                    p.checked = true;
                                }
                            }
                            if ui
                                .small_button(crate::i18n::l("Only priors", "Solo previos"))
                                .clicked()
                            {
                                for p in &mut self.pending_remove_patient_peers {
                                    p.checked = !p.is_target;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("remove_patient_peers_list")
                            .max_height(140.0)
                            .show(ui, |ui| {
                                for p in &mut self.pending_remove_patient_peers {
                                    let suffix = if p.is_target {
                                        crate::i18n::l(" (selected)", " (seleccionado)")
                                    } else {
                                        ""
                                    };
                                    ui.checkbox(&mut p.checked, format!("{}{suffix}", p.label));
                                }
                            });
                    }
                } else {
                    for (_, label) in self.pending_remove_studies.iter().take(6) {
                        ui.label(egui::RichText::new(label).strong());
                    }
                    if self.pending_remove_studies.len() > 6 {
                        let more = self.pending_remove_studies.len() - 6;
                        ui.label(
                            egui::RichText::new(crate::i18n::lf(
                                "… and {more} more study(ies)",
                                "… y {more} estudio(s) más",
                                &[("more", &more)],
                            ))
                            .small()
                            .color(crate::ui::theme::dim_text(ui)),
                        );
                    }
                }

                // Recompute live selection count & file count after any checkbox/choice clicks.
                let live_uids: Vec<String> = if has_peers {
                    self.pending_remove_patient_peers
                        .iter()
                        .filter(|p| p.checked)
                        .map(|p| p.uid.clone())
                        .collect()
                } else {
                    self.pending_remove_studies
                        .iter()
                        .map(|(u, _)| u.clone())
                        .collect()
                };
                let live_count = live_uids.len();
                let live_files: usize = live_uids.iter().map(|uid| self.study_file_count(uid)).sum();

                ui.add_space(6.0);
                let msg = if live_count == 0 {
                    crate::i18n::l(
                        "Select at least one study to remove.",
                        "Selecciona al menos un estudio para eliminar.",
                    )
                    .to_string()
                } else if live_count == 1 {
                    crate::i18n::lf(
                        "Do you want to remove this study from the library only, or also move its {file_count} file(s) to the Recycle Bin?",
                        "¿Deseas eliminar este estudio solo de la biblioteca o también enviar sus {file_count} archivo(s) a la papelera?",
                        &[("file_count", &live_files)],
                    )
                } else {
                    crate::i18n::lf(
                        "Do you want to remove these {count} studies from the library only, or also move their {file_count} file(s) to the Recycle Bin?",
                        "¿Deseas eliminar estos {count} estudios solo de la biblioteca o también enviar sus {file_count} archivo(s) a la papelera?",
                        &[("count", &live_count), ("file_count", &live_files)],
                    )
                };
                ui.label(msg);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let lib_lbl = crate::i18n::l("Library Only", "Solo de la biblioteca");
                    let disk_lbl = crate::i18n::l("Move to Recycle Bin", "Enviar a la papelera");
                    let cancel_lbl = crate::i18n::l("Cancel", "Cancelar");
                    ui.add_enabled_ui(live_count > 0, |ui| {
                        if ui.button(lib_lbl).clicked() {
                            action = Some(false);
                        }
                        if ui
                            .button(
                                egui::RichText::new(disk_lbl)
                                    .color(crate::ui::theme::error_color(ui)),
                            )
                            .clicked()
                        {
                            action = Some(true);
                        }
                    });
                    if ui.button(cancel_lbl).clicked() {
                        cancel = true;
                    }
                });
            });
        if let Some(delete_files) = action {
            let uids: Vec<String> = if has_peers {
                self.pending_remove_patient_peers
                    .iter()
                    .filter(|p| p.checked)
                    .map(|p| p.uid.clone())
                    .collect()
            } else {
                self.pending_remove_studies
                    .iter()
                    .map(|(u, _)| u.clone())
                    .collect()
            };
            self.pending_remove_studies.clear();
            self.pending_remove_patient_peers.clear();
            if !uids.is_empty() {
                self.execute_remove_studies(&uids, delete_files);
            }
        } else if !open || cancel {
            self.pending_remove_studies.clear();
            self.pending_remove_patient_peers.clear();
        }
    }

    pub(super) fn draw_clear_library_modal(&mut self, ctx: &egui::Context) {
        if !self.pending_clear_library {
            return;
        }
        let mut open = true;
        let mut confirm = false;
        let mut cancel = false;
        let title = crate::i18n::l("Clear Library", "Limpiar biblioteca");
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let msg = crate::i18n::l("Clear all studies and ROIs from the SekhmetX library?\nYour files and folders on disk will NOT be deleted.", "¿Limpiar todos los estudios y ROIs de la biblioteca de SekhmetX?\nTus archivos y carpetas en el equipo NO se eliminarán.");
                ui.label(msg);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let yes_lbl = crate::i18n::l("Clear Library", "Limpiar biblioteca");
                    let cancel_lbl = crate::i18n::l("Cancel", "Cancelar");
                    if ui.button(yes_lbl).clicked() {
                        confirm = true;
                    }
                    if ui.button(cancel_lbl).clicked() {
                        cancel = true;
                    }
                });
            });
        if confirm {
            self.pending_clear_library = false;
            if let Some(db) = &self.db {
                let _ = db.clear_all();
            }
            self.index = None;
            self.selected_db_study = None;
            self.scan_gen = self.scan_gen.wrapping_add(1);
            self.thumbnails.clear();
            self.thumbnails_queued.clear();
            self.volumes.clear();
            self.series_spacing_override.clear();
            for vp in &mut self.viewports {
                vp.reset_series_state(None);
            }
        } else if !open || cancel {
            self.pending_clear_library = false;
        }
    }

    pub(super) fn draw_pacs_modal(&mut self, ctx: &egui::Context) {
        if !self.show_pacs_modal {
            return;
        }
        let title = crate::i18n::l("PACS / DICOMweb — Query & Retrieve", "PACS / DICOMweb — Consulta y Descarga");
        let mut open = self.show_pacs_modal;
        responsive_window(title, ctx, 660.0, 520.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if crate::ui::icons::choice(ui, !self.pacs_tab_dimse && !self.pacs_tab_routing, "DICOMweb (QIDO / WADO)")
                        .clicked()
                    {
                        self.pacs_tab_dimse = false;
                        self.pacs_tab_routing = false;
                    }
                    if crate::ui::icons::choice(ui, self.pacs_tab_dimse && !self.pacs_tab_routing, "DICOM PACS (DIMSE)")
                        .clicked()
                    {
                        self.pacs_tab_dimse = true;
                        self.pacs_tab_routing = false;
                    }
                    if crate::ui::icons::choice(ui, self.pacs_tab_routing, crate::i18n::l("Routing", "Enrutamiento")).clicked() {
                        self.pacs_tab_routing = true;
                    }
                });
                ui.separator();

                if self.pacs_tab_routing {
                    self.draw_routing_tab(ui, ctx);
                } else if !self.pacs_tab_dimse {
                    self.draw_dicomweb_tab(ui, ctx);
                } else {
                    self.draw_dimse_tab(ui, ctx);
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if self.pacs_busy {
                        ui.spinner();
                        ui.label(crate::i18n::l("Connecting…", "Conectando…"));
                    } else if let Some(ref st) = self.pacs_status {
                        ui.label(st);
                    }
                });
            });
        self.show_pacs_modal = open;
    }

    fn draw_dicomweb_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.dicomweb_servers.is_empty() && self.selected_dicomweb >= self.dicomweb_servers.len()
        {
            self.selected_dicomweb = 0;
        }
        ui.horizontal(|ui| {
            ui.label(crate::i18n::l("Server:", "Servidor:"));
            let cur_label = self
                .dicomweb_servers
                .get(self.selected_dicomweb)
                .map(|s| format!("{} ({})", s.name, s.base_url))
                .unwrap_or_else(|| {
                    crate::i18n::l("None configured", "Ninguno configurado").to_string()
                });
            egui::ComboBox::from_id_salt("dicomweb_server_combo")
                .selected_text(cur_label)
                .width(340.0)
                .show_ui(ui, |ui| {
                    for (i, s) in self.dicomweb_servers.iter().enumerate() {
                        let lbl = format!("{} ({})", s.name, s.base_url);
                        ui.selectable_value(&mut self.selected_dicomweb, i, lbl);
                    }
                });
            if !self.dicomweb_servers.is_empty()
                && ui
                    .button(crate::i18n::l("Remove", "Eliminar"))
                    .clicked()
            {
                self.dicomweb_servers.remove(self.selected_dicomweb);
                if self.selected_dicomweb >= self.dicomweb_servers.len() {
                    self.selected_dicomweb = self.dicomweb_servers.len().saturating_sub(1);
                }
                if let Some(ref db) = self.db {
                    crate::settings::AppSettings::new(db)
                        .set_dicomweb_servers(&self.dicomweb_servers);
                }
            }
        });

        let needs_secret = self
            .dicomweb_servers
            .get(self.selected_dicomweb)
            .is_some_and(|s| s.auth != crate::net::DicomWebAuth::None);
        if needs_secret {
            ui.horizontal(|ui| {
                ui.label(crate::i18n::l("Token / Credential (session only):", "Token / Credencial (solo sesión):"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.dicomweb_secret)
                        .password(true)
                        .desired_width(240.0),
                );
            });
        }

        ui.collapsing(
            crate::i18n::l("Add DICOMweb Server", "Agregar servidor DICOMweb"),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::l("Name:", "Nombre:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_dw_name)
                            .desired_width(120.0)
                            .hint_text("Orthanc"),
                    );
                    ui.label("URL:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_dw_url)
                            .desired_width(240.0)
                            .hint_text("https://host/dicom-web"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::l("Auth:", "Autenticación:"));
                    for (auth, lbl) in [
                        (crate::net::DicomWebAuth::None, crate::i18n::l("None", "Ninguna")),
                        (crate::net::DicomWebAuth::BearerToken, "Bearer"),
                        (crate::net::DicomWebAuth::Basic, "Basic"),
                    ] {
                        if crate::ui::icons::choice(ui, self.new_dw_auth == auth, lbl).clicked() {
                            self.new_dw_auth = auth;
                        }
                    }
                    let can_add = !self.new_dw_name.trim().is_empty()
                        && !self.new_dw_url.trim().is_empty();
                    if ui
                        .add_enabled(can_add, egui::Button::new(crate::i18n::l("Add", "Agregar")))
                        .clicked()
                    {
                        self.dicomweb_servers.push(crate::net::DicomWebServer {
                            name: self.new_dw_name.trim().to_string(),
                            base_url: self.new_dw_url.trim().to_string(),
                            auth: self.new_dw_auth,
                        });
                        self.selected_dicomweb = self.dicomweb_servers.len() - 1;
                        self.new_dw_name.clear();
                        self.new_dw_url.clear();
                        if let Some(ref db) = self.db {
                            crate::settings::AppSettings::new(db)
                                .set_dicomweb_servers(&self.dicomweb_servers);
                        }
                    }
                });
            },
        );

        ui.separator();
        ui.horizontal(|ui| {
            ui.label(crate::i18n::l("Patient:", "Paciente:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.pacs_filter.patient_name)
                    .desired_width(120.0)
                    .hint_text("DOE*"),
            );
            ui.label("ID:");
            ui.add(
                egui::TextEdit::singleline(&mut self.pacs_filter.patient_id).desired_width(80.0),
            );
            ui.label("Mod:");
            ui.add(
                egui::TextEdit::singleline(&mut self.pacs_filter.modality)
                    .desired_width(48.0)
                    .hint_text("CT"),
            );
            ui.label(crate::i18n::l("Date:", "Fecha:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.pacs_filter.study_date)
                    .desired_width(90.0)
                    .hint_text("YYYYMMDD"),
            );
            let can_search = !self.pacs_busy && !self.dicomweb_servers.is_empty();
            if ui
                .add_enabled(
                    can_search,
                    egui::Button::new(crate::i18n::l("Search", "Buscar")),
                )
                .clicked()
            {
                let srv = self.dicomweb_servers[self.selected_dicomweb].clone();
                let filter = self.pacs_filter.clone();
                let secret = if self.dicomweb_secret.trim().is_empty() {
                    None
                } else {
                    Some(self.dicomweb_secret.clone())
                };
                let tx = self.pacs_tx.clone();
                let ctx_c = ctx.clone();
                self.pacs_busy = true;
                self.pacs_status = None;
                std::thread::spawn(move || {
                    let res = crate::net::dicomweb::qido_search_studies(
                        &srv,
                        secret.as_deref(),
                        &filter,
                    )
                    .map_err(|e| format!("{e:#}"));
                    let _ = tx.send(crate::app::PacsBgResult::Qido(res));
                    ctx_c.request_repaint();
                });
            }
            let study_files = self.active_study_file_paths();
            let can_stow = !self.pacs_busy && !self.dicomweb_servers.is_empty() && !study_files.is_empty();
            if ui
                .add_enabled(
                    can_stow,
                    egui::Button::new(crate::i18n::l("Send (STOW)", "Enviar (STOW)")),
                )
                .clicked()
            {
                let srv = self.dicomweb_servers[self.selected_dicomweb].clone();
                let secret = if self.dicomweb_secret.trim().is_empty() {
                    None
                } else {
                    Some(self.dicomweb_secret.clone())
                };
                let tx = self.pacs_tx.clone();
                let ctx_c = ctx.clone();
                self.pacs_busy = true;
                self.pacs_status = Some(crate::i18n::lf("Uploading {v0} file(s) via STOW-RS…", "Enviando {v0} archivos por STOW-RS…", &[("v0", &study_files.len())]));
                std::thread::spawn(move || {
                    let res = crate::net::dicomweb::stow_store_files(
                        &srv,
                        secret.as_deref(),
                        &study_files,
                    )
                    .map_err(|e| format!("{e:#}"))
                    .map(|sent| crate::net::pacs_ops::Sent { sent, failed: 0, warned: 0, first_problem: None, stored: Vec::new() });
                    let _ = tx.send(crate::app::PacsBgResult::Store(res));
                    ctx_c.request_repaint();
                });
            }
        });

        ui.add_space(4.0);
        let mut retrieve_uid: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt("pacs_results_scroll")
            .max_height(220.0)
            .show(ui, |ui| {
                if self.pacs_results.is_empty() {
                    ui.label(
                        egui::RichText::new(crate::i18n::l("No results yet. Click Search to query studies via QIDO-RS.", "Sin resultados. Use Buscar para consultar estudios por QIDO-RS."))
                        .weak(),
                    );
                } else {
                    for st in &self.pacs_results {
                        ui.horizontal(|ui| {
                            let label = format!(
                                "{}  |  {}  |  {}  |  {}",
                                if st.patient_name.is_empty() {
                                    "—"
                                } else {
                                    &st.patient_name
                                },
                                st.study_date,
                                st.modalities,
                                st.description
                            );
                            ui.label(label);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(
                                            !self.pacs_busy,
                                            egui::Button::new(crate::i18n::l("Retrieve & Open", "Descargar y Abrir")),
                                        )
                                        .clicked()
                                    {
                                        retrieve_uid = Some(st.study_uid.clone());
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                }
            });

        if let Some(uid) = retrieve_uid
            && let Some(srv) = self.dicomweb_servers.get(self.selected_dicomweb).cloned()
        {
            let secret = if self.dicomweb_secret.trim().is_empty() {
                None
            } else {
                Some(self.dicomweb_secret.clone())
            };
            let safe_uid: String = uid
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
                .collect();
            let dest_dir = crate::db::managed_studies_dir()
                .join("pacs_retrieved")
                .join(safe_uid);
            let tx = self.pacs_tx.clone();
            let ctx_c = ctx.clone();
            self.pacs_busy = true;
            self.pacs_status = Some(crate::i18n::l("Retrieving study via WADO-RS…", "Descargando estudio por WADO-RS…").to_string());
            std::thread::spawn(move || {
                let res = crate::net::dicomweb::wado_retrieve_study(
                    &srv,
                    secret.as_deref(),
                    &uid,
                    &dest_dir,
                )
                .map(|n| (dest_dir, n))
                .map_err(|e| format!("{e:#}"));
                let _ = tx.send(crate::app::PacsBgResult::Wado(res));
                ctx_c.request_repaint();
            });
        }
    }

    fn draw_dimse_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.pacs_nodes.is_empty() && self.selected_pacs_node >= self.pacs_nodes.len() {
            self.selected_pacs_node = 0;
        }
        ui.horizontal(|ui| {
            ui.label(crate::i18n::l("PACS Node:", "Nodo PACS:"));
            let cur_label = self
                .pacs_nodes
                .get(self.selected_pacs_node)
                .map(|n| format!("{} ({}@{}:{})", n.name, n.ae_title, n.host, n.port))
                .unwrap_or_else(|| {
                    crate::i18n::l("None configured", "Ninguno configurado").to_string()
                });
            egui::ComboBox::from_id_salt("pacs_node_combo")
                .selected_text(cur_label)
                .width(300.0)
                .show_ui(ui, |ui| {
                    for (i, n) in self.pacs_nodes.iter().enumerate() {
                        let lbl = format!("{} ({}@{}:{})", n.name, n.ae_title, n.host, n.port);
                        ui.selectable_value(&mut self.selected_pacs_node, i, lbl);
                    }
                });
            // How studies come back (Ruthos): C-GET over the same connection,
            // C-MOVE to this computer's receiver, or C-GET when offered.
            if let Some(node) = self.pacs_nodes.get_mut(self.selected_pacs_node) {
                use crate::net::RetrieveMethod as M;
                let label = |m: M| match m {
                    M::Auto => crate::i18n::l("Automatic (C-GET, else C-MOVE)", "Automático (C-GET, si no C-MOVE)"),
                    M::CGet => "C-GET",
                    M::CMove => "C-MOVE",
                };
                let before = node.retrieve_method;
                ui.label(crate::i18n::l("Retrieve with", "Traer con"));
                egui::ComboBox::from_id_salt("pacs_retrieve_method").selected_text(label(node.retrieve_method)).show_ui(ui, |ui| {
                    for m in [M::Auto, M::CGet, M::CMove] {
                        ui.selectable_value(&mut node.retrieve_method, m, label(m));
                    }
                });
                let was_on = node.activated;
                ui.checkbox(&mut node.activated, crate::i18n::l("Routing may send here", "El enrutamiento puede enviar aquí"));
                if (node.retrieve_method != before || node.activated != was_on)
                    && let Some(ref db) = self.db
                {
                    crate::settings::AppSettings::new(db).set_pacs_nodes(&self.pacs_nodes);
                }
            }
            let can_echo = !self.pacs_busy && !self.pacs_nodes.is_empty();
            if ui
                .add_enabled(
                    can_echo,
                    egui::Button::new(crate::i18n::l("Test (C-ECHO)", "Probar (C-ECHO)")),
                )
                .clicked()
            {
                let node = self.pacs_nodes[self.selected_pacs_node].clone();
                let tx = self.pacs_tx.clone();
                let ctx_c = ctx.clone();
                let me = self.pacs_listener();
                self.pacs_busy = true;
                self.pacs_status = None;
                std::thread::spawn(move || {
                    let res = crate::net::pacs_ops::echo(&node, &me);
                    let _ = tx.send(crate::app::PacsBgResult::Echo(res));
                    ctx_c.request_repaint();
                });
            }
            if !self.pacs_nodes.is_empty()
                && ui
                    .button(crate::i18n::l("Remove", "Eliminar"))
                    .clicked()
            {
                self.pacs_nodes.remove(self.selected_pacs_node);
                if self.selected_pacs_node >= self.pacs_nodes.len() {
                    self.selected_pacs_node = self.pacs_nodes.len().saturating_sub(1);
                }
                if let Some(ref db) = self.db {
                    crate::settings::AppSettings::new(db).set_pacs_nodes(&self.pacs_nodes);
                }
            }
        });

        ui.horizontal(|ui| {
            ui.label(crate::i18n::l("Patient:", "Paciente:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.pacs_filter.patient_name)
                    .desired_width(110.0)
                    .hint_text("DOE*"),
            );
            ui.label("Mod:");
            ui.add(
                egui::TextEdit::singleline(&mut self.pacs_filter.modality)
                    .desired_width(48.0)
                    .hint_text("CT"),
            );
            ui.label(crate::i18n::l("Date:", "Fecha:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.pacs_filter.study_date)
                    .desired_width(90.0)
                    .hint_text("YYYYMMDD"),
            );
            // IsiX's date choices (Today, Last 7 days…).
            let menu = crate::net::query_window::menu();
            let current = menu.iter().find(|(t, _)| *t == self.pacs_date_preset).map(|(_, l)| *l).unwrap_or(menu[0].1);
            egui::ComboBox::from_id_salt("pacs_date_preset").selected_text(current).show_ui(ui, |ui| {
                for (t, label) in menu {
                    ui.selectable_value(&mut self.pacs_date_preset, t, label);
                }
            });
            let can_find = !self.pacs_busy && !self.pacs_nodes.is_empty();
            if ui
                .add_enabled(
                    can_find,
                    egui::Button::new(crate::i18n::l("Search (C-FIND)", "Buscar (C-FIND)")),
                )
                .clicked()
            {
                let node = self.pacs_nodes[self.selected_pacs_node].clone();
                let mut filter = self.pacs_filter.clone();
                if let Some(date) = crate::net::query_window::study_date_for(self.pacs_date_preset) {
                    filter.study_date = date;
                }
                let tx = self.pacs_tx.clone();
                let ctx_c = ctx.clone();
                let me = self.pacs_listener();
                self.pacs_busy = true;
                self.pacs_status = None;
                self.pacs_series.clear();
                std::thread::spawn(move || {
                    let res = crate::net::pacs_ops::find_studies(&node, &filter, &me);
                    let _ = tx.send(crate::app::PacsBgResult::Find(res));
                    ctx_c.request_repaint();
                });
            }
            let study_files = self.active_study_file_paths();
            let can_store = !self.pacs_busy && !self.pacs_nodes.is_empty() && !study_files.is_empty();
            if ui
                .add_enabled(
                    can_store,
                    egui::Button::new(crate::i18n::l("Send (C-STORE)", "Enviar (C-STORE)")),
                )
                .clicked()
            {
                let node = self.pacs_nodes[self.selected_pacs_node].clone();
                let tx = self.pacs_tx.clone();
                let ctx_c = ctx.clone();
                let me = self.pacs_listener();
                let commit = self.pacs_commit;
                let retry = self.pacs_send_retry;
                self.pacs_busy = true;
                self.pacs_status = Some(crate::i18n::lf("Sending {v0} file(s) via C-STORE…", "Enviando {v0} archivos por C-STORE…", &[("v0", &study_files.len())]));
                std::thread::spawn(move || {
                    let cancel = std::sync::atomic::AtomicBool::new(false);
                    let res = crate::net::pacs_ops::send_with_retry(&node, &study_files, &me, retry, &cancel);
                    let stored = res.as_ref().map(|s| s.stored.clone()).unwrap_or_default();
                    let _ = tx.send(crate::app::PacsBgResult::Store(res));
                    ctx_c.request_repaint();
                    // Storage commitment (Ruthos): the PACS confirms what it holds.
                    if commit && !stored.is_empty() {
                        let _ = tx.send(crate::app::PacsBgResult::Committed(crate::net::pacs_ops::commit(&node, &stored, &me)));
                        ctx_c.request_repaint();
                    }
                });
            }
            egui::ComboBox::from_id_salt("pacs_send_retry")
                .width(96.0)
                .selected_text(match self.pacs_send_retry {
                    crate::net::send_queue::SendRetryPolicy::Never => crate::i18n::l("No retry", "Sin reintento"),
                    crate::net::send_queue::SendRetryPolicy::FiveTimes => crate::i18n::l("Retry 5×", "Reintentar 5×"),
                    crate::net::send_queue::SendRetryPolicy::ForOneHour => crate::i18n::l("Retry 1 h", "Reintentar 1 h"),
                    crate::net::send_queue::SendRetryPolicy::ForTwelveHours => crate::i18n::l("Retry 12 h", "Reintentar 12 h"),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.pacs_send_retry, crate::net::send_queue::SendRetryPolicy::Never, crate::i18n::l("No retry", "Sin reintento"));
                    ui.selectable_value(&mut self.pacs_send_retry, crate::net::send_queue::SendRetryPolicy::FiveTimes, crate::i18n::l("Retry 5×", "Reintentar 5×"));
                    ui.selectable_value(&mut self.pacs_send_retry, crate::net::send_queue::SendRetryPolicy::ForOneHour, crate::i18n::l("Retry 1 h", "Reintentar 1 h"));
                    ui.selectable_value(&mut self.pacs_send_retry, crate::net::send_queue::SendRetryPolicy::ForTwelveHours, crate::i18n::l("Retry 12 h", "Reintentar 12 h"));
                });
            ui.checkbox(&mut self.pacs_commit, crate::i18n::l("Ask it to confirm", "Pedir confirmación"))
                .on_hover_text(crate::i18n::l(
                    "After sending, ask the PACS to confirm it holds every image (storage commitment)",
                    "Tras enviar, pedir al PACS que confirme que guarda cada imagen (confirmación de almacenamiento)",
                ));
        });

        if !self.pacs_results.is_empty() {
            // (study UID, series UID) to retrieve; a study UID to list series of.
            let mut fetch: Option<(String, Option<String>)> = None;
            let mut list_series: Option<String> = None;
            let can = !self.pacs_busy && !self.pacs_nodes.is_empty();
            egui::ScrollArea::vertical()
                .id_salt("dimse_results_scroll")
                .max_height(200.0)
                .show(ui, |ui| {
                    for st in &self.pacs_results {
                        ui.horizontal(|ui| {
                            ui.label(format!(
                                "{}  |  {}  |  {}  |  {}",
                                if st.patient_name.is_empty() { "—" } else { &st.patient_name },
                                st.study_date,
                                st.modalities,
                                st.description
                            ));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add_enabled(can, egui::Button::new(crate::i18n::l("Retrieve", "Traer"))).clicked() {
                                    fetch = Some((st.study_uid.clone(), None));
                                }
                                if ui.add_enabled(can, egui::Button::new(crate::i18n::l("Series", "Series"))).clicked() {
                                    list_series = Some(st.study_uid.clone());
                                }
                            });
                        });
                        if let Some(series) = self.pacs_series.get(&st.study_uid) {
                            for se in series {
                                ui.horizontal(|ui| {
                                    ui.add_space(24.0);
                                    ui.label(format!(
                                        "#{}  {}  {}  ({})",
                                        se.number.map(|n| n.to_string()).unwrap_or_default(),
                                        se.modality,
                                        se.description,
                                        crate::i18n::lf("{n} images", "{n} imágenes", &[("n", &se.instances.unwrap_or(0))])
                                    ));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.add_enabled(can, egui::Button::new(crate::i18n::l("Retrieve", "Traer"))).clicked() {
                                            fetch = Some((st.study_uid.clone(), Some(se.series_uid.clone())));
                                        }
                                    });
                                });
                            }
                        }
                    }
                });
            if let Some(uid) = list_series
                && let Some(node) = self.pacs_nodes.get(self.selected_pacs_node).cloned()
            {
                let (tx, ctx_c, me) = (self.pacs_tx.clone(), ctx.clone(), self.pacs_listener());
                self.pacs_busy = true;
                std::thread::spawn(move || {
                    let res = crate::net::pacs_ops::find_series(&node, &uid, &me);
                    let _ = tx.send(crate::app::PacsBgResult::Series(uid, res));
                    ctx_c.request_repaint();
                });
            }
            if let Some((study, series)) = fetch
                && let Some(node) = self.pacs_nodes.get(self.selected_pacs_node).cloned()
            {
                let (tx, ctx_c, me) = (self.pacs_tx.clone(), ctx.clone(), self.pacs_listener());
                let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
                let dir = crate::crash_log::app_data_dir().join("pacs_retrieved").join(format!("{nanos}"));
                self.pacs_busy = true;
                self.pacs_status = Some(crate::i18n::l("Retrieving from the PACS…", "Trayendo del PACS…").to_string());
                std::thread::spawn(move || {
                    let res = crate::net::pacs_ops::retrieve(&node, &study, series.as_deref(), &dir, &me).map(|r| (dir, r));
                    let _ = tx.send(crate::app::PacsBgResult::Retrieved(res));
                    ctx_c.request_repaint();
                });
            }
        }

        // Modality worklist (Ruthos): what is scheduled, for a date.
        ui.horizontal(|ui| {
            ui.label(crate::i18n::l("Worklist date:", "Fecha de la lista:"));
            ui.add(egui::TextEdit::singleline(&mut self.pacs_worklist_date).desired_width(90.0).hint_text("YYYYMMDD"));
            if ui
                .add_enabled(!self.pacs_busy && !self.pacs_nodes.is_empty(), egui::Button::new(crate::i18n::l("Worklist (MWL)", "Lista de trabajo (MWL)")))
                .clicked()
                && let Some(node) = self.pacs_nodes.get(self.selected_pacs_node).cloned()
            {
                let q = crate::net::pacs_ops::WorklistQuery {
                    date: self.pacs_worklist_date.trim().to_string(),
                    modality: self.pacs_filter.modality.trim().to_ascii_uppercase(),
                    ..Default::default()
                };
                let (tx, ctx_c, me) = (self.pacs_tx.clone(), ctx.clone(), self.pacs_listener());
                self.pacs_busy = true;
                std::thread::spawn(move || {
                    let _ = tx.send(crate::app::PacsBgResult::Worklist(crate::net::pacs_ops::worklist(&node, &q, &me)));
                    ctx_c.request_repaint();
                });
            }
        });
        if !self.pacs_worklist.is_empty() {
            egui::ScrollArea::vertical().id_salt("worklist_scroll").max_height(120.0).show(ui, |ui| {
                egui::Grid::new("worklist_grid").striped(true).num_columns(5).show(ui, |ui| {
                    for w in &self.pacs_worklist {
                        ui.label(format!("{} {}", w.date, w.time.get(..4).unwrap_or(&w.time)));
                        ui.label(w.patient_name.replace('^', " "));
                        ui.label(&w.patient_id);
                        ui.label(format!("{} {}", w.modality, w.procedure));
                        ui.label(&w.accession);
                        ui.end_row();
                    }
                });
            });
        }

        ui.separator();
        ui.horizontal(|ui| {
            let listening = self.scp_stop.is_some();
            ui.label(crate::i18n::l("Local C-STORE SCP Receiver (port):", "Receptor local C-STORE SCP (puerto):"));
            ui.add_enabled(
                !listening,
                egui::TextEdit::singleline(&mut self.scp_port).desired_width(60.0),
            );
            ui.add_enabled(!listening, egui::Checkbox::new(&mut self.scp_tls_enabled, "TLS"));
            if listening {
                if ui
                    .button(crate::i18n::l("Stop Listener", "Detener receptor"))
                    .clicked()
                {
                    if let Some(flag) = self.scp_stop.take() {
                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    self.pacs_status = Some(crate::i18n::l("C-STORE listener stopped.", "Receptor C-STORE detenido.").into());
                }
            } else if let Ok(port) = self.scp_port.trim().parse::<u16>()
                && port > 0
                && ui
                    .button(crate::i18n::l("Start Listener", "Iniciar receptor"))
                    .clicked()
            {
                let tls_res = crate::net::pacs_ops::build_scp_tls(&crate::net::tls::TlsListenerSettings {
                    enabled: self.scp_tls_enabled,
                    cert_path: self.scp_tls_cert.clone(),
                    key_path: self.scp_tls_key.clone(),
                    ..Default::default()
                });
                match tls_res {
                    Err(e) => {
                        self.pacs_status = Some(format!("SCP TLS error: {e}"));
                    }
                    Ok(tls_cfg) => match std::net::TcpListener::bind(("0.0.0.0", port)) {
                    Ok(listener) => {
                        // The receiver (from Ruthos), answering searches and
                        // retrieves of this library when allowed (from IsiX).
                        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                        self.scp_stop = Some(stop.clone());
                        let tx = self.pacs_tx.clone();
                        let ctx_c = ctx.clone();
                        let config = crate::net::rnet::scp::ScpConfig {
                            ae_title: self.pacs_nodes.first().map(|n| n.local_ae_title.trim().to_string()).filter(|a| !a.is_empty()).unwrap_or_else(|| "SEKHMETX".into()),
                            out_dir: crate::db::managed_studies_dir().join("pacs_scp_incoming"),
                            library: self.scp_share.then(|| crate::db::default_db_dir().join("sekhmetx.db")),
                            nodes: self.pacs_nodes.clone(),
                            only_listed: self.scp_only_listed,
                            allow: self.scp_allow.clone(),
                            tls: tls_cfg,
                        };
                        self.pacs_status = Some(crate::i18n::lf("Listening for C-STORE SCP on port {port}…", "Escuchando C-STORE SCP en puerto {port}…", &[("port", &port)]));
                        let events: std::sync::Arc<dyn Fn(crate::net::rnet::scp::Event) + Send + Sync> = std::sync::Arc::new(move |e| {
                            use crate::net::rnet::scp::Event;
                            let msg = match e {
                                Event::Received { dir, count, .. } => {
                                    let _ = tx.send(crate::app::PacsBgResult::ScpReceived(dir, count));
                                    None
                                }
                                Event::Refused { peer_ae, peer_addr } => Some(crate::i18n::lf(
                                    "Refused {ae} ({address}): it is not in the list of devices allowed to connect.",
                                    "Se rechazó a {ae} ({address}): no está en la lista de equipos autorizados.",
                                    &[("ae", &peer_ae), ("address", &peer_addr)],
                                )),
                                Event::Committed { peer_ae, commitment } => Some(crate::i18n::lf(
                                    "{ae} confirms it holds {n} images; {f} not held.",
                                    "{ae} confirma que guarda {n} imágenes; {f} no guardadas.",
                                    &[("ae", &peer_ae), ("n", &commitment.committed.len()), ("f", &commitment.failed.len())],
                                )),
                                Event::Moved { peer_ae, destination, sent, failed } => Some(crate::i18n::lf(
                                    "At {ae}'s request, sent {n} images to {dest} ({f} failed).",
                                    "A pedido de {ae}, se enviaron {n} imágenes a {dest} ({f} fallidas).",
                                    &[("ae", &peer_ae), ("n", &sent), ("dest", &destination), ("f", &failed)],
                                )),
                                Event::Answered { .. } | Event::Error(_) => None,
                            };
                            if let Some(m) = msg {
                                let _ = tx.send(crate::app::PacsBgResult::Routing(m));
                            }
                            ctx_c.request_repaint();
                        });
                        std::thread::spawn(move || crate::net::rnet::scp::serve(listener, stop, config, events));
                    }
                    Err(e) => {
                        self.pacs_status = Some(format!("SCP bind error: {e}"));
                    }
                },
                }
            }
        });
        // Guided Direct Modality Receive setup card (auto-detected LAN IP, AE Title, and Port)
        {
            static LAN_IP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            let lan_ip = LAN_IP.get_or_init(|| {
                std::net::UdpSocket::bind("0.0.0.0:0")
                    .and_then(|s| {
                        s.connect("1.1.1.1:80")?;
                        s.local_addr()
                    })
                    .map(|addr| addr.ip().to_string())
                    .unwrap_or_else(|_| "127.0.0.1".to_string())
            });
            let ae_title = self
                .pacs_nodes
                .first()
                .map(|n| n.local_ae_title.trim().to_string())
                .filter(|a| !a.is_empty())
                .unwrap_or_else(|| "SEKHMETX".to_string());
            let port_str = self.scp_port.trim();
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(crate::i18n::l(
                            "Direct Modality Receive:",
                            "Recepción directa desde modalidad:",
                        ))
                        .small()
                        .strong(),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "AE: {ae_title}  ·  IP: {lan_ip}  ·  Port: {port_str}"
                        ))
                        .monospace()
                        .small(),
                    );
                    if ui
                        .small_button(crate::i18n::l("Copy Setup", "Copiar datos"))
                        .clicked()
                    {
                        let txt = format!("AE Title: {ae_title}\nHost / IP: {lan_ip}\nPort: {port_str}");
                        ctx.copy_text(txt);
                        self.pacs_status = Some(
                            crate::i18n::l(
                                "Copied Direct Modality Receive settings to clipboard.",
                                "Datos de recepción directa copiados al portapapeles.",
                            )
                            .into(),
                        );
                    }
                });
                ui.label(
                    egui::RichText::new(crate::i18n::l(
                        "Enter this AE Title, IP, and Port as a DICOM Send destination on your CT, MR, or US scanner, then click Start Listener above.",
                        "Configure este AE Title, IP y Puerto como destino DICOM en su escáner TC, RM o Ecógrafo y pulse Iniciar receptor arriba.",
                    ))
                    .small()
                    .color(crate::ui::theme::dim_text(ui)),
                );
            });
        }
        if self.scp_tls_enabled {
            let listening = self.scp_stop.is_some();
            ui.horizontal(|ui| {
                ui.label(crate::i18n::l("Server cert PEM:", "Certificado servidor PEM:"));
                ui.add_enabled(!listening, egui::TextEdit::singleline(&mut self.scp_tls_cert).desired_width(150.0));
                ui.label(crate::i18n::l("Key PEM:", "Clave PEM:"));
                ui.add_enabled(!listening, egui::TextEdit::singleline(&mut self.scp_tls_key).desired_width(150.0));
            });
        }

        self.draw_receiver_settings(ui);
        ui.separator();
        self.draw_auto_queries(ui);
        ui.separator();
        ui.label(
            egui::RichText::new(crate::i18n::l("Add DICOM (DIMSE) Node", "Agregar nodo DICOM (DIMSE)"))
            .strong(),
        );
        ui.horizontal(|ui| {
            ui.label(crate::i18n::l("Name:", "Nombre:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_pacs_name)
                    .desired_width(110.0)
                    .hint_text("Local PACS"),
            );
            ui.label("Called AE:");
            ui.add(
                egui::TextEdit::singleline(&mut self.new_pacs_ae)
                    .desired_width(90.0)
                    .hint_text("ORTHANC"),
            );
            ui.label("Local AE:");
            ui.add(
                egui::TextEdit::singleline(&mut self.new_pacs_local_ae).desired_width(90.0),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Host:");
            ui.add(
                egui::TextEdit::singleline(&mut self.new_pacs_host)
                    .desired_width(180.0)
                    .hint_text("127.0.0.1"),
            );
            ui.label(crate::i18n::l("Port:", "Puerto:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_pacs_port).desired_width(60.0),
            );
            ui.checkbox(&mut self.new_pacs_tls, "TLS");
            let port_ok = self.new_pacs_port.trim().parse::<u16>().ok().filter(|&p| p > 0);
            let candidate = port_ok.map(|port| crate::net::PacsNode {
                name: self.new_pacs_name.trim().to_string(),
                ae_title: self.new_pacs_ae.trim().to_string(),
                host: self.new_pacs_host.trim().to_string(),
                port,
                local_ae_title: self.new_pacs_local_ae.trim().to_string(),
                use_tls: self.new_pacs_tls,
                retrieve_method: crate::net::RetrieveMethod::Auto,
                activated: true,
                tls_settings: crate::net::tls::TlsNodeSettings {
                    enabled: self.new_pacs_tls,
                    verification: self.new_pacs_tls_verification,
                    ca_cert_path: self.new_pacs_tls_ca.trim().to_string(),
                    ..Default::default()
                },
            });
            let valid = candidate
                .as_ref()
                .is_some_and(|n| !n.name.is_empty() && n.is_valid());
            if ui
                .add_enabled(valid, egui::Button::new(crate::i18n::l("Add", "Agregar")))
                .clicked()
                && let Some(node) = candidate
            {
                self.pacs_nodes.push(node);
                self.selected_pacs_node = self.pacs_nodes.len() - 1;
                self.new_pacs_name.clear();
                self.new_pacs_ae.clear();
                self.new_pacs_host.clear();
                self.new_pacs_tls_ca.clear();
                if let Some(ref db) = self.db {
                    crate::settings::AppSettings::new(db).set_pacs_nodes(&self.pacs_nodes);
                }
            }
        });
        if self.new_pacs_tls {
            ui.horizontal(|ui| {
                ui.label(crate::i18n::l("TLS verify:", "Verificar TLS:"));
                egui::ComboBox::from_id_salt("new_pacs_tls_verify")
                    .width(90.0)
                    .selected_text(match self.new_pacs_tls_verification {
                        crate::net::tls::TlsVerification::Require => crate::i18n::l("Require", "Requerir"),
                        crate::net::tls::TlsVerification::Verify => crate::i18n::l("Verify", "Verificar"),
                        crate::net::tls::TlsVerification::Ignore => crate::i18n::l("Ignore", "Ignorar"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.new_pacs_tls_verification, crate::net::tls::TlsVerification::Require, crate::i18n::l("Require", "Requerir"));
                        ui.selectable_value(&mut self.new_pacs_tls_verification, crate::net::tls::TlsVerification::Verify, crate::i18n::l("Verify", "Verificar"));
                        ui.selectable_value(&mut self.new_pacs_tls_verification, crate::net::tls::TlsVerification::Ignore, crate::i18n::l("Ignore", "Ignorar"));
                    });
                ui.label(crate::i18n::l("CA PEM (optional):", "CA PEM (opcional):"));
                ui.add(egui::TextEdit::singleline(&mut self.new_pacs_tls_ca).desired_width(180.0));
            });
        }
    }

    pub(super) fn draw_rename_zip_modal(&mut self, ctx: &egui::Context) {
        let Some((study_uid, zip_path)) = self.rename_zip_target.clone() else {
            return;
        };
        let title = crate::i18n::l("Rename .zip file", "Renombrar archivo .zip");
        let mut open = true;
        let mut do_rename = false;
        let mut cancel = false;
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                let cur_name = zip_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("archive.zip");
                ui.label(format!(
                    "{} {cur_name}",
                    crate::i18n::l("Current file:", "Archivo actual:")
                ));
                ui.add_space(4.0);
                ui.label(crate::i18n::l("New name (without .zip):", "Nuevo nombre (sin .zip):"));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.rename_zip_text)
                        .desired_width(f32::INFINITY),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_rename = true;
                }
                ui.add_space(4.0);
                ui.small(crate::i18n::l("Manual renaming prevents auto-rename from overwriting this file's name.", "Renombrar manualmente evita que el renombrado automático sobrescriba este archivo."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.rename_zip_text.trim().is_empty(),
                            egui::Button::new(crate::i18n::l("Rename", "Renombrar")),
                        )
                        .clicked()
                    {
                        do_rename = true;
                    }
                    if ui
                        .button(crate::i18n::l("Cancel", "Cancelar"))
                        .clicked()
                    {
                        cancel = true;
                    }
                });
            });

        if do_rename {
            match crate::dicom_index::rename_zip_file(&zip_path, &self.rename_zip_text) {
                Ok(new_path) => {
                    self.manually_renamed_zips.insert(study_uid);
                    if let Some(ref db) = self.db {
                        crate::settings::AppSettings::new(db)
                            .set_manually_renamed_zips(&self.manually_renamed_zips);
                    }
                    let fname = new_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("archive.zip");
                    self.message = Some(crate::i18n::lf("Renamed ZIP to: {fname}", "ZIP renombrado manualmente a: {fname}", &[("fname", &fname)]));
                    self.rename_zip_target = None;
                }
                Err(e) => {
                    self.message = Some(format!("ZIP rename failed: {e}"));
                }
            }
        } else if !open || cancel {
            self.rename_zip_target = None;
        }
    }

    /// Interactive Teaching Slides exporter dialog (inspired by `dicom-slides`):
    /// lets the reader export either the current slice, a chosen slice sub-range (e.g. just the liver),
    /// or the full series, optionally with Coronal & Sagittal MPR planes.
    pub(super) fn draw_slides_export_modal(&mut self, ctx: &egui::Context) {
        if !self.show_slides_modal {
            return;
        }
        let t = crate::i18n::l;
        let vp_idx = self.active_viewport;
        let total_slices = self
            .viewport_series(vp_idx)
            .map(|s| s.slices.len())
            .unwrap_or(0);
        let cur_slice = self.viewports[vp_idx].slice.min(total_slices.saturating_sub(1));
        let has_volume = self.viewport_volume(vp_idx).is_some();

        let mut open = self.show_slides_modal;
        let mut cancel = false;
        let mut do_export = false;
        responsive_window(
            t(
                "Export Interactive Teaching Slides (.html)",
                "Exportar Diapositivas Interactivas (.html)",
            ),
            ctx,
            490.0,
            440.0,
        )
        .open(&mut open)
        .show(ctx, |ui| {
            if total_slices == 0 {
                ui.label(t(
                    "Open a series first to export interactive slides.",
                    "Abra una serie primero para exportar diapositivas interactivas.",
                ));
                return;
            }
            ui.label(
                egui::RichText::new(t(
                    "Creates one self-contained, offline, anonymized HTML slide viewer with live Window/Level, presets, scrolling, cine playback, and zoom.",
                    "Crea un único archivo HTML interactivo, sin conexión y anonimizado, con ventana/nivel en vivo, presets, desplazamiento, cine y zoom.",
                ))
                .small()
                .color(crate::ui::theme::dim_text(ui)),
            );
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label(t("Slide Title:", "Título:"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.slides_title)
                        .desired_width(310.0)
                        .hint_text(t("Teaching Case (anonymized)", "Caso Clínico (anonimizado)")),
                );
            });
            ui.add_space(6.0);

            ui.label(egui::RichText::new(t("What to export:", "Qué exportar:")).strong());
            ui.horizontal(|ui| {
                if crate::ui::icons::choice(
                    ui,
                    self.slides_scope_mode == 0,
                    t("Current Image Only", "Solo Imagen Actual"),
                )
                .clicked()
                {
                    self.slides_scope_mode = 0;
                }
                if crate::ui::icons::choice(
                    ui,
                    self.slides_scope_mode == 1,
                    t("Slice Range", "Rango de Cortes"),
                )
                .clicked()
                {
                    self.slides_scope_mode = 1;
                }
                if crate::ui::icons::choice(
                    ui,
                    self.slides_scope_mode == 2,
                    t("Full Series", "Serie Completa"),
                )
                .clicked()
                {
                    self.slides_scope_mode = 2;
                }
            });

            let max_idx = total_slices.saturating_sub(1);
            self.slides_range_start = self.slides_range_start.min(max_idx);
            self.slides_range_end = self.slides_range_end.min(max_idx);

            if self.slides_scope_mode == 0 {
                ui.add_space(4.0);
                ui.label(format!(
                    "{} {} / {} {}",
                    t("Exports slice", "Exporta el corte"),
                    cur_slice + 1,
                    total_slices,
                    t(
                        "(full 16-bit precision for live W/L adjustments).",
                        "(precisión de 16 bits para ajustar ventana/nivel en vivo)."
                    )
                ));
            } else if self.slides_scope_mode == 1 {
                ui.add_space(4.0);
                let mut start_1 = self.slides_range_start + 1;
                let mut end_1 = self.slides_range_end + 1;
                ui.horizontal(|ui| {
                    ui.label(t("From slice:", "Desde corte:"));
                    if ui
                        .add(egui::DragValue::new(&mut start_1).range(1..=total_slices))
                        .changed()
                    {
                        self.slides_range_start = start_1.saturating_sub(1);
                    }
                    if ui
                        .small_button(t("Set = Current", "Usar Actual"))
                        .clicked()
                    {
                        self.slides_range_start = cur_slice;
                    }
                    ui.separator();
                    ui.label(t("To slice:", "Hasta corte:"));
                    if ui
                        .add(egui::DragValue::new(&mut end_1).range(1..=total_slices))
                        .changed()
                    {
                        self.slides_range_end = end_1.saturating_sub(1);
                    }
                    if ui
                        .small_button(t("Set = Current", "Usar Actual"))
                        .clicked()
                    {
                        self.slides_range_end = cur_slice;
                    }
                });
                let lo = self.slides_range_start.min(self.slides_range_end);
                let hi = self.slides_range_start.max(self.slides_range_end);
                let count = hi - lo + 1;
                ui.label(
                    egui::RichText::new(format!(
                        "{}: {} – {} ({count} {})",
                        t("Selected range", "Rango seleccionado"),
                        lo + 1,
                        hi + 1,
                        t("images", "imágenes")
                    ))
                    .small()
                    .color(crate::ui::theme::dim_text(ui)),
                );
            } else {
                ui.add_space(4.0);
                ui.label(format!(
                    "{} ({total_slices} {})",
                    t("Exports all slices in the active series", "Exporta todos los cortes de la serie activa"),
                    t("images", "imágenes")
                ));
            }

            if self.slides_scope_mode != 0 {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(t(
                        "Multi-planar planes (for selected region):",
                        "Planos multiplanares (para la región seleccionada):",
                    ))
                    .strong(),
                );
                ui.add_enabled_ui(has_volume, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.slides_inc_cor, t("Include Coronal MPR", "Incluir MPR Coronal"));
                        ui.checkbox(&mut self.slides_inc_sag, t("Include Sagittal MPR", "Incluir MPR Sagital"));
                    });
                });
                if !has_volume {
                    ui.label(
                        egui::RichText::new(t(
                            "3D volume still loading or unavailable — only the native plane will be exported.",
                            "Volumen 3D aún cargando o no disponible: se exportará solo el plano nativo.",
                        ))
                        .small()
                        .color(crate::ui::theme::warn_color(ui)),
                    );
                }
            }

            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(t(
                                "Export Interactive Slides (.html)…",
                                "Exportar Diapositivas (.html)…",
                            ))
                            .strong(),
                        )
                        .fill(crate::ui::theme::accent()),
                    )
                    .clicked()
                {
                    do_export = true;
                }
                if ui.button(t("Cancel", "Cancelar")).clicked() {
                    cancel = true;
                }
            });
        });

        self.show_slides_modal = open && !cancel;
        if do_export {
            let Some(series) = self.viewport_series(vp_idx).cloned() else {
                return;
            };
            let volume = self.viewport_volume(vp_idx).cloned();
            let frame_opt = self.viewport_frame(vp_idx).cloned();
            let initial_window = frame_opt
                .as_ref()
                .map(|f| self.effective_window(vp_idx, f))
                .unwrap_or_else(|| crate::imaging::Window::new(40.0, 400.0));
            let invert = self.viewports[vp_idx].effective_invert();
            let scope = match self.slides_scope_mode {
                0 => crate::export_slides::SlideScope::CurrentImage(cur_slice),
                1 => crate::export_slides::SlideScope::SliceRange {
                    start: self.slides_range_start.min(self.slides_range_end),
                    end: self.slides_range_start.max(self.slides_range_end),
                },
                _ => crate::export_slides::SlideScope::FullSeries,
            };
            let title = if self.slides_title.trim().is_empty() {
                if series.description.is_empty() {
                    "SekhmetX Interactive Slide".to_string()
                } else {
                    series.description.clone()
                }
            } else {
                self.slides_title.trim().to_string()
            };
            let opts = crate::export_slides::SlideExportOptions {
                title,
                scope,
                include_coronal: self.slides_scope_mode != 0 && self.slides_inc_cor,
                include_sagittal: self.slides_scope_mode != 0 && self.slides_inc_sag,
                initial_window,
                invert,
                max_dim: 512,
            };
            let Some(out_path) = rfd::FileDialog::new()
                .add_filter("Interactive HTML Slide", &["html"])
                .set_file_name("teaching_slides.html")
                .save_file()
            else {
                return;
            };
            match crate::export_slides::export_interactive_slides_html(
                &series,
                volume.as_deref(),
                &opts,
                &out_path,
            ) {
                Ok(summary) => {
                    let planes_list = summary.planes.join(" + ");
                    // The slides carry only pixels, but text burned into them (ultrasound,
                    // screen captures) stays: warn as the anonymized DICOM export does.
                    let burned_in = series
                        .slices
                        .first()
                        .is_some_and(|sl| crate::export::has_likely_burned_in_text(&sl.path));
                    let mut msg = crate::i18n::lf("Saved interactive slides ({v0} images · {planes_list}): {v1}", "Diapositivas interactivas guardadas ({v0} imágenes · {planes_list}): {v1}", &[("v0", &summary.total_frames), ("planes_list", &planes_list), ("v1", &out_path.display())]);
                    if burned_in {
                        msg.push_str(crate::i18n::l(" · Warning: patient text may be burned into the pixels; check the images before sharing.", " · Atención: puede haber texto del paciente grabado en la imagen; revíselas antes de compartir."));
                    }
                    self.message = Some(msg);
                    self.show_slides_modal = false;
                }
                Err(e) => {
                    self.message = Some(crate::i18n::lf("Slides export failed: {e}", "Error al exportar diapositivas: {e}", &[("e", &format!("{:#}", e))]));
                }
            }
        }
    }

    /// Unified Local AI Models Manager & Anatomy "Study Mode" panel:
    /// install/run optional on-demand local Python/ONNX model packs (TotalSegmentator,
    /// SynthSeg, MedSAM2, autoPET, BraTS, or custom local CLI/ONNX models), inspect organ
    /// volumes & derived clinical metrics, and review AI findings before inserting into reports.
    pub(super) fn draw_totalseg_modal(&mut self, ctx: &egui::Context) {
        if !self.show_totalseg_modal {
            return;
        }
        let es = self.lang == crate::i18n::Lang::Es;
        let t = crate::i18n::l;
        let vp_idx = self.active_viewport;
        let active_sel = self.viewports[vp_idx].selected;
        let exe_found = self
            .totalseg_exe_cache
            .get_or_insert_with(crate::imaging::totalseg::find_totalseg_executable)
            .clone();
        let pack_statuses = self
            .ai_pack_statuses
            .get_or_insert_with(crate::imaging::ai_models::probe_all_packs)
            .clone();

        let selected_pack = self.ai_selected_pack;
        let selected_status = pack_statuses
            .iter()
            .find(|s| s.pack == selected_pack)
            .cloned()
            .unwrap_or(crate::imaging::ai_models::AiModelStatus {
                pack: selected_pack,
                installed: false,
                offline_ready: false,
                disk_mb: 0,
                runner_path: None,
            });
        let pack_ready = if selected_pack == crate::imaging::ai_models::AiModelPack::TotalSegmentator {
            exe_found.is_some()
        } else {
            selected_status.installed
        };

        let mut open = self.show_totalseg_modal;
        let mut launch_install_pack: Option<crate::imaging::ai_models::AiModelPack> = None;
        let mut uninstall_pack_req: Option<crate::imaging::ai_models::AiModelPack> = None;
        let mut pick_weights_pack: Option<crate::imaging::ai_models::AiModelPack> = None;
        let mut launch_run_pack: Option<crate::imaging::ai_models::AiModelPack> = None;
        let mut launch_run_custom: Option<crate::imaging::ai_models::CustomAiModel> = None;
        let mut import_file = false;
        let mut import_folder = false;
        let mut export_nifti = false;
        let mut export_nrrd = false;
        let mut export_dicom_seg = false;
        let mut run_grow_3d = false;
        let mut clear_overlay = false;

        responsive_window(
            t(
                "Local AI Models & Study Mode",
                "Modelos IA Locales y Modo Estudio",
            ),
            ctx,
            560.0,
            580.0,
        )
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(t(
                    "Download only the local AI packs you need. Once installed, every model runs offline on your computer.",
                    "Descargue solo los paquetes IA locales que necesite. Una vez instalados, todos funcionan sin conexión en su equipo.",
                ))
                .small()
                .color(crate::ui::theme::dim_text(ui)),
            );
            ui.add_space(6.0);

            // Model Pack Selector Strip
            ui.horizontal_wrapped(|ui| {
                for st in &pack_statuses {
                    let is_inst = if st.pack == crate::imaging::ai_models::AiModelPack::TotalSegmentator {
                        exe_found.is_some()
                    } else {
                        st.installed
                    };
                    let dot = if is_inst { "✓ " } else { "○ " };
                    let lbl = format!("{dot}{}", st.pack.display_name());
                    if ui
                        .selectable_label(self.ai_selected_pack == st.pack, lbl)
                        .clicked()
                    {
                        self.ai_selected_pack = st.pack;
                    }
                }
            });
            ui.add_space(4.0);

            // Selected Pack Details & Install / Offline Status Card
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .corner_radius(6)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(selected_pack.display_name());
                        ui.label(
                            egui::RichText::new(format!(
                                "[{} · {}]",
                                selected_pack.modalities(),
                                selected_pack.approx_size_label()
                            ))
                            .small()
                            .color(crate::ui::theme::dim_text(ui)),
                        );
                    });
                    ui.label(
                        egui::RichText::new(selected_pack.summary(es))
                            .small()
                            .color(crate::ui::theme::dim_text(ui)),
                    );
                    ui.add_space(4.0);

                    ui.horizontal_wrapped(|ui| {
                        if pack_ready {
                            let disk_txt = if selected_status.disk_mb > 0 {
                                format!(" ({} MB)", selected_status.disk_mb)
                            } else {
                                String::new()
                            };
                            ui.label(
                                egui::RichText::new(format!(
                                    "{}{disk_txt}",
                                    t("✓ Installed · Offline ready", "✓ Instalado · Listo sin conexión")
                                ))
                                .color(crate::ui::theme::ok_color(ui))
                                .strong(),
                            );
                            if selected_pack == crate::imaging::ai_models::AiModelPack::TotalSegmentator
                                && !cfg!(target_os = "macos")
                            {
                                ui.add_enabled_ui(!self.totalseg_busy, |ui| {
                                    if ui
                                        .small_button(t("Setup / Update GPU", "Configurar / Actualizar GPU"))
                                        .on_hover_text(t(
                                            "Auto-detects NVIDIA CUDA, AMD ROCm, or Intel Arc XPU and installs matching PyTorch GPU support",
                                            "Detecta automáticamente NVIDIA CUDA, AMD ROCm o Intel Arc XPU e instala PyTorch con soporte GPU",
                                        ))
                                        .clicked()
                                    {
                                        launch_install_pack = Some(selected_pack);
                                    }
                                });
                            }
                            if selected_pack != crate::imaging::ai_models::AiModelPack::TotalSegmentator {
                                ui.add_enabled_ui(!self.totalseg_busy, |ui| {
                                    if ui
                                        .small_button(t("Weights / .onnx…", "Pesos / .onnx…"))
                                        .on_hover_text(t(
                                            "Optional: point to a local .onnx or checkpoint file for air-gapped offline inference",
                                            "Opcional: seleccione un archivo local .onnx o checkpoint para inferencia sin conexión",
                                        ))
                                        .clicked()
                                    {
                                        pick_weights_pack = Some(selected_pack);
                                    }
                                });
                            }
                            ui.add_enabled_ui(!self.totalseg_busy, |ui| {
                                if ui
                                    .small_button(t("Remove Pack", "Quitar Paquete"))
                                    .on_hover_text(t(
                                        "Delete this model pack's local folder to free disk space",
                                        "Eliminar la carpeta local de este paquete para liberar espacio",
                                    ))
                                    .clicked()
                                {
                                    uninstall_pack_req = Some(selected_pack);
                                }
                            });
                        } else {
                            ui.label(
                                egui::RichText::new(t(
                                    "Not installed yet",
                                    "Aún no instalado",
                                ))
                                .color(crate::ui::theme::warn_color(ui)),
                            );
                            ui.add_enabled_ui(!self.totalseg_busy, |ui| {
                                if ui
                                    .button(t("Install Pack (Python / ONNX)", "Instalar Paquete (Python / ONNX)"))
                                    .clicked()
                                {
                                    launch_install_pack = Some(selected_pack);
                                }
                            });
                        }
                    });
                    if let Some(w) = self.ai_registry.weight_paths.get(selected_pack.id())
                        && !w.is_empty()
                    {
                        ui.label(
                            egui::RichText::new(format!("{} {w}", t("Local weights:", "Pesos locales:")))
                                .small()
                                .monospace()
                                .color(crate::ui::theme::dim_text(ui)),
                        );
                    }
                });

            ui.add_space(4.0);
            if selected_pack == crate::imaging::ai_models::AiModelPack::TotalSegmentator {
                ui.horizontal(|ui| {
                    ui.label(t("Task:", "Tarea:"));
                    egui::ComboBox::from_id_salt("totalseg_task_combo")
                        .selected_text(self.totalseg_task.label(es))
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            for task in crate::imaging::totalseg::TotalSegTask::ALL {
                                ui.selectable_value(&mut self.totalseg_task, task, task.label(es));
                            }
                        });
                });
            } else if selected_pack == crate::imaging::ai_models::AiModelPack::MedSam2 {
                ui.label(
                    egui::RichText::new(t(
                        "Tip: Place a Point ROI (T) inside the lesion or organ on the current slice before running MedSAM2.",
                        "Consejo: Coloque un Punto ROI (T) dentro de la lesión u órgano en el corte actual antes de ejecutar MedSAM2.",
                    ))
                    .small()
                    .color(crate::ui::theme::warn_color(ui)),
                );
            }
            ui.horizontal(|ui| {
                if selected_pack == crate::imaging::ai_models::AiModelPack::TotalSegmentator {
                    ui.checkbox(&mut self.totalseg_fast, t("Fast mode (3 mm)", "Modo rápido (3 mm)"));
                }
                ui.checkbox(
                    &mut self.totalseg_gpu,
                    t("Use GPU (CUDA / ROCm / XPU / Metal)", "Usar GPU (CUDA / ROCm / XPU / Metal)"),
                );
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(!self.totalseg_busy && active_sel.is_some() && pack_ready, |ui| {
                    let run_lbl = format!(
                        "{} {}",
                        t("Run", "Ejecutar"),
                        selected_pack.display_name()
                    );
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new(run_lbl).strong())
                                .fill(crate::ui::theme::accent()),
                        )
                        .clicked()
                    {
                        launch_run_pack = Some(selected_pack);
                    }
                });
                ui.add_enabled_ui(!self.totalseg_busy && active_sel.is_some(), |ui| {
                    if ui
                        .button(t(
                            "Import NIfTI / NRRD…",
                            "Importar NIfTI / NRRD…",
                        ))
                        .on_hover_text(t(
                            "Loads mask using the selected pack's anatomical labels & clinical metrics (e.g. SynthSeg brain volumetrics, BraTS ET/TC/WT)",
                            "Carga la máscara con las etiquetas anatómicas y métricas clínicas del paquete seleccionado (ej. volumetría SynthSeg, BraTS ET/TC/WT)",
                        ))
                        .clicked()
                    {
                        import_file = true;
                    }
                    if ui
                        .button(t("Import Mask Folder…", "Importar Carpeta…"))
                        .clicked()
                    {
                        import_folder = true;
                    }
                });
            });

            // Optional Custom Local AI Models (ONNX / Python / CLI)
            ui.add_space(4.0);
            ui.collapsing(
                t("Custom Local AI Models (ONNX / CLI)", "Modelos IA Locales Personalizados (ONNX / CLI)"),
                |ui| {
                    let mut remove_idx: Option<usize> = None;
                    for (idx, cm) in self.ai_registry.custom_models.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(&cm.name);
                            ui.label(
                                egui::RichText::new(format!("[{}]", cm.modalities))
                                    .small()
                                    .color(crate::ui::theme::dim_text(ui)),
                            );
                            ui.add_enabled_ui(!self.totalseg_busy && active_sel.is_some(), |ui| {
                                if ui.small_button(t("Run", "Ejecutar")).clicked() {
                                    launch_run_custom = Some(cm.clone());
                                }
                            });
                            if ui.small_button("✕").clicked() {
                                remove_idx = Some(idx);
                            }
                        });
                    }
                    if let Some(i) = remove_idx {
                        self.ai_registry.custom_models.remove(i);
                        self.ai_registry
                            .save(&crate::imaging::ai_models::AiModelRegistry::default_path());
                    }
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.ai_custom_name)
                                .desired_width(120.0)
                                .hint_text(t("Model name", "Nombre del modelo")),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.ai_custom_mod)
                                .desired_width(70.0)
                                .hint_text("CT / MR"),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.ai_custom_cmd)
                                .desired_width(90.0)
                                .hint_text("python3"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.ai_custom_args)
                                .desired_width(340.0)
                                .hint_text("script.py --input {in_dir} --output {out_nii} --device {device}"),
                        );
                        if ui.small_button(t("Add Model", "Añadir Modelo")).clicked()
                            && !self.ai_custom_name.trim().is_empty()
                            && !self.ai_custom_cmd.trim().is_empty()
                        {
                            self.ai_registry.custom_models.push(
                                crate::imaging::ai_models::CustomAiModel {
                                    name: self.ai_custom_name.trim().to_string(),
                                    command: self.ai_custom_cmd.trim().to_string(),
                                    args_template: self.ai_custom_args.trim().to_string(),
                                    modalities: self.ai_custom_mod.trim().to_string(),
                                },
                            );
                            self.ai_custom_name.clear();
                            self.ai_registry
                                .save(&crate::imaging::ai_models::AiModelRegistry::default_path());
                        }
                    });
                },
            );

            if self.totalseg_busy {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    let live = self.totalseg_status.as_deref().unwrap_or(t(
                        "Running in background… (you can keep viewing images)",
                        "Ejecutando en segundo plano… (puede seguir viendo imágenes)",
                    ));
                    ui.add(egui::Label::new(egui::RichText::new(live).small()).truncate());
                });
                if !self.totalseg_log.is_empty() {
                    egui::Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .corner_radius(4)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            for line in self.totalseg_log.iter().rev().take(5).rev() {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(line)
                                            .monospace()
                                            .size(10.5)
                                            .color(crate::ui::theme::dim_text(ui)),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                }
            } else if let Some(ref st) = self.totalseg_status {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(st).small());
            }

            ui.separator();
            // 3D Slicer-inspired Semi-Automatic 3D Lesion Volume (Grow from Point ROI)
            ui.collapsing(
                t(
                    "3D Lesion Volume (Grow from Point ROI)",
                    "Volumen de Lesión 3D (Crecer desde Punto)",
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(t("Name:", "Nombre:"));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.grow3d_name)
                                .desired_width(130.0)
                                .hint_text(crate::i18n::l("Lesion 1", "Lesión 1")),
                        );
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(t("Grow 3D Volume", "Crecer Volumen 3D"))
                                        .strong(),
                                )
                                .fill(crate::ui::theme::accent()),
                            )
                            .on_hover_text(t(
                                "Place a Point (T) inside a lesion first, then click to compute its 3D volume (cm³)",
                                "Coloque un Punto (T) dentro de una lesión primero y pulse para calcular su volumen 3D (cm³)",
                            ))
                            .clicked()
                        {
                            run_grow_3d = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Slider::new(&mut self.grow3d_tolerance, 5.0..=300.0)
                                .text(t("± Tol.", "± Tol."))
                                .suffix(" HU")
                                .fixed_decimals(0),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.grow3d_radius_mm, 5.0..=200.0)
                                .text(t("Max R", "Radio máx."))
                                .suffix(" mm")
                                .fixed_decimals(0),
                        );
                    });
                    if let Some(ref sum) = self.grow3d_last_summary {
                        let sum_clone = sum.clone();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(&sum_clone)
                                    .small()
                                    .monospace()
                                    .color(crate::ui::theme::ok_color(ui)),
                            );
                            if ui
                                .small_button(t("Insert into Report", "Insertar en informe"))
                                .clicked()
                            {
                                if !self.report_ed.text.is_empty() && !self.report_ed.text.ends_with('\n') {
                                    self.report_ed.text.push('\n');
                                }
                                self.report_ed.text.push_str(&format!("3D Lesion Volumetry: {sum_clone}\n"));
                                self.report_ed.open = true;
                                self.message = Some(
                                    t("Inserted 3D lesion volume into Report Editor.", "Volumen 3D insertado en el informe.")
                                        .into(),
                                );
                            }
                        });
                    }
                },
            );

            ui.separator();
            let mut insert_ai_volumes: Option<String> = None;
            if let Some(ref mut ov) = self.anatomy_overlay {
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut self.anatomy_visible,
                        t("Show Overlay (Study Mode)", "Mostrar Superposición (Modo Estudio)"),
                    );
                    ui.label(t("Opacity:", "Opacidad:"));
                    if ui
                        .add(egui::Slider::new(&mut self.anatomy_opacity, 0.05..=0.95).fixed_decimals(2))
                        .changed()
                    {
                        changed = true;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button(t("All", "Todas")).clicked() {
                        for s in &mut ov.structures {
                            s.visible = true;
                        }
                        changed = true;
                    }
                    if ui.small_button(t("None", "Ninguna")).clicked() {
                        for s in &mut ov.structures {
                            s.visible = false;
                        }
                        changed = true;
                    }
                    if ui.small_button(t("Clear Overlay", "Quitar Máscara")).clicked() {
                        clear_overlay = true;
                    }
                    if ui.small_button(t("Export .nii.gz", "Exportar .nii.gz")).clicked() {
                        export_nifti = true;
                    }
                    if ui.small_button(t("Export .nrrd", "Exportar .nrrd")).clicked() {
                        export_nrrd = true;
                    }
                    if ui.small_button(t("Export DICOM SEG", "Exportar DICOM SEG")).clicked() {
                        export_dicom_seg = true;
                    }
                    if ui
                        .small_button(t("Insert Volumes into Report", "Insertar volúmenes en informe"))
                        .on_hover_text(t(
                            "Insert all currently visible AI-segmented structure volumes into the Report Editor",
                            "Insertar todos los volúmenes de estructuras visibles en el editor de informes",
                        ))
                        .clicked()
                    {
                        let lines: Vec<String> = ov
                            .structures
                            .iter()
                            .filter(|s| s.visible && s.volume_cm3 > 0.0)
                            .map(|s| format!("- {}: {:.1} cm³", s.name, s.volume_cm3))
                            .collect();
                        if !lines.is_empty() {
                            insert_ai_volumes = Some(format!(
                                "AI Volumetric Segmentation:\n{}\n",
                                lines.join("\n")
                            ));
                        }
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "{} {}",
                            ov.structures.len(),
                            t("structures", "estructuras")
                        ))
                        .small()
                        .color(crate::ui::theme::dim_text(ui)),
                    );
                });
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
                    for s in &mut ov.structures {
                        ui.horizontal(|ui| {
                            let (swatch, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                            ui.painter().rect_filled(
                                swatch,
                                2.0,
                                Color32::from_rgb(s.color[0], s.color[1], s.color[2]),
                            );
                            if ui.checkbox(&mut s.visible, &s.name).changed() {
                                changed = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    egui::RichText::new(format!("{:.1} cm³", s.volume_cm3))
                                        .monospace()
                                        .small()
                                        .color(crate::ui::theme::dim_text(ui)),
                                );
                            });
                        });
                    }
                });
                if changed {
                    self.anatomy_rev = self.anatomy_rev.wrapping_add(1);
                    self.anatomy_slice_tex.clear();
                }
            } else {
                ui.label(
                    egui::RichText::new(t(
                        "No anatomy mask loaded yet. Run TotalSegmentator on a CT/MR series or import any DICOM SEG (.dcm), NIfTI (.nii / .nii.gz), or NRRD segmentation mask.",
                        "Sin máscara anatómica cargada. Ejecute TotalSegmentator en una serie TC/RM o importe una segmentación DICOM SEG (.dcm), NIfTI (.nii / .nii.gz) o NRRD.",
                    ))
                    .small()
                    .color(crate::ui::theme::dim_text(ui)),
                );
            }
            if let Some(txt) = insert_ai_volumes {
                if !self.report_ed.text.is_empty() && !self.report_ed.text.ends_with('\n') {
                    self.report_ed.text.push('\n');
                }
                self.report_ed.text.push_str(&txt);
                self.report_ed.open = true;
                self.message = Some(
                    t("Inserted AI organ volumes into Report Editor.", "Volúmenes IA insertados en el informe.")
                        .into(),
                );
            }

            // Reviewable AI Findings (Confirm / Correct / Discard before sending to report)
            if let Some((active_si, _)) = self.viewports[vp_idx].selected
                && let Some(study_uid) = self.study_at(active_si).map(|s| s.uid.clone())
            {
                ui.add_space(6.0);
                ui.separator();
                let mut sync_now = false;
                let mut insert_reviewed = false;
                let mut ai_changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.strong(t(
                        "Reviewable AI Findings (Confirm / Correct / Discard)",
                        "Hallazgos IA revisables (Confirmar / Corregir / Descartar)",
                    ));
                    if ui
                        .small_button(t("Sync from Overlay / 3D Lesion", "Sincronizar desde máscara / lesión 3D"))
                        .clicked()
                    {
                        sync_now = true;
                    }
                    if ui
                        .small_button(t("Insert Confirmed into Report", "Insertar confirmados en informe"))
                        .clicked()
                    {
                        insert_reviewed = true;
                    }
                });
                if sync_now {
                    self.sync_ai_review_from_overlay();
                }
                if let Some(list) = self.ai_review.by_study.get_mut(&study_uid) {
                    let es_lang = self.lang == crate::i18n::Lang::Es;
                    egui::ScrollArea::vertical()
                        .id_salt("ai_review_findings_scroll")
                        .max_height(140.0)
                        .show(ui, |ui| {
                            for f in list.iter_mut() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(f.status.badge())
                                            .strong()
                                            .color(match f.status {
                                                crate::imaging::ai_review::AiReviewStatus::Confirmed => crate::ui::theme::ok_color(ui),
                                                crate::imaging::ai_review::AiReviewStatus::Corrected => crate::ui::theme::warn_color(ui),
                                                crate::imaging::ai_review::AiReviewStatus::Discarded => crate::ui::theme::error_color(ui),
                                                crate::imaging::ai_review::AiReviewStatus::Pending => crate::ui::theme::dim_text(ui),
                                            }),
                                    );
                                    if f.status == crate::imaging::ai_review::AiReviewStatus::Corrected {
                                        if ui.add(egui::TextEdit::singleline(&mut f.corrected_text).desired_width(220.0)).changed() {
                                            ai_changed = true;
                                        }
                                    } else {
                                        ui.label(format!("{}: {}", f.label, f.measurement));
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("✕").on_hover_text(t("Discard", "Descartar")).clicked() {
                                            f.status = crate::imaging::ai_review::AiReviewStatus::Discarded;
                                            ai_changed = true;
                                        }
                                        if ui.small_button("✎").on_hover_text(t("Correct / Edit", "Corregir / Editar")).clicked() {
                                            f.status = crate::imaging::ai_review::AiReviewStatus::Corrected;
                                            ai_changed = true;
                                        }
                                        if ui.small_button("✓").on_hover_text(t("Confirm", "Confirmar")).clicked() {
                                            f.status = crate::imaging::ai_review::AiReviewStatus::Confirmed;
                                            ai_changed = true;
                                        }
                                        ui.label(
                                            egui::RichText::new(f.status.label(es_lang))
                                                .small()
                                                .color(crate::ui::theme::dim_text(ui)),
                                        );
                                    });
                                });
                            }
                        });
                    if ai_changed {
                        self.ai_review
                            .save(&crate::crash_log::app_data_dir().join("ai_findings.json"));
                    }
                    if insert_reviewed
                        && let Some(block) = crate::imaging::ai_review::format_reviewed_ai_report(
                            self.ai_review.by_study.get(&study_uid).map(Vec::as_slice).unwrap_or(&[]),
                            self.lang == crate::i18n::Lang::Es,
                        )
                    {
                        if !self.report_ed.text.is_empty() && !self.report_ed.text.ends_with('\n') {
                            self.report_ed.text.push('\n');
                        }
                        self.report_ed.text.push_str(&block);
                        self.report_ed.text.push('\n');
                        self.report_ed.open = true;
                        self.message = Some(
                            t("Inserted confirmed AI findings into Report Editor.", "Hallazgos IA confirmados insertados en el informe.")
                                .into(),
                        );
                    }
                }
            }
        });

        self.show_totalseg_modal = open;
        if clear_overlay {
            self.anatomy_overlay = None;
            self.anatomy_slice_tex.clear();
        }
        if run_grow_3d {
            self.grow_3d_lesion_at_active_point();
        }
        if (export_nifti || export_nrrd || export_dicom_seg)
            && let Some(ref ov) = self.anatomy_overlay
        {
            let study_uid_opt = self
                .study_at(ov.series_key.0)
                .map(|s| s.uid.clone());
            let spacing = self
                .viewport_volume(vp_idx)
                .map(|v| v.spacing)
                .unwrap_or([1.0, 1.0, 1.0]);
            if export_dicom_seg {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("DICOM Segmentation", &["dcm"])
                    .set_file_name("segmentation.dcm")
                    .save_file()
                {
                    let seg_ctx = self
                        .viewport_series(vp_idx)
                        .map(|ser| crate::imaging::dicom_seg::SegExportContext::from_series(ser, spacing))
                        .unwrap_or_else(|| crate::imaging::dicom_seg::SegExportContext {
                            patient_name: String::new(),
                            patient_id: String::new(),
                            study_instance_uid: study_uid_opt.clone().unwrap_or_default(),
                            series_instance_uid: String::new(),
                            frame_of_reference_uid: String::new(),
                            study_date: String::new(),
                            study_time: String::new(),
                            accession_number: String::new(),
                            spacing,
                            orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                            slices: Vec::new(),
                        });
                    match crate::imaging::dicom_seg::export_anatomy_dicom_seg(
                        ov,
                        &seg_ctx,
                        &path,
                        "SEKHMETX_SEG",
                    ) {
                        Ok(()) => {
                            if let Some(suid) = study_uid_opt {
                                self.study_generated_files
                                    .entry(suid)
                                    .or_default()
                                    .push(path.clone());
                            }
                            self.totalseg_status = Some(crate::i18n::lf(
                                "Exported DICOM SEG: {v0}",
                                "Exportado DICOM SEG: {v0}",
                                &[("v0", &path.display())],
                            ));
                        }
                        Err(e) => self.totalseg_status = Some(format!("{e:#}")),
                    }
                }
            } else if export_nifti {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("NIfTI-1 Compressed", &["nii.gz", "gz"])
                    .set_file_name("segmentation.nii.gz")
                    .save_file()
                {
                    match crate::imaging::totalseg::export_anatomy_nifti_gz(ov, spacing, &path) {
                        Ok(()) => {
                            if let Some(suid) = study_uid_opt {
                                self.study_generated_files
                                    .entry(suid)
                                    .or_default()
                                    .push(path.clone());
                            }
                            self.totalseg_status = Some(crate::i18n::lf("Exported NIfTI: {v0}", "Exportado NIfTI: {v0}", &[("v0", &path.display())]));
                        }
                        Err(e) => self.totalseg_status = Some(format!("{e:#}")),
                    }
                }
            } else if let Some(path) = rfd::FileDialog::new()
                .add_filter("3D Slicer NRRD", &["nrrd"])
                .set_file_name("segmentation.nrrd")
                .save_file()
            {
                match crate::imaging::totalseg::export_anatomy_nrrd(ov, spacing, &path) {
                    Ok(()) => {
                        if let Some(suid) = study_uid_opt {
                            self.study_generated_files
                                .entry(suid)
                                .or_default()
                                .push(path.clone());
                        }
                        self.totalseg_status = Some(crate::i18n::lf("Exported NRRD (3D Slicer): {v0}", "Exportado NRRD (3D Slicer): {v0}", &[("v0", &path.display())]));
                    }
                    Err(e) => self.totalseg_status = Some(format!("{e:#}")),
                }
            }
        }
        if let Some(pack) = uninstall_pack_req {
            match crate::imaging::ai_models::uninstall_pack(pack) {
                Ok(()) => {
                    self.ai_pack_statuses = None;
                    if pack == crate::imaging::ai_models::AiModelPack::TotalSegmentator {
                        self.totalseg_exe_cache = Some(None);
                    }
                    let name = pack.display_name();
                    self.totalseg_status = Some(crate::i18n::lf(
                        "Removed local AI pack: {name}",
                        "Paquete IA local eliminado: {name}",
                        &[("name", &name)],
                    ));
                }
                Err(e) => {
                    self.totalseg_status = Some(format!("{e:#}"));
                }
            }
        }
        if let Some(pack) = pick_weights_pack
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("ONNX / Model Weights", &["onnx", "pt", "pth", "ckpt", "h5"])
                .pick_file()
        {
            self.ai_registry
                .weight_paths
                .insert(pack.id().to_string(), path.display().to_string());
            self.ai_registry
                .save(&crate::imaging::ai_models::AiModelRegistry::default_path());
            let name = pack.display_name();
            let p = path.display().to_string();
            self.totalseg_status = Some(crate::i18n::lf(
                "Saved local weights for {name}: {p}",
                "Pesos locales guardados para {name}: {p}",
                &[("name", &name), ("p", &p)],
            ));
        }
        if let Some(pack) = launch_install_pack {
            self.totalseg_busy = true;
            self.totalseg_log.clear();
            let name = pack.display_name();
            self.totalseg_status = Some(crate::i18n::lf(
                "Installing local AI pack ({name})…",
                "Instalando paquete IA local ({name})…",
                &[("name", &name)],
            ));
            let prefer_gpu = self.totalseg_gpu;
            let tx = self.totalseg_tx.clone();
            let ctx_c = ctx.clone();
            std::thread::spawn(move || {
                let tx_p = tx.clone();
                let ctx_p = ctx_c.clone();
                let res = crate::imaging::ai_models::install_model_pack(
                    pack,
                    prefer_gpu,
                    move |msg| {
                        let _ = tx_p.send(TotalSegBgResult::Progress(msg.to_string()));
                        ctx_p.request_repaint();
                    },
                )
                .map_err(|e| format!("{e:#}"));
                let _ = tx.send(TotalSegBgResult::PackInstalled(pack, res));
                ctx_c.request_repaint();
            });
        }
        if let Some(pack) = launch_run_pack
            && let Some(sel) = active_sel
            && let Some(series) = self.viewport_series(vp_idx).cloned()
        {
            self.totalseg_busy = true;
            self.totalseg_log.clear();
            let name = pack.display_name();
            self.totalseg_status = Some(crate::i18n::lf(
                "Running {name} on active series…",
                "Ejecutando {name} sobre la serie activa…",
                &[("name", &name)],
            ));
            let gpu = self.totalseg_gpu;
            let tx = self.totalseg_tx.clone();
            let ctx_c = ctx.clone();
            if pack == crate::imaging::ai_models::AiModelPack::TotalSegmentator {
                let task = self.totalseg_task;
                let fast = self.totalseg_fast;
                std::thread::spawn(move || {
                    let tx_p = tx.clone();
                    let ctx_p = ctx_c.clone();
                    let res = crate::imaging::totalseg::run_totalseg_on_series(
                        &series,
                        sel,
                        task,
                        fast,
                        gpu,
                        move |msg| {
                            let _ = tx_p.send(TotalSegBgResult::Progress(msg.to_string()));
                            ctx_p.request_repaint();
                        },
                    )
                    .map_err(|e| format!("{e:#}"));
                    let _ = tx.send(TotalSegBgResult::Segmented(res));
                    ctx_c.request_repaint();
                });
            } else {
                let point_prompt = if pack == crate::imaging::ai_models::AiModelPack::MedSam2 {
                    self.viewport_measure_key(vp_idx).and_then(|k| {
                        self.measures.get(&k).and_then(|list| {
                            list.iter().rev().find_map(|m| match m {
                                Measure::Point(p) | Measure::Arrow { tip: p, .. } => {
                                    Some(crate::imaging::ai_models::AiPointPrompt {
                                        x: p.x.max(0.0).round() as usize,
                                        y: p.y.max(0.0).round() as usize,
                                        z: self.viewports[vp_idx].slice,
                                    })
                                }
                                _ => None,
                            })
                        })
                    })
                } else {
                    None
                };
                let weights_opt = self.ai_registry.weight_paths.get(pack.id()).cloned();
                std::thread::spawn(move || {
                    let tx_p = tx.clone();
                    let ctx_p = ctx_c.clone();
                    let res = crate::imaging::ai_models::run_model_pack_on_series(
                        pack,
                        &series,
                        sel,
                        gpu,
                        point_prompt,
                        weights_opt.as_deref(),
                        move |msg| {
                            let _ = tx_p.send(TotalSegBgResult::Progress(msg.to_string()));
                            ctx_p.request_repaint();
                        },
                    )
                    .map_err(|e| format!("{e:#}"));
                    let _ = tx.send(TotalSegBgResult::PackSegmented(pack, res));
                    ctx_c.request_repaint();
                });
            }
        }
        if let Some(custom) = launch_run_custom
            && let Some(sel) = active_sel
            && let Some(series) = self.viewport_series(vp_idx).cloned()
        {
            self.totalseg_busy = true;
            self.totalseg_log.clear();
            let name = custom.name.clone();
            self.totalseg_status = Some(crate::i18n::lf(
                "Running {name} on active series…",
                "Ejecutando {name} sobre la serie activa…",
                &[("name", &name)],
            ));
            let gpu = self.totalseg_gpu;
            let tx = self.totalseg_tx.clone();
            let ctx_c = ctx.clone();
            std::thread::spawn(move || {
                let tx_p = tx.clone();
                let ctx_p = ctx_c.clone();
                let res = crate::imaging::ai_models::run_custom_model_on_series(
                    &custom,
                    &series,
                    sel,
                    gpu,
                    move |msg| {
                        let _ = tx_p.send(TotalSegBgResult::Progress(msg.to_string()));
                        ctx_p.request_repaint();
                    },
                )
                .map_err(|e| format!("{e:#}"));
                let _ = tx.send(TotalSegBgResult::Segmented(res));
                ctx_c.request_repaint();
            });
        }
        if import_file
            && let Some(sel) = active_sel
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("DICOM SEG / NIfTI / NRRD Mask", &["dcm", "nii", "gz", "nrrd"])
                .pick_file()
        {
            let is_dcm = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("dcm"));
            let spacing = self
                .viewport_volume(vp_idx)
                .map(|v| v.spacing)
                .unwrap_or([1.0, 1.0, 1.0]);
            let res = if is_dcm {
                let ser = self.viewport_series(vp_idx);
                crate::imaging::dicom_seg::load_dicom_seg_overlay(&path, sel, ser, spacing)
            } else {
                crate::imaging::ai_models::load_overlay_for_pack(selected_pack, &path, sel)
            };
            match res {
                Ok(ov) => {
                    let n = ov.structures.len();
                    let study_uid = self.study_at(sel.0).map(|s| s.uid.clone());
                    let derived = crate::imaging::ai_models::derive_clinical_findings_for_pack(
                        selected_pack,
                        &ov,
                        spacing,
                    );
                    self.anatomy_overlay = Some(ov);
                    self.anatomy_visible = true;
                    self.anatomy_rev = self.anatomy_rev.wrapping_add(1);
                    self.anatomy_slice_tex.clear();
                    if let Some(uid) = study_uid
                        && !derived.is_empty()
                    {
                        self.ai_review.merge_findings(&uid, derived);
                        self.ai_review
                            .save(&crate::crash_log::app_data_dir().join("ai_findings.json"));
                    }
                    self.totalseg_status = Some(crate::i18n::lf("Loaded {n} structure(s) from {v0}", "Cargadas {n} estructura(s) desde {v0}", &[("n", &n), ("v0", &path.display())]));
                }
                Err(e) => {
                    self.totalseg_status = Some(format!("{e:#}"));
                }
            }
        }
        if import_folder
            && let Some(sel) = active_sel
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
        {
            match crate::imaging::totalseg::load_anatomy_overlay(&dir, sel) {
                Ok(ov) => {
                    let n = ov.structures.len();
                    self.anatomy_overlay = Some(ov);
                    self.anatomy_visible = true;
                    self.anatomy_rev = self.anatomy_rev.wrapping_add(1);
                    self.anatomy_slice_tex.clear();
                    self.totalseg_status = Some(crate::i18n::lf("Loaded {n} structure(s) from {v0}", "Cargadas {n} estructura(s) desde {v0}", &[("n", &n), ("v0", &dir.display())]));
                }
                Err(e) => {
                    self.totalseg_status = Some(format!("{e:#}"));
                }
            }
        }
    }

    /// 3D Slicer-inspired 3D-Linked Markups (Landmarks) manager:
    /// displays all persistent 3D landmarks for the active study with one-click Jump across 2D, MPR, and 3D VR.
    pub(super) fn draw_markups_modal(&mut self, ctx: &egui::Context) {
        if !self.show_markups_modal {
            return;
        }
        let t = crate::i18n::l;
        let vp_idx = self.active_viewport;
        let active_study_uid = self
            .viewports
            .get(vp_idx)
            .and_then(|v| v.selected)
            .and_then(|(si, _)| self.study_at(si))
            .map(|s| s.uid.clone());

        let mut open = self.show_markups_modal;
        let mut add_here = false;
        let mut jump_lps: Option<[f64; 3]> = None;
        let mut remove_idx: Option<usize> = None;

        egui::Window::new(t(
            "3D Landmarks (2D · MPR · 3D VR)",
            "Marcadores 3D (2D · MPR · VR 3D)",
        ))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(400.0)
        .default_height(300.0)
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(t(
                    "Right-click any 2D/MPR image → 'Add 3D Landmark here', or drop one below. Landmarks appear on 2D, MPR, and 3D VR simultaneously.",
                    "Clic derecho en cualquier imagen 2D/MPR → 'Agregar marcador 3D aquí', o añádalo abajo. Los marcadores se muestran en 2D, MPR y VR 3D.",
                ))
                .small()
                .color(crate::ui::theme::dim_text(ui)),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(t("Label:", "Etiqueta:"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_markup_label)
                        .desired_width(160.0)
                        .hint_text(t("Fracture / Nodule 1", "Fractura / Nódulo 1")),
                );
                if ui
                    .add_enabled(
                        active_study_uid.is_some(),
                        egui::Button::new(t("Add Landmark", "Agregar")),
                    )
                    .clicked()
                {
                    add_here = true;
                }
            });
            ui.add_space(4.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(t("Spine / Rib Auto-Stamp:", "Sellado columna / costillas:")).strong());
                    let cur_seq = self.spine_stamp.sequence;
                    egui::ComboBox::from_id_salt("spine_stamp_seq")
                        .selected_text(cur_seq.label())
                        .width(175.0)
                        .show_ui(ui, |ui| {
                            for seq in crate::imaging::spine_stamp::StampSequence::ALL {
                                if ui.selectable_label(cur_seq == seq, seq.label()).clicked() {
                                    self.spine_stamp.set_sequence(seq);
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    let toggle_lbl = if self.spine_stamp.active {
                        t("■ Stop Stamping", "■ Detener sellado")
                    } else {
                        t("▶ Start Click-to-Stamp", "▶ Iniciar clic para sellar")
                    };
                    if ui
                        .add_enabled(active_study_uid.is_some(), egui::Button::new(toggle_lbl))
                        .clicked()
                    {
                        self.spine_stamp.active = !self.spine_stamp.active;
                    }
                    if let Some(next) = self.spine_stamp.peek_label() {
                        let c = crate::imaging::spine_stamp::StampSequence::color_for_label(next);
                        ui.colored_label(
                            Color32::from_rgb(c[0], c[1], c[2]),
                            format!(
                                "{} {} ({}/{})",
                                t("Next:", "Sig.:"),
                                next,
                                self.spine_stamp.next_index + 1,
                                self.spine_stamp.total()
                            ),
                        );
                    } else {
                        ui.label(egui::RichText::new(t("Sequence complete", "Secuencia completa")).weak());
                    }
                    if ui
                        .add_enabled(self.spine_stamp.next_index > 0, egui::Button::new("↶"))
                        .on_hover_text(t("Undo last stamped level", "Deshacer último nivel sellado"))
                        .clicked()
                    {
                        self.undo_last_spine_stamp();
                    }
                    if ui
                        .small_button("↺")
                        .on_hover_text(t("Reset sequence to start", "Reiniciar secuencia"))
                        .clicked()
                    {
                        self.spine_stamp.reset();
                    }
                });
            });
            ui.separator();
            let Some(ref suid) = active_study_uid else {
                ui.label(t("Open a study first.", "Abra un estudio primero."));
                return;
            };
            let mut any = false;
            egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                for (i, m) in self.markups_3d.iter().enumerate() {
                    if m.study_uid != *suid {
                        continue;
                    }
                    any = true;
                    ui.horizontal(|ui| {
                        let (sw, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().circle_filled(
                            sw.center(),
                            4.5,
                            Color32::from_rgb(m.color[0], m.color[1], m.color[2]),
                        );
                        ui.label(egui::RichText::new(&m.label).strong());
                        ui.label(
                            egui::RichText::new(format!(
                                "({:.1}, {:.1}, {:.1}) mm",
                                m.lps[0], m.lps[1], m.lps[2]
                            ))
                            .monospace()
                            .small()
                            .color(crate::ui::theme::dim_text(ui)),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                remove_idx = Some(i);
                            }
                            if ui.small_button(t("Jump", "Ir")).clicked() {
                                jump_lps = Some(m.lps);
                            }
                        });
                    });
                }
            });
            if !any {
                ui.label(
                    egui::RichText::new(t(
                        "No 3D landmarks in this study yet.",
                        "Aún no hay marcadores 3D en este estudio.",
                    ))
                    .small()
                    .color(crate::ui::theme::dim_text(ui)),
                );
            }
        });

        self.show_markups_modal = open;
        if add_here {
            self.add_3d_landmark_at_viewport(vp_idx);
        }
        if let Some(lps) = jump_lps {
            self.jump_to_3d_landmark(lps);
        }
        if let Some(idx) = remove_idx {
            self.markups_3d.remove(idx);
            self.persist_markups_3d();
        }
    }
}

/// Opens `dir` in the system file manager (Explorer, Finder, or the desktop's own).
pub(super) fn open_in_file_manager(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(dir).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
}

fn summarize_samples(samples: &[f32]) -> (f32, f32, f32) {
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    let mut sum = 0.0_f64;
    for &v in samples {
        min_v = min_v.min(v);
        max_v = max_v.max(v);
        sum += v as f64;
    }
    let mean_v = (sum / samples.len().max(1) as f64) as f32;
    (min_v, max_v, mean_v)
}

fn draw_histogram_bars(
    ui: &mut egui::Ui,
    frame: &crate::frame::Frame,
    outline: &[crate::roi::RoiPoint],
    unit: &str,
) {
    let samples = crate::roi::sample_region_values(frame, outline);
    if samples.is_empty() {
        ui.small(crate::i18n::l("No interior pixels.", "Sin píxeles dentro de la ROI."));
        return;
    }
    let (min_v, max_v, mean_v) = summarize_samples(&samples);
    ui.small(format!(
        "N: {}  Min: {min_v:.1}  Mean: {mean_v:.1}  Max: {max_v:.1} {unit}",
        samples.len()
    ));
    const BINS: usize = 28;
    let mut counts = [0_u32; BINS];
    let span = (max_v - min_v).max(1e-3);
    for &v in &samples {
        let norm = ((v - min_v) / span).clamp(0.0, 0.9999);
        let b = (norm * BINS as f32) as usize;
        counts[b.min(BINS - 1)] += 1;
    }
    let max_c = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
    let desired = egui::vec2(ui.available_width().max(180.0), 92.0);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, Color32::from_gray(22));
    let inner = rect.shrink(4.0);
    let bw = inner.width() / BINS as f32;
    for (i, &c) in counts.iter().enumerate() {
        let h = (c as f32 / max_c) * inner.height();
        let x0 = inner.left() + i as f32 * bw;
        let bar = Rect::from_min_max(
            egui::pos2(x0 + 0.5, inner.bottom() - h),
            egui::pos2(x0 + bw - 0.5, inner.bottom()),
        );
        p.rect_filled(bar, 1.0, Color32::from_rgb(90, 175, 255));
    }
}

impl ViewerApp {
    /// The interface language menu (Settings and the first-run window). Languages
    /// other than English and Spanish are machine translations, marked as such.
    pub(super) fn language_picker(&mut self, ui: &mut egui::Ui) {
        use crate::i18n::Lang;
        let label = |l: Lang| match l {
            Lang::En | Lang::Es => l.native_name().to_string(),
            _ => format!("{} — {} (beta)", l.native_name(), l.english_name()),
        };
        egui::ComboBox::from_id_salt("language_picker")
            .selected_text(label(self.lang))
            .width(230.0)
            .show_ui(ui, |ui| {
                for lang in Lang::ALL {
                    if ui.selectable_label(self.lang == lang, label(lang)).clicked() && self.lang != lang {
                        self.set_language(lang);
                    }
                }
            });
    }

    pub(super) fn set_language(&mut self, lang: crate::i18n::Lang) {
        self.lang = lang;
        crate::i18n::set_current(lang);
        if let Some(ref db) = self.db {
            crate::settings::AppSettings::new(db).set_language(lang);
        }
    }

    /// Quick-Start & Keyboard Shortcuts cheat-sheet toggled with `F1`.
    pub(super) fn draw_quickstart_modal(&mut self, ctx: &egui::Context) {
        if !self.show_quickstart_modal {
            return;
        }
        let t = crate::i18n::l;
        let mut open = self.show_quickstart_modal;
        responsive_window(
            t("Quick-Start & Keyboard Shortcuts (F1)", "Guía rápida y atajos de teclado (F1)"),
            ctx,
            560.0,
            480.0,
        )
        .open(&mut open)
        .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    type ShortcutRow = (&'static str, &'static str, &'static str);
                    type ShortcutSection = (&'static str, &'static str, &'static [ShortcutRow]);
                    let sections: &[ShortcutSection] = &[
                        (
                            "Navigation & Viewing",
                            "Navegación y visualización",
                            &[
                                ("Mouse Wheel / ↑ ↓", "Scroll slices (page-step in Mosaic mode)", "Desplazar cortes (por página en modo Mosaico)"),
                                ("Left-drag (W)", "Window / Level adjustment", "Ajuste de Ventana / Nivel"),
                                ("1 – 9", "Horos Window / Level presets", "Preajustes de Ventana / Nivel Horos"),
                                ("0 / R", "Reset Window / Reset view & zoom", "Restablecer ventana / Restablecer vista"),
                                ("I / H / V", "Invert grayscale / Flip H / Flip V", "Invertir grises / Voltear H / Voltear V"),
                                ("Space / P", "Play / Pause Cine loop", "Reproducir / Pausar cine"),
                                ("Double-click tile", "Maximize / restore viewport (or exit Mosaic tile)", "Maximizar / restaurar visor"),
                            ],
                        ),
                        (
                            "MPR, Thick-Slab MIP & 3D VR",
                            "MPR, MIP grueso y 3D VR",
                            &[
                                ("O", "Toggle 3-pane Orthogonal MPR (Ax·Cor·Sag)", "Alternar MPR ortogonal en 3 paneles"),
                                ("Slab slider (50 mm+)", "Main stop at 50 mm; drag further or click ▾ for extra stops up to Full", "Tope principal en 50 mm; arrastre más o pulse ▾ hasta Volumen completo"),
                                ("Ctrl/Cmd + Drag (Compare)", "Manually offset or rotate linked 3D study", "Desplazar o rotar manualmente el estudio enlazado"),
                                ("3D VR Presets", "Bone, Vascular, Airways, Renal Calculi, Dental, 3D Slicer & 29 Horos", "Hueso, Vascular, Vías aéreas, Litiasis renal, Dental, Slicer y Horos"),
                            ],
                        ),
                        (
                            "Measurements, Auto-Stamp & Reports",
                            "Mediciones, sellado automático e informes",
                            &[
                                ("L / A / C / E / B / T", "Length / Angle / Cobb / Oval / Brush / Point ROI", "Longitud / Ángulo / Cobb / Óvalo / Pincel / Punto"),
                                ("Alt (while drawing)", "Show 4× pixel magnifier / Erase in Brush mode", "Lupa 4× / Borrar en modo Pincel"),
                                ("Ctrl/Cmd + Z / Y", "Undo / Redo ROI edits", "Deshacer / Rehacer ROIs"),
                                ("Ctrl/Cmd + Shift + C / V", "Copy / Paste ROIs across series (physical mm)", "Copiar / Pegar ROIs entre series (mm físicos)"),
                                ("ROI → Spine / Rib Auto-Stamp", "Click vertebrae (S1→L1, T1→T12, C2→C7) or ribs in 3D space", "Clic en vértebras o costillas para etiquetarlas en 3D"),
                                ("K / Ctrl+C", "Mark Key Image / Copy anonymized screenshot", "Marcar imagen clave / Copiar captura anonimizada"),
                                ("F1", "Toggle this Quick-Start & Shortcuts guide", "Mostrar u ocultar esta guía rápida"),
                            ],
                        ),
                    ];
                    for (en_h, es_h, rows) in sections {
                        ui.label(egui::RichText::new(t(en_h, es_h)).strong().size(14.0));
                        egui::Grid::new(*en_h)
                            .num_columns(2)
                            .striped(true)
                            .spacing([14.0, 4.0])
                            .show(ui, |ui| {
                                for (k, en_d, es_d) in *rows {
                                    ui.label(egui::RichText::new(*k).monospace().strong());
                                    ui.label(t(en_d, es_d));
                                    ui.end_row();
                                }
                            });
                        ui.add_space(8.0);
                    }
                });
            });
        self.show_quickstart_modal = open;
    }

    /// Modal for downloading and opening a DICOM `.zip` or `.dcm` directly from a URL (`Ctrl+Shift+U`).
    pub(super) fn draw_open_url_modal(&mut self, ctx: &egui::Context) {
        if !self.show_open_url_modal {
            return;
        }
        let t = crate::i18n::l;
        let mut open = self.show_open_url_modal;
        let mut close_clicked = false;
        let mut start_download = false;
        egui::Window::new(t("Open Study from URL (Ctrl+Shift+U)", "Abrir estudio desde URL (Ctrl+Mayús+U)"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(t(
                        "Paste a direct .zip / .dcm link, or a shared Google Drive or Dropbox link ('Anyone with the link').",
                        "Pegue un enlace directo .zip / .dcm, o un enlace compartido de Google Drive o Dropbox.",
                    ))
                    .small()
                    .color(crate::ui::theme::dim_text(ui)),
                );
                ui.add_space(6.0);
                let resp = ui.add_enabled(
                    !self.open_url_busy,
                    egui::TextEdit::singleline(&mut self.open_url_input)
                        .desired_width(450.0)
                        .hint_text("https://drive.google.com/file/d/…  or  https://…/study.zip"),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.open_url_busy {
                    start_download = true;
                }
                ui.add_space(6.0);
                if let Some(ref st) = self.open_url_status {
                    ui.colored_label(crate::ui::theme::warn_color(ui), st);
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    if self.open_url_busy {
                        ui.spinner();
                        ui.label(t("Downloading study…", "Descargando estudio…"));
                    } else if ui
                        .add_enabled(
                            !self.open_url_input.trim().is_empty(),
                            egui::Button::new(t("Download & Open", "Descargar y abrir")),
                        )
                        .clicked()
                    {
                        start_download = true;
                    }
                    if ui.button(t("Close", "Cerrar")).clicked() {
                        close_clicked = true;
                    }
                });
            });
        self.show_open_url_modal = open && !close_clicked;
        if start_download && !self.open_url_busy {
            let raw = self.open_url_input.trim().to_string();
            match crate::net::url_fetch::normalize_study_url(&raw) {
                Err(e) => {
                    self.open_url_status = Some(e);
                }
                Ok(_) => {
                    self.open_url_busy = true;
                    self.open_url_status = None;
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.open_url_rx = Some(rx);
                    let staging = crate::db::managed_studies_dir().join("url_downloads");
                    let ctx_c = ctx.clone();
                    std::thread::spawn(move || {
                        let res = crate::net::url_fetch::download_study_url(&raw, &staging);
                        let _ = tx.send(res);
                        ctx_c.request_repaint();
                    });
                }
            }
        }
    }

    pub(crate) fn draw_compress_report_modal(&mut self, ctx: &egui::Context) {
        let Some((label, report)) = self.compress_report_modal.clone() else {
            return;
        };
        let t = crate::i18n::l;
        let es = self.lang == crate::i18n::Lang::Es;
        let summary = report.format_summary(es);
        let mut open = true;
        let mut close_clicked = false;
        egui::Window::new(t(
            "Lossless Archive Compression Report",
            "Informe de compresión sin pérdida",
        ))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(480.0)
        .show(ctx, |ui| {
            ui.strong(&label);
            ui.separator();
            ui.label(egui::RichText::new(&summary).monospace().size(12.0));
            if !report.errors.is_empty() {
                ui.add_space(6.0);
                ui.colored_label(
                    crate::ui::theme::error_color(ui),
                    t("Errors (original files preserved):", "Errores (archivos originales preservados):"),
                );
                egui::ScrollArea::vertical().max_height(100.0).show(ui, |ui| {
                    for e in &report.errors {
                        ui.label(egui::RichText::new(e).small());
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(t("Copy Report", "Copiar informe")).clicked() {
                    ctx.copy_text(summary.clone());
                    self.message = Some(
                        t("Compression audit report copied to clipboard.", "Informe de compresión copiado al portapapeles.")
                            .into(),
                    );
                }
                if ui.button(t("Close", "Cerrar")).clicked() {
                    close_clicked = true;
                }
            });
        });
        if !open || close_clicked {
            self.compress_report_modal = None;
        }
    }
}

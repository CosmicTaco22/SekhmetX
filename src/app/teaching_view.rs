// SPDX-License-Identifier: LGPL-3.0-only
//! "Export as Teaching Case…": the active study as a de-identified copy under
//! a teaching case, and the case register.
//!
//! Rebuilt after Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-ui/src/anonymize.rs` (case choice, reference, name, title,
//! "preserve season") and `crates/ruthos-core/src/teaching.rs` (the case is
//! written to the register only once its copy is done; the register never
//! leaves the library). The copy goes through SekhmetX's anonymizer and its
//! check (`crate::export::anonymize_series`, `crate::deid_verify`).

use eframe::egui;

use super::ViewerApp;
use crate::i18n::{l, lf};
use crate::teaching::{TeachingCase, valid_label};

pub(crate) struct TeachingForm {
    /// The study's index in the library.
    pub study: usize,
    pub cases: Vec<TeachingCase>,
    /// An existing case, or `None` for a new one.
    pub case: Option<i64>,
    pub reference: String,
    pub name: String,
    pub title: String,
    pub keep_season: bool,
}

impl ViewerApp {
    /// Open the teaching window for the active study.
    pub(crate) fn open_teaching_export(&mut self) {
        let Some((si, _)) = self.viewports[self.active_viewport].selected else { return };
        let Some(uid) = self.index.as_ref().and_then(|i| i.studies.get(si)).map(|s| s.uid.clone()) else { return };
        let cases = self.db.as_ref().and_then(|d| d.teaching_cases().ok()).unwrap_or_default();
        let next = self
            .db
            .as_ref()
            .and_then(|d| d.get_setting("teaching_next_number"))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(cases.len() as u64 + 1);
        let year = crate::sr_write::dicom_now().0.get(..4).unwrap_or("2026").to_string();
        let (reference, name) = crate::teaching::suggest_reference(&year, next);
        // A study already in a case goes back into it (same dates and UIDs).
        let case = cases.iter().find(|c| c.studies.contains(&uid)).map(|c| c.id);
        self.teaching_form = Some(TeachingForm { study: si, cases, case, reference, name, title: String::new(), keep_season: false });
    }

    /// Write a teaching case (and its source study) to the register; a note
    /// for the message.
    pub(super) fn register_teaching(&mut self, case: &TeachingCase, study_uid: &str) -> String {
        let Some(db) = &self.db else { return String::new() };
        match db.register_teaching_case(case, study_uid) {
            Ok(_) => {
                if case.id == 0 {
                    let n = db.get_setting("teaching_next_number").and_then(|v| v.parse::<u64>().ok()).unwrap_or(1);
                    let _ = db.set_setting("teaching_next_number", &(n.max(db.teaching_cases().map(|c| c.len() as u64).unwrap_or(0)) + 1).to_string());
                }
                lf(" · Teaching case {reference}.", " · Caso docente {reference}.", &[("reference", &case.reference)])
            }
            Err(e) => lf(" · The register could not be updated: {e}", " · No se pudo actualizar el registro: {e}", &[("e", &e)]),
        }
    }

    pub(super) fn draw_teaching_modal(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.teaching_form.take() else { return };
        let (mut export, mut keep, mut remove) = (false, true, None);
        let taken = |f: &TeachingForm| {
            f.cases.iter().any(|c| c.reference.eq_ignore_ascii_case(f.reference.trim()) || c.name.eq_ignore_ascii_case(f.name.trim()))
        };
        egui::Window::new(l("Export as Teaching Case", "Exportar como caso docente"))
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(l(
                    "A de-identified copy for teaching. The patient's name and ID become the case's; every date moves back by the case's own offset, so ages and intervals stay true; UIDs are replaced in a way only this library can repeat. Which patient a case came from is kept only in this library.",
                    "Una copia anonimizada para docencia. El nombre e ID del paciente pasan a ser los del caso; todas las fechas retroceden según el desfase propio del caso, así que edades e intervalos se mantienen; los UID se reemplazan de un modo que solo esta biblioteca puede repetir. De qué paciente proviene un caso solo queda en esta biblioteca.",
                ));
                ui.add_space(6.0);
                egui::Grid::new("teaching_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label(l("Case", "Caso"));
                    let shown = |c: &TeachingCase| format!("{} · {}{}", c.reference, c.name, if c.title.is_empty() { String::new() } else { format!(" · {}", c.title) });
                    let current = form.case.and_then(|id| form.cases.iter().find(|c| c.id == id)).map(shown).unwrap_or_else(|| l("New case", "Caso nuevo").to_string());
                    egui::ComboBox::from_id_salt("teaching_case").width(320.0).selected_text(current).show_ui(ui, |ui| {
                        ui.selectable_value(&mut form.case, None, l("New case", "Caso nuevo"));
                        for c in &form.cases {
                            ui.selectable_value(&mut form.case, Some(c.id), shown(c));
                        }
                    });
                    ui.end_row();
                    if form.case.is_none() {
                        ui.label(l("Reference", "Referencia"));
                        ui.add(egui::TextEdit::singleline(&mut form.reference).desired_width(220.0));
                        ui.end_row();
                        ui.label(l("Case name", "Nombre del caso"));
                        ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(220.0));
                        ui.end_row();
                        ui.label(l("Title (optional)", "Título (opcional)"));
                        ui.add(
                            egui::TextEdit::singleline(&mut form.title)
                                .desired_width(320.0)
                                .hint_text(l("Becomes the study description", "Pasa a ser la descripción del estudio")),
                        );
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(&mut form.keep_season, l("Keep the season (move dates by whole years)", "Mantener la estación (mover las fechas en años enteros)"));
                        ui.end_row();
                    }
                });
                let problem = if form.case.is_some() {
                    None
                } else if !valid_label(&form.reference, false) || !valid_label(&form.name, true) {
                    Some(l(
                        "Reference and name: letters, digits, spaces, - and ' only (^ also in the name), up to 64 characters.",
                        "Referencia y nombre: solo letras, dígitos, espacios, - y ' (también ^ en el nombre), hasta 64 caracteres.",
                    ))
                } else if taken(&form) {
                    Some(l("That reference or name is already in the register.", "Esa referencia o nombre ya está en el registro."))
                } else {
                    None
                };
                if let Some(p) = problem {
                    ui.colored_label(ui.visuals().warn_fg_color, p);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(problem.is_none(), egui::Button::new(l("Export…", "Exportar…"))).clicked() {
                        export = true;
                        keep = false;
                    }
                    if ui.button(l("Cancel", "Cancelar")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        keep = false;
                    }
                });
                if !form.cases.is_empty() {
                    ui.add_space(6.0);
                    egui::CollapsingHeader::new(lf("Teaching register ({n} cases)", "Registro docente ({n} casos)", &[("n", &form.cases.len())]))
                        .id_salt("teaching_register")
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                egui::Grid::new("teaching_register_grid").striped(true).num_columns(4).show(ui, |ui| {
                                    for c in &form.cases {
                                        ui.label(&c.reference);
                                        ui.label(&c.name);
                                        ui.label(lf("{n} studies", "{n} estudios", &[("n", &c.studies.len())]));
                                        if ui
                                            .small_button(l("Remove from register", "Quitar del registro"))
                                            .on_hover_text(l(
                                                "The copies stay where they are, but can no longer be traced back or re-exported with the same dates and UIDs",
                                                "Las copias quedan donde están, pero ya no se pueden rastrear ni reexportar con las mismas fechas y UID",
                                            ))
                                            .clicked()
                                        {
                                            remove = Some(c.id);
                                        }
                                        ui.end_row();
                                    }
                                });
                            });
                        });
                }
            });
        if let Some(id) = remove {
            if let Some(db) = &self.db {
                let _ = db.delete_teaching_case(id);
                form.cases = db.teaching_cases().unwrap_or_default();
            }
            if form.case == Some(id) {
                form.case = None;
            }
        }
        if export {
            self.export_teaching_case(&form);
        }
        if keep {
            self.teaching_form = Some(form);
        }
    }

    fn export_teaching_case(&mut self, form: &TeachingForm) {
        let Some(study) = self.index.as_ref().and_then(|i| i.studies.get(form.study)).cloned() else { return };
        let case = match form.case.and_then(|id| form.cases.iter().find(|c| c.id == id)) {
            Some(c) => c.clone(),
            None => TeachingCase {
                id: 0,
                reference: form.reference.trim().to_string(),
                name: form.name.trim().to_string(),
                title: form.title.trim().to_string(),
                secret: crate::teaching::random_secret(),
                offset_days: crate::teaching::random_offset_days(form.keep_season),
                preserve_season: form.keep_season,
                studies: Vec::new(),
            },
        };
        let Some(parent) = rfd::FileDialog::new().pick_folder() else { return };
        let dir = parent.join(crate::share_package::folder_name(&case.reference));
        let opts = crate::export::AnonymizeOptions {
            patient_name: case.name.clone(),
            patient_id: case.reference.clone(),
            templates: crate::deid_mask::load_templates(),
            teaching: Some(crate::export::TeachingCopy { secret: case.secret, shift: case.shift(), title: case.title.clone() }),
            ..Default::default()
        };
        let slices: Vec<_> = study.series.iter().flat_map(|s| s.slices.iter().cloned()).collect();
        match crate::export::anonymize_series(&slices, &dir, &opts) {
            Ok(copy) if copy.findings.is_empty() => {
                let mut m = Self::anonymized_message(&copy, &dir, "");
                m.push_str(&self.register_teaching(&case, &study.uid));
                self.message = Some(m);
            }
            Ok(copy) => {
                self.anon_review = Some(super::anon_review::AnonReview {
                    slices,
                    dir,
                    opts,
                    copy,
                    blank: Default::default(),
                    note: String::new(),
                    register: Some((case, study.uid.clone())),
                });
            }
            Err(e) => {
                self.message = Some(lf("Anonymized DICOM export failed: {e}", "Error al exportar DICOM anonimizado: {e}", &[("e", &e)]));
            }
        }
    }
}

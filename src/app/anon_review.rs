// SPDX-License-Identifier: LGPL-3.0-only
//! The review of an anonymized copy: what the independent check
//! (`crate::deid_verify`) found, with the choice to blank an attribute and
//! check again, keep the copy, or delete it.
//!
//! Rebuilt after Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-ui/src/anonymize.rs` (the findings list, "Blank this
//! attribute" and "Verify again"). Ruthos asks a reason to accept a hit;
//! here "Keep the copy" accepts the remaining ones, which are only words in
//! descriptive texts (see `DEVIATIONS.md`).

use std::collections::BTreeSet;
use std::path::PathBuf;

use dicom_core::Tag;
use eframe::egui;

use super::ViewerApp;
use crate::dicom_index::SliceRef;
use crate::export::{AnonymizeOptions, AnonymizedCopy};

pub(crate) struct AnonReview {
    pub slices: Vec<SliceRef>,
    pub dir: PathBuf,
    pub opts: AnonymizeOptions,
    pub copy: AnonymizedCopy,
    /// Attributes ticked to blank.
    pub blank: BTreeSet<(u16, u16)>,
    /// Added to the final message (burned-in text notes).
    pub note: String,
    /// A teaching copy's case and source study, registered once the copy is kept.
    pub register: Option<(crate::teaching::TeachingCase, String)>,
}

impl ViewerApp {
    /// The message once an anonymized copy is done (checked, kept).
    pub(super) fn anonymized_message(copy: &AnonymizedCopy, dir: &std::path::Path, note: &str) -> String {
        let mut m = crate::i18n::lf(
            "{n} anonymized images exported to {dir}",
            "{n} imágenes anonimizadas exportadas a {dir}",
            &[("n", &copy.files.len()), ("dir", &dir.display())],
        );
        if copy.findings.is_empty() {
            m.push_str(crate::i18n::l(
                " · Checked: nothing from the original patient details was found in the copied headers.",
                " · Comprobado: no se encontró nada de los datos originales del paciente en las cabeceras copiadas.",
            ));
        } else {
            m.push_str(&crate::i18n::lf(
                " · Kept with {n} accepted words in descriptive texts.",
                " · Conservada con {n} palabras aceptadas en textos descriptivos.",
                &[("n", &copy.findings.len())],
            ));
        }
        for device in &copy.templates_used {
            m.push_str(&crate::i18n::lf(
                " · Burned-in text blanked with the template for {device}.",
                " · Texto grabado borrado con la plantilla de {device}.",
                &[("device", device)],
            ));
        }
        m.push_str(note);
        m
    }

    /// The active image's file header (no pixels) and its device.
    fn active_device(&self) -> Option<(String, String, u32, u32)> {
        let (path, _) = self.viewport_measure_key(self.active_viewport)?;
        let obj = crate::deid_verify::read_header(&path)?;
        Some(crate::deid_mask::device_of(&obj))
    }

    /// Save the rectangles drawn on the active image as its scanner's
    /// blanking template (Ruthos "Save as the template for …").
    pub(crate) fn save_blanking_template(&mut self) {
        let Some(key) = self.viewport_measure_key(self.active_viewport) else { return };
        let Some((manufacturer, model, columns, rows)) = self.active_device() else { return };
        if manufacturer.is_empty() {
            self.message = Some(
                crate::i18n::l(
                    "This image does not name its scanner (Manufacturer), so no template can be saved for it.",
                    "Esta imagen no indica su equipo (Manufacturer), así que no se puede guardar una plantilla para ella.",
                )
                .to_string(),
            );
            return;
        }
        let rects: Vec<crate::deid_mask::Rect> = self
            .measures
            .get(&key)
            .into_iter()
            .flatten()
            .filter_map(|m| match m {
                super::Measure::Rect(a, b) => {
                    let clamp = |v: f32, max: u32| (v.max(0.0) as u32).min(max.saturating_sub(1));
                    Some(crate::deid_mask::Rect {
                        x0: clamp(a.x.min(b.x).floor(), columns),
                        y0: clamp(a.y.min(b.y).floor(), rows),
                        x1: clamp(a.x.max(b.x).ceil(), columns),
                        y1: clamp(a.y.max(b.y).ceil(), rows),
                    })
                }
                _ => None,
            })
            .collect();
        if rects.is_empty() || columns == 0 || rows == 0 {
            self.message = Some(
                crate::i18n::l(
                    "Draw rectangles over the burned-in patient text on this image first (Rectangle ROI tool).",
                    "Primero dibuje rectángulos sobre el texto del paciente grabado en esta imagen (herramienta ROI rectángulo).",
                )
                .to_string(),
            );
            return;
        }
        let device = format!("{manufacturer} {model}").trim().to_string();
        let t = crate::deid_mask::MaskTemplate { manufacturer, model, columns, rows, rects };
        self.message = Some(match crate::deid_mask::save_template(&t) {
            Ok(_) => crate::i18n::lf(
                "Blanking template saved for {device} ({w}×{h}): {n} rectangles will be blanked in anonymized copies from this scanner.",
                "Plantilla de borrado guardada para {device} ({w}×{h}): se borrarán {n} rectángulos en las copias anonimizadas de este equipo.",
                &[("device", &device), ("w", &t.columns), ("h", &t.rows), ("n", &t.rects.len())],
            ),
            Err(e) => crate::i18n::lf("Could not save the template: {e}", "No se pudo guardar la plantilla: {e}", &[("e", &e)]),
        });
    }

    /// Forget the active image's scanner template.
    pub(crate) fn remove_blanking_template(&mut self) {
        let Some((manufacturer, model, columns, rows)) = self.active_device() else { return };
        let device = format!("{manufacturer} {model}").trim().to_string();
        self.message = Some(if crate::deid_mask::remove_template(&manufacturer, &model, columns, rows) {
            crate::i18n::lf("Blanking template removed for {device}.", "Plantilla de borrado eliminada para {device}.", &[("device", &device)])
        } else {
            crate::i18n::lf("{device} has no blanking template.", "{device} no tiene plantilla de borrado.", &[("device", &device)])
        });
    }

    pub(super) fn draw_anon_review(&mut self, ctx: &egui::Context) {
        let Some(mut review) = self.anon_review.take() else { return };
        enum Act {
            None,
            Recheck,
            Keep,
            Delete,
        }
        let mut act = Act::None;
        // The same finding in many images is listed once.
        let mut rows: Vec<(&crate::deid_verify::Finding, usize)> = Vec::new();
        for f in &review.copy.findings {
            match rows.iter_mut().find(|(r, _)| r.path == f.path && r.kind == f.kind && r.matched == f.matched) {
                Some(r) => r.1 += 1,
                None => rows.push((f, 1)),
            }
        }
        let all_overridable = review.copy.findings.iter().all(|f| f.overridable);
        let mut open = true;
        egui::Window::new(crate::i18n::l("Check of the anonymized copy", "Comprobación de la copia anonimizada"))
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(crate::i18n::lf(
                    "The copy was read back and compared with the originals. {n} things that could identify the patient are still in it:",
                    "Se volvió a leer la copia y se comparó con los originales. Aún contiene {n} datos que podrían identificar al paciente:",
                    &[("n", &rows.len())],
                ));
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    egui::Grid::new("anon_findings").striped(true).num_columns(4).spacing([12.0, 4.0]).show(ui, |ui| {
                        for (f, files) in &rows {
                            let name = f.tag.and_then(|t| {
                                use dicom_core::dictionary::DataDictionary;
                                dicom_dictionary_std::StandardDataDictionary.by_tag(t).map(|e| e.alias)
                            });
                            let mut job = egui::text::LayoutJob::default();
                            let mono = egui::TextFormat {
                                font_id: egui::FontId::monospace(12.0),
                                color: ui.visuals().text_color(),
                                ..Default::default()
                            };
                            job.append(&f.path, 0.0, mono);
                            if let Some(n) = name {
                                let dim = egui::TextFormat {
                                    font_id: egui::FontId::proportional(11.5),
                                    color: crate::ui::theme::dim_text(ui),
                                    ..Default::default()
                                };
                                job.append(n, 6.0, dim);
                            }
                            ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                            let mut what = f.kind.label().to_string();
                            if !f.matched.is_empty() {
                                what.push_str(&format!(": \"{}\"", f.matched));
                            }
                            ui.label(what);
                            ui.label(crate::i18n::lf("{n} files", "{n} archivos", &[("n", files)]));
                            match f.tag {
                                Some(t) if f.overridable => {
                                    let key = (t.group(), t.element());
                                    let mut on = review.blank.contains(&key);
                                    if ui.checkbox(&mut on, crate::i18n::l("Blank", "Vaciar")).changed() {
                                        if on {
                                            review.blank.insert(key);
                                        } else {
                                            review.blank.remove(&key);
                                        }
                                    }
                                }
                                _ => {
                                    ui.label(
                                        egui::RichText::new(crate::i18n::l("cannot be accepted", "no se puede aceptar"))
                                            .color(crate::ui::theme::dim_text(ui)),
                                    );
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(crate::i18n::l(
                        "Blanked attributes are removed wherever they appear. Words in descriptive texts can be accepted; names, IDs, original UIDs and dates cannot.",
                        "Los atributos vaciados se quitan dondequiera que estén. Las palabras en textos descriptivos se pueden aceptar; los nombres, ID, UID y fechas originales no.",
                    ))
                    .small()
                    .color(crate::ui::theme::dim_text(ui)),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !review.blank.is_empty(),
                            egui::Button::new(crate::i18n::l("Blank and check again", "Vaciar y comprobar de nuevo")),
                        )
                        .clicked()
                    {
                        act = Act::Recheck;
                    }
                    if ui
                        .add_enabled(all_overridable, egui::Button::new(crate::i18n::l("Keep the copy", "Conservar la copia")))
                        .on_disabled_hover_text(crate::i18n::l(
                            "Something that cannot be accepted is still in the copy.",
                            "La copia aún contiene algo que no se puede aceptar.",
                        ))
                        .clicked()
                    {
                        act = Act::Keep;
                    }
                    if ui.button(crate::i18n::l("Delete the copy", "Eliminar la copia")).clicked() {
                        act = Act::Delete;
                    }
                });
            });
        if !open {
            act = Act::Delete;
        }
        match act {
            Act::None => self.anon_review = Some(review),
            Act::Recheck => {
                for &(g, e) in &review.blank {
                    if !review.opts.blank_tags.contains(&Tag(g, e)) {
                        review.opts.blank_tags.push(Tag(g, e));
                    }
                }
                review.blank.clear();
                match crate::export::anonymize_series(&review.slices, &review.dir, &review.opts) {
                    Ok(copy) if copy.findings.is_empty() => {
                        let mut m = Self::anonymized_message(&copy, &review.dir, &review.note);
                        if let Some((case, uid)) = &review.register {
                            m.push_str(&self.register_teaching(case, uid));
                        }
                        self.message = Some(m);
                    }
                    Ok(copy) => {
                        review.copy = copy;
                        self.anon_review = Some(review);
                    }
                    Err(e) => {
                        for f in &review.copy.files {
                            let _ = std::fs::remove_file(f);
                        }
                        self.message = Some(crate::i18n::lf(
                            "Anonymized DICOM export failed: {e}",
                            "Error al exportar DICOM anonimizado: {e}",
                            &[("e", &e)],
                        ));
                    }
                }
            }
            Act::Keep => {
                let mut m = Self::anonymized_message(&review.copy, &review.dir, &review.note);
                if let Some((case, uid)) = &review.register {
                    m.push_str(&self.register_teaching(case, uid));
                }
                self.message = Some(m);
            }
            Act::Delete => {
                for f in &review.copy.files {
                    let _ = std::fs::remove_file(f);
                }
                self.message = Some(
                    crate::i18n::l("The anonymized copy was deleted.", "Se eliminó la copia anonimizada.").to_string(),
                );
            }
        }
    }
}

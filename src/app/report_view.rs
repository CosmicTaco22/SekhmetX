//! Report editor: write a report from a template, with the study's details and its
//! key images, and save it as a PDF.
//!
//! Not from IsiX (it has no report editor). The templates and the plain-text
//! approach to Word/RTF files follow ThalesMMS/Radiology-Templates and
//! ThalesMMS/reports-to-llm (MIT); see `src/report`.

use super::*;
use crate::report::pdf::Block;
use crate::report::{self, Source, Template};

/// Filter tabs for the report template sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TemplateTab {
    #[default]
    All,
    Starter,
    RadReport,
}

/// The report editor window's state.
#[derive(Default)]
pub(crate) struct ReportEditor {
    pub(crate) open: bool,
    pub(crate) text: String,
    patient: String,
    patient_id: String,
    birth: String,
    study: String,
    date: String,
    accession: String,
    include_patient: bool,
    include_keys: bool,
    study_idx: Option<usize>,
    templates: Vec<Template>,
    filter: String,
    tab: TemplateTab,
    all_radreport_langs: bool,
    save_name: String,
    status: Option<String>,
    rads_sys: crate::report::rads::RadsSystem,
    birads_idx: usize,
    lirads_idx: usize,
    tirads: crate::report::rads::TiRadsInput,
}

/// Largest side of a key image placed in the PDF, in pixels.
const KEY_IMAGE_MAX_PX: u32 = 900;

impl ViewerApp {
    /// Opens the report editor for the active viewport's study, filling in its details.
    pub(crate) fn open_report_editor(&mut self) {
        let lang_code = self.lang.code();
        let si = self.viewports[self.active_viewport].selected.map(|(si, _)| si);
        let study = si.and_then(|si| self.study_at(si)).map(|st| {
            (
                st.patient_name.replace('^', " ").trim().to_string(),
                st.patient_id.clone(),
                crate::dicom_index::format_date(&st.birth_date),
                st.description.clone(),
                crate::dicom_index::format_date(&st.date),
                st.accession.clone(),
            )
        });
        let ed = &mut self.report_ed;
        // Keep the text when it is reopened for the same study.
        if ed.study_idx != si || ed.text.is_empty() {
            ed.text.clear();
            ed.status = None;
        }
        if let Some((p, id, b, d, dt, acc)) = study {
            ed.patient = p;
            ed.patient_id = id;
            ed.birth = b;
            ed.study = d;
            ed.date = dt;
            ed.accession = acc;
        } else if ed.study_idx != si {
            ed.patient.clear();
            ed.patient_id.clear();
            ed.birth.clear();
            ed.study.clear();
            ed.date.clear();
            ed.accession.clear();
        }
        if ed.study_idx != si || ed.templates.is_empty() {
            ed.include_patient = true;
            ed.include_keys = true;
        }
        ed.study_idx = si;
        ed.templates = report::all_templates_with_radreport(lang_code, ed.all_radreport_langs);
        ed.open = true;
    }

    pub(super) fn draw_report_editor(&mut self, ctx: &egui::Context) {
        if !self.report_ed.open {
            return;
        }
        let es = self.lang == crate::i18n::Lang::Es;
        let lang_code = self.lang.code();
        let t = crate::i18n::l;
        let key_count = self.report_ed.study_idx.map_or(0, |si| self.study_key_image_count(si));
        let mut open = true;
        let mut export_pdf = false;
        let mut export_dicom_pdf = false;
        let mut import = false;
        let mut save_template = false;
        let mut copy_text = false;
        let mut pick: Option<usize> = None;
        let mut delete: Option<usize> = None;
        let mut open_folder = false;
        let mut reload_templates = false;
        let ed = &mut self.report_ed;
        egui::Window::new(t("Report", "Informe"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([940.0, 660.0])
            .min_width(680.0)
            .show(ctx, |ui| {
                egui::Panel::left("report_templates")
                    .resizable(true)
                    .default_size(270.0)
                    .min_size(200.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(t("Templates", "Plantillas")).strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut ed.filter)
                                .hint_text(t("Search title, specialty, ID…", "Buscar título, especialidad, ID…"))
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.selectable_value(&mut ed.tab, TemplateTab::All, t("All", "Todas"));
                            ui.selectable_value(&mut ed.tab, TemplateTab::Starter, t("Starter", "Básicas"));
                            ui.selectable_value(&mut ed.tab, TemplateTab::RadReport, "RadReport");
                        });
                        if ed.tab != TemplateTab::Starter
                            && ui
                                .checkbox(
                                    &mut ed.all_radreport_langs,
                                    t("All RadReport languages", "Todos los idiomas RadReport"),
                                )
                                .changed()
                        {
                            reload_templates = true;
                        }
                        ui.add_space(4.0);
                        let filter = ed.filter.to_lowercase();
                        egui::ScrollArea::vertical().id_salt("report_tpl_list").show(ui, |ui| {
                            let mut last_group: Option<&str> = None;
                            for (i, tpl) in ed.templates.iter().enumerate() {
                                let tab_ok = match ed.tab {
                                    TemplateTab::All => true,
                                    TemplateTab::Starter => tpl.source != Source::RadReport,
                                    TemplateTab::RadReport => tpl.source == Source::RadReport,
                                };
                                if !tab_ok {
                                    continue;
                                }
                                if !filter.is_empty()
                                    && !tpl.name.to_lowercase().contains(&filter)
                                    && !tpl.group.to_lowercase().contains(&filter)
                                    && !tpl.id.as_deref().unwrap_or("").contains(&filter)
                                {
                                    continue;
                                }
                                if last_group != Some(tpl.group.as_str()) {
                                    ui.add_space(4.0);
                                    let mut g = egui::RichText::new(&tpl.group).small().strong();
                                    if tpl.source == Source::Own {
                                        g = g.color(crate::ui::theme::accent());
                                    } else {
                                        g = g.color(crate::ui::theme::dim_text(ui));
                                    }
                                    ui.label(g);
                                    last_group = Some(tpl.group.as_str());
                                }
                                let display_name = if tpl.source == Source::RadReport
                                    && !tpl.lang.is_empty()
                                    && tpl.lang != lang_code
                                {
                                    format!("{} [{}]", tpl.name, tpl.lang.to_uppercase())
                                } else {
                                    tpl.name.clone()
                                };
                                let resp = ui.selectable_label(false, display_name).on_hover_text(t(
                                    "Replace the report text with this template",
                                    "Reemplazar el texto del informe por esta plantilla",
                                ));
                                if resp.clicked() {
                                    pick = Some(i);
                                }
                                if tpl.path.is_some() {
                                    resp.context_menu(|ui| {
                                        if ui.button(t("Delete template", "Eliminar plantilla")).clicked() {
                                            delete = Some(i);
                                            ui.close();
                                        }
                                        if ui.button(t("Open templates folder", "Abrir carpeta de plantillas")).clicked() {
                                            open_folder = true;
                                            ui.close();
                                        }
                                    });
                                }
                            }
                        });
                    });
                egui::Panel::bottom("report_actions").show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut ed.include_patient, t("Patient details", "Datos del paciente"));
                        ui.add_enabled_ui(key_count > 0, |ui| {
                            ui.checkbox(
                                &mut ed.include_keys,
                                crate::i18n::lf("Key images ({key_count})", "Imágenes clave ({key_count})", &[("key_count", &key_count)]),
                            )
                            .on_disabled_hover_text(t(
                                "Mark key images (★) in the viewer to add them",
                                "Marque imágenes clave (★) en el visor para agregarlas",
                            ));
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t("Export PDF…", "Exportar PDF…")).clicked() {
                            export_pdf = true;
                        }
                        if ui
                            .button(t("Export DICOM PDF…", "Exportar DICOM PDF…"))
                            .on_hover_text(t(
                                "Save report as a DICOM Encapsulated PDF (.dcm) carrying this study's UID for PACS",
                                "Guardar el informe como DICOM PDF encapsulado (.dcm) con el UID del estudio para PACS",
                            ))
                            .clicked()
                        {
                            export_dicom_pdf = true;
                        }
                        if ui.button(t("Copy text", "Copiar texto")).clicked() {
                            copy_text = true;
                        }
                        ui.separator();
                        if ui
                            .button(t("Import Word/RTF…", "Importar Word/RTF…"))
                            .on_hover_text(t(
                                "Add a .docx, .rtf or .txt file to your templates (text only)",
                                "Agregar un archivo .docx, .rtf o .txt a sus plantillas (solo texto)",
                            ))
                            .clicked()
                        {
                            import = true;
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut ed.save_name)
                                .hint_text(t("Template name", "Nombre de plantilla"))
                                .desired_width(140.0),
                        );
                        if ui
                            .add_enabled(
                                !ed.save_name.trim().is_empty() && !ed.text.trim().is_empty(),
                                egui::Button::new(t("Save as template", "Guardar como plantilla")),
                            )
                            .clicked()
                        {
                            save_template = true;
                        }
                    });
                    if let Some(s) = &ed.status {
                        ui.label(egui::RichText::new(s).small().color(crate::ui::theme::dim_text(ui)));
                    }
                    ui.add_space(2.0);
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    let field = |ui: &mut egui::Ui, label: &str, v: &mut String| {
                        ui.add_sized([78.0, 20.0], egui::Label::new(label).truncate());
                        ui.add(egui::TextEdit::singleline(v).desired_width(200.0));
                    };
                    ui.horizontal(|ui| {
                        field(ui, t("Patient", "Paciente"), &mut ed.patient);
                        field(ui, "ID", &mut ed.patient_id);
                    });
                    ui.horizontal(|ui| {
                        field(ui, t("Birth date", "Nacimiento"), &mut ed.birth);
                        field(ui, t("Study date", "Fecha"), &mut ed.date);
                    });
                    ui.horizontal(|ui| {
                        field(ui, t("Study", "Estudio"), &mut ed.study);
                        field(ui, t("Accession", "Acceso"), &mut ed.accession);
                    });
                    ui.add_space(3.0);
                    egui::CollapsingHeader::new(t(
                        "Structured Scoring (BI-RADS · LI-RADS · TI-RADS)",
                        "Clasificación estructurada (BI-RADS · LI-RADS · TI-RADS)",
                    ))
                    .default_open(false)
                    .show(ui, |ui| {
                        use crate::report::rads::{
                            BIRADS_ENTRIES, LIRADS_ENTRIES, RadsSystem, compute_tirads,
                        };
                        ui.horizontal(|ui| {
                            for sys in RadsSystem::ALL {
                                ui.selectable_value(&mut ed.rads_sys, sys, sys.label());
                            }
                        });
                        match ed.rads_sys {
                            RadsSystem::BiRads | RadsSystem::LiRads => {
                                let entries = if ed.rads_sys == RadsSystem::BiRads {
                                    BIRADS_ENTRIES
                                } else {
                                    LIRADS_ENTRIES
                                };
                                let idx = if ed.rads_sys == RadsSystem::BiRads {
                                    &mut ed.birads_idx
                                } else {
                                    &mut ed.lirads_idx
                                };
                                *idx = (*idx).min(entries.len() - 1);
                                ui.horizontal_wrapped(|ui| {
                                    for (i, e) in entries.iter().enumerate() {
                                        ui.selectable_value(idx, i, e.code);
                                    }
                                });
                                let chosen = entries[*idx];
                                let preview = chosen.format_markdown(es);
                                ui.label(
                                    egui::RichText::new(&preview)
                                        .small()
                                        .color(crate::ui::theme::dim_text(ui)),
                                );
                                if ui.small_button(t("Insert into report", "Insertar en informe")).clicked() {
                                    if !ed.text.is_empty() && !ed.text.ends_with('\n') {
                                        ed.text.push('\n');
                                    }
                                    ed.text.push_str(&preview);
                                    ed.text.push('\n');
                                }
                            }
                            RadsSystem::TiRads => {
                                egui::Grid::new("report_tirads_grid")
                                    .num_columns(4)
                                    .spacing([8.0, 4.0])
                                    .show(ui, |ui| {
                                        ui.label(t("Composition:", "Composición:"));
                                        egui::ComboBox::from_id_salt("tr_comp")
                                            .selected_text(match ed.tirads.composition_pts {
                                                0 => t("Cystic/spongiform (0)", "Quístico/espongiforme (0)"),
                                                1 => t("Mixed cystic/solid (1)", "Mixto (1)"),
                                                _ => t("Solid (2)", "Sólido (2)"),
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut ed.tirads.composition_pts, 0, t("Cystic/spongiform (0)", "Quístico/espongiforme (0)"));
                                                ui.selectable_value(&mut ed.tirads.composition_pts, 1, t("Mixed cystic/solid (1)", "Mixto (1)"));
                                                ui.selectable_value(&mut ed.tirads.composition_pts, 2, t("Solid (2)", "Sólido (2)"));
                                            });
                                        ui.label(t("Echogenicity:", "Ecogenicidad:"));
                                        egui::ComboBox::from_id_salt("tr_echo")
                                            .selected_text(match ed.tirads.echogenicity_pts {
                                                0 => t("Anechoic (0)", "Anecoico (0)"),
                                                1 => t("Hyper/isoechoic (1)", "Hiper/isoecoico (1)"),
                                                2 => t("Hypoechoic (2)", "Hipoecoico (2)"),
                                                _ => t("Very hypoechoic (3)", "Muy hipoecoico (3)"),
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut ed.tirads.echogenicity_pts, 0, t("Anechoic (0)", "Anecoico (0)"));
                                                ui.selectable_value(&mut ed.tirads.echogenicity_pts, 1, t("Hyper/isoechoic (1)", "Hiper/isoecoico (1)"));
                                                ui.selectable_value(&mut ed.tirads.echogenicity_pts, 2, t("Hypoechoic (2)", "Hipoecoico (2)"));
                                                ui.selectable_value(&mut ed.tirads.echogenicity_pts, 3, t("Very hypoechoic (3)", "Muy hipoecoico (3)"));
                                            });
                                        ui.end_row();

                                        ui.label(t("Shape:", "Forma:"));
                                        egui::ComboBox::from_id_salt("tr_shape")
                                            .selected_text(if ed.tirads.shape_pts == 0 {
                                                t("Wider-than-tall (0)", "Más ancho que alto (0)")
                                            } else {
                                                t("Taller-than-wide (3)", "Más alto que ancho (3)")
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut ed.tirads.shape_pts, 0, t("Wider-than-tall (0)", "Más ancho que alto (0)"));
                                                ui.selectable_value(&mut ed.tirads.shape_pts, 3, t("Taller-than-wide (3)", "Más alto que ancho (3)"));
                                            });
                                        ui.label(t("Margin:", "Márgenes:"));
                                        egui::ComboBox::from_id_salt("tr_margin")
                                            .selected_text(match ed.tirads.margin_pts {
                                                0 => t("Smooth/ill-defined (0)", "Lisos/mal definidos (0)"),
                                                2 => t("Lobulated/irregular (2)", "Lobulados/irregulares (2)"),
                                                _ => t("Extrathyroidal ext. (3)", "Extensión extratiroidea (3)"),
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut ed.tirads.margin_pts, 0, t("Smooth/ill-defined (0)", "Lisos/mal definidos (0)"));
                                                ui.selectable_value(&mut ed.tirads.margin_pts, 2, t("Lobulated/irregular (2)", "Lobulados/irregulares (2)"));
                                                ui.selectable_value(&mut ed.tirads.margin_pts, 3, t("Extrathyroidal ext. (3)", "Extensión extratiroidea (3)"));
                                            });
                                        ui.end_row();

                                        ui.label(t("Echogenic foci:", "Focos ecogénicos:"));
                                        egui::ComboBox::from_id_salt("tr_foci")
                                            .selected_text(match ed.tirads.foci_pts {
                                                0 => t("None/comet-tail (0)", "Ninguno/cola de cometa (0)"),
                                                1 => t("Macrocalcifications (1)", "Macrocalcificaciones (1)"),
                                                2 => t("Rim calcifications (2)", "Calcif. periféricas (2)"),
                                                _ => t("Punctate foci (3)", "Focos puntiformes (3)"),
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut ed.tirads.foci_pts, 0, t("None/comet-tail (0)", "Ninguno/cola de cometa (0)"));
                                                ui.selectable_value(&mut ed.tirads.foci_pts, 1, t("Macrocalcifications (1)", "Macrocalcificaciones (1)"));
                                                ui.selectable_value(&mut ed.tirads.foci_pts, 2, t("Rim calcifications (2)", "Calcif. periféricas (2)"));
                                                ui.selectable_value(&mut ed.tirads.foci_pts, 3, t("Punctate foci (3)", "Focos puntiformes (3)"));
                                            });
                                        ui.label(t("Nodule size (cm):", "Tamaño (cm):"));
                                        ui.add(
                                            egui::DragValue::new(&mut ed.tirads.size_cm)
                                                .range(0.1..=15.0)
                                                .speed(0.1)
                                                .fixed_decimals(1),
                                        );
                                        ui.end_row();
                                    });
                                let res = compute_tirads(ed.tirads);
                                let preview = res.format_markdown(ed.tirads.size_cm, es);
                                ui.label(
                                    egui::RichText::new(&preview)
                                        .small()
                                        .color(crate::ui::theme::dim_text(ui)),
                                );
                                if ui.small_button(t("Insert into report", "Insertar en informe")).clicked() {
                                    if !ed.text.is_empty() && !ed.text.ends_with('\n') {
                                        ed.text.push('\n');
                                    }
                                    ed.text.push_str(&preview);
                                    ed.text.push('\n');
                                }
                            }
                        }
                    });
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(t(
                            "**bold**   ·   # heading   ·   first line in ** = title   ·   *note*",
                            "**negrita**   ·   # título de sección   ·   primera línea en ** = título   ·   *nota*",
                        ))
                        .small()
                        .color(crate::ui::theme::dim_text(ui)),
                    );
                    egui::ScrollArea::vertical().id_salt("report_text").show(ui, |ui| {
                        ui.add_sized(
                            [ui.available_width(), ui.available_height().max(300.0)],
                            egui::TextEdit::multiline(&mut ed.text)
                                .hint_text(t(
                                    "Pick a template on the left, or start typing.",
                                    "Elija una plantilla a la izquierda o empiece a escribir.",
                                )),
                        );
                    });
                });
            });
        self.report_ed.open = open;
        if reload_templates {
            self.report_ed.templates =
                report::all_templates_with_radreport(lang_code, self.report_ed.all_radreport_langs);
        }
        if let Some(i) = pick
            && let Some(tpl) = self.report_ed.templates.get(i)
        {
            self.report_ed.text = tpl.body.clone();
            self.report_ed.status = None;
        }
        if let Some(i) = delete
            && let Some(p) = self.report_ed.templates.get(i).and_then(|t| t.path.clone())
        {
            let name = self.report_ed.templates[i].name.clone();
            self.report_ed.status = Some(match std::fs::remove_file(&p) {
                Ok(()) => {
                    self.report_ed.templates = report::all_templates_with_radreport(
                        lang_code,
                        self.report_ed.all_radreport_langs,
                    );
                    crate::i18n::lf("Template deleted: {name}", "Plantilla eliminada: {name}", &[("name", &name)])
                }
                Err(e) => format!("{}: {e}", t("Could not delete", "No se pudo eliminar")),
            });
        }
        if open_folder {
            let dir = report::own_dir();
            let _ = std::fs::create_dir_all(&dir);
            super::modals::open_in_file_manager(&dir);
        }
        if copy_text {
            ctx.copy_text(report::plain_text(&self.report_ed.text));
            self.report_ed.status = Some(t("Copied to the clipboard", "Copiado al portapapeles").into());
        }
        if save_template {
            let name = self.report_ed.save_name.trim().to_string();
            self.report_ed.status = Some(match report::save_own(&name, &self.report_ed.text) {
                Ok(_) => {
                    self.report_ed.templates = report::all_templates_with_radreport(
                        lang_code,
                        self.report_ed.all_radreport_langs,
                    );
                    crate::i18n::lf("Saved to My templates: {name}", "Guardada en Mis plantillas: {name}", &[("name", &name)])
                }
                Err(e) => format!("{}: {e}", t("Could not save", "No se pudo guardar")),
            });
        }
        if import {
            self.import_report_template(lang_code);
        }
        if export_pdf {
            self.export_report_pdf(es);
        }
        if export_dicom_pdf {
            self.export_report_dicom_pdf(es);
        }
    }

    fn import_report_template(&mut self, lang_code: &str) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Word / RTF / Text", &["docx", "rtf", "txt", "md"])
            .pick_file()
        else {
            return;
        };
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("template").to_string();
        let result = report::import::import_file(&path).and_then(|text| {
            report::save_own(&name, &text)?;
            Ok(text)
        });
        self.report_ed.status = Some(match result {
            Ok(text) => {
                self.report_ed.templates = report::all_templates_with_radreport(
                    lang_code,
                    self.report_ed.all_radreport_langs,
                );
                if self.report_ed.text.trim().is_empty() {
                    self.report_ed.text = text;
                }
                crate::i18n::lf("Imported to My templates: {name}", "Importada a Mis plantillas: {name}", &[("name", &name)])
            }
            Err(e) => {
                crate::i18n::lf("Could not import: {e}", "No se pudo importar: {e}", &[("e", &e)])
            }
        });
    }

    /// The report as PDF blocks (see `report::assemble`).
    fn report_blocks(&self, es: bool) -> Vec<Block> {
        let ed = &self.report_ed;
        let header = report::Header {
            patient: ed.patient.clone(),
            patient_id: ed.patient_id.clone(),
            birth: ed.birth.clone(),
            study: ed.study.clone(),
            date: ed.date.clone(),
            accession: ed.accession.clone(),
        };
        let images = if ed.include_keys { self.report_key_images() } else { Vec::new() };
        report::assemble(&ed.text, &header, ed.include_patient, images, es)
    }

    /// The study's key images as shown when marked (snapshot), else rendered from the
    /// file with the active viewport's window and colour table.
    fn report_key_images(&self) -> Vec<Block> {
        let Some(st) = self.report_ed.study_idx.and_then(|si| self.study_at(si)) else {
            return Vec::new();
        };
        let vp = &self.viewports[self.active_viewport];
        let snap_dir = key_image_dir();
        let mut out = Vec::new();
        for se in &st.series {
            for (idx, s) in se.slices.iter().enumerate() {
                if !self.key_images.contains(&(s.path.clone(), s.frame)) {
                    continue;
                }
                let snap = snap_dir.join(format!("{}.png", key_image_stem(&s.path, s.frame)));
                let rgba = image::open(&snap).ok().map(|im| im.to_rgba8()).or_else(|| {
                    let f = crate::frame::load_frame(&s.path, s.frame).ok()?;
                    let w = match vp.window {
                        Some(req) => f.requested(req).unwrap_or(f.full_window),
                        None => f.default_window(),
                    };
                    let (w, h, px) = crate::export::render_frame_rgba(
                        &f,
                        w,
                        vp.effective_invert(),
                        &vp.clut_name,
                        vp.convolution_idx,
                    );
                    image::RgbaImage::from_raw(w, h, px)
                });
                let Some(mut img) = rgba else { continue };
                if img.width().max(img.height()) > KEY_IMAGE_MAX_PX {
                    let scale = KEY_IMAGE_MAX_PX as f32 / img.width().max(img.height()) as f32;
                    img = image::imageops::resize(
                        &img,
                        ((img.width() as f32 * scale).round() as u32).max(1),
                        ((img.height() as f32 * scale).round() as u32).max(1),
                        image::imageops::FilterType::Triangle,
                    );
                }
                let (w, h) = img.dimensions();
                let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8().into_raw();
                let caption = format!("{} — {} {}", series_label(se), crate::i18n::l("Image", "Imagen"), idx + 1);
                out.push(Block::Image { width: w, height: h, rgb, width_pt: 260.0, caption });
                out.push(Block::Space(8.0));
            }
        }
        out
    }

    fn export_report_pdf(&mut self, es: bool) {
        let ed = &self.report_ed;
        let base = if ed.study.trim().is_empty() { "report".to_string() } else { ed.study.trim().to_string() };
        let file_name: String = base
            .chars()
            .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name(format!("{}.pdf", file_name.trim()))
            .save_file()
        else {
            return;
        };
        let blocks = self.report_blocks(es);
        let (regular, bold) = report::pdf::report_faces();
        let title = crate::i18n::l("Report", "Informe");
        let result = report::pdf::render(title, &blocks, &regular, bold.as_ref())
            .and_then(|bytes| std::fs::write(&path, bytes).map_err(Into::into));
        self.report_ed.status = Some(match result {
            Ok(()) => {
                crate::i18n::lf("PDF saved: {v0}", "PDF guardado: {v0}", &[("v0", &path.display())])
            }
            Err(e) => {
                crate::i18n::lf("Could not create the PDF: {e}", "No se pudo crear el PDF: {e}", &[("e", &e)])
            }
        });
    }

    fn export_report_dicom_pdf(&mut self, es: bool) {
        let ed = &self.report_ed;
        let base = if ed.study.trim().is_empty() { "report".to_string() } else { ed.study.trim().to_string() };
        let file_name: String = base
            .chars()
            .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("DICOM Encapsulated PDF", &["dcm"])
            .set_file_name(format!("{}.dcm", file_name.trim()))
            .save_file()
        else {
            return;
        };
        let blocks = self.report_blocks(es);
        let (regular, bold) = report::pdf::report_faces();
        let title = crate::i18n::l("Report", "Informe");
        let study_uid = self
            .report_ed
            .study_idx
            .and_then(|si| self.study_at(si))
            .map(|st| st.uid.clone());
        let ed = &self.report_ed;
        let meta = report::encapsulated_pdf::EncapsulatedPdfMeta {
            patient_name: ed.patient.clone(),
            patient_id: ed.patient_id.clone(),
            birth_date: ed.birth.clone(),
            study_date: ed.date.clone(),
            study_description: ed.study.clone(),
            accession: ed.accession.clone(),
            study_uid,
            document_title: if ed.study.trim().is_empty() {
                title.to_string()
            } else {
                ed.study.trim().to_string()
            },
        };
        let result = report::pdf::render(title, &blocks, &regular, bold.as_ref())
            .and_then(|bytes| report::encapsulated_pdf::write_encapsulated_pdf_dicom(&path, &bytes, &meta));
        self.report_ed.status = Some(match result {
            Ok(()) => crate::i18n::lf(
                "DICOM Encapsulated PDF saved: {v0}",
                "DICOM PDF encapsulado guardado: {v0}",
                &[("v0", &path.display())],
            ),
            Err(e) => crate::i18n::lf(
                "Could not create DICOM PDF: {e}",
                "No se pudo crear el DICOM PDF: {e}",
                &[("e", &e)],
            ),
        });
    }
}

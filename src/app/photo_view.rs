//! "Import Photos as DICOM": the window that asks for the patient before
//! pictures are converted by `crate::photo_import` (from Ruthos `sc.rs`; Horos
//! asks the same before importing pictures).

use super::*;

impl ViewerApp {
    /// Pick pictures, then show the form, prefilled from the open study.
    pub(crate) fn open_photo_import(&mut self) {
        let Some(files) = rfd::FileDialog::new()
            .add_filter(crate::i18n::l("Pictures", "Imágenes"), &["jpg", "jpeg", "png"])
            .pick_files()
        else {
            return;
        };
        if files.is_empty() {
            return;
        }
        let mut info = crate::photo_import::PictureInfo { modality: "XC".into(), max_edge: Some(4096), ..Default::default() };
        let study = self.viewports[self.active_viewport]
            .selected
            .and_then(|(si, _)| self.index.as_ref().and_then(|i| i.studies.get(si)));
        if let Some(st) = study {
            info.patient_name = st.patient_name.replace('^', ", ");
            info.patient_id = st.patient_id.clone();
            info.birth_date = st.birth_date.clone();
            info.accession = st.accession.clone();
            info.study_description = st.description.clone();
            info.existing_study_uid = Some(st.uid.clone());
        }
        self.photo_add_to_study = info.existing_study_uid.is_some();
        self.photo_files = files;
        self.photo_info = info;
        self.show_photo_modal = true;
    }

    pub(super) fn draw_photo_modal(&mut self, ctx: &egui::Context) {
        if !self.show_photo_modal {
            return;
        }
        let l = crate::i18n::l;
        let mut open = true;
        let mut convert = false;
        let mut cancel = false;
        egui::Window::new(l("Import Photos as DICOM", "Importar fotos como DICOM"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(crate::i18n::lf(
                    "{n} pictures become one DICOM series (secondary capture).",
                    "{n} imágenes se convierten en una serie DICOM (captura secundaria).",
                    &[("n", &self.photo_files.len())],
                ));
                ui.add_space(6.0);
                let can_add = self.photo_info.existing_study_uid.is_some();
                ui.add_enabled_ui(can_add, |ui| {
                    ui.checkbox(&mut self.photo_add_to_study, l("Add them to the open study", "Añadirlas al estudio abierto"));
                });
                let info = &mut self.photo_info;
                let row = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str| {
                    ui.horizontal(|ui| {
                        ui.add_sized([120.0, 20.0], egui::Label::new(label));
                        ui.add(egui::TextEdit::singleline(value).desired_width(220.0).hint_text(hint));
                    });
                };
                row(ui, l("Patient", "Paciente"), &mut info.patient_name, l("Surname, Name", "Apellido, Nombre"));
                row(ui, l("Patient ID", "ID del paciente"), &mut info.patient_id, "");
                row(ui, l("Birth date", "Fecha de nacimiento"), &mut info.birth_date, "YYYY-MM-DD");
                row(ui, l("Sex (M/F/O)", "Sexo (M/F/O)"), &mut info.sex, "");
                row(ui, l("Accession number", "Número de acceso"), &mut info.accession, "");
                row(ui, l("Study", "Estudio"), &mut info.study_description, "");
                row(ui, l("Series", "Serie"), &mut info.series_description, l("Pictures", "Imágenes"));
                row(ui, l("Modality", "Modalidad"), &mut info.modality, "XC");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(l("Convert and open", "Convertir y abrir")).clicked() {
                        convert = true;
                    }
                    if ui.button(l("Cancel", "Cancelar")).clicked() {
                        cancel = true;
                    }
                });
            });
        if convert {
            let mut info = self.photo_info.clone();
            if !self.photo_add_to_study {
                info.existing_study_uid = None;
            }
            let (date, time) = crate::sr_write::dicom_now();
            let out = crate::db::managed_studies_dir().join("Photos").join(format!("{date}-{time}"));
            match crate::photo_import::convert_pictures(&self.photo_files, &info, &out) {
                Ok(files) => {
                    let n = files.len();
                    self.start_scan(files);
                    self.message = Some(crate::i18n::lf(
                        "{n} pictures converted to DICOM: {dir}",
                        "{n} imágenes convertidas a DICOM: {dir}",
                        &[("n", &n), ("dir", &out.display())],
                    ));
                }
                Err(e) => {
                    self.message = Some(crate::i18n::lf(
                        "Could not convert the pictures: {e}",
                        "No se pudieron convertir las imágenes: {e}",
                        &[("e", &e)],
                    ));
                }
            }
        }
        if !open || convert || cancel {
            self.show_photo_modal = false;
        }
    }
}

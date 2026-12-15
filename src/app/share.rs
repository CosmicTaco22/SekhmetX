// SPDX-License-Identifier: LGPL-3.0-only
//! "Share Study": the active study as a package anyone can open
//! (`crate::share_package`, from Ruthos `crates/ruthos-core/src/package.rs`,
//! LGPL-3.0-only).

use std::path::PathBuf;

use super::{key_image_dir, key_image_stem, series_label, ViewerApp};
use crate::share_package::{KeyPicture, Page, StudyLine};

impl ViewerApp {
    /// Save the active study as a share package: a folder, or one zip file.
    pub(crate) fn export_share_package(&mut self, as_zip: bool) {
        let Some((si, _)) = self.viewports[self.active_viewport].selected else {
            return;
        };
        let Some(study) = self.index.as_ref().and_then(|i| i.studies.get(si)).cloned() else {
            return;
        };
        let date = {
            let d: String = study.date.chars().filter(|c| c.is_ascii_digit()).collect();
            if d.len() >= 8 { format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8]) } else { String::new() }
        };
        let patient = study.patient_name.replace('^', " ").split_whitespace().collect::<Vec<_>>().join(" ");
        let mut modalities: Vec<String> = study.series.iter().map(|s| s.modality.trim().to_string()).filter(|m| !m.is_empty()).collect();
        modalities.sort();
        modalities.dedup();
        let title = [patient.as_str(), &modalities.join(" "), &date]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let images: usize = study.series.iter().map(|s| s.slices.len()).sum();
        let what = if study.description.trim().is_empty() { modalities.join(", ") } else { study.description.clone() };
        let page = Page { title: title.clone(), patient, studies: vec![StudyLine { date, what, images }] };

        // Key images: the picture taken when each was marked (with its
        // measurements), or one drawn now at the image's own window.
        let scratch = std::env::temp_dir().join(format!("sekhmetx-share-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&scratch);
        let mut pictures = Vec::new();
        for se in &study.series {
            for (n, sl) in se.slices.iter().enumerate() {
                if !self.key_images.contains(&(sl.path.clone(), sl.frame)) {
                    continue;
                }
                let stem = key_image_stem(&sl.path, sl.frame);
                let snap = key_image_dir().join(format!("{stem}.png"));
                let png = if snap.exists() {
                    Some(snap)
                } else {
                    let out: PathBuf = scratch.join(format!("{stem}.png"));
                    crate::frame::load_frame(&sl.path, sl.frame)
                        .ok()
                        .and_then(|f| {
                            crate::export::export_frame_png(
                                &f,
                                f.default_window(),
                                false,
                                crate::imaging::clut::ColourTableBook::NONE_TITLE,
                                None,
                                &out,
                            )
                            .ok()
                        })
                        .map(|_| out)
                };
                if let Some(png) = png {
                    let caption = format!("{} · {} {}", series_label(se), crate::i18n::l("Image", "Imagen"), n + 1);
                    pictures.push(KeyPicture { caption, png });
                }
            }
        }

        let result = if as_zip {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("Zip", &["zip"])
                .set_file_name(format!("{}.zip", crate::share_package::folder_name(&title)))
                .save_file()
            else {
                let _ = std::fs::remove_dir_all(&scratch);
                return;
            };
            crate::share_package::write_zip(&study, &page, &pictures, &path).map(|n| (path, n))
        } else {
            let Some(parent) = rfd::FileDialog::new().pick_folder() else {
                let _ = std::fs::remove_dir_all(&scratch);
                return;
            };
            crate::share_package::write_folder(&study, &page, &pictures, &parent)
        };
        let _ = std::fs::remove_dir_all(&scratch);
        self.message = Some(match result {
            Ok((path, n)) => crate::i18n::lf(
                "Study ready to share ({n} images, {k} key pictures, a page to open first): {path}",
                "Estudio listo para compartir ({n} imágenes, {k} imágenes clave, una página para abrir primero): {path}",
                &[("n", &n), ("k", &pictures.len()), ("path", &path.display())],
            ),
            Err(e) => crate::i18n::lf("Export failed: {e}", "La exportación falló: {e}", &[("e", &e)]),
        });
    }
}

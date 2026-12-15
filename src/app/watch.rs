//! Watch folders (after Ruthos `crates/ruthos-core/src/watch.rs`): folders
//! SekhmetX looks in every half minute, importing DICOM files that appeared
//! since the last look. Opening files resets the viewers, so the look happens
//! only while the library is shown, never in the middle of reading a study.

use super::*;
use crate::ui::theme;

/// Seconds between looks.
const WATCH_EVERY_SECS: f64 = 30.0;

/// Files under `folders` changed after `since` (seconds since 1970).
pub(crate) fn changed_since(folders: &[PathBuf], since: u64) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in folders {
        for e in walkdir::WalkDir::new(root).into_iter().flatten() {
            if !e.file_type().is_file() {
                continue;
            }
            let modified = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            if modified > since {
                out.push(e.path().to_path_buf());
            }
        }
    }
    out
}

impl ViewerApp {
    pub(super) fn load_watch_settings(&mut self) {
        if let Some(db) = &self.db {
            self.watch_folders = db
                .get_setting("watch_folders")
                .and_then(|j| serde_json::from_str::<Vec<PathBuf>>(&j).ok())
                .unwrap_or_default();
            self.watch_last_secs = db.get_setting("watch_last_secs").and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }

    pub(super) fn save_watch_settings(&self) {
        if let Some(db) = &self.db {
            let _ = db.set_setting("watch_folders", &serde_json::to_string(&self.watch_folders).unwrap_or_default());
            let _ = db.set_setting("watch_last_secs", &self.watch_last_secs.to_string());
        }
    }

    /// Look in the watch folders now and then, while the library is shown.
    pub(super) fn poll_watch_folders(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.watch_rx
            && let Ok((files, at)) = rx.try_recv()
        {
            self.watch_rx = None;
            self.watch_last_secs = at;
            self.save_watch_settings();
            if !files.is_empty() && self.scan.is_none() {
                let n = files.len();
                self.routing_pending.extend(files.iter().cloned());
                self.start_scan(files);
                self.message = Some(crate::i18n::lf(
                    "Watch folder: importing {n} new files.",
                    "Carpeta vigilada: importando {n} archivos nuevos.",
                    &[("n", &n)],
                ));
            }
        }
        if self.watch_folders.is_empty() || !self.show_database_view || self.scan.is_some() || self.watch_rx.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now < self.watch_next_check {
            return;
        }
        self.watch_next_check = now + WATCH_EVERY_SECS;
        let (folders, since) = (self.watch_folders.clone(), self.watch_last_secs);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let _ = tx.send((changed_since(&folders, since), at));
        });
        self.watch_rx = Some(rx);
        ctx.request_repaint_after(std::time::Duration::from_secs(WATCH_EVERY_SECS as u64));
    }

    /// The watch-folder list in Settings.
    pub(super) fn draw_watch_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new(crate::i18n::l("Watch folders", "Carpetas vigiladas")).strong());
        ui.label(
            egui::RichText::new(crate::i18n::l(
                "New DICOM files in these folders are imported every half minute while the library is shown.",
                "Los archivos DICOM nuevos de estas carpetas se importan cada medio minuto mientras se muestra la biblioteca.",
            ))
            .size(11.0)
            .color(theme::dim_text(ui)),
        );
        let mut remove = None;
        for (i, f) in self.watch_folders.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("✕").on_hover_text(crate::i18n::l("Stop watching", "Dejar de vigilar")).clicked() {
                    remove = Some(i);
                }
                ui.label(f.display().to_string());
            });
        }
        if let Some(i) = remove {
            self.watch_folders.remove(i);
            self.save_watch_settings();
        }
        if ui.button(crate::i18n::l("Watch a folder…", "Vigilar una carpeta…")).clicked()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
            && !self.watch_folders.contains(&dir)
        {
            self.watch_folders.push(dir);
            // Only what arrives from now on; what is there already can be opened by hand.
            self.watch_last_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            self.watch_next_check = 0.0;
            self.save_watch_settings();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_changed_after_the_last_look_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.dcm");
        std::fs::write(&old, b"x").unwrap();
        let mtime = |p: &std::path::Path| {
            std::fs::metadata(p).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
        };
        let t = mtime(&old);
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        let new = dir.path().join("sub").join("new.dcm");
        std::fs::write(&new, b"x").unwrap();
        let folders = [dir.path().to_path_buf()];
        assert_eq!(changed_since(&folders, t.saturating_sub(1)).len(), 2);
        assert!(changed_since(&folders, mtime(&new)).is_empty(), "nothing newer than the last look");
    }
}

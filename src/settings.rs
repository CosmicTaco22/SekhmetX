use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::db::{CopyToLibraryPolicy, Database};
use crate::i18n::Lang;

/// User-defined Window / Level preset saved in SQLite settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomPreset {
    pub name: String,
    pub level: f32,
    pub width: f32,
}

/// Hanging protocol rule: preferred layout & auto-MPR for a given modality.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HangingProtocol {
    pub modality: String,
    pub rows: usize,
    pub cols: usize,
    pub auto_mpr: bool,
}

/// Persisted multi-monitor window geometry and preferred viewport tiling (`0.9.50`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowLayout {
    pub pos: Option<[f32; 2]>,
    pub size: [f32; 2],
    pub maximized: bool,
    pub tiling_rows: usize,
    pub tiling_cols: usize,
}

/// Action assigned to a mouse button drag inside a 2D/MPR viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButtonAction {
    ActiveTool,
    WindowLevel,
    ScrollSlices,
    Pan,
    Zoom,
    Rotate,
    None,
}

impl MouseButtonAction {
    pub const ALL: [Self; 7] = [
        Self::ActiveTool,
        Self::WindowLevel,
        Self::ScrollSlices,
        Self::Pan,
        Self::Zoom,
        Self::Rotate,
        Self::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ActiveTool => crate::i18n::l("Active Toolbar Tool", "Herramienta Activa"),
            Self::WindowLevel => crate::i18n::l("Window / Level", "Ventana / Nivel"),
            Self::ScrollSlices => crate::i18n::l("Scroll Slices", "Desplazar Cortes"),
            Self::Pan => crate::i18n::l("Pan (Move)", "Mover (Pan)"),
            Self::Zoom => crate::i18n::l("Zoom", "Zoom"),
            Self::Rotate => crate::i18n::l("Rotate 2D / 3D", "Rotar 2D / 3D"),
            Self::None => crate::i18n::l("Disabled", "Desactivado"),
        }
    }
}

/// Action assigned to the mouse scroll wheel inside a 2D/MPR viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScrollWheelAction {
    ScrollSlices,
    Zoom,
    WindowLevel,
}

impl ScrollWheelAction {
    pub const ALL: [Self; 3] = [Self::ScrollSlices, Self::Zoom, Self::WindowLevel];

    pub fn label(self) -> &'static str {
        match self {
            Self::ScrollSlices => crate::i18n::l("Scroll Slices", "Desplazar Cortes"),
            Self::Zoom => crate::i18n::l("Zoom", "Zoom"),
            Self::WindowLevel => crate::i18n::l("Window Level", "Nivel de Ventana"),
        }
    }
}

/// One-click workstation mouse button profiles matching major PACS viewers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MousePreset {
    SekhmetHoros,
    PhilipsIntelliSpace,
    Sectra,
    CarestreamVue,
    GeCentricity,
    Custom,
}

impl MousePreset {
    pub const BUILTIN: [Self; 5] = [
        Self::SekhmetHoros,
        Self::PhilipsIntelliSpace,
        Self::Sectra,
        Self::CarestreamVue,
        Self::GeCentricity,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::SekhmetHoros => "SekhmetX / Horos",
            Self::PhilipsIntelliSpace => "Philips IntelliSpace",
            Self::Sectra => "Sectra",
            Self::CarestreamVue => "Carestream / Vue",
            Self::GeCentricity => "GE Centricity",
            Self::Custom => "Custom",
        }
    }
}

/// Customizable mouse button & scroll-wheel bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseBindings {
    pub preset: MousePreset,
    pub left_drag: MouseButtonAction,
    pub right_drag: MouseButtonAction,
    pub middle_drag: MouseButtonAction,
    pub side_back_drag: MouseButtonAction,
    pub side_forward_drag: MouseButtonAction,
    pub wheel: ScrollWheelAction,
    pub invert_wheel: bool,
}

impl Default for MouseBindings {
    fn default() -> Self {
        Self::from_preset(MousePreset::SekhmetHoros)
    }
}

impl MouseBindings {
    pub const fn from_preset(preset: MousePreset) -> Self {
        match preset {
            MousePreset::SekhmetHoros | MousePreset::Custom => Self {
                preset: MousePreset::SekhmetHoros,
                left_drag: MouseButtonAction::ActiveTool,
                right_drag: MouseButtonAction::Zoom,
                middle_drag: MouseButtonAction::Pan,
                side_back_drag: MouseButtonAction::WindowLevel,
                side_forward_drag: MouseButtonAction::ScrollSlices,
                wheel: ScrollWheelAction::ScrollSlices,
                invert_wheel: false,
            },
            MousePreset::PhilipsIntelliSpace => Self {
                preset: MousePreset::PhilipsIntelliSpace,
                left_drag: MouseButtonAction::ScrollSlices,
                right_drag: MouseButtonAction::WindowLevel,
                middle_drag: MouseButtonAction::Pan,
                side_back_drag: MouseButtonAction::Zoom,
                side_forward_drag: MouseButtonAction::Rotate,
                wheel: ScrollWheelAction::ScrollSlices,
                invert_wheel: false,
            },
            MousePreset::Sectra => Self {
                preset: MousePreset::Sectra,
                left_drag: MouseButtonAction::ActiveTool,
                right_drag: MouseButtonAction::WindowLevel,
                middle_drag: MouseButtonAction::Zoom,
                side_back_drag: MouseButtonAction::Pan,
                side_forward_drag: MouseButtonAction::ScrollSlices,
                wheel: ScrollWheelAction::ScrollSlices,
                invert_wheel: false,
            },
            MousePreset::CarestreamVue => Self {
                preset: MousePreset::CarestreamVue,
                left_drag: MouseButtonAction::WindowLevel,
                right_drag: MouseButtonAction::Zoom,
                middle_drag: MouseButtonAction::Pan,
                side_back_drag: MouseButtonAction::ScrollSlices,
                side_forward_drag: MouseButtonAction::Rotate,
                wheel: ScrollWheelAction::ScrollSlices,
                invert_wheel: false,
            },
            MousePreset::GeCentricity => Self {
                preset: MousePreset::GeCentricity,
                left_drag: MouseButtonAction::ActiveTool,
                right_drag: MouseButtonAction::WindowLevel,
                middle_drag: MouseButtonAction::Pan,
                side_back_drag: MouseButtonAction::Zoom,
                side_forward_drag: MouseButtonAction::ScrollSlices,
                wheel: ScrollWheelAction::ScrollSlices,
                invert_wheel: false,
            },
        }
    }
}

/// Automatic PACS / DICOMweb prior-study background prefetch settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacsPrefetchConfig {
    pub enabled: bool,
    pub auto_retrieve: bool,
    pub same_modality_only: bool,
    pub max_priors: usize,
}

impl Default for PacsPrefetchConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_retrieve: false,
            same_modality_only: true,
            max_priors: 3,
        }
    }
}

/// Typed wrapper around `Database` settings so setting keys are not scattered across UI code.
pub struct AppSettings<'a> {
    db: &'a Database,
}

impl<'a> AppSettings<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    pub fn language(&self) -> Lang {
        self.db
            .get_setting("lang")
            .map(|s| Lang::from_code(&s))
            .unwrap_or(Lang::En)
    }

    pub fn set_language(&self, lang: Lang) {
        let _ = self.db.set_setting("lang", lang.code());
    }

    pub fn custom_studies_dir(&self) -> Option<PathBuf> {
        self.db
            .get_setting("custom_studies_dir")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    }

    pub fn set_custom_studies_dir(&self, dir: Option<&std::path::Path>) {
        let val = dir
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = self.db.set_setting("custom_studies_dir", &val);
    }

    /// Additional local DICOM storage folders indexed alongside the primary managed library.
    pub fn extra_storage_dirs(&self) -> Vec<PathBuf> {
        self.db
            .get_setting("extra_storage_dirs")
            .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .collect()
    }

    pub fn set_extra_storage_dirs(&self, dirs: &[PathBuf]) {
        let strs: Vec<String> = dirs
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if let Ok(json) = serde_json::to_string(&strs) {
            let _ = self.db.set_setting("extra_storage_dirs", &json);
        }
    }

    /// Saved multi-monitor window position, size, maximized flag, and viewport tiling.
    pub fn window_layout(&self) -> Option<WindowLayout> {
        self.db
            .get_setting("window_layout")
            .and_then(|json| serde_json::from_str::<WindowLayout>(&json).ok())
    }

    pub fn set_window_layout(&self, layout: &WindowLayout) {
        if let Ok(json) = serde_json::to_string(layout) {
            let _ = self.db.set_setting("window_layout", &json);
        }
    }

    pub fn copy_to_library_policy(&self) -> CopyToLibraryPolicy {
        self.db
            .get_setting("copy_to_library_policy")
            .map(|s| CopyToLibraryPolicy::from_str(&s))
            .unwrap_or(CopyToLibraryPolicy::Ask)
    }

    pub fn study_storage_zip(&self) -> bool {
        self.db.get_setting("study_storage_format").as_deref() == Some("zip")
    }

    pub fn set_study_storage_zip(&self, zip: bool) {
        let _ = self
            .db
            .set_setting("study_storage_format", if zip { "zip" } else { "unzip" });
    }

    pub fn check_updates_on_startup(&self) -> bool {
        self.db
            .get_setting("check_updates_on_startup")
            .as_deref()
            != Some("0")
    }

    pub fn set_check_updates_on_startup(&self, enabled: bool) {
        let _ = self.db.set_setting(
            "check_updates_on_startup",
            if enabled { "1" } else { "0" },
        );
    }

    pub fn first_run_notice_ack(&self) -> bool {
        self.db.get_setting("first_run_notice_ack").as_deref() == Some("1")
    }

    pub fn set_first_run_notice_ack(&self, ack: bool) {
        let _ = self
            .db
            .set_setting("first_run_notice_ack", if ack { "1" } else { "0" });
    }

    pub fn crash_report_opt_in(&self) -> bool {
        self.db
            .get_setting("crash_report_opt_in")
            .as_deref()
            != Some("0")
    }

    pub fn set_crash_report_opt_in(&self, enabled: bool) {
        let _ = self
            .db
            .set_setting("crash_report_opt_in", if enabled { "1" } else { "0" });
    }

    pub fn patient_links(&self) -> HashMap<String, String> {
        self.db
            .get_setting("patient_links")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn custom_presets(&self) -> Vec<CustomPreset> {
        self.db
            .get_setting("custom_presets")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_custom_presets(&self, presets: &[CustomPreset]) {
        if let Ok(json) = serde_json::to_string(presets) {
            let _ = self.db.set_setting("custom_presets", &json);
        }
    }

    pub fn hanging_protocols(&self) -> Vec<HangingProtocol> {
        self.db
            .get_setting("hanging_protocols")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_hanging_protocols(&self, protocols: &[HangingProtocol]) {
        if let Ok(json) = serde_json::to_string(protocols) {
            let _ = self.db.set_setting("hanging_protocols", &json);
        }
    }

    pub fn pacs_nodes(&self) -> Vec<crate::net::PacsNode> {
        self.db
            .get_setting("pacs_nodes")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_pacs_nodes(&self, nodes: &[crate::net::PacsNode]) {
        if let Ok(json) = serde_json::to_string(nodes) {
            let _ = self.db.set_setting("pacs_nodes", &json);
        }
    }

    pub fn dicomweb_servers(&self) -> Vec<crate::net::DicomWebServer> {
        self.db
            .get_setting("dicomweb_servers")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_dicomweb_servers(&self, servers: &[crate::net::DicomWebServer]) {
        if let Ok(json) = serde_json::to_string(servers) {
            let _ = self.db.set_setting("dicomweb_servers", &json);
        }
    }

    pub fn report_template(&self) -> String {
        self.db.get_setting("report_template").unwrap_or_default()
    }

    pub fn set_report_template(&self, template: &str) {
        let _ = self.db.set_setting("report_template", template);
    }

    pub fn custom_shortcuts(&self) -> HashMap<String, String> {
        self.db
            .get_setting("custom_shortcuts")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_custom_shortcuts(&self, shortcuts: &HashMap<String, String>) {
        if let Ok(json) = serde_json::to_string(shortcuts) {
            let _ = self.db.set_setting("custom_shortcuts", &json);
        }
    }

    pub fn auto_rename_zips(&self) -> bool {
        self.db.get_setting("auto_rename_zips").as_deref() == Some("1")
    }

    pub fn set_auto_rename_zips(&self, enabled: bool) {
        let _ = self
            .db
            .set_setting("auto_rename_zips", if enabled { "1" } else { "0" });
    }

    pub fn manually_renamed_zips(&self) -> std::collections::HashSet<String> {
        self.db
            .get_setting("manually_renamed_zips")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_manually_renamed_zips(&self, uids: &std::collections::HashSet<String>) {
        if let Ok(json) = serde_json::to_string(uids) {
            let _ = self.db.set_setting("manually_renamed_zips", &json);
        }
    }

    pub fn precise_mouse_for_measuring(&self) -> bool {
        self.db
            .get_setting("precise_mouse_for_measuring")
            .as_deref()
            == Some("1")
    }

    pub fn set_precise_mouse_for_measuring(&self, enabled: bool) {
        let _ = self.db.set_setting(
            "precise_mouse_for_measuring",
            if enabled { "1" } else { "0" },
        );
    }

    pub fn precise_mouse_for_zoom(&self) -> bool {
        self.db.get_setting("precise_mouse_for_zoom").as_deref() == Some("1")
    }

    pub fn set_precise_mouse_for_zoom(&self, enabled: bool) {
        let _ = self
            .db
            .set_setting("precise_mouse_for_zoom", if enabled { "1" } else { "0" });
    }

    pub fn precise_mouse_factor(&self) -> f32 {
        self.db
            .get_setting("precise_mouse_factor")
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.1, 1.0))
            .unwrap_or(0.35)
    }

    #[allow(dead_code)]
    pub fn set_precise_mouse_factor(&self, factor: f32) {
        let clamped = factor.clamp(0.1, 1.0);
        let _ = self
            .db
            .set_setting("precise_mouse_factor", &format!("{clamped:.2}"));
    }

    pub fn show_roi_labels(&self) -> bool {
        self.db.get_setting("show_roi_labels").as_deref() != Some("0")
    }

    pub fn set_show_roi_labels(&self, show: bool) {
        let _ = self
            .db
            .set_setting("show_roi_labels", if show { "1" } else { "0" });
    }

    pub fn roi_labels_only_when_selected(&self) -> bool {
        self.db
            .get_setting("roi_labels_only_when_selected")
            .as_deref()
            == Some("1")
    }

    pub fn set_roi_labels_only_when_selected(&self, only_selected: bool) {
        let _ = self.db.set_setting(
            "roi_labels_only_when_selected",
            if only_selected { "1" } else { "0" },
        );
    }

    pub fn show_previous_exam_label(&self) -> bool {
        self.db.get_setting("show_previous_exam_label").as_deref() != Some("0")
    }

    pub fn set_show_previous_exam_label(&self, show: bool) {
        let _ = self
            .db
            .set_setting("show_previous_exam_label", if show { "1" } else { "0" });
    }

    /// On by default (IsiX 6.1.5): a lone viewport showing a previous study takes that study's colour.
    pub fn previous_exam_colours_lone_window(&self) -> bool {
        self.db
            .get_setting("previous_exam_colours_lone_window")
            .as_deref()
            != Some("0")
    }

    pub fn set_previous_exam_colours_lone_window(&self, enabled: bool) {
        let _ = self.db.set_setting(
            "previous_exam_colours_lone_window",
            if enabled { "1" } else { "0" },
        );
    }

    pub fn recent_studies(&self) -> crate::db_rules::RecentStudies {
        self.db
            .get_setting("recent_studies")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_recent_studies(&self, recent: &crate::db_rules::RecentStudies) {
        if let Ok(json) = serde_json::to_string(recent) {
            let _ = self.db.set_setting("recent_studies", &json);
        }
    }

    pub fn study_opened_at(&self) -> HashMap<String, i64> {
        self.db
            .get_setting("study_opened_at")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_study_opened_at(&self, map: &HashMap<String, i64>) {
        if let Ok(json) = serde_json::to_string(map) {
            let _ = self.db.set_setting("study_opened_at", &json);
        }
    }

    pub fn study_added_at(&self) -> HashMap<String, i64> {
        self.db
            .get_setting("study_added_at")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_study_added_at(&self, map: &HashMap<String, i64>) {
        if let Ok(json) = serde_json::to_string(map) {
            let _ = self.db.set_setting("study_added_at", &json);
        }
    }

    pub fn study_opening_start(&self) -> Option<i64> {
        self.db
            .get_setting("study_opening_start")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|&v| v > 0)
    }

    pub fn set_study_opening_start(&self, ts: i64) {
        let _ = self
            .db
            .set_setting("study_opening_start", &ts.to_string());
    }

    pub fn mouse_bindings(&self) -> MouseBindings {
        self.db
            .get_setting("mouse_bindings")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_mouse_bindings(&self, bindings: &MouseBindings) {
        if let Ok(json) = serde_json::to_string(bindings) {
            let _ = self.db.set_setting("mouse_bindings", &json);
        }
    }

    pub fn smart_hanging_enabled(&self) -> bool {
        self.db.get_setting("smart_hanging_enabled").as_deref() != Some("0")
    }

    pub fn set_smart_hanging_enabled(&self, enabled: bool) {
        let _ = self
            .db
            .set_setting("smart_hanging_enabled", if enabled { "1" } else { "0" });
    }

    pub fn pacs_prefetch(&self) -> PacsPrefetchConfig {
        self.db
            .get_setting("pacs_prefetch")
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_pacs_prefetch(&self, cfg: &PacsPrefetchConfig) {
        if let Ok(json) = serde_json::to_string(cfg) {
            let _ = self.db.set_setting("pacs_prefetch", &json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_settings_roundtrip() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = Database::open_at(&dir.path().join("test.db")).unwrap();
        let settings = AppSettings::new(&db);

        assert_eq!(settings.language(), Lang::En);
        settings.set_language(Lang::Es);
        assert_eq!(settings.language(), Lang::Es);

        assert!(!settings.study_storage_zip());
        settings.set_study_storage_zip(true);
        assert!(settings.study_storage_zip());

        assert!(settings.crash_report_opt_in());
        settings.set_crash_report_opt_in(false);
        assert!(!settings.crash_report_opt_in());

        let presets = vec![CustomPreset {
            name: "Liver".into(),
            level: 60.0,
            width: 150.0,
        }];
        settings.set_custom_presets(&presets);
        assert_eq!(settings.custom_presets(), presets);

        let protos = vec![HangingProtocol {
            modality: "CT".into(),
            rows: 1,
            cols: 2,
            auto_mpr: true,
        }];
        settings.set_hanging_protocols(&protos);
        assert_eq!(settings.hanging_protocols(), protos);

        let nodes = vec![crate::net::PacsNode {
            name: "Local PACS".into(),
            ae_title: "ORTHANC".into(),
            host: "127.0.0.1".into(),
            port: 4242,
            local_ae_title: "SEKHMETX".into(),
            use_tls: false,
            retrieve_method: crate::net::RetrieveMethod::CMove,
            activated: true,
            tls_settings: Default::default(),
        }];
        settings.set_pacs_nodes(&nodes);
        assert_eq!(settings.pacs_nodes(), nodes);

        let servers = vec![crate::net::DicomWebServer {
            name: "Demo DICOMweb".into(),
            base_url: "https://example.org/dicom-web".into(),
            auth: crate::net::DicomWebAuth::BearerToken,
        }];
        settings.set_dicomweb_servers(&servers);
        assert_eq!(settings.dicomweb_servers(), servers);

        settings.set_report_template("FINDINGS:\n- Normal\n\nIMPRESSION:\n- Unremarkable");
        assert!(settings.report_template().contains("IMPRESSION:"));

        let mut sc = HashMap::new();
        sc.insert("wl".to_string(), "W".to_string());
        sc.insert("pacs".to_string(), "P".to_string());
        settings.set_custom_shortcuts(&sc);
        assert_eq!(settings.custom_shortcuts(), sc);

        assert!(!settings.auto_rename_zips());
        settings.set_auto_rename_zips(true);
        assert!(settings.auto_rename_zips());

        let mut manual = std::collections::HashSet::new();
        manual.insert("1.2.3.4".to_string());
        settings.set_manually_renamed_zips(&manual);
        assert_eq!(settings.manually_renamed_zips(), manual);

        assert!(!settings.first_run_notice_ack());
        settings.set_first_run_notice_ack(true);
        assert!(settings.first_run_notice_ack());

        assert!(!settings.precise_mouse_for_measuring());
        settings.set_precise_mouse_for_measuring(true);
        assert!(settings.precise_mouse_for_measuring());

        assert!(!settings.precise_mouse_for_zoom());
        settings.set_precise_mouse_for_zoom(true);
        assert!(settings.precise_mouse_for_zoom());

        assert!(settings.show_roi_labels());
        settings.set_show_roi_labels(false);
        assert!(!settings.show_roi_labels());

        assert!(!settings.roi_labels_only_when_selected());
        settings.set_roi_labels_only_when_selected(true);
        assert!(settings.roi_labels_only_when_selected());

        assert!(settings.show_previous_exam_label());
        settings.set_show_previous_exam_label(false);
        assert!(!settings.show_previous_exam_label());

        assert!(settings.previous_exam_colours_lone_window());
        settings.set_previous_exam_colours_lone_window(false);
        assert!(!settings.previous_exam_colours_lone_window());

        let mut recent = crate::db_rules::RecentStudies::new();
        recent.add("1.2.3", "default", None, 10);
        settings.set_recent_studies(&recent);
        assert_eq!(settings.recent_studies(), recent);

        let extra = vec![PathBuf::from("/mnt/nas/dicom"), PathBuf::from("/data/teaching")];
        settings.set_extra_storage_dirs(&extra);
        assert_eq!(settings.extra_storage_dirs(), extra);

        let layout = WindowLayout {
            pos: Some([1920.0, 40.0]),
            size: [1600.0, 960.0],
            maximized: false,
            tiling_rows: 1,
            tiling_cols: 2,
        };
        settings.set_window_layout(&layout);
        assert_eq!(settings.window_layout(), Some(layout));

        let mut mb = MouseBindings::from_preset(MousePreset::PhilipsIntelliSpace);
        mb.invert_wheel = true;
        settings.set_mouse_bindings(&mb);
        assert_eq!(settings.mouse_bindings(), mb);

        assert!(settings.smart_hanging_enabled());
        settings.set_smart_hanging_enabled(false);
        assert!(!settings.smart_hanging_enabled());

        let pf = PacsPrefetchConfig {
            enabled: true,
            auto_retrieve: true,
            same_modality_only: false,
            max_priors: 5,
        };
        settings.set_pacs_prefetch(&pf);
        assert_eq!(settings.pacs_prefetch(), pf);
    }
}

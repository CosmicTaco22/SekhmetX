//! Interface languages for SekhmetX.
//!
//! English is the reference: every interface text is written in English in the
//! code, with its Spanish beside it (`l("Open", "Abrir")`, or the `EN`/`ES`
//! tables below). The other languages are tables keyed by the English text, one
//! file per language in `assets/i18n/<code>.tsv` (`English<TAB>translation`, with
//! `\n` for a line break). A text missing from a table shows in English.
//! `python3 tools/i18n.py` lists the texts and what each table is missing.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[repr(u8)]
pub enum Lang {
    #[default]
    En,
    Es,
    Pt,
    Fr,
    De,
    Ru,
    Zh,
    Ja,
    Hi,
    Bn,
    Id,
}

impl Lang {
    /// Every language, in the order of the picker.
    pub const ALL: [Lang; 11] =
        [Lang::En, Lang::Es, Lang::Pt, Lang::Fr, Lang::De, Lang::Ru, Lang::Zh, Lang::Ja, Lang::Hi, Lang::Bn, Lang::Id];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
            Lang::Pt => "pt",
            Lang::Fr => "fr",
            Lang::De => "de",
            Lang::Ru => "ru",
            Lang::Zh => "zh",
            Lang::Ja => "ja",
            Lang::Hi => "hi",
            Lang::Bn => "bn",
            Lang::Id => "id",
        }
    }

    /// The language's own name, for the picker.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Es => "Español",
            Lang::Pt => "Português",
            Lang::Fr => "Français",
            Lang::De => "Deutsch",
            Lang::Ru => "Русский",
            Lang::Zh => "中文（简体）",
            Lang::Ja => "日本語",
            Lang::Hi => "हिन्दी",
            Lang::Bn => "বাংলা",
            Lang::Id => "Bahasa Indonesia",
        }
    }

    /// The language's name in English (shown beside the native name, in case the
    /// computer has no font for its script).
    pub fn english_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Es => "Spanish",
            Lang::Pt => "Portuguese",
            Lang::Fr => "French",
            Lang::De => "German",
            Lang::Ru => "Russian",
            Lang::Zh => "Chinese",
            Lang::Ja => "Japanese",
            Lang::Hi => "Hindi",
            Lang::Bn => "Bengali",
            Lang::Id => "Indonesian",
        }
    }

    /// From a saved code or a locale such as `es-AR` or `pt_BR`; English otherwise.
    pub fn from_code(s: &str) -> Self {
        let s = s.trim().to_ascii_lowercase();
        let prefix = s.split(['-', '_', '.']).next().unwrap_or("");
        Lang::ALL.into_iter().find(|l| l.code() == prefix).unwrap_or(Lang::En)
    }

    /// The translation table for languages other than English and Spanish.
    fn table_source(self) -> Option<&'static str> {
        match self {
            Lang::En | Lang::Es => None,
            Lang::Pt => Some(include_str!("../assets/i18n/pt.tsv")),
            Lang::Fr => Some(include_str!("../assets/i18n/fr.tsv")),
            Lang::De => Some(include_str!("../assets/i18n/de.tsv")),
            Lang::Ru => Some(include_str!("../assets/i18n/ru.tsv")),
            Lang::Zh => Some(include_str!("../assets/i18n/zh.tsv")),
            Lang::Ja => Some(include_str!("../assets/i18n/ja.tsv")),
            Lang::Hi => Some(include_str!("../assets/i18n/hi.tsv")),
            Lang::Bn => Some(include_str!("../assets/i18n/bn.tsv")),
            Lang::Id => Some(include_str!("../assets/i18n/id.tsv")),
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Lang::En as u8);

/// Sets the interface language (called at start-up and from Settings).
pub fn set_current(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

/// The interface language.
pub fn current() -> Lang {
    let v = CURRENT.load(Ordering::Relaxed);
    Lang::ALL.into_iter().find(|l| *l as u8 == v).unwrap_or(Lang::En)
}

/// Parses a table file: `English<TAB>translation` per line; `#` starts a comment;
/// `\n` and `\t` are a line break and a tab.
pub fn parse_table(src: &str) -> HashMap<String, String> {
    let unescape = |s: &str| s.replace("\\n", "\n").replace("\\t", "\t");
    src.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| (unescape(k), unescape(v)))
        .collect()
}

fn table(lang: Lang) -> Option<&'static HashMap<&'static str, &'static str>> {
    static TABLES: OnceLock<Vec<OnceLock<HashMap<&'static str, &'static str>>>> = OnceLock::new();
    let src = lang.table_source()?;
    let tables = TABLES.get_or_init(|| Lang::ALL.iter().map(|_| OnceLock::new()).collect());
    Some(tables[lang as usize].get_or_init(|| {
        // Leaked once per language: the texts live as long as the app.
        parse_table(src)
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), &*Box::leak(v.into_boxed_str())))
            .collect()
    }))
}

/// `en` in the given language: Spanish is `es`; other languages come from their
/// table, falling back to English.
pub fn l_in(lang: Lang, en: &'static str, es: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::Es => es,
        _ => table(lang).and_then(|t| t.get(en).copied()).unwrap_or(en),
    }
}

/// `en` in the interface language (see `l_in`).
pub fn l(en: &'static str, es: &'static str) -> &'static str {
    l_in(current(), en, es)
}

/// A text with values: `template` (English, with `{name}` placeholders) in the
/// interface language, then each `{name}` replaced by its value.
pub fn lf(en: &'static str, es: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = l(en, es).to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), &value.to_string());
    }
    out
}

pub struct Strings {
    pub open: &'static str,
    pub open_hover: &'static str,
    pub browser_hover: &'static str,
    #[allow(dead_code)] // short label kept for menus; the toolbar shows an icon
    pub wl: &'static str,
    #[allow(dead_code)] // short label kept for menus; the toolbar shows an icon
    pub scroll: &'static str,
    #[allow(dead_code)] // short label kept for menus; the toolbar shows an icon
    pub pan: &'static str,
    #[allow(dead_code)] // short label kept for menus; the toolbar shows an icon
    pub zoom: &'static str,
    #[allow(dead_code)] // short label kept for menus; the toolbar shows an icon
    pub rot: &'static str,
    #[allow(dead_code)] // short label kept for menus; the toolbar shows an icon
    pub orbit_3d: &'static str,
    #[allow(dead_code)] // short label kept for menus; the toolbar shows an icon
    pub roi: &'static str,
    pub clear_rois: &'static str,
    pub ortho_mpr: &'static str,
    pub mpr_3d: &'static str,
    pub view: &'static str,
    pub search_hint: &'static str,
    pub all: &'static str,
    pub no_studies: &'static str,
    pub drop_hint: &'static str,
    pub library: &'static str,
    pub studies: &'static str,
    pub clear: &'static str,
    pub remove_from_library: &'static str,
    pub compare: &'static str,
    pub images: &'static str,
    pub reformats_hint: &'static str,
    /// Tooltip suffix for a complete volume (`MPR` badge).
    pub full_volume_hint: &'static str,
    pub force_3d_title: &'static str,
    pub force_3d_headline: &'static str,
    pub force_3d_body: &'static str,
    pub force_3d_yes: &'static str,
    pub force_3d_no: &'static str,
    pub updates_title: &'static str,
    pub current_version: &'static str,
    pub checking_updates: &'static str,
    pub up_to_date: &'static str,
    pub check_again: &'static str,
    pub new_version: &'static str,
    pub download_install: &'static str,
    pub open_github: &'static str,
    pub installing_update: &'static str,
    pub restart_sekhmetx: &'static str,
    pub retry: &'static str,
    pub reset_viewport: &'static str,
    pub flip_h: &'static str,
    pub flip_v: &'static str,
    pub invert: &'static str,
    pub ref_lines: &'static str,
    pub overlays: &'static str,
    pub sync_label: &'static str,
    pub copy_zip_prompt: &'static str,
    pub copy_btn: &'static str,
    pub always_btn: &'static str,
    pub no_btn: &'static str,
    pub never_btn: &'static str,
    pub export_menu: &'static str,
    pub export_png: &'static str,
    pub export_series_png: &'static str,
    pub export_series_gif: &'static str,
    pub export_anon_dicom: &'static str,
    // Toolbar tooltips & ROI menu
    pub wl_hover: &'static str,
    pub scroll_hover: &'static str,
    pub pan_hover: &'static str,
    pub zoom_hover: &'static str,
    pub rot_hover: &'static str,
    pub orbit_3d_hover: &'static str,
    pub length_hover: &'static str,
    pub oval_hover: &'static str,
    pub rect_hover: &'static str,
    pub roi_menu_hover: &'static str,
    pub roi_length: &'static str,
    pub roi_angle: &'static str,
    pub roi_cobb: &'static str,
    pub roi_arrow: &'static str,
    pub roi_oval: &'static str,
    pub roi_rect: &'static str,
    pub roi_polygon: &'static str,
    pub roi_pencil: &'static str,
    pub roi_curve: &'static str,
    pub roi_point: &'static str,
    // Presentation
    pub presets_none: &'static str,
    pub presets_prefix: &'static str,
    pub preset_default: &'static str,
    pub preset_full_dyn: &'static str,
    pub filter_prefix: &'static str,
    pub filter_none: &'static str,
    pub filter_no_filter: &'static str,
    // 3D, View, Cine, Tiling
    pub ortho_mpr_hover: &'static str,
    pub mpr_3d_hover: &'static str,
    pub rotate_ccw: &'static str,
    pub rotate_cw: &'static str,
    pub smooth_interp: &'static str,
    pub view_hover: &'static str,
    pub cine_hover: &'static str,
    pub cine_speed_hover: &'static str,
    pub tiling_hover: &'static str,
    pub viewport_singular: &'static str,
    pub viewport_plural: &'static str,
    // Toolbar group captions
    pub grp_database: &'static str,
    pub grp_windows: &'static str,
    pub grp_mouse: &'static str,
    pub grp_roi: &'static str,
    pub grp_wl_clut: &'static str,
    pub grp_view_3d: &'static str,
    pub grp_cine: &'static str,
    // Scrubber & MPR strip
    pub prev_series: &'static str,
    pub next_series: &'static str,
    pub first_slice: &'static str,
    pub prev_slice: &'static str,
    pub slice_word: &'static str,
    pub next_slice: &'static str,
    pub last_slice: &'static str,
    pub ax_hover: &'static str,
    pub cor_hover: &'static str,
    pub sag_hover: &'static str,
    pub nat_hover: &'static str,
    pub slab_prefix: &'static str,
    pub blend_siblings: &'static str,
    pub blend_siblings_hover: &'static str,
    pub blended_from: &'static str,
    pub roi_stats_disabled: &'static str,
    pub lock_3d_sync: &'static str,
    pub lock_3d_sync_hover: &'static str,
    // Viewport & Status bar
    pub indexing_short: &'static str,
    pub assign_vp_hint: &'static str,
    #[allow(dead_code)]
    pub looking_for_files: &'static str,
    pub indexing_files: &'static str,
    pub files_word: &'static str,
    pub other_files_skipped: &'static str,
    pub pipeline_word: &'static str,
    // Virtual PACS
    pub choose_folder: &'static str,
    #[allow(dead_code)]
    // Crash report and patient link/unlink
    pub crash_report_github: &'static str,
    pub refreshing_db: &'static str,
    pub link_patient: &'static str,
    pub link_here: &'static str,
    pub cancel_link: &'static str,
    pub unlink_study: &'static str,
    pub linking_banner: &'static str,
    #[allow(dead_code)]
    pub settings_hover: &'static str,
    pub settings_title: &'static str,
    pub settings_language: &'static str,
    pub settings_studies_folder: &'static str,
    pub settings_reset_default: &'static str,
    pub settings_on_open: &'static str,
    pub settings_add_to_db: &'static str,
    pub settings_policy_ask: &'static str,
    pub settings_policy_always: &'static str,
    pub settings_policy_never: &'static str,
    pub settings_storage_format: &'static str,
    pub settings_format_unzip: &'static str,
    pub settings_format_zip: &'static str,
    // PET-CT / Multi-modality Fusion
    pub fusion_btn: &'static str,
    pub fusion_hover: &'static str,
    pub fusion_enable: &'static str,
    pub fusion_series: &'static str,
    pub fusion_opacity: &'static str,
    pub fusion_mode: &'static str,
    pub fusion_clut: &'static str,
    pub fusion_no_series: &'static str,
}

pub const EN: Strings = Strings {
    open: "Open",
    open_hover: "Open folder, DICOM files, or .zip archive (Ctrl+O)",
    browser_hover: "Show / Hide Study Browser",
    wl: "WL",
    scroll: "Scroll",
    pan: "Pan",
    zoom: "Zoom",
    rot: "Rot",
    orbit_3d: "3D",
    roi: "ROI",
    clear_rois: "Clear ROIs",
    ortho_mpr: "Ax·Cor·Sag",
    mpr_3d: "3D MPR",
    view: "View",
    search_hint: "Search patient, ID, study, series…",
    all: "All",
    no_studies: "No studies loaded.",
    drop_hint: "Use “Open” or drop a folder / .zip onto the window.",
    library: "Library",
    studies: "studies",
    clear: "Clear",
    remove_from_library: "Remove from Library",
    compare: "Compare:",
    images: "images",
    reformats_hint: "Also included as separate reconstructions (axial, coronal or sagittal series made from this volume). Click to show or hide them.",
    full_volume_hint: " · complete volume: axial, coronal and sagittal without losing detail",
    force_3d_title: "Low-Quality 3D Reconstruction Warning",
    force_3d_headline: "This acquisition does not have enough slices or 3D orientation data for standard multiplanar reconstruction.",
    force_3d_body: "Forcing 3D slicing on this series may produce a blurry, stretched, or low-quality image.\n\nAre you sure you want to continue?",
    force_3d_yes: "Yes, Force 3D",
    force_3d_no: "No, Cancel",
    updates_title: "SekhmetX Updates",
    current_version: "Current version",
    checking_updates: "Checking GitHub Releases for updates…",
    up_to_date: "You are running the latest version",
    check_again: "Check Again",
    new_version: "New version available",
    download_install: "Download & Install",
    open_github: "Open GitHub Release",
    installing_update: "Downloading and installing update…",
    restart_sekhmetx: "Restart SekhmetX",
    retry: "Retry",
    reset_viewport: "Reset Viewport (R)",
    flip_h: "Flip Horizontal (H)",
    flip_v: "Flip Vertical (V)",
    invert: "Invert (I)",
    ref_lines: "Reference Lines",
    overlays: "Annotations / HUD",
    sync_label: "Sync:",
    copy_zip_prompt: "Copy opened ZIP study into library?",
    copy_btn: "Copy",
    always_btn: "Always",
    no_btn: "No",
    never_btn: "Never",
    export_menu: "Export",
    export_png: "Export Image (PNG)…",
    export_series_png: "Export Series (PNGs)…",
    export_series_gif: "Export Series (Animated GIF)…",
    export_anon_dicom: "Export Anonymized DICOM…",
    wl_hover: "Window / Level (W)",
    scroll_hover: "Stack scroll (S)",
    pan_hover: "Pan (Middle mouse button)",
    zoom_hover: "Zoom (Right mouse button / Ctrl+wheel) (Z)",
    rot_hover: "In-plane 2D rotation",
    orbit_3d_hover: "3D Trackball orbit rotation (O)",
    length_hover: "Length (mm) (L / M)",
    oval_hover: "Oval / Ellipse ROI (E)",
    rect_hover: "Rectangle ROI (B)",
    roi_menu_hover: "Measurement & ROI tools",
    roi_length: "Length (L)",
    roi_angle: "Angle",
    roi_cobb: "Cobb Angle",
    roi_arrow: "Arrow (Y)",
    roi_oval: "Oval ROI (E)",
    roi_rect: "Rect ROI (B)",
    roi_polygon: "Polygon ROI (G)",
    roi_pencil: "Pencil ROI (F)",
    roi_curve: "Curved MPR path (U): click along a structure, Enter to finish",
    roi_point: "Point Probe (T)",
    presets_none: "WL/WW Presets",
    presets_prefix: "WL/WW:",
    preset_default: "0   Default",
    preset_full_dyn: "Full dynamic",
    filter_prefix: "Filter",
    filter_none: "None",
    filter_no_filter: "No Filter",
    ortho_mpr_hover: "Classic Horos 3-pane Orthogonal MPR (Axial | Coronal | Sagittal) with interactive crosshairs",
    mpr_3d_hover: "In-place 3D volume slicing inside active viewport",
    rotate_ccw: "Rotate 90° CCW",
    rotate_cw: "Rotate 90° CW",
    smooth_interp: "Smooth Interpolation (Bilinear)",
    view_hover: "Orientation, Invert, Reference Lines, HUD, Sync & Reset",
    cine_hover: "Play / pause cine loop (Space / P)",
    cine_speed_hover: "Cine playback speed",
    tiling_hover: "Viewport grid layout",
    viewport_singular: "viewport",
    viewport_plural: "viewports",
    grp_database: "Database",
    grp_windows: "Windows",
    grp_mouse: "Mouse function",
    grp_roi: "ROI",
    grp_wl_clut: "WL/WW & CLUT",
    grp_view_3d: "2D / 3D",
    grp_cine: "Cine",
    prev_series: "Previous series ([)",
    next_series: "Next series (])",
    first_slice: "First slice (Home)",
    prev_slice: "Previous slice",
    slice_word: "Slice",
    next_slice: "Next slice",
    last_slice: "Last slice (End)",
    ax_hover: "Axial plane (A) — uses native Axial series if in MPR group",
    cor_hover: "Coronal plane (C) — uses native Coronal series if in MPR group",
    sag_hover: "Sagittal plane (S) — uses native Sagittal series if in MPR group",
    nat_hover: "Native orientation",
    slab_prefix: "Slab:",
    blend_siblings: "Blend Siblings",
    blend_siblings_hover: "Sample neighboring series to fill gaps in oblique MPR (disables ROI stats)",
    blended_from: "Blended from",
    roi_stats_disabled: "series (ROI stats disabled)",
    lock_3d_sync: "Lock 3D Sync",
    lock_3d_sync_hover: "Keep the viewports aligned as they are now. To correct a patient lying rotated on one date, first turn that image alone with Ctrl+drag (Cmd on Mac) using Rotate or 3D Rotate, then lock.",
    indexing_short: "Indexing…",
    assign_vp_hint: "Right-click a series in the browser to assign to this viewport",
    looking_for_files: "Looking for files…",
    indexing_files: "Indexing",
    files_word: "files",
    other_files_skipped: "other files skipped",
    pipeline_word: "pipeline",
    choose_folder: "Choose Folder…",
    crash_report_github: "Report Crash on GitHub & Delete…",
    refreshing_db: "Refreshing database…",
    link_patient: "Link to Another Patient…",
    link_here: "Link Here",
    cancel_link: "Cancel",
    unlink_study: "Unlink Study",
    linking_banner: "Select target patient to link:",
    settings_hover: "Settings",
    settings_title: "Settings",
    settings_language: "Language:",
    settings_studies_folder: "Local Studies Folder:",
    settings_reset_default: "Reset Default",
    settings_on_open: "When Opening Studies:",
    settings_add_to_db: "Add to Local Database:",
    settings_policy_ask: "Ask",
    settings_policy_always: "Always",
    settings_policy_never: "Never",
    settings_storage_format: "Library Storage Format:",
    settings_format_unzip: "Unzipped (DICOM files)",
    settings_format_zip: "Compressed (.zip)",
    fusion_btn: "Fusion",
    fusion_hover: "PET-CT / multi-modality 2D fusion overlay",
    fusion_enable: "Enable Fusion Overlay",
    fusion_series: "Overlay Series:",
    fusion_opacity: "Opacity:",
    fusion_mode: "Alpha Curve:",
    fusion_clut: "Fusion CLUT:",
    fusion_no_series: "No other series in this study",
};

pub const ES: Strings = Strings {
    open: "Abrir",
    open_hover: "Abrir carpeta, archivos DICOM o archivo .zip (Ctrl+O)",
    browser_hover: "Mostrar / Ocultar Explorador de Estudios",
    wl: "NV",
    scroll: "Cortes",
    pan: "Mover",
    zoom: "Zoom",
    rot: "Rotar",
    orbit_3d: "3D",
    roi: "ROI",
    clear_rois: "Borrar ROIs",
    ortho_mpr: "Ax·Cor·Sag",
    mpr_3d: "3D MPR",
    view: "Vista",
    search_hint: "Buscar paciente, ID, estudio, serie…",
    all: "Todos",
    no_studies: "No hay estudios cargados.",
    drop_hint: "Use “Abrir” o arrastre una carpeta / .zip a la ventana.",
    library: "Biblioteca",
    studies: "estudios",
    clear: "Limpiar",
    remove_from_library: "Quitar de la Biblioteca",
    compare: "Comparar:",
    images: "imágenes",
    reformats_hint: "También incluidas como reconstrucciones aparte (series axiales, coronales o sagitales hechas de este volumen). Haga clic para mostrarlas u ocultarlas.",
    full_volume_hint: " · volumen completo: axial, coronal y sagital sin perder detalle",
    force_3d_title: "Advertencia de Reconstrucción 3D de Baja Calidad",
    force_3d_headline: "Esta adquisición no tiene suficientes cortes ni orientación 3D para una reconstrucción multiplanar estándar.",
    force_3d_body: "Forzar el corte 3D en esta serie puede generar una imagen borrosa, estirada o de baja calidad.\n\n¿Está seguro de que desea continuar?",
    force_3d_yes: "Sí, Forzar 3D",
    force_3d_no: "No, Cancelar",
    updates_title: "Actualizaciones de SekhmetX",
    current_version: "Versión actual",
    checking_updates: "Buscando actualizaciones en GitHub…",
    up_to_date: "Está usando la versión más reciente",
    check_again: "Buscar de nuevo",
    new_version: "Nueva versión disponible",
    download_install: "Descargar e Instalar",
    open_github: "Abrir en GitHub",
    installing_update: "Descargando e instalando actualización…",
    restart_sekhmetx: "Reiniciar SekhmetX",
    retry: "Reintentar",
    reset_viewport: "Restablecer Visor (R)",
    flip_h: "Voltear Horizontal (H)",
    flip_v: "Voltear Vertical (V)",
    invert: "Invertir (I)",
    ref_lines: "Líneas de Referencia",
    overlays: "Anotaciones / HUD",
    sync_label: "Sincr.:",
    copy_zip_prompt: "¿Copiar el estudio ZIP abierto a la biblioteca?",
    copy_btn: "Copiar",
    always_btn: "Siempre",
    no_btn: "No",
    never_btn: "Nunca",
    export_menu: "Exportar",
    export_png: "Exportar Imagen (PNG)…",
    export_series_png: "Exportar Serie (PNGs)…",
    export_series_gif: "Exportar Serie (GIF Animado)…",
    export_anon_dicom: "Exportar DICOM Anonimizado…",
    wl_hover: "Ventana / Nivel (W)",
    scroll_hover: "Desplazar cortes (S)",
    pan_hover: "Mover / Desplazar (Botón central)",
    zoom_hover: "Zoom (Botón derecho / Ctrl+rueda) (Z)",
    rot_hover: "Rotación 2D en el plano",
    orbit_3d_hover: "Rotación orbital 3D (O)",
    length_hover: "Longitud (mm) (L / M)",
    oval_hover: "ROI Oval / Elipse (E)",
    rect_hover: "ROI Rectangular (B)",
    roi_menu_hover: "Herramientas de medición y ROI",
    roi_length: "Longitud (L)",
    roi_angle: "Ángulo",
    roi_cobb: "Ángulo de Cobb",
    roi_arrow: "Flecha (Y)",
    roi_oval: "ROI Oval (E)",
    roi_rect: "ROI Rect. (B)",
    roi_polygon: "ROI Polígono (G)",
    roi_pencil: "ROI Lápiz (F)",
    roi_curve: "Trazado de MPR curva (U): clic a lo largo de una estructura, Enter para terminar",
    roi_point: "Sonda de Punto (T)",
    presets_none: "Preajustes NV/AV",
    presets_prefix: "NV/AV:",
    preset_default: "0   Predeterminado",
    preset_full_dyn: "Rango completo",
    filter_prefix: "Filtro",
    filter_none: "Ninguno",
    filter_no_filter: "Sin filtro",
    ortho_mpr_hover: "MPR Ortogonal de 3 paneles (Axial | Coronal | Sagital) con líneas de referencia interactivas",
    mpr_3d_hover: "Corte volumétrico 3D directo en el visor activo",
    rotate_ccw: "Rotar 90° Izq.",
    rotate_cw: "Rotar 90° Der.",
    smooth_interp: "Interpolación suave (Bilineal)",
    view_hover: "Orientación, Invertir, Líneas de referencia, HUD, Sincr. y Restablecer",
    cine_hover: "Reproducir / pausar cine (Espacio / P)",
    cine_speed_hover: "Velocidad de reproducción cine",
    tiling_hover: "Distribución de visores",
    viewport_singular: "visor",
    viewport_plural: "visores",
    grp_database: "Base de datos",
    grp_windows: "Ventanas",
    grp_mouse: "Función ratón",
    grp_roi: "ROI",
    grp_wl_clut: "WL/WW y CLUT",
    grp_view_3d: "2D / 3D",
    grp_cine: "Cine",
    prev_series: "Serie anterior ([)",
    next_series: "Serie siguiente (])",
    first_slice: "Primer corte (Inicio)",
    prev_slice: "Corte anterior",
    slice_word: "Corte",
    next_slice: "Corte siguiente",
    last_slice: "Último corte (Fin)",
    ax_hover: "Plano Axial (A) — usa la serie Axial nativa si pertenece al grupo MPR",
    cor_hover: "Plano Coronal (C) — usa la serie Coronal nativa si pertenece al grupo MPR",
    sag_hover: "Plano Sagital (S) — usa la serie Sagital nativa si pertenece al grupo MPR",
    nat_hover: "Orientación nativa",
    slab_prefix: "Espesor:",
    blend_siblings: "Mezclar series",
    blend_siblings_hover: "Muestrear series vecinas para rellenar huecos en MPR oblicuo (desactiva estadísticas ROI)",
    blended_from: "Mezclado de",
    roi_stats_disabled: "series (estadísticas ROI desactivadas)",
    lock_3d_sync: "Fijar Sincr. 3D",
    lock_3d_sync_hover: "Mantener los visores alineados como están ahora. Para corregir un paciente rotado en una de las fechas, primero gire solo esa imagen con Ctrl+arrastrar (Cmd en Mac) usando Rotar o Rotación 3D, y luego fije.",
    indexing_short: "Indexando…",
    assign_vp_hint: "Haga clic derecho en una serie del explorador para asignarla a este visor",
    looking_for_files: "Buscando archivos…",
    indexing_files: "Indexando",
    files_word: "archivos",
    other_files_skipped: "otros archivos omitidos",
    pipeline_word: "motor",
    choose_folder: "Elegir Carpeta…",
    crash_report_github: "Enviar Fallo a GitHub y Eliminar…",
    refreshing_db: "Actualizando base de datos…",
    link_patient: "Vincular con otro paciente…",
    link_here: "Vincular Aquí",
    cancel_link: "Cancelar",
    unlink_study: "Desvincular Estudio",
    linking_banner: "Seleccione el paciente destino para vincular:",
    settings_hover: "Configuración",
    settings_title: "Configuración",
    settings_language: "Idioma:",
    settings_studies_folder: "Carpeta Local de Estudios:",
    settings_reset_default: "Restablecer",
    settings_on_open: "Al Abrir Estudios:",
    settings_add_to_db: "Agregar a la Base Local:",
    settings_policy_ask: "Preguntar",
    settings_policy_always: "Siempre",
    settings_policy_never: "Nunca",
    settings_storage_format: "Formato en Biblioteca:",
    settings_format_unzip: "Descomprimido (archivos DICOM)",
    settings_format_zip: "Comprimido (.zip)",
    fusion_btn: "Fusión",
    fusion_hover: "Fusión PET-CT / superposición multimodalidad 2D",
    fusion_enable: "Activar Superposición de Fusión",
    fusion_series: "Serie superpuesta:",
    fusion_opacity: "Opacidad:",
    fusion_mode: "Curva alfa:",
    fusion_clut: "CLUT de Fusión:",
    fusion_no_series: "No hay otras series en este estudio",
};

pub fn tr(lang: Lang) -> &'static Strings {
    static OTHERS: OnceLock<Vec<OnceLock<Strings>>> = OnceLock::new();
    match lang {
        Lang::En => &EN,
        Lang::Es => &ES,
        _ => {
            let all = OTHERS.get_or_init(|| Lang::ALL.iter().map(|_| OnceLock::new()).collect());
            all[lang as usize].get_or_init(|| {
                let f = |en: &'static str| l_in(lang, en, en);
                Strings {
                    open: f(EN.open),
                    open_hover: f(EN.open_hover),
                    browser_hover: f(EN.browser_hover),
                    wl: f(EN.wl),
                    scroll: f(EN.scroll),
                    pan: f(EN.pan),
                    zoom: f(EN.zoom),
                    rot: f(EN.rot),
                    orbit_3d: f(EN.orbit_3d),
                    roi: f(EN.roi),
                    clear_rois: f(EN.clear_rois),
                    ortho_mpr: f(EN.ortho_mpr),
                    mpr_3d: f(EN.mpr_3d),
                    view: f(EN.view),
                    search_hint: f(EN.search_hint),
                    all: f(EN.all),
                    no_studies: f(EN.no_studies),
                    drop_hint: f(EN.drop_hint),
                    library: f(EN.library),
                    studies: f(EN.studies),
                    clear: f(EN.clear),
                    remove_from_library: f(EN.remove_from_library),
                    compare: f(EN.compare),
                    images: f(EN.images),
                    reformats_hint: f(EN.reformats_hint),
                    full_volume_hint: f(EN.full_volume_hint),
                    force_3d_title: f(EN.force_3d_title),
                    force_3d_headline: f(EN.force_3d_headline),
                    force_3d_body: f(EN.force_3d_body),
                    force_3d_yes: f(EN.force_3d_yes),
                    force_3d_no: f(EN.force_3d_no),
                    updates_title: f(EN.updates_title),
                    current_version: f(EN.current_version),
                    checking_updates: f(EN.checking_updates),
                    up_to_date: f(EN.up_to_date),
                    check_again: f(EN.check_again),
                    new_version: f(EN.new_version),
                    download_install: f(EN.download_install),
                    open_github: f(EN.open_github),
                    installing_update: f(EN.installing_update),
                    restart_sekhmetx: f(EN.restart_sekhmetx),
                    retry: f(EN.retry),
                    reset_viewport: f(EN.reset_viewport),
                    flip_h: f(EN.flip_h),
                    flip_v: f(EN.flip_v),
                    invert: f(EN.invert),
                    ref_lines: f(EN.ref_lines),
                    overlays: f(EN.overlays),
                    sync_label: f(EN.sync_label),
                    copy_zip_prompt: f(EN.copy_zip_prompt),
                    copy_btn: f(EN.copy_btn),
                    always_btn: f(EN.always_btn),
                    no_btn: f(EN.no_btn),
                    never_btn: f(EN.never_btn),
                    export_menu: f(EN.export_menu),
                    export_png: f(EN.export_png),
                    export_series_png: f(EN.export_series_png),
                    export_series_gif: f(EN.export_series_gif),
                    export_anon_dicom: f(EN.export_anon_dicom),
                    wl_hover: f(EN.wl_hover),
                    scroll_hover: f(EN.scroll_hover),
                    pan_hover: f(EN.pan_hover),
                    zoom_hover: f(EN.zoom_hover),
                    rot_hover: f(EN.rot_hover),
                    orbit_3d_hover: f(EN.orbit_3d_hover),
                    length_hover: f(EN.length_hover),
                    oval_hover: f(EN.oval_hover),
                    rect_hover: f(EN.rect_hover),
                    roi_menu_hover: f(EN.roi_menu_hover),
                    roi_length: f(EN.roi_length),
                    roi_angle: f(EN.roi_angle),
                    roi_cobb: f(EN.roi_cobb),
                    roi_arrow: f(EN.roi_arrow),
                    roi_oval: f(EN.roi_oval),
                    roi_rect: f(EN.roi_rect),
                    roi_polygon: f(EN.roi_polygon),
                    roi_pencil: f(EN.roi_pencil),
                    roi_curve: f(EN.roi_curve),
                    roi_point: f(EN.roi_point),
                    presets_none: f(EN.presets_none),
                    presets_prefix: f(EN.presets_prefix),
                    preset_default: f(EN.preset_default),
                    preset_full_dyn: f(EN.preset_full_dyn),
                    filter_prefix: f(EN.filter_prefix),
                    filter_none: f(EN.filter_none),
                    filter_no_filter: f(EN.filter_no_filter),
                    ortho_mpr_hover: f(EN.ortho_mpr_hover),
                    mpr_3d_hover: f(EN.mpr_3d_hover),
                    rotate_ccw: f(EN.rotate_ccw),
                    rotate_cw: f(EN.rotate_cw),
                    smooth_interp: f(EN.smooth_interp),
                    view_hover: f(EN.view_hover),
                    cine_hover: f(EN.cine_hover),
                    cine_speed_hover: f(EN.cine_speed_hover),
                    tiling_hover: f(EN.tiling_hover),
                    viewport_singular: f(EN.viewport_singular),
                    viewport_plural: f(EN.viewport_plural),
                    grp_database: f(EN.grp_database),
                    grp_windows: f(EN.grp_windows),
                    grp_mouse: f(EN.grp_mouse),
                    grp_roi: f(EN.grp_roi),
                    grp_wl_clut: f(EN.grp_wl_clut),
                    grp_view_3d: f(EN.grp_view_3d),
                    grp_cine: f(EN.grp_cine),
                    prev_series: f(EN.prev_series),
                    next_series: f(EN.next_series),
                    first_slice: f(EN.first_slice),
                    prev_slice: f(EN.prev_slice),
                    slice_word: f(EN.slice_word),
                    next_slice: f(EN.next_slice),
                    last_slice: f(EN.last_slice),
                    ax_hover: f(EN.ax_hover),
                    cor_hover: f(EN.cor_hover),
                    sag_hover: f(EN.sag_hover),
                    nat_hover: f(EN.nat_hover),
                    slab_prefix: f(EN.slab_prefix),
                    blend_siblings: f(EN.blend_siblings),
                    blend_siblings_hover: f(EN.blend_siblings_hover),
                    blended_from: f(EN.blended_from),
                    roi_stats_disabled: f(EN.roi_stats_disabled),
                    lock_3d_sync: f(EN.lock_3d_sync),
                    lock_3d_sync_hover: f(EN.lock_3d_sync_hover),
                    indexing_short: f(EN.indexing_short),
                    assign_vp_hint: f(EN.assign_vp_hint),
                    looking_for_files: f(EN.looking_for_files),
                    indexing_files: f(EN.indexing_files),
                    files_word: f(EN.files_word),
                    other_files_skipped: f(EN.other_files_skipped),
                    pipeline_word: f(EN.pipeline_word),
                    choose_folder: f(EN.choose_folder),
                    crash_report_github: f(EN.crash_report_github),
                    refreshing_db: f(EN.refreshing_db),
                    link_patient: f(EN.link_patient),
                    link_here: f(EN.link_here),
                    cancel_link: f(EN.cancel_link),
                    unlink_study: f(EN.unlink_study),
                    linking_banner: f(EN.linking_banner),
                    settings_hover: f(EN.settings_hover),
                    settings_title: f(EN.settings_title),
                    settings_language: f(EN.settings_language),
                    settings_studies_folder: f(EN.settings_studies_folder),
                    settings_reset_default: f(EN.settings_reset_default),
                    settings_on_open: f(EN.settings_on_open),
                    settings_add_to_db: f(EN.settings_add_to_db),
                    settings_policy_ask: f(EN.settings_policy_ask),
                    settings_policy_always: f(EN.settings_policy_always),
                    settings_policy_never: f(EN.settings_policy_never),
                    settings_storage_format: f(EN.settings_storage_format),
                    settings_format_unzip: f(EN.settings_format_unzip),
                    settings_format_zip: f(EN.settings_format_zip),
                    fusion_btn: f(EN.fusion_btn),
                    fusion_hover: f(EN.fusion_hover),
                    fusion_enable: f(EN.fusion_enable),
                    fusion_series: f(EN.fusion_series),
                    fusion_opacity: f(EN.fusion_opacity),
                    fusion_mode: f(EN.fusion_mode),
                    fusion_clut: f(EN.fusion_clut),
                    fusion_no_series: f(EN.fusion_no_series),
                }
            })
        }
    }
}

/// Every English text of the `Strings` tables (for the coverage check).
#[cfg(test)]
pub fn strings_keys() -> Vec<&'static str> {
    vec![EN.open, EN.open_hover, EN.browser_hover, EN.wl, EN.scroll, EN.pan, EN.zoom, EN.rot, EN.orbit_3d, EN.roi, EN.clear_rois, EN.ortho_mpr, EN.mpr_3d, EN.view, EN.search_hint, EN.all, EN.no_studies, EN.drop_hint, EN.library, EN.studies, EN.clear, EN.remove_from_library, EN.compare, EN.images, EN.reformats_hint, EN.full_volume_hint, EN.force_3d_title, EN.force_3d_headline, EN.force_3d_body, EN.force_3d_yes, EN.force_3d_no, EN.updates_title, EN.current_version, EN.checking_updates, EN.up_to_date, EN.check_again, EN.new_version, EN.download_install, EN.open_github, EN.installing_update, EN.restart_sekhmetx, EN.retry, EN.reset_viewport, EN.flip_h, EN.flip_v, EN.invert, EN.ref_lines, EN.overlays, EN.sync_label, EN.copy_zip_prompt, EN.copy_btn, EN.always_btn, EN.no_btn, EN.never_btn, EN.export_menu, EN.export_png, EN.export_series_png, EN.export_series_gif, EN.export_anon_dicom, EN.wl_hover, EN.scroll_hover, EN.pan_hover, EN.zoom_hover, EN.rot_hover, EN.orbit_3d_hover, EN.length_hover, EN.oval_hover, EN.rect_hover, EN.roi_menu_hover, EN.roi_length, EN.roi_angle, EN.roi_cobb, EN.roi_arrow, EN.roi_oval, EN.roi_rect, EN.roi_polygon, EN.roi_pencil, EN.roi_curve, EN.roi_point, EN.presets_none, EN.presets_prefix, EN.preset_default, EN.preset_full_dyn, EN.filter_prefix, EN.filter_none, EN.filter_no_filter, EN.ortho_mpr_hover, EN.mpr_3d_hover, EN.rotate_ccw, EN.rotate_cw, EN.smooth_interp, EN.view_hover, EN.cine_hover, EN.cine_speed_hover, EN.tiling_hover, EN.viewport_singular, EN.viewport_plural, EN.grp_database, EN.grp_windows, EN.grp_mouse, EN.grp_roi, EN.grp_wl_clut, EN.grp_view_3d, EN.grp_cine, EN.prev_series, EN.next_series, EN.first_slice, EN.prev_slice, EN.slice_word, EN.next_slice, EN.last_slice, EN.ax_hover, EN.cor_hover, EN.sag_hover, EN.nat_hover, EN.slab_prefix, EN.blend_siblings, EN.blend_siblings_hover, EN.blended_from, EN.roi_stats_disabled, EN.lock_3d_sync, EN.lock_3d_sync_hover, EN.indexing_short, EN.assign_vp_hint, EN.looking_for_files, EN.indexing_files, EN.files_word, EN.other_files_skipped, EN.pipeline_word, EN.choose_folder, EN.crash_report_github, EN.refreshing_db, EN.link_patient, EN.link_here, EN.cancel_link, EN.unlink_study, EN.linking_banner, EN.settings_hover, EN.settings_title, EN.settings_language, EN.settings_studies_folder, EN.settings_reset_default, EN.settings_on_open, EN.settings_add_to_db, EN.settings_policy_ask, EN.settings_policy_always, EN.settings_policy_never, EN.settings_storage_format, EN.settings_format_unzip, EN.settings_format_zip, EN.fusion_btn, EN.fusion_hover, EN.fusion_enable, EN.fusion_series, EN.fusion_opacity, EN.fusion_mode, EN.fusion_clut, EN.fusion_no_series]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_roundtrip_and_fallback() {
        assert_eq!(Lang::from_code("es"), Lang::Es);
        assert_eq!(Lang::from_code("es-AR"), Lang::Es);
        assert_eq!(Lang::from_code("en"), Lang::En);
        assert_eq!(Lang::from_code("unknown"), Lang::En);
        assert_eq!(Lang::from_code("pt_BR"), Lang::Pt);
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), lang);
        }
    }

    #[test]
    fn tables_parse_and_keep_placeholders() {
        assert_eq!(parse_table("# c\nOpen\tAbrir\nA\\nB\tC\\nD\nEmpty\t\n").len(), 2);
        for lang in Lang::ALL {
            let Some(src) = lang.table_source() else { continue };
            for (en, tr) in parse_table(src) {
                // Placeholders such as {count} must survive translation.
                let marks = |s: &str| {
                    let mut v: Vec<String> = s
                        .split('{')
                        .skip(1)
                        .filter_map(|p| p.split_once('}').map(|(n, _)| n.to_string()))
                        .collect();
                    v.sort();
                    v
                };
                assert_eq!(marks(&en), marks(&tr), "{}: placeholders differ in {en:?}", lang.code());
            }
        }
        // Lookup falls back to English for a missing text.
        assert_eq!(l_in(Lang::Pt, "zzz-not-a-key", "x"), "zzz-not-a-key");
        assert_eq!(l_in(Lang::Es, "Open", "Abrir"), "Abrir");
        assert!(!tr(Lang::De).open.is_empty());
        assert!(!strings_keys().is_empty());
    }

    #[test]
    fn en_and_es_strings_are_all_non_empty() {
        for s in [&EN, &ES] {
            let fields = [
                s.open, s.open_hover, s.browser_hover, s.wl, s.scroll, s.pan, s.zoom,
                s.rot, s.orbit_3d, s.roi, s.clear_rois, s.ortho_mpr, s.mpr_3d, s.view,
                s.search_hint, s.all, s.no_studies, s.drop_hint, s.library,
                s.studies, s.clear, s.remove_from_library, s.compare, s.images,
                s.force_3d_title, s.force_3d_headline, s.force_3d_body, s.force_3d_yes,
                s.force_3d_no, s.updates_title, s.current_version, s.checking_updates,
                s.up_to_date, s.check_again, s.new_version, s.download_install,
                s.open_github, s.installing_update, s.restart_sekhmetx, s.retry,
                s.reset_viewport, s.flip_h, s.flip_v, s.invert, s.ref_lines,
                s.overlays, s.sync_label, s.copy_zip_prompt, s.copy_btn,
                s.always_btn, s.no_btn, s.never_btn, s.export_menu, s.export_png,
                s.export_series_png, s.export_series_gif, s.export_anon_dicom,
                s.wl_hover, s.scroll_hover, s.pan_hover, s.zoom_hover, s.rot_hover,
                s.orbit_3d_hover, s.length_hover, s.oval_hover, s.rect_hover,
                s.roi_menu_hover, s.roi_length, s.roi_angle, s.roi_cobb, s.roi_arrow, s.roi_oval, s.roi_rect,
                s.roi_polygon, s.roi_pencil, s.roi_curve, s.roi_point, s.presets_none,
                s.presets_prefix, s.preset_default, s.preset_full_dyn, s.filter_prefix,
                s.filter_none, s.filter_no_filter, s.ortho_mpr_hover, s.mpr_3d_hover,
                s.rotate_ccw, s.rotate_cw, s.smooth_interp, s.view_hover, s.cine_hover,
                s.cine_speed_hover, s.tiling_hover,
                s.viewport_singular, s.viewport_plural,
                s.grp_database, s.grp_windows, s.grp_mouse, s.grp_roi,
                s.grp_wl_clut, s.grp_view_3d, s.grp_cine,
                s.prev_series, s.next_series,
                s.first_slice, s.prev_slice, s.slice_word, s.next_slice, s.last_slice,
                s.ax_hover, s.cor_hover, s.sag_hover, s.nat_hover, s.slab_prefix,
                s.blend_siblings, s.blend_siblings_hover, s.blended_from,
                s.roi_stats_disabled, s.lock_3d_sync, s.lock_3d_sync_hover,
                s.indexing_short, s.assign_vp_hint, s.looking_for_files,
                s.indexing_files, s.files_word, s.other_files_skipped, s.pipeline_word,
                s.choose_folder,
                s.crash_report_github,
                s.refreshing_db, s.link_patient, s.link_here, s.cancel_link,
                s.unlink_study, s.linking_banner,
                s.settings_hover, s.settings_title, s.settings_language,
                s.settings_studies_folder, s.settings_reset_default,
                s.settings_on_open, s.settings_add_to_db, s.settings_policy_ask,
                s.settings_policy_always, s.settings_policy_never,
                s.settings_storage_format, s.settings_format_unzip,
                s.settings_format_zip,
                s.fusion_btn, s.fusion_hover, s.fusion_enable, s.fusion_series,
                s.fusion_opacity, s.fusion_mode, s.fusion_clut, s.fusion_no_series,
                ];
            for f in fields {
                assert!(!f.trim().is_empty(), "empty i18n string found");
            }
        }
    }
}

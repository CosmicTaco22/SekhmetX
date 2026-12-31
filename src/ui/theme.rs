//! App-wide look: one palette, one set of spacings and text sizes.
//!
//! Screens are rebuilt (not ported): the target is the Horos viewer's neutral
//! dark chrome, with thin separators, flat toolbar buttons and one accent colour.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Theme};

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Accent colours offered in Settings (English name, Spanish name, colour).
pub const ACCENT_PRESETS: [(&str, &str, Color32); 8] = [
    ("Blue", "Azul", Color32::from_rgb(76, 139, 245)),
    ("Teal", "Verde azulado", Color32::from_rgb(36, 168, 168)),
    ("Green", "Verde", Color32::from_rgb(62, 168, 102)),
    ("Amber", "Ámbar", Color32::from_rgb(218, 152, 46)),
    ("Red", "Rojo", Color32::from_rgb(216, 78, 78)),
    ("Pink", "Rosa", Color32::from_rgb(214, 88, 154)),
    ("Purple", "Morado", Color32::from_rgb(142, 104, 228)),
    ("Graphite", "Grafito", Color32::from_rgb(122, 130, 144)),
];
pub const DEFAULT_ACCENT: Color32 = ACCENT_PRESETS[0].2;

static ACCENT_RGB: AtomicU32 = AtomicU32::new(0x004C_8BF5); // DEFAULT_ACCENT
static TINT_CHROME: AtomicBool = AtomicBool::new(false);
static OLED_MODE: AtomicBool = AtomicBool::new(false);
static TITLEBAR_SYNC_FRAMES: AtomicU32 = AtomicU32::new(4);

/// Marks the native OS window title bar for re-synchronization over the next few frames
/// (so Windows 11 DWM caption colors always apply after `winit` finishes `SetTheme`).
pub fn request_titlebar_sync() {
    TITLEBAR_SYNC_FRAMES.store(4, Ordering::Relaxed);
}

pub fn oled_mode() -> bool {
    OLED_MODE.load(Ordering::Relaxed)
}

pub fn set_oled(ctx: &egui::Context, oled: bool) {
    OLED_MODE.store(oled, Ordering::Relaxed);
    install(ctx);
    request_titlebar_sync();
}

/// Selection / active-tool accent (chosen in Settings).
pub fn accent() -> Color32 {
    let v = ACCENT_RGB.load(Ordering::Relaxed);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Lighter accent for borders and text on dark backgrounds.
pub fn accent_bright() -> Color32 {
    let c = accent();
    let lift = |x: u8| x.saturating_add(((255 - x) as f32 * 0.4) as u8);
    Color32::from_rgb(lift(c.r()), lift(c.g()), lift(c.b()))
}

/// Changes the accent and whether the toolbars are tinted with it, then
/// re-installs the looks so every widget picks it up on the next frame.
pub fn set_accent(ctx: &egui::Context, color: Color32, tint_chrome: bool) {
    let v = ((color.r() as u32) << 16) | ((color.g() as u32) << 8) | color.b() as u32;
    ACCENT_RGB.store(v, Ordering::Relaxed);
    TINT_CHROME.store(tint_chrome, Ordering::Relaxed);
    install(ctx);
    request_titlebar_sync();
}

pub fn tint_chrome() -> bool {
    TINT_CHROME.load(Ordering::Relaxed)
}

/// `#rrggbb` for storing in settings.
pub fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Parses `#rrggbb` (the `#` is optional).
pub fn from_hex(s: &str) -> Option<Color32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Background of ordinary panels (sidebar, library) — deep sleek carbon-slate.
pub const PANEL: Color32 = Color32::from_rgb(17, 19, 24);
/// Background of the toolbar and status bar.
pub const CHROME: Color32 = Color32::from_rgb(21, 24, 31);
/// Inset surfaces: text fields, table bodies, thumbnail wells.
pub const INSET: Color32 = Color32::from_rgb(11, 13, 17);
/// Alternate table row.
pub const ROW_ALT: Color32 = Color32::from_rgb(15, 17, 22);
/// Table header strip and elevated cards.
pub const RAISED: Color32 = Color32::from_rgb(26, 30, 38);

pub const TEXT: Color32 = Color32::from_rgb(230, 234, 240);
pub const TEXT_DIM: Color32 = Color32::from_rgb(134, 144, 160);

/// Crisp subtle hairline divider color for the current theme.
pub fn hairline(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) {
        if oled_mode() {
            Color32::from_rgb(28, 31, 38)
        } else {
            Color32::from_rgb(36, 41, 52)
        }
    } else {
        Color32::from_rgb(218, 222, 230)
    }
}

/// Restrained, sleek tinted fill for active/selected pills and rows (avoids loud candy blocks).
pub fn selection_fill(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) {
        let base = if oled_mode() { Color32::from_rgb(8, 10, 14) } else { CHROME };
        mix(base, accent(), 0.34)
    } else {
        mix(Color32::WHITE, accent(), 0.2)
    }
}

/// Captions under toolbar buttons and groups: quieter than body text, but
/// readable on a dimmed reading-room screen (half-way from `dim_text`).
pub fn caption_text(ui: &egui::Ui) -> Color32 {
    mix(dim_text(ui), ui.visuals().text_color(), 0.45)
}

/// Crisp subtle border for active/selected controls.
pub fn selection_stroke(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) {
        mix(CHROME, accent_bright(), 0.52)
    } else {
        mix(Color32::WHITE, accent(), 0.48)
    }
}

/// Colour of a plane badge (AX / COR / SAG / other), matching the MPR pane colours.
pub fn plane_color(badge: &str) -> Color32 {
    match badge {
        "AX" => Color32::from_rgb(90, 160, 255),
        "COR" => Color32::from_rgb(95, 200, 120),
        "SAG" => Color32::from_rgb(240, 110, 100),
        // A complete volume: every plane available.
        "MPR" => Color32::from_rgb(236, 178, 72),
        // The same reconstruction as complete volumes in several planes: the gold of
        // MPR leaning towards the plane's colour. Gold and blue are opposites (an even
        // mix is grey), so the axial one is a soft sky blue with a warm cast.
        "MPR-A" => Color32::from_rgb(150, 178, 222),
        "MPR-C" => Color32::from_rgb(176, 202, 92),
        "MPR-S" => Color32::from_rgb(240, 146, 86),
        _ => Color32::from_rgb(170, 174, 182),
    }
}

/// Installs the dark and light looks and the shared spacing. Call once at startup.
pub fn install(ctx: &egui::Context) {
    let oled = oled_mode();
    let mut dark = egui::Visuals::dark();
    dark.panel_fill = if oled { Color32::BLACK } else { PANEL };
    dark.window_fill = if oled {
        Color32::from_rgb(9, 10, 13)
    } else {
        Color32::from_rgb(24, 28, 36)
    };
    dark.extreme_bg_color = if oled { Color32::BLACK } else { INSET };
    dark.faint_bg_color = if oled {
        Color32::from_rgb(10, 11, 14)
    } else {
        ROW_ALT
    };
    dark.override_text_color = None;
    dark.window_stroke = Stroke::new(
        1.0,
        if oled {
            Color32::from_rgb(32, 36, 44)
        } else {
            Color32::from_rgb(44, 50, 62)
        },
    );
    dark.window_corner_radius = CornerRadius::same(8);
    dark.menu_corner_radius = CornerRadius::same(6);
    dark.window_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    dark.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    // Subtle translucent accent selection instead of blinding solid blocks
    let dark_sel_bg = mix(if oled { Color32::from_rgb(8, 10, 14) } else { CHROME }, accent(), 0.28);
    let dark_sel_stroke = mix(CHROME, accent_bright(), 0.65);
    dark.selection.bg_fill = dark_sel_bg;
    dark.selection.stroke = Stroke::new(1.0, dark_sel_stroke);
    dark.hyperlink_color = accent_bright();

    let r = CornerRadius::same(4);
    let w = &mut dark.widgets;
    w.noninteractive.bg_fill = if oled { Color32::BLACK } else { PANEL };
    w.noninteractive.bg_stroke = Stroke::new(
        1.0,
        if oled {
            Color32::from_rgb(28, 31, 38)
        } else {
            Color32::from_rgb(36, 41, 52)
        },
    );
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = r;

    // Quiet, sleek buttons with hairline edge instead of heavy raised gray blocks
    let inactive_fill = if oled {
        Color32::from_rgb(14, 16, 20)
    } else {
        Color32::from_rgb(28, 32, 41)
    };
    let inactive_stroke = if oled {
        Color32::from_rgb(30, 34, 42)
    } else {
        Color32::from_rgb(44, 50, 62)
    };
    w.inactive.bg_fill = inactive_fill;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_stroke = Stroke::new(1.0, inactive_stroke);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = r;

    let hovered_fill = if oled {
        Color32::from_rgb(24, 28, 36)
    } else {
        Color32::from_rgb(38, 44, 56)
    };
    w.hovered.bg_fill = hovered_fill;
    w.hovered.weak_bg_fill = hovered_fill;
    w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(64, 74, 92));
    w.hovered.fg_stroke = Stroke::new(1.2, Color32::WHITE);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;

    let active_fill = if oled {
        Color32::from_rgb(32, 38, 48)
    } else {
        Color32::from_rgb(46, 54, 68)
    };
    w.active.bg_fill = active_fill;
    w.active.weak_bg_fill = active_fill;
    w.active.bg_stroke = Stroke::new(1.0, dark_sel_stroke);
    w.active.fg_stroke = Stroke::new(1.2, Color32::WHITE);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;

    let open_fill = if oled {
        Color32::from_rgb(20, 24, 30)
    } else {
        Color32::from_rgb(34, 40, 50)
    };
    w.open.bg_fill = open_fill;
    w.open.weak_bg_fill = open_fill;
    w.open.bg_stroke = Stroke::new(1.0, Color32::from_rgb(64, 74, 92));
    w.open.corner_radius = r;
    ctx.set_visuals_of(Theme::Dark, dark);

    let mut light = egui::Visuals::light();
    light.panel_fill = Color32::from_rgb(246, 247, 250);
    light.window_fill = Color32::WHITE;
    light.extreme_bg_color = Color32::WHITE;
    light.faint_bg_color = Color32::from_rgb(241, 243, 247);
    light.window_stroke = Stroke::new(1.0, Color32::from_rgb(214, 219, 228));
    light.selection.bg_fill = mix(Color32::WHITE, accent(), 0.16);
    light.selection.stroke = Stroke::new(1.0, accent());
    light.window_corner_radius = CornerRadius::same(8);
    light.menu_corner_radius = CornerRadius::same(6);
    for wv in [
        &mut light.widgets.noninteractive,
        &mut light.widgets.inactive,
        &mut light.widgets.hovered,
        &mut light.widgets.active,
        &mut light.widgets.open,
    ] {
        wv.corner_radius = r;
    }
    light.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(220, 224, 232));
    light.widgets.hovered.expansion = 0.0;
    light.widgets.active.expansion = 0.0;
    light.widgets.inactive.bg_fill = Color32::from_rgb(238, 240, 245);
    light.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    light.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(214, 219, 228));
    light.widgets.hovered.bg_fill = Color32::from_rgb(228, 232, 240);
    light.widgets.hovered.weak_bg_fill = Color32::from_rgb(228, 232, 240);
    light.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(184, 192, 206));
    light.widgets.active.bg_fill = Color32::from_rgb(216, 222, 234);
    light.widgets.active.weak_bg_fill = Color32::from_rgb(216, 222, 234);
    light.widgets.active.bg_stroke = Stroke::new(1.0, accent());
    ctx.set_visuals_of(Theme::Light, light);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 5.0);
        style.spacing.button_padding = egui::vec2(8.0, 3.5);
        style.spacing.interact_size = egui::vec2(34.0, 22.0);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.window_margin = egui::Margin::same(14);
        style.spacing.combo_height = 320.0;
        style.spacing.scroll.bar_width = 7.0;
        style.spacing.slider_rail_height = 4.0;
        style.text_styles = [
            (TextStyle::Heading, FontId::new(16.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(10.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
    });
}

/// True when the dark look is active (custom-painted chrome picks its colours from this).
pub fn is_dark(ui: &egui::Ui) -> bool {
    ui.visuals().dark_mode
}

/// Toolbar / status-bar background for the current theme.
/// Fill of a recessed group (the toolbar's segmented button groups).
pub fn recessed_fill(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) {
        if oled_mode() { Color32::from_rgb(8, 10, 14) } else { Color32::from_rgb(14, 17, 22) }
    } else {
        Color32::from_rgb(236, 239, 245)
    }
}

pub fn chrome_fill(ctx: &egui::Context) -> Color32 {
    let base = if ctx.global_style().visuals.dark_mode {
        if oled_mode() {
            Color32::BLACK
        } else {
            CHROME
        }
    } else {
        Color32::from_rgb(232, 233, 236)
    };
    if tint_chrome() {
        mix(base, accent(), 0.16)
    } else {
        base
    }
}

/// `a` moved `t` of the way towards `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Secondary text colour for the current theme.
pub fn dim_text(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) {
        TEXT_DIM
    } else {
        Color32::from_rgb(95, 98, 106)
    }
}

/// Primary (bright) text colour for custom-coloured labels in panels.
pub fn strong_text(ui: &egui::Ui) -> Color32 {
    ui.visuals().strong_text_color()
}

/// Green used for "done / connected / up to date" messages.
pub fn ok_color(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) { Color32::from_rgb(120, 225, 150) } else { Color32::from_rgb(20, 130, 60) }
}

/// Amber used for warnings and notices.
pub fn warn_color(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) { Color32::from_rgb(255, 200, 80) } else { Color32::from_rgb(170, 105, 0) }
}

/// Red used for errors and destructive confirmations.
pub fn error_color(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) { Color32::from_rgb(240, 115, 115) } else { Color32::from_rgb(190, 35, 35) }
}

/// Gold used for key-image stars and other "marked" highlights.
pub fn star_color(ui: &egui::Ui) -> Color32 {
    if is_dark(ui) { Color32::from_rgb(255, 205, 65) } else { Color32::from_rgb(200, 140, 0) }
}

/// Converts an egui `Color32` to a Win32 `COLORREF` (`0x00BBGGRR`) for `DwmSetWindowAttribute`.
pub(crate) fn color32_to_win32_colorref(c: Color32) -> u32 {
    ((c.b() as u32) << 16) | ((c.g() as u32) << 8) | (c.r() as u32)
}

/// Keeps the Windows 11 / Windows 10 native title bar seamless with SekhmetX's active
/// theme, OLED mode, and tinted-chrome accent colour across all open SekhmetX windows.
#[cfg(target_os = "windows")]
pub fn sync_native_titlebar(ctx: &egui::Context) {
    use std::ffi::c_void;
    use std::sync::atomic::AtomicU64;

    const DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1: u32 = 19;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(
            dw_thread_id: u32,
            lpfn: unsafe extern "system" fn(isize, isize) -> i32,
            lparam: isize,
        ) -> i32;
        fn IsWindowVisible(hwnd: isize) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    unsafe extern "system" fn collect_hwnd(hwnd: isize, lparam: isize) -> i32 {
        // SAFETY: lparam points to our stack Vec<isize> for the duration of EnumThreadWindows.
        unsafe {
            if IsWindowVisible(hwnd) != 0 {
                let list = &mut *(lparam as *mut Vec<isize>);
                list.push(hwnd);
            }
        }
        1
    }

    let dark = ctx.global_style().visuals.dark_mode;
    let caption = chrome_fill(ctx);
    let text = if dark {
        TEXT
    } else {
        Color32::from_rgb(28, 32, 38)
    };
    let border = if dark {
        if oled_mode() {
            Color32::from_rgb(28, 31, 38)
        } else {
            Color32::from_rgb(36, 41, 52)
        }
    } else {
        Color32::from_rgb(218, 222, 230)
    };

    let mut hwnds: Vec<isize> = Vec::with_capacity(4);
    // SAFETY: Standard Win32 thread-window enumeration with stack-allocated Vec pointer.
    unsafe {
        let tid = GetCurrentThreadId();
        let _ = EnumThreadWindows(tid, collect_hwnd, (&mut hwnds as *mut Vec<isize>) as isize);
    }
    if hwnds.is_empty() {
        return;
    }

    let caption_ref = color32_to_win32_colorref(caption);
    let text_ref = color32_to_win32_colorref(text);
    let border_ref = color32_to_win32_colorref(border);

    let mut hwnd_hash = hwnds.len() as u64;
    for &h in &hwnds {
        hwnd_hash = hwnd_hash.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(h as u64);
    }
    let sig = (caption_ref as u64)
        | ((dark as u64) << 24)
        | ((hwnd_hash & 0xFFFF_FFFF) << 32);

    static LAST_SIG: AtomicU64 = AtomicU64::new(0);
    let pending = TITLEBAR_SYNC_FRAMES.load(Ordering::Relaxed);
    let changed = LAST_SIG.swap(sig, Ordering::Relaxed) != sig;
    if !changed && pending == 0 {
        return;
    }
    if pending > 0 {
        TITLEBAR_SYNC_FRAMES.store(pending - 1, Ordering::Relaxed);
        ctx.request_repaint();
    }

    let dark_val: u32 = if dark { 1 } else { 0 };
    for hwnd in hwnds {
        // SAFETY: Valid visible top-level HWND owned by the current UI thread; DWM safely
        // ignores attributes unsupported on older Windows 10 builds (returns E_INVALIDARG).
        unsafe {
            let hr = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark_val as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );
            if hr != 0 {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1,
                    (&dark_val as *const u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                (&caption_ref as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TEXT_COLOR,
                (&text_ref as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&border_ref as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn sync_native_titlebar(_ctx: &egui::Context) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_and_rejects_bad_input() {
        for (_, _, c) in ACCENT_PRESETS {
            assert_eq!(from_hex(&to_hex(c)), Some(c));
        }
        assert_eq!(from_hex("4c8bf5"), Some(DEFAULT_ACCENT));
        assert_eq!(from_hex("#12345"), None);
        assert_eq!(from_hex("#gg0000"), None);
    }

    #[test]
    fn default_accent_matches_initial_value() {
        assert_eq!(accent(), DEFAULT_ACCENT);
    }

    #[test]
    fn win32_colorref_packs_bgr_order() {
        let c = Color32::from_rgb(0x12, 0x34, 0x56);
        assert_eq!(color32_to_win32_colorref(c), 0x0056_3412);
        assert_eq!(color32_to_win32_colorref(Color32::BLACK), 0x0000_0000);
        assert_eq!(color32_to_win32_colorref(Color32::WHITE), 0x00FF_FFFF);
    }
}

// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod amm;
mod app;
mod cli_mcp;
mod crash_log;
mod db;
mod decode_guard;
mod deid_mask;
mod deid_verify;
mod share_package;
mod teaching;
mod dicom_index;
mod dicomdir_write;
mod export;
mod export_slides;
mod frame;
mod geometry;
mod gpu_view;
mod horos_import;
mod i18n;
mod imaging;
#[cfg(feature = "jpeg12")]
mod jpeg_turbo;
mod loader;
mod loop_trim;
mod navigation;
mod net;
mod report;
mod legacy_cleanup;
mod photo_import;
mod roi;
mod scale_basis;
mod sculpt;
mod db_rules;
mod secondary_capture;
mod study_marks;
mod settings;
mod smart_album;
mod sr_write;
mod ui;
mod updater;
mod volume;

use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;

use eframe::egui;

pub const BUILD_VERSION: &str = env!("SEKHMETX_INTERNAL_VERSION");

const USAGE: &str = "\
SekhmetX

  sekhmetx [FOLDER_OR_FILES...]               open the viewer (optionally with a folder)
  sekhmetx --list FOLDER                      print the studies and series found
  sekhmetx --check FOLDER                     try to decode every image and report failures
  sekhmetx --render FOLDER OUT.png [SERIES] [IMAGE] [WIDTH LEVEL]
                                              save one image as PNG (no window)
  sekhmetx --roi FOLDER_OR_FILE [SERIES IMAGE] (ellipse|rect|length) X1 Y1 X2 Y2
                                              compute Horos-compatible ROI stats/length
  sekhmetx --mcp                              run the AI agent DICOM MCP server on stdio
";

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(String::as_str) {
        Some("--help") | Some("-h") => {
            print!("{USAGE}");
            return Ok(());
        }
        Some("--list") => {
            cli_list(&args[1..]);
            return Ok(());
        }
        Some("--check") => {
            cli_check(&args[1..]);
            return Ok(());
        }
        Some("--render") => {
            if let Err(e) = cli_render(&args[1..]) {
                eprintln!("error: {e:#}");
                std::process::exit(1);
            }
            return Ok(());
        }
        Some("--roi") => {
            if let Err(e) = cli_roi(&args[1..]) {
                eprintln!("error: {e:#}");
                std::process::exit(1);
            }
            return Ok(());
        }
        Some("--mcp") => {
            if let Err(e) = cli_mcp::run_mcp_stdio() {
                eprintln!("error: {e:#}");
                std::process::exit(1);
            }
            return Ok(());
        }
        _ => {}
    }

    let prev_crash = crash_log::previous_run_crashed();
    crash_log::init();
    let mut initial: Vec<PathBuf> = Vec::new();
    let mut ris_links: Vec<net::ris::RisLink> = Vec::new();
    for arg in &args {
        if let Some(link) = net::ris::parse_ris_uri(arg) {
            ris_links.push(link);
        } else {
            initial.push(PathBuf::from(arg));
        }
    }
    let mut vp_builder = egui::ViewportBuilder::default()
        .with_title("SekhmetX")
        .with_icon(app_icon())
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([800.0, 500.0])
        .with_drag_and_drop(true);
    if let Ok(db) = db::Database::open_default()
        && let Some(wl) = settings::AppSettings::new(&db).window_layout()
    {
        let w = wl.size[0].clamp(800.0, 7680.0);
        let h = wl.size[1].clamp(500.0, 4320.0);
        vp_builder = vp_builder.with_inner_size([w, h]);
        if let Some([x, y]) = wl.pos
            && x.is_finite()
            && y.is_finite()
            && (-8000.0..=8000.0).contains(&x)
            && (-4000.0..=4000.0).contains(&y)
        {
            vp_builder = vp_builder.with_position(egui::pos2(x, y));
        }
        if wl.maximized {
            vp_builder = vp_builder.with_maximized(true);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport: vp_builder,
        ..Default::default()
    };
    // Windows: pick ONE graphics system and start only that one (see `gpu_start`).
    #[cfg(target_os = "windows")]
    let gpu_api = gpu_start::choose();
    #[cfg(target_os = "windows")]
    if let Some(api) = gpu_api
        && let eframe::egui_wgpu::WgpuSetup::CreateNew(ref mut create_new) =
            options.wgpu_options.wgpu_setup
    {
        create_new.instance_descriptor.backends = api.backends();
    }
    let res = eframe::run_native(
        "SekhmetX",
        options,
        Box::new(move |cc| {
            let mut app = app::ViewerApp::new(cc, initial);
            app.previous_crash_pending = prev_crash;
            for link in &ris_links {
                app.handle_ris_link(link);
            }
            Ok(Box::new(app))
        }),
    );
    if let Err(ref e) = res {
        crash_log::log_line("ERROR", &format!("eframe::run_native failed: {e}"));
        #[cfg(target_os = "windows")]
        if let Some(api) = gpu_api {
            gpu_start::start_failed(api, &e.to_string());
        }
    }
    res
}

/// A graphics system wgpu can draw with on Windows, from fastest to most compatible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
enum GpuApi {
    Vulkan,
    Dx12,
    Gl,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
impl GpuApi {
    fn name(self) -> &'static str {
        match self {
            GpuApi::Vulkan => "vulkan",
            GpuApi::Dx12 => "dx12",
            GpuApi::Gl => "gl",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "vulkan" => Some(GpuApi::Vulkan),
            "dx12" => Some(GpuApi::Dx12),
            "gl" => Some(GpuApi::Gl),
            _ => None,
        }
    }

    /// The next, more compatible system to try after this one failed.
    fn next(self) -> Option<Self> {
        match self {
            GpuApi::Vulkan => Some(GpuApi::Dx12),
            GpuApi::Dx12 => Some(GpuApi::Gl),
            GpuApi::Gl => None,
        }
    }

    /// Only this system is started: wgpu's default also starts Vulkan next to
    /// Direct3D 12, which loads the Vulkan driver even when it is not used.
    fn backends(self) -> eframe::egui_wgpu::wgpu::Backends {
        use eframe::egui_wgpu::wgpu::Backends;
        match self {
            GpuApi::Vulkan => Backends::VULKAN,
            GpuApi::Dx12 => Backends::DX12,
            GpuApi::Gl => Backends::GL,
        }
    }
}

/// The graphics system for this start and the one to remember for later starts.
/// `saved`: chosen after an earlier failure; `failed_last`: the system of a start
/// that never drew its first frame; `nvidia_or_amd`: whether such graphics exist.
/// After a failure the next system down is used, and never a faster one than saved.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn choose_gpu_api(
    saved: Option<GpuApi>,
    failed_last: Option<GpuApi>,
    nvidia_or_amd: impl FnOnce() -> bool,
) -> (GpuApi, Option<GpuApi>) {
    let after_failure = failed_last.map(|f| f.next().unwrap_or(GpuApi::Gl));
    let remembered = saved.max(after_failure);
    let api = remembered.unwrap_or_else(|| if nvidia_or_amd() { GpuApi::Vulkan } else { GpuApi::Dx12 });
    (api, remembered)
}

/// Windows graphics start (GitHub issue #1). Vulkan is used only on NVIDIA and AMD
/// graphics: it holds large 3D volumes with less overhead there, but Intel drivers
/// advertise Vulkan and then crash inside the driver (`igvk64.dll`) as soon as it is
/// loaded, so the graphics card is identified through Direct3D 12 and only the
/// chosen system is started. Each start is remembered until its first frame is
/// drawn; a start that never got there makes the next one use the next, more
/// compatible system (Vulkan → Direct3D 12 → OpenGL), kept in `graphics.txt` in the
/// data folder. `WGPU_BACKEND` overrides all of this.
mod gpu_start {
    #[cfg(target_os = "windows")]
    use super::GpuApi;
    #[cfg(target_os = "windows")]
    use crate::crash_log;
    use std::sync::atomic::{AtomicBool, Ordering};

    static FIRST_FRAME_SEEN: AtomicBool = AtomicBool::new(false);

    #[cfg(target_os = "windows")]
    fn pending_marker() -> std::path::PathBuf {
        crash_log::app_data_dir().join("graphics-start-pending")
    }

    #[cfg(target_os = "windows")]
    fn saved_file() -> std::path::PathBuf {
        crash_log::app_data_dir().join("graphics.txt")
    }

    #[cfg(target_os = "windows")]
    fn read_api(path: &std::path::Path) -> Option<GpuApi> {
        std::fs::read_to_string(path).ok()?.lines().next().and_then(GpuApi::parse)
    }

    #[cfg(target_os = "windows")]
    fn save(api: GpuApi, reason: &str) {
        crash_log::log_line("WARN", &format!("Graphics: {reason}; using {} from now on", api.name()));
        let _ = std::fs::create_dir_all(crash_log::app_data_dir());
        let _ = std::fs::write(
            saved_file(),
            format!(
                "{}\r\n\r\nSekhmetX uses this graphics system (vulkan, dx12 or gl) on this PC because {reason}.\r\n\
                 Delete this file to let SekhmetX choose again.\r\n",
                api.name()
            ),
        );
    }

    /// The graphics system for this start, or `None` when `WGPU_BACKEND` decides.
    #[cfg(target_os = "windows")]
    pub fn choose() -> Option<GpuApi> {
        if std::env::var_os("WGPU_BACKEND").is_some() {
            crash_log::log_line("INFO", "WGPU_BACKEND is set; using it");
            return None;
        }
        let dir = crash_log::app_data_dir();
        // 0.9.6 wrote this file after a failed Vulkan start.
        let legacy = dir.join("use-direct3d12.txt");
        let saved = read_api(&saved_file()).or_else(|| legacy.exists().then_some(GpuApi::Dx12));
        let failed_last = read_api(&pending_marker());
        let _ = std::fs::remove_file(pending_marker());
        let (api, remembered) = super::choose_gpu_api(saved, failed_last, super::windows_has_nvidia_or_amd);
        if remembered != saved || legacy.exists() {
            let reason = match failed_last {
                Some(f) => format!("the last start with {} did not reach its first frame", f.name()),
                None => "an earlier start failed".to_string(),
            };
            save(api, &reason);
            let _ = std::fs::remove_file(legacy);
        }
        crash_log::log_line("INFO", &format!("Graphics: using {}", api.name()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(pending_marker(), api.name());
        Some(api)
    }

    /// Called once the first frame is on screen: the graphics start worked.
    pub fn first_frame_drawn() {
        if !FIRST_FRAME_SEEN.swap(true, Ordering::Relaxed) {
            #[cfg(target_os = "windows")]
            let _ = std::fs::remove_file(pending_marker());
        }
    }

    /// The graphics failed with an error (not a crash): remember the next system
    /// and say so in a message box instead of closing silently.
    #[cfg(target_os = "windows")]
    pub fn start_failed(api: GpuApi, error: &str) {
        let _ = std::fs::remove_file(pending_marker());
        let next = api.next();
        if let Some(n) = next {
            save(n, &format!("{} failed to start", api.name()));
        }
        let retry = if next.is_some() {
            "SekhmetX will use another graphics system the next time it starts: please open it again.\n\
             SekhmetX usará otro sistema de gráficos la próxima vez: vuelva a abrirlo.\n\n"
        } else {
            ""
        };
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("SekhmetX")
            .set_description(format!(
                "SekhmetX could not start its graphics.\n\
                 SekhmetX no pudo iniciar los gráficos.\n\n\
                 {retry}\
                 Updating the graphics driver (Intel, NVIDIA or AMD website, or Windows Update) usually fixes this.\n\
                 Actualizar el controlador de gráficos (web de Intel, NVIDIA o AMD, o Windows Update) suele resolverlo.\n\n\
                 {error}"
            ))
            .show();
    }
}

/// Vulkan is trusted on NVIDIA (0x10DE) and AMD (0x1002) graphics hardware only.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn vulkan_preferred(vendor: u32, device_type: eframe::egui_wgpu::wgpu::DeviceType) -> bool {
    use eframe::egui_wgpu::wgpu::DeviceType;
    matches!(vendor, 0x10DE | 0x1002) && matches!(device_type, DeviceType::DiscreteGpu | DeviceType::IntegratedGpu)
}

/// True when the PC has NVIDIA or AMD graphics (`vulkan_preferred`). Asked through
/// Direct3D 12, never Vulkan: merely loading Intel's Vulkan driver can crash.
/// (Also built in tests, so this Windows-only path compiles and runs in CI on every system.)
#[cfg(any(target_os = "windows", test))]
fn windows_has_nvidia_or_amd() -> bool {
    use eframe::egui_wgpu::wgpu;
    use std::future::Future;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    let instance = wgpu::Instance::new(desc);
    let mut fut = std::pin::pin!(instance.enumerate_adapters(wgpu::Backends::DX12));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    // Native adapter enumeration completes immediately; if it ever did not, keep
    // the safe default (Direct3D 12).
    match fut.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(adapters) => {
            let infos: Vec<_> = adapters.iter().map(|a| a.get_info()).collect();
            crash_log::log_line(
                "INFO",
                &format!(
                    "Graphics adapters: {}",
                    infos.iter().map(|i| format!("{} ({:04X})", i.name, i.vendor)).collect::<Vec<_>>().join(", ")
                ),
            );
            infos.iter().any(|i| vulkan_preferred(i.vendor, i.device_type))
        }
        std::task::Poll::Pending => false,
    }
}

fn scan(folder: &str) -> dicom_index::Index {
    let (d, t) = (AtomicUsize::new(0), AtomicUsize::new(0));
    dicom_index::scan(&[PathBuf::from(folder)], &d, &t)
}

fn cli_list(args: &[String]) {
    let Some(folder) = args.first() else {
        eprint!("{USAGE}");
        return;
    };
    let index = scan(folder);
    println!(
        "{} files, {} skipped, {} studies, {} images",
        index.files_seen,
        index.files_skipped,
        index.studies.len(),
        index.image_count()
    );
    for (si, st) in index.studies.iter().enumerate() {
        println!("[{si}] {} | {} | {} | {}", st.patient_name, st.date, st.description, st.uid);
        for (ri, se) in st.series.iter().enumerate() {
            println!(
                "    [{si}.{ri}] {} #{} {:?} {} images {}x{}",
                se.modality,
                se.number,
                se.description,
                se.slices.len(),
                se.columns,
                se.rows
            );
        }
    }
}

fn cli_render(args: &[String]) -> anyhow::Result<()> {
    let (Some(folder), Some(out)) = (args.first(), args.get(1)) else {
        anyhow::bail!("usage: --render FOLDER OUT.png [SERIES] [IMAGE] [WIDTH LEVEL]");
    };
    let series_n: usize = args.get(2).map(|s| s.parse()).transpose()?.unwrap_or(0);
    let image_n: Option<usize> = args.get(3).map(|s| s.parse()).transpose()?;
    let window = match (args.get(4), args.get(5)) {
        (Some(w), Some(l)) => Some(imaging::Window::new(l.parse::<f32>()?, w.parse::<f32>()?)),
        _ => None,
    };

    let index = scan(folder);
    let series: Vec<&dicom_index::Series> = index.studies.iter().flat_map(|s| &s.series).collect();
    let se = series
        .get(series_n)
        .ok_or_else(|| anyhow::anyhow!("series {series_n} not found ({} series)", series.len()))?;
    let i = image_n.unwrap_or(se.slices.len() / 2).min(se.slices.len() - 1);
    let s = &se.slices[i];
    let f = frame::load_frame(&s.path, s.frame)?;
    let w = match window {
        Some(w) => f.requested(w).unwrap_or(f.full_window),
        None => f.default_window(),
    };
    let rgba = f.render(w, false);
    image::save_buffer(out, &rgba, f.width, f.height, image::ColorType::Rgba8)?;
    println!(
        "{} image {}/{} ({}x{}) WL {:.0} WW {:.0} -> {out}",
        se.description,
        i + 1,
        se.slices.len(),
        f.width,
        f.height,
        w.level,
        w.width
    );
    Ok(())
}

fn cli_check(args: &[String]) {
    let Some(folder) = args.first() else {
        eprint!("{USAGE}");
        return;
    };
    let index = scan(folder);
    let (mut ok, mut bad) = (0, 0);
    for st in &index.studies {
        for se in &st.series {
            for s in &se.slices {
                let r = std::panic::catch_unwind(|| frame::load_frame(&s.path, s.frame))
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("decoder crashed")));
                match r {
                    Ok(_) => ok += 1,
                    Err(e) => {
                        bad += 1;
                        println!("FAIL {} [frame {}]: {e:#}", s.path.display(), s.frame);
                    }
                }
            }
        }
    }
    println!("{ok} images decoded, {bad} failed, {} non-image files skipped", index.files_skipped);
}

fn evaluate_cli_roi(
    f: &frame::Frame,
    shape: &str,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
) -> anyhow::Result<String> {
    use roi::{RoiBoundingBox, RoiKind, RoiPlanarGeometry, RoiPoint, RoiSize};
    let a = RoiPoint::new(x1, y1);
    let b = RoiPoint::new(x2, y2);
    match shape.to_ascii_lowercase().as_str() {
        "ellipse" | "oval" => {
            let rect = RoiBoundingBox::rect(a, b, true);
            let outline = RoiPlanarGeometry::outline_of_oval(rect, 64);
            let eval = roi::evaluate_region(
                f,
                RoiKind::Oval,
                &outline,
                Some(RoiSize::new(rect.size.width, rect.size.height)),
            );
            let st = eval
                .stats
                .unwrap_or_else(|| roi::RoiPixelStatistics::compute(&[], false, false));
            let area_str = if let (Some(cm2), Some(mm2)) = (eval.area_cm2_or_px2, eval.area_mm2) {
                format!("area_cm2={cm2:.4} area_mm2={mm2:.2}")
            } else {
                format!("area_px2={:.2}", eval.area_cm2_or_px2.unwrap_or(0.0))
            };
            Ok(format!(
                "shape=ellipse {area_str} mean={:.2} sd={:.2} min={:.2} max={:.2} count={}",
                st.mean, st.deviation, st.minimum, st.maximum, st.count
            ))
        }
        "rect" | "rectangle" => {
            let rect = RoiBoundingBox::rect(a, b, false);
            let outline = RoiPlanarGeometry::outline_of_rectangle(rect);
            let eval = roi::evaluate_region(f, RoiKind::Rectangle, &outline, None);
            let st = eval
                .stats
                .unwrap_or_else(|| roi::RoiPixelStatistics::compute(&[], false, false));
            let area_str = if let (Some(cm2), Some(mm2)) = (eval.area_cm2_or_px2, eval.area_mm2) {
                format!("area_cm2={cm2:.4} area_mm2={mm2:.2}")
            } else {
                format!("area_px2={:.2}", eval.area_cm2_or_px2.unwrap_or(0.0))
            };
            Ok(format!(
                "shape=rect {area_str} mean={:.2} sd={:.2} min={:.2} max={:.2} count={}",
                st.mean, st.deviation, st.minimum, st.maximum, st.count
            ))
        }
        "length" | "line" => {
            let eval = roi::evaluate_length(f, a, b);
            if let Some(mm) = eval.length_mm {
                Ok(format!(
                    "shape=length length_mm={mm:.3} length_px={:.2}",
                    eval.length_px.unwrap_or(0.0)
                ))
            } else {
                Ok(format!(
                    "shape=length length_px={:.2} (uncalibrated)",
                    eval.length_px.unwrap_or(0.0)
                ))
            }
        }
        other => anyhow::bail!("unknown ROI shape '{other}'; expected ellipse, rect, or length"),
    }
}

fn cli_roi(args: &[String]) -> anyhow::Result<()> {
    let Some(target) = args.first() else {
        anyhow::bail!("usage: --roi FOLDER_OR_FILE [SERIES IMAGE] (ellipse|rect|length) X1 Y1 X2 Y2");
    };
    let (series_n, image_n, shape, coords) = if args.len() >= 6
        && matches!(
            args[1].to_ascii_lowercase().as_str(),
            "ellipse" | "oval" | "rect" | "rectangle" | "length" | "line"
        ) {
        (0usize, None, args[1].as_str(), &args[2..6])
    } else if args.len() >= 8 {
        let s: usize = args[1].parse()?;
        let i: usize = args[2].parse()?;
        (s, Some(i), args[3].as_str(), &args[4..8])
    } else {
        anyhow::bail!("usage: --roi FOLDER_OR_FILE [SERIES IMAGE] (ellipse|rect|length) X1 Y1 X2 Y2");
    };
    let x1: f64 = coords[0].parse()?;
    let y1: f64 = coords[1].parse()?;
    let x2: f64 = coords[2].parse()?;
    let y2: f64 = coords[3].parse()?;

    let index = scan(target);
    let series: Vec<&dicom_index::Series> = index.studies.iter().flat_map(|s| &s.series).collect();
    let se = series
        .get(series_n)
        .ok_or_else(|| anyhow::anyhow!("series {series_n} not found ({} series)", series.len()))?;
    let i = image_n.unwrap_or(se.slices.len() / 2).min(se.slices.len() - 1);
    let s = &se.slices[i];
    let f = frame::load_frame(&s.path, s.frame)?;
    let report = evaluate_cli_roi(&f, shape, x1, y1, x2, y2)?;
    println!("{report}");
    Ok(())
}

/// The window and taskbar icon (`assets/icon/sekhmetx.svg`, an original drawing).
fn app_icon() -> egui::IconData {
    let rgba = image::load_from_memory(include_bytes!("../assets/icon/sekhmetx-256.png"))
        .map(|i| i.into_rgba8())
        .unwrap_or_else(|_| image::RgbaImage::new(1, 1));
    let (width, height) = rgba.dimensions();
    egui::IconData { rgba: rgba.into_raw(), width, height }
}

#[cfg(test)]
mod icon_tests {
    #[test]
    fn app_icon_decodes() {
        let icon = super::app_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn cli_roi_computes_rect_ellipse_and_length() {
        let mut pixels = vec![100.0f32; 64 * 64];
        for y in 10..=20 {
            for x in 10..=20 {
                pixels[y * 64 + x] = 200.0;
            }
        }
        let f = frame::Frame {
            width: 64,
            height: 64,
            pixels: frame::Pixels::Gray(pixels),
            stored_window: None,
            full_window: imaging::Window::new(150.0, 200.0),
            bits_window: None,
            inverts: false,
            voi_lut_applied: false,
            slope: 1.0,
            spacing: Some((0.5, 0.5)),
            pixel_ratio: 1.0,
            origin: None,
            orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            is_3d_plane: true,
            frame_of_reference_uid: None,
            slice_thickness: None,
            slice_location: None,
            value_unit: "HU",
            suv_factor: None,
            scale_basis: crate::scale_basis::ScaleBasis::PatientPlane,
        };
        let rect_out = evaluate_cli_roi(&f, "rect", 10.0, 10.0, 20.0, 20.0).unwrap();
        assert!(rect_out.contains("shape=rect"), "{rect_out}");
        assert!(rect_out.contains("mean=200.00"), "{rect_out}");

        let ell_out = evaluate_cli_roi(&f, "ellipse", 15.0, 15.0, 5.0, 5.0).unwrap();
        assert!(ell_out.contains("shape=ellipse"), "{ell_out}");

        let len_out = evaluate_cli_roi(&f, "length", 0.0, 0.0, 10.0, 0.0).unwrap();
        assert!(len_out.contains("length_mm=5.000"), "{len_out}");
    }
}

#[cfg(test)]
mod vulkan_probe_tests {
    #[test]
    fn vulkan_probe_answers_without_panicking() {
        // The answer depends on the machine; it must simply return.
        let _ = super::windows_has_nvidia_or_amd();
    }

    /// GitHub issue #1, second part: a start that never drew its first frame steps
    /// down Vulkan → Direct3D 12 → OpenGL and stays there.
    #[test]
    fn failed_start_steps_down_and_is_remembered() {
        use super::{GpuApi::*, choose_gpu_api};
        assert_eq!(choose_gpu_api(None, None, || true), (Vulkan, None));
        assert_eq!(choose_gpu_api(None, None, || false), (Dx12, None));
        assert_eq!(choose_gpu_api(None, Some(Vulkan), || true), (Dx12, Some(Dx12)));
        assert_eq!(choose_gpu_api(None, Some(Dx12), || panic!("no probe")), (Gl, Some(Gl)));
        assert_eq!(choose_gpu_api(Some(Dx12), None, || panic!("no probe")), (Dx12, Some(Dx12)));
        // A failure never moves back to a faster, already failed system.
        assert_eq!(choose_gpu_api(Some(Gl), Some(Vulkan), || true), (Gl, Some(Gl)));
        assert_eq!(choose_gpu_api(Some(Gl), Some(Gl), || true), (Gl, Some(Gl)));
        assert_eq!(super::GpuApi::parse(" DX12\r"), Some(Dx12));
    }

    /// GitHub issue #1: Intel's Vulkan driver crashed on start; Vulkan only on
    /// NVIDIA and AMD hardware.
    #[test]
    fn vulkan_only_on_nvidia_and_amd_hardware() {
        use eframe::egui_wgpu::wgpu::DeviceType;
        assert!(super::vulkan_preferred(0x10DE, DeviceType::DiscreteGpu));
        assert!(super::vulkan_preferred(0x1002, DeviceType::IntegratedGpu));
        assert!(!super::vulkan_preferred(0x8086, DeviceType::IntegratedGpu), "Intel");
        assert!(!super::vulkan_preferred(0x10DE, DeviceType::Cpu), "software Vulkan");
        assert!(!super::vulkan_preferred(0x1414, DeviceType::VirtualGpu), "Microsoft virtual GPU");
    }
}

//! Decoding one image (frame) and turning it into display pixels.
//!
//! Decoding is dicom-rs; how the image is windowed and shown follows Horos
//! (see `crate::imaging` and `crate::geometry`).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use dicom_core::Tag;
use dicom_dictionary_std::tags;
use dicom_object::{DefaultDicomObject, OpenFileOptions};
use dicom_pixeldata::{PhotometricInterpretation, PixelDecoder};

use crate::dicom_index::{get_f64, get_f64s, get_int, get_str};
use crate::geometry::{ImagePlaneCoordinates, ImagePlaneGeometry};
use crate::imaging::{
    clut::ColorLookupTable, defaults, photometry, suv::SuvParameters, us_region::UsRegion,
    voi_lut::VoiLut, window, Window,
};

#[derive(Clone)]
pub enum Pixels {
    /// Grey values after the modality LUT (Hounsfield units for CT), and
    /// after a VOI LUT table when the file has one Horos applies.
    Gray(Vec<f32>),
    /// Colour images (ultrasound, screenshots, ...), RGBA8.
    Rgba(Vec<u8>),
}

#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    /// The file's Window Center/Width, or a VOI LUT table's output range.
    pub stored_window: Option<Window>,
    /// Smallest to largest value: Horos's "full dynamic".
    pub full_window: Window,
    /// What the stored bits can hold: the last-resort window.
    pub bits_window: Option<Window>,
    /// Shown black-for-white (MONOCHROME1, except PET).
    pub inverts: bool,
    pub voi_lut_applied: bool,
    pub slope: f32,
    /// (row spacing, column spacing) in mm.
    pub spacing: Option<(f64, f64)>,
    /// Aspect ratio `spacing_y / spacing_x` settled by `ImagePlaneGeometry`.
    #[allow(dead_code)]
    pub pixel_ratio: f64,
    pub origin: Option<[f64; 3]>,
    pub orientation: [f64; 9],
    pub is_3d_plane: bool,
    #[allow(dead_code)]
    pub frame_of_reference_uid: Option<String>,
    pub slice_thickness: Option<f64>,
    pub slice_location: Option<f64>,
    pub value_unit: &'static str,
    /// PET-to-SUV multiplication factor (when the frame has valid SUV metadata).
    pub suv_factor: Option<f64>,
    /// What `spacing` rests on (detector, patient plane, …), from Ruthos.
    pub scale_basis: crate::scale_basis::ScaleBasis,
}

impl Frame {
    pub fn bytes(&self) -> usize {
        match &self.pixels {
            Pixels::Gray(v) => v.len() * 4,
            Pixels::Rgba(v) => v.len(),
        }
    }

    /// The window this image opens with in Horos: its stored window, else its
    /// full dynamic, else its stored bits.
    pub fn default_window(&self) -> Window {
        defaults::default_window(self.stored_window, Some(self.full_window), self.bits_window)
            .unwrap_or(self.full_window)
    }

    /// What a requested window becomes on this image (whole values on wide
    /// images, a minimum width), or `None` for "the full window".
    pub fn requested(&self, w: Window) -> Option<Window> {
        window::requested(w.level, w.width, self.full_window.width, self.slope)
    }

    /// Value at pixel (x, y), for the cursor readout.
    pub fn value_at(&self, x: u32, y: u32) -> Option<String> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize) * (self.width as usize) + (x as usize);
        match &self.pixels {
            Pixels::Gray(v) => {
                let val = *v.get(i)?;
                if let Some(f) = self.suv_factor {
                    let suv = (val as f64) * f;
                    return Some(format!("{suv:.2} SUV"));
                }
                Some(if val.fract().abs() < 1e-3 {
                    format!("{:.0} {}", val, self.value_unit)
                } else {
                    format!("{:.2} {}", val, self.value_unit)
                })
            }
            Pixels::Rgba(v) => {
                let p = v.get(i * 4..i * 4 + 4)?;
                Some(format!("RGB {} {} {}", p[0], p[1], p[2]))
            }
        }
    }

    /// 3D patient coordinates `(X, Y, Z)` in mm at pixel `(x, y)` when this slice has a 3D plane.
    pub fn patient_coords_at(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        if !self.is_3d_plane {
            return None;
        }
        let origin = self.origin?;
        let (row_sp, col_sp) = self.spacing?;
        Some(ImagePlaneCoordinates::pixel_to_patient_double(
            x,
            y,
            origin,
            &self.orientation,
            col_sp,
            row_sp,
            true,
        ))
    }

    /// RGBA8 pixels for display with the given window. `invert` is the
    /// viewer's invert toggle; a MONOCHROME1 image is already shown inverted.
    #[allow(dead_code)]
    pub fn render(&self, w: Window, invert: bool) -> Vec<u8> {
        self.render_with_clut(w, invert, None)
    }

    /// RGBA8 pixels for display with the given window and optional 256-entry RGB CLUT.
    pub fn render_with_clut(
        &self,
        w: Window,
        invert: bool,
        clut: Option<&ColorLookupTable>,
    ) -> Vec<u8> {
        let flip = invert != self.inverts;
        match &self.pixels {
            Pixels::Gray(values) => {
                let mut out = vec![0u8; values.len() * 4];
                window::linear_rgba_with_clut(values, &mut out, w, flip, clut);
                out
            }
            Pixels::Rgba(rgba) => {
                let mut out = vec![0u8; rgba.len()];
                window::colour_rgba(rgba, &mut out, &window::colour_table(w), flip);
                out
            }
        }
    }

    /// RGBA8 pixels for 2D fusion overlay, using `clut` for RGB and `alpha_table` for A.
    pub fn render_fusion_rgba(
        &self,
        w: Window,
        invert: bool,
        clut: Option<&ColorLookupTable>,
        alpha_table: &[u8; 256],
    ) -> Vec<u8> {
        let flip = invert != self.inverts;
        let low = w.low();
        let inv_w = if w.width.abs() > 1e-6 {
            255.0 / w.width
        } else {
            0.0
        };
        match &self.pixels {
            Pixels::Gray(values) => {
                let mut out = vec![0u8; values.len() * 4];
                for (i, &val) in values.iter().enumerate() {
                    let mut idx = ((val - low) * inv_w).clamp(0.0, 255.0) as u8;
                    if flip {
                        idx = 255 - idx;
                    }
                    let (r, g, b) = if let Some(c) = clut {
                        (c.red[idx as usize], c.green[idx as usize], c.blue[idx as usize])
                    } else {
                        (idx, idx, idx)
                    };
                    let a = alpha_table[idx as usize];
                    let o = i * 4;
                    out[o] = r;
                    out[o + 1] = g;
                    out[o + 2] = b;
                    out[o + 3] = a;
                }
                out
            }
            Pixels::Rgba(rgba) => {
                let mut out = vec![0u8; rgba.len()];
                window::colour_rgba(rgba, &mut out, &window::colour_table(w), flip);
                for px in out.as_chunks_mut::<4>().0 {
                    let lum = ((px[0] as u16 * 77 + px[1] as u16 * 150 + px[2] as u16 * 29) >> 8)
                        as usize;
                    px[3] = alpha_table[lum.min(255)];
                }
                out
            }
        }
    }

    /// Returns a new `Frame` with 2D spatial convolution applied (`ImageConvolution`).
    pub fn with_convolution(&self, conv: &crate::imaging::convolution::ImageConvolution) -> Self {
        let w = self.width as usize;
        let h = self.height as usize;
        let pixels = match &self.pixels {
            Pixels::Gray(values) => Pixels::Gray(conv.filtered(values, w, h)),
            Pixels::Rgba(rgba) => Pixels::Rgba(conv.filtered_rgba(rgba, w, h)),
        };
        Self {
            width: self.width,
            height: self.height,
            pixels,
            stored_window: self.stored_window,
            full_window: self.full_window,
            bits_window: self.bits_window,
            inverts: self.inverts,
            voi_lut_applied: self.voi_lut_applied,
            slope: self.slope,
            spacing: self.spacing,
            pixel_ratio: self.pixel_ratio,
            origin: self.origin,
            orientation: self.orientation,
            is_3d_plane: self.is_3d_plane,
            frame_of_reference_uid: self.frame_of_reference_uid.clone(),
            slice_thickness: self.slice_thickness,
            slice_location: self.slice_location,
            value_unit: self.value_unit,
            suv_factor: self.suv_factor,
            scale_basis: self.scale_basis,
        }
    }

    /// Downsampled RGBA8 mini-thumbnail for the Horos Study Browser series list.
    pub fn render_thumbnail(&self, max_side: u32) -> (u32, u32, Vec<u8>) {
        let max_side = max_side.max(8);
        let w = self.width.max(1);
        let h = self.height.max(1);
        let scale = (max_side as f32 / w.max(h) as f32).min(1.0);
        let tw = ((w as f32 * scale).round() as u32).max(1);
        let th = ((h as f32 * scale).round() as u32).max(1);
        let win = self.default_window();
        let full_rgba = self.render_with_clut(win, false, None);
        let mut out = vec![0u8; (tw * th * 4) as usize];
        for ty in 0..th {
            let sy = ((ty * h) / th).min(h - 1) as usize;
            for tx in 0..tw {
                let sx = ((tx * w) / tw).min(w - 1) as usize;
                let src = (sy * w as usize + sx) * 4;
                let dst = (ty * tw + tx) as usize * 4;
                out[dst..dst + 4].copy_from_slice(&full_rgba[src..src + 4]);
            }
        }
        (tw, th, out)
    }
}

/// Reads `SequenceOfUltrasoundRegions` `(0018,6011)` for calibrated US measurements.
pub(crate) fn read_us_regions(obj: &DefaultDicomObject) -> Vec<UsRegion> {
    let Some(seq) = obj
        .element_opt(tags::SEQUENCE_OF_ULTRASOUND_REGIONS)
        .ok()
        .flatten()
    else {
        return Vec::new();
    };
    let Some(items) = seq.items() else {
        return Vec::new();
    };
    items
        .iter()
        .map(|item| {
            let get_i = |t| {
                item.element_opt(t)
                    .ok()
                    .flatten()
                    .and_then(|e| e.to_int::<i32>().ok())
                    .unwrap_or(0)
            };
            let get_f = |t| {
                item.element_opt(t)
                    .ok()
                    .flatten()
                    .and_then(|e| e.to_float64().ok())
                    .unwrap_or(0.0)
            };
            UsRegion {
                region_spatial_format: get_i(tags::REGION_SPATIAL_FORMAT),
                region_data_type: get_i(tags::REGION_DATA_TYPE),
                region_flags: get_i(tags::REGION_FLAGS),
                region_location_min_x0: get_i(tags::REGION_LOCATION_MIN_X0),
                region_location_min_y0: get_i(tags::REGION_LOCATION_MIN_Y0),
                region_location_max_x1: get_i(tags::REGION_LOCATION_MAX_X1),
                region_location_max_y1: get_i(tags::REGION_LOCATION_MAX_Y1),
                reference_pixel_x0: get_i(tags::REFERENCE_PIXEL_X0),
                reference_pixel_y0: get_i(tags::REFERENCE_PIXEL_Y0),
                physical_units_x_direction: get_i(tags::PHYSICAL_UNITS_X_DIRECTION),
                physical_units_y_direction: get_i(tags::PHYSICAL_UNITS_Y_DIRECTION),
                ref_pixel_physical_value_x: get_f(tags::REFERENCE_PIXEL_PHYSICAL_VALUE_X),
                ref_pixel_physical_value_y: get_f(tags::REFERENCE_PIXEL_PHYSICAL_VALUE_Y),
                physical_delta_x: get_f(tags::PHYSICAL_DELTA_X),
                physical_delta_y: get_f(tags::PHYSICAL_DELTA_Y),
                doppler_correction_angle: get_f(tags::DOPPLER_CORRECTION_ANGLE),
                is_reference_pixel_x0_present: item
                    .element_opt(tags::REFERENCE_PIXEL_X0)
                    .ok()
                    .flatten()
                    .is_some(),
                is_reference_pixel_y0_present: item
                    .element_opt(tags::REFERENCE_PIXEL_Y0)
                    .ok()
                    .flatten()
                    .is_some(),
            }
        })
        .collect()
}

/// Reads PET SUV parameters from a DICOM object, following IsiX `SUVParameters.swift`.
fn read_suv_parameters(obj: &DefaultDicomObject) -> Option<SuvParameters> {
    let mut params = SuvParameters {
        patients_weight: get_f64(obj, tags::PATIENT_WEIGHT).unwrap_or(0.0) as f32,
        units: get_str(obj, tags::UNITS),
        decay_correction: get_str(obj, tags::DECAY_CORRECTION),
        decay_factor: 1.0,
        philips_factor: obj
            .element_opt(Tag(0x7053, 0x1000))
            .ok()
            .flatten()
            .and_then(|e| e.to_float64().ok())
            .unwrap_or(0.0) as f32,
        ..Default::default()
    };

    if let Some(seq) = obj
        .element_opt(tags::RADIOPHARMACEUTICAL_INFORMATION_SEQUENCE)
        .ok()
        .flatten()
        && let Some(item) = seq.items().and_then(|items| items.first())
    {
        params.radionuclide_total_dose = item
            .element_opt(tags::RADIONUCLIDE_TOTAL_DOSE)
            .ok()
            .flatten()
            .and_then(|e| e.to_float64().ok())
            .unwrap_or(0.0) as f32;
        params.halflife = item
            .element_opt(tags::RADIONUCLIDE_HALF_LIFE)
            .ok()
            .flatten()
            .and_then(|e| e.to_float64().ok())
            .unwrap_or(0.0) as f32;

        // Date/time priority 0 (Horos default): Series -> Acquisition -> Content -> Study.
        let date_tags = [
            tags::SERIES_DATE,
            tags::ACQUISITION_DATE,
            tags::CONTENT_DATE,
            tags::STUDY_DATE,
        ];
        let time_tags = [
            tags::SERIES_TIME,
            tags::ACQUISITION_TIME,
            tags::CONTENT_TIME,
            tags::STUDY_TIME,
        ];
        let preferred_date = date_tags
            .iter()
            .find_map(|&t| get_str(obj, t).filter(|s| !s.is_empty()));
        let preferred_time = time_tags
            .iter()
            .find_map(|&t| get_str(obj, t).filter(|s| !s.is_empty()));

        let inj_dt = item
            .element_opt(tags::RADIOPHARMACEUTICAL_START_DATE_TIME)
            .ok()
            .flatten()
            .and_then(|e| e.to_str().ok().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty());
        let inj_time = item
            .element_opt(tags::RADIOPHARMACEUTICAL_START_TIME)
            .ok()
            .flatten()
            .and_then(|e| e.to_str().ok().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty());

        if let (Some(d), Some(t)) = (&preferred_date, &preferred_time) {
            if let Some(full_inj) = &inj_dt {
                params.radiopharmaceutical_start_datetime = Some(full_inj.clone());
                params.acquisition_datetime = Some(format!("{d}{t}"));
            } else if let Some(it) = &inj_time {
                params.radiopharmaceutical_start_datetime = Some(format!("{d}{it}"));
                params.acquisition_datetime = Some(format!("{d}{t}"));
            }
        }

        // Without decay correction each image has its own reference: its own
        // acquisition, not the start of the series.
        if params.decay_correction.as_deref() == Some("NONE") {
            read_uncorrected_times(obj, inj_dt.as_deref(), inj_time.as_deref(), &mut params);
        }
    }

    Some(params)
}

/// The injection and the acquisition of an image whose values were not decay
/// corrected (Decay Correction `NONE`), and how long it was measured. There are
/// none, and so no SUV, when the image does not say when it was acquired, when
/// it holds several frames, or when the injection has a UTC offset that is not
/// known to be that of the acquisition.
fn read_uncorrected_times(
    obj: &DefaultDicomObject,
    inj_dt: Option<&str>,
    inj_time: Option<&str>,
    params: &mut SuvParameters,
) {
    params.radiopharmaceutical_start_datetime = None;
    params.acquisition_datetime = None;
    params.frame_duration =
        get_f64(obj, tags::ACTUAL_FRAME_DURATION).unwrap_or(0.0).max(0.0) as f32 / 1000.0;

    if get_int(obj, tags::NUMBER_OF_FRAMES).unwrap_or(1) > 1 {
        return;
    }
    let text = |tag| get_str(obj, tag).filter(|s| !s.is_empty());
    let (Some(date), Some(time)) = (text(tags::ACQUISITION_DATE), text(tags::ACQUISITION_TIME)) else {
        return;
    };
    let injection = match (inj_dt, inj_time) {
        (Some(dt), _) => {
            if let Some(i) = dt.find(['+', '-'])
                && text(tags::TIMEZONE_OFFSET_FROM_UTC).as_deref() != Some(&dt[i..])
            {
                return;
            }
            dt.to_string()
        }
        (None, Some(t)) => format!("{date}{t}"),
        (None, None) => return,
    };
    params.radiopharmaceutical_start_datetime = Some(injection);
    params.acquisition_datetime = Some(format!("{date}{time}"));
}

/// The first item of the VOI LUT Sequence as a table, if there is one usable.
fn read_voi_lut(obj: &DefaultDicomObject, signed: bool) -> Option<VoiLut> {
    let seq = obj.element_opt(tags::VOILUT_SEQUENCE).ok().flatten()?;
    let item = seq.items()?.first()?;
    let descriptor: Vec<i64> = item
        .element(tags::LUT_DESCRIPTOR)
        .ok()?
        .to_multi_int::<i64>()
        .ok()?;
    let data = item.element(tags::LUT_DATA).ok()?.to_bytes().ok()?;
    VoiLut::new(&descriptor, None, Some(&data), signed)
}

/// Small cache of recently opened multi-frame DICOM objects so stepping through
/// frames of a multi-frame cine file doesn't re-read and re-parse the whole file
/// from disk on every frame.
const MULTIFRAME_CACHE_LEN: usize = 4;

type DicomCache = VecDeque<(PathBuf, Arc<DefaultDicomObject>)>;

fn open_dicom_cached(path: &Path) -> Result<Arc<DefaultDicomObject>> {
    static CACHE: OnceLock<Mutex<DicomCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MULTIFRAME_CACHE_LEN)));

    if let Ok(mut guard) = cache.lock()
        && let Some(pos) = guard.iter().position(|(p, _)| p == path) {
            let entry = guard.remove(pos).unwrap();
            let obj = entry.1.clone();
            guard.push_back(entry);
            return Ok(obj);
        }

    let obj = if let Some((zip_part, entry_name)) = path.to_str().and_then(|s| s.split_once("::")) {
        let zfile = std::fs::File::open(zip_part)
            .with_context(|| format!("could not open zip archive {zip_part}"))?;
        let mut archive = zip::ZipArchive::new(zfile)
            .with_context(|| format!("invalid zip archive {zip_part}"))?;
        let mut entry = archive
            .by_name(entry_name)
            .with_context(|| format!("missing zip entry {entry_name} in {zip_part}"))?;
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        std::io::Read::read_to_end(&mut entry, &mut bytes)?;
        Arc::new(
            OpenFileOptions::new()
                .from_reader(std::io::Cursor::new(bytes))
                .with_context(|| format!("could not parse DICOM entry {entry_name}"))?,
        )
    } else {
        Arc::new(
            OpenFileOptions::new()
                .open_file(path)
                .with_context(|| format!("could not open {}", path.display()))?,
        )
    };

    let num_frames = get_int(&obj, tags::NUMBER_OF_FRAMES).unwrap_or(1);
    if num_frames > 1
        && let Ok(mut guard) = cache.lock()
            && !guard.iter().any(|(p, _)| p == path) {
                while guard.len() >= MULTIFRAME_CACHE_LEN {
                    guard.pop_front();
                }
                guard.push_back((path.to_path_buf(), obj.clone()));
            }

    Ok(obj)
}

pub fn load_frame(path: &Path, frame: u32) -> Result<Frame> {
    let obj = open_dicom_cached(path)?;
    // Refuse damaged or impossible pixel data before any decoder (some are C
    // libraries that would take the whole program down) reads it.
    crate::decode_guard::check_frame(&obj, frame).context("this image was not opened")?;

    // JPEG the pure-Rust decoder refuses (12-bit Extended, a bad scan header)
    // goes through libjpeg-turbo, which hands back an uncompressed one-frame
    // copy of the same header (see `crate::jpeg_turbo`, from Ruthos).
    #[cfg(feature = "jpeg12")]
    let turbo_copy: DefaultDicomObject;
    let decoded = match obj.decode_pixel_data_frame(frame) {
        Ok(d) => d,
        #[cfg(feature = "jpeg12")]
        Err(e) if crate::jpeg_turbo::is_jpeg_transfer_syntax(obj.meta().transfer_syntax()) => {
            turbo_copy = crate::jpeg_turbo::as_uncompressed(&obj, frame)
                .with_context(|| format!("could not decode the pixel data ({e})"))?;
            turbo_copy
                .decode_pixel_data_frame(0)
                .context("could not decode the pixel data (unsupported compression?)")?
        }
        Err(e) => {
            return Err(anyhow::Error::new(e).context("could not decode the pixel data (unsupported compression?)"))
        }
    };

    let width = decoded.columns();
    let height = decoded.rows();
    let modality = get_str(&obj, tags::MODALITY).unwrap_or_default();
    let photometric = decoded.photometric_interpretation().clone();
    let mono1 = matches!(photometric, PhotometricInterpretation::Monochrome1);
    let inverts = photometry::inverts(
        if mono1 {
            "MONOCHROME1"
        } else {
            photometric.as_str()
        },
        &modality,
        false,
    );

    let spacing_pair = |tag| {
        get_f64s(&obj, tag)
            .filter(|v| v.len() >= 2 && v[0] > 0.0 && v[1] > 0.0)
            .map(|v| (v[0], v[1]))
    };
    let pixel_spacing = spacing_pair(tags::PIXEL_SPACING);
    let imager_spacing = spacing_pair(tags::IMAGER_PIXEL_SPACING);
    let us_spacing = UsRegion::primary_spacing_row_col_mm(&read_us_regions(&obj));
    let calibration_type = get_str(&obj, tags::PIXEL_SPACING_CALIBRATION_TYPE).unwrap_or_default();
    let origin = get_f64s(&obj, tags::IMAGE_POSITION_PATIENT)
        .filter(|v| v.len() >= 3)
        .map(|v| [v[0], v[1], v[2]]);
    let mut raw_spacing = pixel_spacing.or(imager_spacing).or(us_spacing);
    let mut scale_basis = crate::scale_basis::ScaleBasis::resolve(
        &modality,
        pixel_spacing.is_some(),
        imager_spacing,
        pixel_spacing,
        &calibration_type,
        us_spacing.is_some(),
    );
    // Optional (Settings, off by default): magnification estimate on unpositioned
    // projection radiographs whose spacing comes from the detector (IsiX 6.1.5 / Ruthos).
    if crate::scale_basis::magnification_correction()
        && let Some(corrected) = crate::scale_basis::magnification_corrected(
            &modality,
            pixel_spacing,
            imager_spacing,
            &calibration_type,
            get_f64s(&obj, tags::ESTIMATED_RADIOGRAPHIC_MAGNIFICATION_FACTOR).and_then(|v| v.first().copied()),
            origin.is_some(),
        )
    {
        raw_spacing = Some(corrected);
        scale_basis = crate::scale_basis::ScaleBasis::MagnificationEstimated;
    }
    let (spacing, pixel_ratio) = match raw_spacing {
        Some((row_sp, col_sp)) => {
            let settled = ImagePlaneGeometry::settled_pixel_spacing(
                col_sp,
                row_sp,
                height as i32,
                width as i32,
                false,
            );
            (
                (settled.x > 0.0 && settled.y > 0.0).then_some((settled.y, settled.x)),
                settled.ratio,
            )
        }
        None => (None, 1.0),
    };

    let raw_orientation = get_f64s(&obj, tags::IMAGE_ORIENTATION_PATIENT)
        .filter(|v| v.len() >= 6)
        .map(|v| [v[0], v[1], v[2], v[3], v[4], v[5]]);
    let (orientation, is_3d_plane) = match raw_orientation {
        Some(raw) => {
            let norm = ImagePlaneCoordinates::normalized_orientation(&raw);
            let has_plane =
                origin.is_some() && (norm[6] != 0.0 || norm[7] != 0.0 || norm[8] != 0.0);
            (norm, has_plane)
        }
        None => (ImagePlaneGeometry::DEFAULT_ORIENTATION, false),
    };

    let slice_location = get_f64(&obj, tags::SLICE_LOCATION)
        .or_else(|| origin.and_then(|pos| ImagePlaneGeometry::slice_location(pos, &orientation)));
    let frame_of_reference_uid = get_str(&obj, tags::FRAME_OF_REFERENCE_UID);

    let slope = get_f64(&obj, tags::RESCALE_SLOPE).unwrap_or(1.0) as f32;
    let intercept = get_f64(&obj, tags::RESCALE_INTERCEPT).unwrap_or(0.0) as f32;
    let signed = get_int(&obj, tags::PIXEL_REPRESENTATION).unwrap_or(0) == 1;

    let mut voi_lut_applied = false;
    let (pixels, stored_window, full_window, bits_window) = if decoded.samples_per_pixel() == 1 {
        let mut values: Vec<f32> = decoded
            .to_vec_frame(0)
            .context("could not convert pixel values")?;

        let mut stored_window = decoded
            .window()
            .ok()
            .flatten()
            .and_then(|w| w.first().copied())
            .map(|w| Window::new(w.center as f32, w.width as f32));

        // PS 3.3 C.11.2.1.1: the table's input is the output of the modality
        // LUT, so with a rescale the values (already rescaled by the decoder)
        // enter it by their nearest integer. Every frame is mapped; what the
        // image holds afterwards is the table's output, with no rescale left.
        // (IsiX 6.0.4 `DCMPix+FrameLoading.applyVOILUT`.)
        let rescaled = slope != 1.0 || intercept != 0.0;
        if let Some(lut) = read_voi_lut(&obj, signed) {
            lut.apply(&mut values, signed, rescaled);
            voi_lut_applied = true;
            stored_window = Some(lut.window());
        }
        let (slope, intercept) = if voi_lut_applied { (1.0, 0.0) } else { (slope, intercept) };

        let full = window::full(&values, false);
        let bits = defaults::stored_range(
            decoded.bits_stored() as i32,
            decoded.bits_allocated() as i32,
            signed && !voi_lut_applied,
            slope,
            intercept,
        );
        (Pixels::Gray(values), stored_window, full, bits)
    } else {
        let img = decoded
            .to_dynamic_image(0)
            .context("could not convert colour image")?;
        (
            Pixels::Rgba(img.to_rgba8().into_raw()),
            None,
            window::full(&[], true),
            None,
        )
    };

    let is_rgb = matches!(pixels, Pixels::Rgba(_));
    let suv_factor = if modality == "PT" || modality == "NM" {
        read_suv_parameters(&obj).and_then(|p| p.compute_factor(is_rgb))
    } else {
        None
    };
    let value_unit = if modality == "CT" {
        "HU"
    } else if suv_factor.is_some() {
        "SUV"
    } else if modality == "PT" && get_str(&obj, tags::UNITS).as_deref() == Some("BQML") {
        "Bq/mL"
    } else {
        ""
    };

    Ok(Frame {
        width,
        height,
        pixels,
        stored_window,
        full_window,
        bits_window,
        inverts,
        voi_lut_applied,
        slope,
        spacing,
        pixel_ratio,
        origin,
        orientation,
        is_3d_plane,
        frame_of_reference_uid,
        slice_thickness: get_f64(&obj, tags::SLICE_THICKNESS),
        slice_location,
        value_unit,
        suv_factor,
        scale_basis,
    })
}

/// A plain grey test image of `width` × `height` values, 1 mm pixels.
#[cfg(test)]
pub(crate) fn test_frame(width: u32, height: u32, values: Vec<f32>) -> Frame {
    Frame {
        width,
        height,
        pixels: Pixels::Gray(values),
        stored_window: None,
        full_window: Window { level: 0.0, width: 1000.0 },
        bits_window: None,
        inverts: false,
        voi_lut_applied: false,
        slope: 1.0,
        spacing: Some((1.0, 1.0)),
        pixel_ratio: 1.0,
        origin: None,
        orientation: ImagePlaneGeometry::DEFAULT_ORIENTATION,
        is_3d_plane: false,
        frame_of_reference_uid: None,
        slice_thickness: None,
        slice_location: None,
        value_unit: "",
        suv_factor: None,
        scale_basis: crate::scale_basis::ScaleBasis::PatientPlane,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The magnification setting (from Ruthos rule 5): a DX with only
    /// detector spacing 0.1 mm and a factor of 1.1 reads 0.0909 mm per pixel
    /// with the setting on, 0.1 mm with it off.
    #[test]
    fn magnification_correction_is_a_setting() {
        use dicom_core::{DataElement, PrimitiveValue, VR};
        use dicom_dictionary_std::uids;
        use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dx.dcm");
        let mut o = InMemDicomObject::new_empty();
        let s = |o: &mut InMemDicomObject, t, vr, v: &str| o.put(DataElement::new(t, vr, PrimitiveValue::from(v)));
        s(&mut o, tags::MODALITY, VR::CS, "DX");
        s(&mut o, tags::SOP_CLASS_UID, VR::UI, uids::DIGITAL_X_RAY_IMAGE_STORAGE_FOR_PRESENTATION);
        s(&mut o, tags::SOP_INSTANCE_UID, VR::UI, "2.25.41");
        s(&mut o, tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2");
        s(&mut o, tags::IMAGER_PIXEL_SPACING, VR::DS, "0.1\\0.1");
        s(&mut o, tags::ESTIMATED_RADIOGRAPHIC_MAGNIFICATION_FACTOR, VR::DS, "1.1");
        for (t, v) in [(tags::ROWS, 4u16), (tags::COLUMNS, 4), (tags::BITS_ALLOCATED, 8), (tags::BITS_STORED, 8), (tags::HIGH_BIT, 7), (tags::PIXEL_REPRESENTATION, 0), (tags::SAMPLES_PER_PIXEL, 1)] {
            o.put(DataElement::new(t, VR::US, PrimitiveValue::from(v)));
        }
        o.put(DataElement::new(tags::PIXEL_DATA, VR::OB, PrimitiveValue::from(vec![9u8; 16])));
        o.with_meta(
            FileMetaTableBuilder::new()
                .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                .media_storage_sop_class_uid(uids::DIGITAL_X_RAY_IMAGE_STORAGE_FOR_PRESENTATION)
                .media_storage_sop_instance_uid("2.25.41"),
        )
        .unwrap()
        .write_to_file(&path)
        .unwrap();
        let off = load_frame(&path, 0).unwrap();
        assert_eq!(off.scale_basis, crate::scale_basis::ScaleBasis::DetectorPlane);
        assert!((off.spacing.unwrap().0 - 0.1).abs() < 1e-9);
        crate::scale_basis::set_magnification_correction(true);
        let on = load_frame(&path, 0);
        crate::scale_basis::set_magnification_correction(false);
        let on = on.unwrap();
        assert_eq!(on.scale_basis, crate::scale_basis::ScaleBasis::MagnificationEstimated);
        assert!((on.spacing.unwrap().0 - 0.1 / 1.1).abs() < 1e-9, "{:?}", on.spacing);
    }

    /// A 2×2 PET image of 1000 Bq/ml without decay correction: 370 MBq of F-18
    /// injected at 09:00 into 70 kg, series started at 10:00.
    fn uncorrected_pet(
        acquired: &str,
        edit: impl FnOnce(&mut dicom_object::InMemDicomObject),
    ) -> Frame {
        use dicom_core::value::DataSetSequence;
        use dicom_core::{DataElement, PrimitiveValue, VR};
        use dicom_dictionary_std::uids;
        use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
        let s = |o: &mut InMemDicomObject, t, vr, v: &str| o.put(DataElement::new(t, vr, PrimitiveValue::from(v)));
        let mut item = InMemDicomObject::new_empty();
        s(&mut item, tags::RADIOPHARMACEUTICAL_START_TIME, VR::TM, "090000");
        s(&mut item, tags::RADIONUCLIDE_TOTAL_DOSE, VR::DS, "370000000");
        s(&mut item, tags::RADIONUCLIDE_HALF_LIFE, VR::DS, "6586.2");
        let mut o = InMemDicomObject::new_empty();
        for (t, vr, v) in [
            (tags::MODALITY, VR::CS, "PT"),
            (tags::SOP_CLASS_UID, VR::UI, uids::POSITRON_EMISSION_TOMOGRAPHY_IMAGE_STORAGE),
            (tags::SOP_INSTANCE_UID, VR::UI, "2.25.42"),
            (tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2"),
            (tags::SERIES_DATE, VR::DA, "20261118"),
            (tags::SERIES_TIME, VR::TM, "100000"),
            (tags::ACQUISITION_DATE, VR::DA, "20261118"),
            (tags::ACQUISITION_TIME, VR::TM, acquired),
            (tags::PATIENT_WEIGHT, VR::DS, "70"),
            (tags::UNITS, VR::CS, "BQML"),
            (tags::DECAY_CORRECTION, VR::CS, "NONE"),
        ] {
            s(&mut o, t, vr, v);
        }
        for (t, v) in [(tags::ROWS, 2u16), (tags::COLUMNS, 2), (tags::BITS_ALLOCATED, 16), (tags::BITS_STORED, 16), (tags::HIGH_BIT, 15), (tags::PIXEL_REPRESENTATION, 0), (tags::SAMPLES_PER_PIXEL, 1)] {
            o.put(DataElement::new(t, VR::US, PrimitiveValue::from(v)));
        }
        o.put(DataElement::new(tags::PIXEL_DATA, VR::OW, PrimitiveValue::from([1000u16; 4])));
        o.put(DataElement::new(
            tags::RADIOPHARMACEUTICAL_INFORMATION_SEQUENCE,
            VR::SQ,
            DataSetSequence::from(vec![item]),
        ));
        edit(&mut o);
        // Its own folder: `open_dicom_cached` keeps multi-frame files by path.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pt.dcm");
        o.with_meta(
            FileMetaTableBuilder::new()
                .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                .media_storage_sop_class_uid(uids::POSITRON_EMISSION_TOMOGRAPHY_IMAGE_STORAGE)
                .media_storage_sop_instance_uid("2.25.42"),
        )
        .unwrap()
        .write_to_file(&path)
        .unwrap();
        load_frame(&path, 0).unwrap()
    }

    /// Each bed of a scan without decay correction has the dose left at its own
    /// acquisition: 253.314 MBq at 10:00 and 223.261 MBq at 10:20.
    #[test]
    fn uncorrected_pet_uses_the_time_of_each_image() {
        for (acquired, dose) in [("100000", 253.314e6), ("102000", 223.261e6)] {
            let f = uncorrected_pet(acquired, |_| ()).suv_factor.unwrap();
            assert!((f * dose / 70_000.0 - 1.0).abs() < 1e-4, "{acquired}: {f}");
        }
    }

    #[test]
    fn uncorrected_pet_without_a_sure_time_has_no_suv() {
        use dicom_core::{DataElement, PrimitiveValue, VR};
        let start = |o: &mut dicom_object::InMemDicomObject, v: &str| {
            let mut item = o
                .element(tags::RADIOPHARMACEUTICAL_INFORMATION_SEQUENCE)
                .unwrap()
                .items()
                .unwrap()[0]
                .clone();
            item.put(DataElement::new(tags::RADIOPHARMACEUTICAL_START_DATE_TIME, VR::DT, PrimitiveValue::from(v)));
            o.put(DataElement::new(
                tags::RADIOPHARMACEUTICAL_INFORMATION_SEQUENCE,
                VR::SQ,
                dicom_core::value::DataSetSequence::from(vec![item]),
            ));
        };
        // The Series Time does not stand in for a missing Acquisition Time.
        let f = uncorrected_pet("100000", |o| {
            o.remove_element(tags::ACQUISITION_TIME);
        });
        assert_eq!((f.suv_factor, f.value_unit), (None, "Bq/mL"));
        // Several frames in one file do not say when each was acquired.
        let f = uncorrected_pet("100000", |o| {
            o.put(DataElement::new(tags::NUMBER_OF_FRAMES, VR::IS, PrimitiveValue::from("2")));
            o.put(DataElement::new(tags::PIXEL_DATA, VR::OW, PrimitiveValue::from([1000u16; 8])));
        });
        assert_eq!(f.suv_factor, None);
        // A time of day after that of the acquisition may be a wrong clock.
        let f = uncorrected_pet("003000", |_| ());
        assert_eq!(f.suv_factor, None);
        // 09:00 at UTC+1, with and without the offset of the other times.
        let f = uncorrected_pet("100000", |o| start(o, "20261118090000+0100"));
        assert_eq!(f.suv_factor, None);
        let f = uncorrected_pet("100000", |o| {
            start(o, "20261118090000+0100");
            o.put(DataElement::new(tags::TIMEZONE_OFFSET_FROM_UTC, VR::SH, PrimitiveValue::from("+0100")));
        });
        assert!((f.suv_factor.unwrap() * 253.314e6 / 70_000.0 - 1.0).abs() < 1e-4);
    }

    use crate::imaging::convolution::FACTORY_CONVOLUTIONS;

    #[test]
    fn convolution_is_presentation_only_and_source_retains_original_values() {
        let mut pixels = vec![0.0_f32; 5 * 5];
        pixels[2 * 5 + 2] = 1000.0;
        let source = Frame {
            width: 5,
            height: 5,
            pixels: Pixels::Gray(pixels),
            stored_window: None,
            full_window: Window { level: 0.0, width: 1000.0 },
            bits_window: None,
            inverts: false,
            voi_lut_applied: false,
            slope: 1.0,
            spacing: Some((1.0, 1.0)),
            pixel_ratio: 1.0,
            origin: None,
            orientation: ImagePlaneGeometry::DEFAULT_ORIENTATION,
            is_3d_plane: false,
            frame_of_reference_uid: None,
            slice_thickness: None,
            slice_location: None,
            value_unit: "HU",
            suv_factor: None,
            scale_basis: crate::scale_basis::ScaleBasis::PatientPlane,
        };
        let conv = FACTORY_CONVOLUTIONS[0].to_convolution();
        let presentation = source.with_convolution(&conv);

        assert_eq!(source.value_at(2, 2).as_deref(), Some("1000 HU"));
        let Pixels::Gray(ref p_vals) = presentation.pixels else {
            panic!("expected gray");
        };
        assert_ne!(p_vals[2 * 5 + 2], 1000.0);
    }

    /// HTJ2K (High-Throughput JPEG 2000, transfer syntaxes .201–.203) is decoded by
    /// OpenJPEG ≥ 2.5. A 16×16 signed CT gradient, value = (y·16 + x)·8 − 1000,
    /// encoded losslessly with OpenJPH (via imagecodecs), must come back exactly.
    #[test]
    fn htj2k_lossless_decodes_exactly() {
        use dicom_core::value::{PixelFragmentSequence, Value};
        use dicom_core::{DataElement, PrimitiveValue, VR};
        use dicom_dictionary_std::{tags, uids};
        use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
        const HTJ2K_16X16: &str = concat!(
            "ff4fff5100294000000000100000001000000000000000000000001000000010000000000000000000018f0101ff5000",
            "0800020000000aff52000c00020001000504044001ff5c00132088909090909090909090909090888888ff6400170001",
            "4f70656e4a50482056657220302e33332e302eff90000a00000000007b0001ff93c00026f3fe0207740000c00012c000",
            "1300900107740022f903077400c000134000138008f2008274008e74e400a35400c00015100005584208f1aa70027500",
            "3efaf0e1e3c04201ecb600c0002ae0001688b66ddbe7c0a7a7a7427800fe7ebfdfeff7fbfd88407bf62101ecba00ffd9",
        );
        let bytes: Vec<u8> = (0..HTJ2K_16X16.len() / 2)
            .map(|i| u8::from_str_radix(&HTJ2K_16X16[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let mut obj = InMemDicomObject::new_empty();
        let us = |obj: &mut InMemDicomObject, tag, v: u16| {
            obj.put(DataElement::new(tag, VR::US, PrimitiveValue::from(v)));
        };
        for (tag, v) in [
            (tags::ROWS, 16),
            (tags::COLUMNS, 16),
            (tags::BITS_ALLOCATED, 16),
            (tags::BITS_STORED, 16),
            (tags::HIGH_BIT, 15),
            (tags::PIXEL_REPRESENTATION, 1),
            (tags::SAMPLES_PER_PIXEL, 1),
        ] {
            us(&mut obj, tag, v);
        }
        obj.put(DataElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, PrimitiveValue::from("MONOCHROME2")));
        obj.put(DataElement::new(tags::MODALITY, VR::CS, PrimitiveValue::from("CT")));
        obj.put(DataElement::new(tags::SOP_CLASS_UID, VR::UI, PrimitiveValue::from(uids::CT_IMAGE_STORAGE)));
        obj.put(DataElement::new(tags::SOP_INSTANCE_UID, VR::UI, PrimitiveValue::from("2.25.1")));
        obj.put(DataElement::new(
            tags::PIXEL_DATA,
            VR::OB,
            Value::from(PixelFragmentSequence::new(vec![], vec![bytes])),
        ));
        let file = obj
            .with_meta(
                FileMetaTableBuilder::new()
                    .transfer_syntax("1.2.840.10008.1.2.4.201")
                    .media_storage_sop_class_uid(uids::CT_IMAGE_STORAGE)
                    .media_storage_sop_instance_uid("2.25.1"),
            )
            .unwrap();
        let path = std::env::temp_dir().join(format!("sekhmetx_htj2k_{}.dcm", std::process::id()));
        file.write_to_file(&path).unwrap();
        let frame = load_frame(&path, 0);
        let _ = std::fs::remove_file(&path);
        let frame = frame.expect("HTJ2K frame decodes");
        assert_eq!((frame.width, frame.height), (16, 16));
        let Pixels::Gray(px) = &frame.pixels else {
            panic!("expected a grey image");
        };
        for (i, v) in px.iter().enumerate() {
            assert_eq!(*v, (i as f32) * 8.0 - 1000.0, "pixel {i}");
        }
    }

    /// 12-bit JPEG Extended (Process 4, .51) is refused by the pure-Rust decoder
    /// and read through libjpeg-turbo (`crate::jpeg_turbo`, from Ruthos). A 16×16
    /// unsigned DX gradient, value = (y·16 + x)·15, encoded by libjpeg-turbo at
    /// quality 100 (via imagecodecs), must come back within rounding.
    #[cfg(feature = "jpeg12")]
    #[test]
    fn jpeg_12bit_extended_decodes() {
        use dicom_core::value::{PixelFragmentSequence, Value};
        use dicom_core::{DataElement, PrimitiveValue, VR};
        use dicom_dictionary_std::{tags, uids};
        use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
        const JPEG12_16X16: &str = concat!(
            "ffd8ffe000104a46494600010100000100010000ffdb0043000101010101010101010101010101010101010101010101",
            "0101010101010101010101010101010101010101010101010101010101010101010101010101010101ffc1000b0c0010",
            "001001011100ffc4001500010100000000000000000000000000000a0effc4001c100000060300000000000000000000",
            "000000090d293548546672ffda0008010100003f009be32ed4eea82635c6aedceb81e0176a7754131ae3576e75c17080",
            "5da9dd504c6b8d5db9d703c02ed4eea82635c6aedceb83ffd9",
        );
        let bytes: Vec<u8> = (0..JPEG12_16X16.len() / 2)
            .map(|i| u8::from_str_radix(&JPEG12_16X16[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let mut obj = InMemDicomObject::new_empty();
        for (tag, v) in [
            (tags::ROWS, 16u16),
            (tags::COLUMNS, 16),
            (tags::BITS_ALLOCATED, 16),
            (tags::BITS_STORED, 12),
            (tags::HIGH_BIT, 11),
            (tags::PIXEL_REPRESENTATION, 0),
            (tags::SAMPLES_PER_PIXEL, 1),
        ] {
            obj.put(DataElement::new(tag, VR::US, PrimitiveValue::from(v)));
        }
        obj.put(DataElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, PrimitiveValue::from("MONOCHROME2")));
        obj.put(DataElement::new(tags::MODALITY, VR::CS, PrimitiveValue::from("DX")));
        obj.put(DataElement::new(tags::SOP_CLASS_UID, VR::UI, PrimitiveValue::from(uids::DIGITAL_X_RAY_IMAGE_STORAGE_FOR_PRESENTATION)));
        obj.put(DataElement::new(tags::SOP_INSTANCE_UID, VR::UI, PrimitiveValue::from("2.25.2")));
        obj.put(DataElement::new(
            tags::PIXEL_DATA,
            VR::OB,
            Value::from(PixelFragmentSequence::new(vec![], vec![bytes])),
        ));
        let file = obj
            .with_meta(
                FileMetaTableBuilder::new()
                    .transfer_syntax("1.2.840.10008.1.2.4.51")
                    .media_storage_sop_class_uid(uids::DIGITAL_X_RAY_IMAGE_STORAGE_FOR_PRESENTATION)
                    .media_storage_sop_instance_uid("2.25.2"),
            )
            .unwrap();
        let path = std::env::temp_dir().join(format!("sekhmetx_jpeg12_{}.dcm", std::process::id()));
        file.write_to_file(&path).unwrap();
        let frame = load_frame(&path, 0);
        let _ = std::fs::remove_file(&path);
        let frame = frame.expect("12-bit JPEG frame decodes");
        assert_eq!((frame.width, frame.height), (16, 16));
        let Pixels::Gray(px) = &frame.pixels else {
            panic!("expected a grey image");
        };
        for (i, v) in px.iter().enumerate() {
            assert!((*v - i as f32 * 15.0).abs() <= 2.0, "pixel {i}: {v}");
        }
    }
}

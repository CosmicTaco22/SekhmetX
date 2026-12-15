// SPDX-License-Identifier: LGPL-3.0-only
//! Anatomical M-mode: a time-and-depth strip read from a 2D ultrasound loop
//! along a line the user draws, straight or curved, after the study.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/amm.rs` (`smooth`, `calibration`, `along`,
//! `value_at`, `read_strip`, `region`, `write_strip`, the rate warning). This
//! file stays under Ruthos's licence.
//!
//! A true M-mode samples about a thousand times a second, and this has only
//! the frames of the loop: a strip holds one reading a frame, and a saved strip
//! gives each frame a block of columns. Everything that shows or saves a strip
//! says the rate it was derived at. A saved strip is an ordinary ultrasound
//! image with an M-mode region (time across, depth down), so the measuring
//! tools work on it with no special case.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use dicom_core::value::{DataSetSequence, Value};
use dicom_core::{DataElement, PrimitiveValue, Tag, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{FileMetaTableBuilder, InMemDicomObject, OpenFileOptions};

use crate::frame::{Frame, Pixels};
use crate::imaging::us_region::UsRegion;

/// How many columns one frame takes up in a saved strip, wide enough to measure on.
pub const COLUMNS_PER_FRAME: usize = 8;
/// The most points along a path.
const MOST_SAMPLES: usize = 4096;
/// Below this rate a strip says plainly that it may miss fast events.
pub const LOW_FRAME_RATE: f64 = 30.0;
/// Points on the smooth curve between two clicked points.
const CURVE_STEPS: usize = 16;

/// The scale a strip is read at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibration {
    /// Millimetres per image pixel, across and down.
    pub mm: [f64; 2],
    pub ms_per_frame: f64,
}

/// Depth down and time across.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    pub frames: usize,
    pub samples: usize,
    /// `samples` rows of `frames` values.
    pub values: Vec<f32>,
    pub mm_per_sample: f64,
    pub ms_per_frame: f64,
    pub curved: bool,
}

impl Strip {
    pub fn frames_per_second(&self) -> f64 {
        1000.0 / self.ms_per_frame
    }

    pub fn length_mm(&self) -> f64 {
        self.samples.saturating_sub(1) as f64 * self.mm_per_sample
    }

    /// What must go with a strip wherever it is seen.
    pub fn label(&self) -> String {
        format!("Anatomical M-mode, derived at {:.0} fps", self.frames_per_second())
    }

    /// Whether fast events can fall between frames.
    pub fn low_rate(&self) -> bool {
        self.frames_per_second() < LOW_FRAME_RATE
    }

    pub fn at(&self, frame: usize, sample: usize) -> f32 {
        self.values[sample * self.frames + frame]
    }
}

/// Smooth a path of three or more points through every one of them. Two
/// points stay a straight line.
pub fn smooth(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let at = |i: isize| points[i.clamp(0, points.len() as isize - 1) as usize];
    let mut out = Vec::with_capacity(points.len() * CURVE_STEPS);
    for i in 0..points.len() as isize - 1 {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for step in 0..CURVE_STEPS {
            let t = step as f64 / CURVE_STEPS as f64;
            let (t2, t3) = (t * t, t * t * t);
            out.push(std::array::from_fn(|a| {
                0.5 * (2.0 * p1[a]
                    + (p2[a] - p0[a]) * t
                    + (2.0 * p0[a] - 5.0 * p1[a] + 4.0 * p2[a] - p3[a]) * t2
                    + (3.0 * p1[a] - p0[a] - 3.0 * p2[a] + p3[a]) * t3)
            }));
        }
    }
    out.extend(points.last());
    out
}

/// Why a strip cannot be read, in words for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoScale {
    NoFrameTime,
    NoPoints,
    NotInRegion,
    LeavesRegion,
}

/// The scale at a path, or why there is none to be had. `ms_per_frame`
/// comes from the file (Frame Time, or Frame Time Vector).
pub fn calibration(regions: &[UsRegion], ms_per_frame: Option<f64>, points: &[[f64; 2]]) -> Result<Calibration, NoScale> {
    let ms_per_frame = ms_per_frame.filter(|ms| *ms > 0.0).ok_or(NoScale::NoFrameTime)?;
    let first = points.first().ok_or(NoScale::NoPoints)?;
    let contains = |r: &UsRegion, p: [f64; 2]| r.holds(p[0].round() as i32, p[1].round() as i32);
    let region = regions
        .iter()
        .find(|r| contains(r, *first))
        .filter(|r| {
            r.region_spatial_format == 1
                && r.physical_units_x_direction == 3
                && r.physical_units_y_direction == 3
                && r.physical_delta_x != 0.0
                && r.physical_delta_y != 0.0
        })
        .ok_or(NoScale::NotInRegion)?;
    if smooth(points).iter().any(|p| !contains(region, *p)) {
        return Err(NoScale::LeavesRegion);
    }
    Ok(Calibration { mm: [region.physical_delta_x.abs() * 10.0, region.physical_delta_y.abs() * 10.0], ms_per_frame })
}

/// Points evenly spaced in millimetres along a path, in image pixels.
fn along(path: &[[f64; 2]], mm: [f64; 2]) -> (Vec<[f64; 2]>, f64) {
    let step = mm[0].min(mm[1]);
    let length = |a: [f64; 2], b: [f64; 2]| ((b[0] - a[0]) * mm[0]).hypot((b[1] - a[1]) * mm[1]);
    let total: f64 = path.windows(2).map(|w| length(w[0], w[1])).sum();
    let count = ((total / step).round() as usize + 1).clamp(2, MOST_SAMPLES);
    let spacing = total / (count - 1) as f64;
    let mut out = Vec::with_capacity(count);
    let (mut segment, mut covered) = (0, 0.0);
    for n in 0..count {
        let wanted = spacing * n as f64;
        while segment + 2 < path.len() && covered + length(path[segment], path[segment + 1]) < wanted {
            covered += length(path[segment], path[segment + 1]);
            segment += 1;
        }
        let (a, b) = (path[segment], path[segment + 1]);
        let span = length(a, b);
        let t = if span > 0.0 { ((wanted - covered) / span).min(1.0) } else { 0.0 };
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    (out, spacing)
}

/// The brightness at a place in a frame, between pixels.
fn value_at(frame: &Frame, x: f64, y: f64) -> f32 {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (x, y) = (x.clamp(0.0, (w - 1) as f64), y.clamp(0.0, (h - 1) as f64));
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
    let pixel = |px: usize, py: usize| -> f32 {
        let i = py * w + px;
        match &frame.pixels {
            Pixels::Gray(v) => v[i],
            Pixels::Rgba(v) => {
                let c = &v[i * 4..i * 4 + 3];
                0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32
            }
        }
    };
    let top = pixel(x0, y0) * (1.0 - fx) + pixel(x1, y0) * fx;
    let bottom = pixel(x0, y1) * (1.0 - fx) + pixel(x1, y1) * fx;
    top * (1.0 - fy) + bottom * fy
}

/// Read a strip from the frames of a loop, along the points clicked.
pub fn read_strip<F: std::ops::Deref<Target = Frame>>(frames: &[F], points: &[[f64; 2]], scale: Calibration) -> Strip {
    let (path, spacing) = along(&smooth(points), scale.mm);
    let samples = path.len();
    let mut values = Vec::with_capacity(samples * frames.len());
    for p in &path {
        values.extend(frames.iter().map(|f| value_at(f, p[0], p[1])));
    }
    Strip { frames: frames.len(), samples, values, mm_per_sample: spacing, ms_per_frame: scale.ms_per_frame, curved: points.len() > 2 }
}

/// Milliseconds a frame lasts, from Frame Time or the Frame Time Vector.
pub fn frame_time_ms(path: &Path) -> Option<f64> {
    let obj = OpenFileOptions::new().read_until(tags::PIXEL_DATA).open_file(path).ok()?;
    let ft = obj.element(tags::FRAME_TIME).ok().and_then(|e| e.to_float64().ok()).filter(|v| *v > 0.0);
    ft.or_else(|| {
        let v = obj.element(tags::FRAME_TIME_VECTOR).ok()?.to_multi_float64().ok()?;
        let steps: Vec<f64> = v.into_iter().skip(1).filter(|t| *t > 0.0).collect();
        (!steps.is_empty()).then(|| steps.iter().sum::<f64>() / steps.len() as f64)
    })
    .or_else(|| {
        let fps = obj.element(tags::CINE_RATE).ok()?.to_float64().ok().filter(|v| *v > 0.0)?;
        Some(1000.0 / fps)
    })
}

fn string(obj: &mut InMemDicomObject, tag: Tag, vr: VR, value: &str) {
    obj.put(DataElement::new(tag, vr, PrimitiveValue::from(value)));
}

fn short(obj: &mut InMemDicomObject, tag: Tag, value: u16) {
    obj.put(DataElement::new(tag, VR::US, PrimitiveValue::from(value)));
}

fn long(obj: &mut InMemDicomObject, tag: Tag, value: u32) {
    obj.put(DataElement::new(tag, VR::UL, PrimitiveValue::from(value)));
}

fn double(obj: &mut InMemDicomObject, tag: Tag, value: f64) {
    obj.put(DataElement::new(tag, VR::FD, PrimitiveValue::from(value)));
}

/// The one region of a strip: time across in seconds, depth down in centimetres.
fn region(strip: &Strip, columns: usize) -> InMemDicomObject {
    let mut r = InMemDicomObject::new_empty();
    short(&mut r, tags::REGION_SPATIAL_FORMAT, 2);
    short(&mut r, tags::REGION_DATA_TYPE, 1);
    long(&mut r, tags::REGION_FLAGS, 0);
    long(&mut r, tags::REGION_LOCATION_MIN_X0, 0);
    long(&mut r, tags::REGION_LOCATION_MIN_Y0, 0);
    long(&mut r, tags::REGION_LOCATION_MAX_X1, columns as u32 - 1);
    long(&mut r, tags::REGION_LOCATION_MAX_Y1, strip.samples as u32 - 1);
    short(&mut r, tags::PHYSICAL_UNITS_X_DIRECTION, 4);
    short(&mut r, tags::PHYSICAL_UNITS_Y_DIRECTION, 3);
    double(&mut r, tags::PHYSICAL_DELTA_X, strip.ms_per_frame / COLUMNS_PER_FRAME as f64 / 1000.0);
    double(&mut r, tags::PHYSICAL_DELTA_Y, strip.mm_per_sample / 10.0);
    r
}

/// Patient and study attributes copied from the loop.
const COPIED: &[Tag] = &[
    tags::PATIENT_NAME,
    tags::PATIENT_ID,
    tags::PATIENT_BIRTH_DATE,
    tags::PATIENT_SEX,
    tags::STUDY_INSTANCE_UID,
    tags::STUDY_DATE,
    tags::STUDY_TIME,
    tags::STUDY_ID,
    tags::STUDY_DESCRIPTION,
    tags::ACCESSION_NUMBER,
    tags::REFERRING_PHYSICIAN_NAME,
];

/// Write a strip as an ultrasound image of the study `template` belongs to,
/// through the given window (centre, width), and return its file.
pub fn write_strip(template: &Path, strip: &Strip, window: (f32, f32), folder: &Path) -> Result<PathBuf> {
    let source = OpenFileOptions::new().read_until(tags::PIXEL_DATA).open_file(template)?;
    let columns = strip.frames * COLUMNS_PER_FRAME;
    if columns > u16::MAX as usize || strip.samples > u16::MAX as usize || strip.frames == 0 {
        bail!("the strip is too large to save");
    }
    let mut obj = InMemDicomObject::new_empty();
    string(&mut obj, tags::SPECIFIC_CHARACTER_SET, VR::CS, "ISO_IR 192");
    for tag in COPIED {
        if let Ok(element) = source.element(*tag) {
            obj.put(element.clone());
        }
    }
    let (date, time) = crate::sr_write::dicom_now();
    let (sop, series) = (crate::sr_write::new_uid(), crate::sr_write::new_uid());
    let label = strip.label();
    let path_kind = if strip.curved { "a curved path" } else { "a straight line" };
    let derivation = format!(
        "Anatomical M-mode in SekhmetX, read along {path_kind} of {:.1} mm through {} frames at {:.0} frames a second",
        strip.length_mm(),
        strip.frames,
        strip.frames_per_second(),
    );
    string(&mut obj, tags::SOP_CLASS_UID, VR::UI, uids::ULTRASOUND_IMAGE_STORAGE);
    string(&mut obj, tags::SOP_INSTANCE_UID, VR::UI, &sop);
    string(&mut obj, tags::SERIES_INSTANCE_UID, VR::UI, &series);
    string(&mut obj, tags::MODALITY, VR::CS, "US");
    string(&mut obj, tags::SERIES_NUMBER, VR::IS, "9500");
    string(&mut obj, tags::INSTANCE_NUMBER, VR::IS, "1");
    string(&mut obj, tags::SERIES_DESCRIPTION, VR::LO, &label);
    string(&mut obj, tags::IMAGE_COMMENTS, VR::LT, &label);
    string(&mut obj, tags::IMAGE_TYPE, VR::CS, "DERIVED\\SECONDARY");
    string(&mut obj, tags::DERIVATION_DESCRIPTION, VR::ST, &derivation);
    string(&mut obj, tags::CONTENT_DATE, VR::DA, &date);
    string(&mut obj, tags::CONTENT_TIME, VR::TM, &time);
    string(&mut obj, tags::SERIES_DATE, VR::DA, &date);
    string(&mut obj, tags::SERIES_TIME, VR::TM, &time);
    string(&mut obj, tags::MANUFACTURER, VR::LO, "SekhmetX");
    string(&mut obj, tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2");
    string(&mut obj, tags::BURNED_IN_ANNOTATION, VR::CS, "NO");
    short(&mut obj, tags::ROWS, strip.samples as u16);
    short(&mut obj, tags::COLUMNS, columns as u16);
    short(&mut obj, tags::SAMPLES_PER_PIXEL, 1);
    short(&mut obj, tags::BITS_ALLOCATED, 8);
    short(&mut obj, tags::BITS_STORED, 8);
    short(&mut obj, tags::HIGH_BIT, 7);
    short(&mut obj, tags::PIXEL_REPRESENTATION, 0);
    let text = |t| source.element(t).ok().and_then(|e| e.to_str().ok()).map(|s| s.trim_end_matches('\0').to_string());
    if let (Some(class), Some(instance)) = (text(tags::SOP_CLASS_UID), text(tags::SOP_INSTANCE_UID)) {
        let mut item = InMemDicomObject::new_empty();
        string(&mut item, tags::REFERENCED_SOP_CLASS_UID, VR::UI, &class);
        string(&mut item, tags::REFERENCED_SOP_INSTANCE_UID, VR::UI, &instance);
        obj.put(DataElement::new(tags::SOURCE_IMAGE_SEQUENCE, VR::SQ, Value::Sequence(DataSetSequence::from(vec![item]))));
    }
    obj.put(DataElement::new(
        tags::SEQUENCE_OF_ULTRASOUND_REGIONS,
        VR::SQ,
        Value::Sequence(DataSetSequence::from(vec![region(strip, columns)])),
    ));
    let (centre, width) = (window.0, window.1.max(1.0));
    let mut pixels = Vec::with_capacity(columns * strip.samples + 1);
    for sample in 0..strip.samples {
        for column in 0..columns {
            let value = strip.at(column / COLUMNS_PER_FRAME, sample);
            pixels.push((((value - centre) / width + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    if pixels.len() % 2 == 1 {
        pixels.push(0);
    }
    obj.put(DataElement::new(tags::PIXEL_DATA, VR::OB, PrimitiveValue::from(pixels)));
    std::fs::create_dir_all(folder)?;
    let file = folder.join(format!("{sop}.dcm"));
    obj.with_meta(
        FileMetaTableBuilder::new()
            .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
            .media_storage_sop_class_uid(uids::ULTRASOUND_IMAGE_STORAGE)
            .media_storage_sop_instance_uid(sop.as_str()),
    )?
    .write_to_file(&file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region_2d() -> UsRegion {
        UsRegion {
            region_spatial_format: 1,
            region_location_min_x0: 0,
            region_location_min_y0: 0,
            region_location_max_x1: 99,
            region_location_max_y1: 99,
            physical_units_x_direction: 3,
            physical_units_y_direction: 3,
            physical_delta_x: 0.02,
            physical_delta_y: 0.02,
            ..Default::default()
        }
    }

    #[test]
    fn a_straight_line_stays_straight_and_curves_pass_through_points() {
        let line = smooth(&[[0.0, 0.0], [10.0, 0.0]]);
        assert_eq!(line.len(), 2);
        let curve = smooth(&[[0.0, 0.0], [10.0, 5.0], [20.0, 0.0]]);
        assert!(curve.contains(&[10.0, 5.0]) && curve.last() == Some(&[20.0, 0.0]));
    }

    #[test]
    fn calibration_needs_a_time_and_a_region() {
        let r = [region_2d()];
        let pts = [[10.0, 10.0], [10.0, 60.0]];
        assert_eq!(calibration(&r, None, &pts), Err(NoScale::NoFrameTime));
        assert_eq!(calibration(&r, Some(33.0), &[[200.0, 10.0], [10.0, 10.0]]), Err(NoScale::NotInRegion));
        assert_eq!(calibration(&r, Some(33.0), &[[10.0, 10.0], [150.0, 10.0]]), Err(NoScale::LeavesRegion));
        let c = calibration(&r, Some(33.0), &pts).unwrap();
        assert_eq!(c.mm, [0.2, 0.2]);
    }

    /// Two frames where a bright dot moves down by 10 pixels: the strip shows
    /// it 10 pixels (2 mm, 10 samples at 0.2 mm) lower in the second column.
    #[test]
    fn a_moving_dot_shows_as_a_slope() {
        let frame = |y: usize| {
            let mut v = vec![0.0f32; 100 * 100];
            v[y * 100 + 50] = 100.0;
            crate::frame::test_frame(100, 100, v)
        };
        let frames = [std::sync::Arc::new(frame(20)), std::sync::Arc::new(frame(30))];
        let scale = Calibration { mm: [0.2, 0.2], ms_per_frame: 40.0 };
        let s = read_strip(&frames, &[[50.0, 0.0], [50.0, 90.0]], scale);
        assert_eq!((s.frames, s.samples), (2, 91));
        let peak = |f| (0..s.samples).max_by(|a, b| s.at(f, *a).total_cmp(&s.at(f, *b))).unwrap();
        assert_eq!((peak(0), peak(1)), (20, 30));
        assert_eq!(s.frames_per_second(), 25.0);
        assert!(s.low_rate(), "25 fps is under 30: the strip warns");
        assert!((s.length_mm() - 18.0).abs() < 1e-9);
    }
}

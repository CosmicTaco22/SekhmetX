//! DICOM Segmentation Storage (SEG) reading, writing, and mask-exchange rules.
//!
//! Ported from IsiX (`Modules/IsiXSegmentation/Sources/MaskSegmentationExchange.swift`
//! and `Horos/Sources/DicomSEG.swift`, LGPL-3.0-or-later):
//! - Bradford D50 sRGB ↔ DICOM Recommended Display CIELab (`MaskCieLab`).
//! - Coded segment concepts and label-to-segment planning (`MaskSegmentPlan`,
//!   `MaskSegmentDescription`, `MaskSegmentCodes`).
//! - Source-slice matching by SOP Instance UID / Frame Number with 3D LPS
//!   position + orientation fallback (`MaskSliceMatcher`).
//! - Multi-layer overlap handling for BINARY / FRACTIONAL segments
//!   (`MaskSegmentLayering`) and LABELMAP assembly (`MaskLabelMapAssembly`).
//! - Standards-compliant DICOM Segmentation Storage (`1.2.840.10008.5.1.4.1.1.66.4`)
//!   writer and BINARY / FRACTIONAL / LABELMAP reader via `dicom-rs`.

#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use dicom_core::header::Length;
use dicom_core::value::{DataSetSequence, PrimitiveValue, Value};
use dicom_core::{DataElement, Tag, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{FileMetaTableBuilder, InMemDicomObject, OpenFileOptions};

use crate::dicom_index::Series;
use crate::imaging::totalseg::{AnatomyOverlay, AnatomyStructure};
use crate::roi::brush::RoiBrushMask;

pub const SEGMENTATION_STORAGE_UID: &str = "1.2.840.10008.5.1.4.1.1.66.4";
pub const LABEL_MAP_SEGMENTATION_STORAGE_UID: &str = "1.2.840.10008.5.1.4.1.1.66.7";

// Standard DICOM SEG tags not always named in dicom_dictionary_std::tags
const TAG_SEGMENTATION_TYPE: Tag = Tag(0x0062, 0x0001);
const TAG_SEGMENT_SEQUENCE: Tag = Tag(0x0062, 0x0002);
const TAG_SEGMENT_NUMBER: Tag = Tag(0x0062, 0x0004);
const TAG_SEGMENT_LABEL: Tag = Tag(0x0062, 0x0005);
const TAG_SEGMENT_ALGORITHM_TYPE: Tag = Tag(0x0062, 0x0008);
const TAG_SEGMENT_ALGORITHM_NAME: Tag = Tag(0x0062, 0x0009);
const TAG_SEGMENT_IDENTIFICATION_SEQUENCE: Tag = Tag(0x0062, 0x000A);
const TAG_REFERENCED_SEGMENT_NUMBER: Tag = Tag(0x0062, 0x000B);
const TAG_RECOMMENDED_DISPLAY_CIELAB_VALUE: Tag = Tag(0x0062, 0x000D);
const TAG_MAXIMUM_FRACTIONAL_VALUE: Tag = Tag(0x0062, 0x000E);
const TAG_SEGMENTATION_FRACTIONAL_TYPE: Tag = Tag(0x0062, 0x0010);
const TAG_SEGMENTED_PROPERTY_CATEGORY_CODE_SEQ: Tag = Tag(0x0062, 0x0003);
const TAG_SEGMENTED_PROPERTY_TYPE_CODE_SEQ: Tag = Tag(0x0062, 0x000F);
const TAG_TRACKING_ID: Tag = Tag(0x0062, 0x0020);
const TAG_TRACKING_UID: Tag = Tag(0x0062, 0x0021);
const TAG_CONTENT_LABEL: Tag = Tag(0x0070, 0x0080);
const TAG_CONTENT_DESCRIPTION: Tag = Tag(0x0070, 0x0081);
const TAG_CONTENT_CREATORS_NAME: Tag = Tag(0x0070, 0x0084);
const TAG_SHARED_FUNCTIONAL_GROUPS_SEQ: Tag = Tag(0x5200, 0x9229);
const TAG_PER_FRAME_FUNCTIONAL_GROUPS_SEQ: Tag = Tag(0x5200, 0x9230);
const TAG_PLANE_POSITION_SEQ: Tag = Tag(0x0020, 0x9113);
const TAG_PLANE_ORIENTATION_SEQ: Tag = Tag(0x0020, 0x9116);
const TAG_PIXEL_MEASURES_SEQ: Tag = Tag(0x0028, 0x9110);
const TAG_DERIVATION_IMAGE_SEQ: Tag = Tag(0x0008, 0x9124);
const TAG_SOURCE_IMAGE_SEQ: Tag = Tag(0x0008, 0x2112);
const TAG_REFERENCED_SERIES_SEQ: Tag = Tag(0x0008, 0x1115);
const TAG_REFERENCED_INSTANCE_SEQ: Tag = Tag(0x0008, 0x114A);
const TAG_REFERENCED_SOP_CLASS_UID: Tag = Tag(0x0008, 0x1150);
const TAG_REFERENCED_SOP_INSTANCE_UID: Tag = Tag(0x0008, 0x1155);
const TAG_REFERENCED_FRAME_NUMBER: Tag = Tag(0x0008, 0x1160);
const TAG_CODE_VALUE: Tag = Tag(0x0008, 0x0100);
const TAG_CODING_SCHEME_DESIGNATOR: Tag = Tag(0x0008, 0x0102);
const TAG_CODE_MEANING: Tag = Tag(0x0008, 0x0104);

// ---------------------------------------------------------------------------
// IsiX MaskSegmentationExchange.swift port
// ---------------------------------------------------------------------------

/// Bradford-adapted D50 sRGB ↔ DICOM Recommended Display CIELab (`MaskCIELab`).
pub struct MaskCieLab;

impl MaskCieLab {
    const TO_XYZ: [[f64; 3]; 3] = [
        [0.4360747, 0.3850649, 0.1430804],
        [0.2225045, 0.7168786, 0.0606169],
        [0.0139322, 0.0971045, 0.7141733],
    ];
    const WHITE: [f64; 3] = [
        0.4360747 + 0.3850649 + 0.1430804,
        0.2225045 + 0.7168786 + 0.0606169,
        0.0139322 + 0.0971045 + 0.7141733,
    ];
    const TO_RGB: [[f64; 3]; 3] = [
        [3.1338561, -1.6168667, -0.4906146],
        [-0.9787684, 1.9161415, 0.0334540],
        [0.0719453, -0.2289914, 1.4052427],
    ];
    const EPSILON: f64 = 6.0 / 29.0;

    /// Converts sRGB components (`0.0..=1.0`) into DICOM scaled CIELab `[L*, a*, b*]` (`0..=65535`).
    pub fn dicom_value(red: f64, green: f64, blue: f64) -> [u16; 3] {
        let lin = [Self::expand(red), Self::expand(green), Self::expand(blue)];
        let dot = |row: [f64; 3], v: [f64; 3]| row[0] * v[0] + row[1] * v[1] + row[2] * v[2];
        let xyz = [
            dot(Self::TO_XYZ[0], lin) / Self::WHITE[0],
            dot(Self::TO_XYZ[1], lin) / Self::WHITE[1],
            dot(Self::TO_XYZ[2], lin) / Self::WHITE[2],
        ];
        let f = [
            Self::compress(xyz[0]),
            Self::compress(xyz[1]),
            Self::compress(xyz[2]),
        ];
        let lightness = 116.0 * f[1] - 16.0;
        let a = 500.0 * (f[0] - f[1]);
        let b = 200.0 * (f[1] - f[2]);
        [
            Self::scaled(lightness / 100.0),
            Self::scaled((a + 128.0) / 255.0),
            Self::scaled((b + 128.0) / 255.0),
        ]
    }

    /// Converts DICOM scaled CIELab (`len == 3`) back to sRGB `(0.0..=1.0)`.
    pub fn rgb(dicom_value: &[u16]) -> Option<[f64; 3]> {
        if dicom_value.len() != 3 {
            return None;
        }
        let lightness = dicom_value[0] as f64 * 100.0 / 65535.0;
        let a = dicom_value[1] as f64 * 255.0 / 65535.0 - 128.0;
        let b = dicom_value[2] as f64 * 255.0 / 65535.0 - 128.0;
        let fy = (lightness + 16.0) / 116.0;
        let xyz = [
            Self::inverse(fy + a / 500.0) * Self::WHITE[0],
            Self::inverse(fy) * Self::WHITE[1],
            Self::inverse(fy - b / 200.0) * Self::WHITE[2],
        ];
        let dot = |row: [f64; 3], v: [f64; 3]| row[0] * v[0] + row[1] * v[1] + row[2] * v[2];
        let lin = [
            dot(Self::TO_RGB[0], xyz),
            dot(Self::TO_RGB[1], xyz),
            dot(Self::TO_RGB[2], xyz),
        ];
        Some([Self::gamma(lin[0]), Self::gamma(lin[1]), Self::gamma(lin[2])])
    }

    fn expand(component: f64) -> f64 {
        let c = if component.is_finite() { component.clamp(0.0, 1.0) } else { 0.0 };
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }

    fn gamma(linear: f64) -> f64 {
        let c = linear.clamp(0.0, 1.0);
        if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
    }

    fn compress(t: f64) -> f64 {
        let e3 = Self::EPSILON * Self::EPSILON * Self::EPSILON;
        if t > e3 { t.cbrt() } else { t / (3.0 * Self::EPSILON * Self::EPSILON) + 4.0 / 29.0 }
    }

    fn inverse(f: f64) -> f64 {
        if f > Self::EPSILON {
            f * f * f
        } else {
            3.0 * Self::EPSILON * Self::EPSILON * (f - 4.0 / 29.0)
        }
    }

    fn scaled(unit: f64) -> u16 {
        (unit.clamp(0.0, 1.0) * 65535.0).round() as u16
    }
}

/// Coded terminology concept (`MaskCodedConcept`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskCodedConcept {
    pub value: String,
    pub scheme: String,
    pub meaning: String,
}

impl MaskCodedConcept {
    pub fn new(value: &str, scheme: &str, meaning: &str) -> Self {
        Self {
            value: value.to_string(),
            scheme: scheme.to_string(),
            meaning: meaning.to_string(),
        }
    }
}

/// Standard fallback codes matching IsiX `MaskSegmentCodes`.
pub struct MaskSegmentCodes;

impl MaskSegmentCodes {
    pub fn tissue() -> MaskCodedConcept {
        MaskCodedConcept::new("85756007", "SCT", "Tissue")
    }
    pub fn background_category() -> MaskCodedConcept {
        MaskCodedConcept::new("123037004", "SCT", "Anatomical Structure")
    }
    pub fn background_type() -> MaskCodedConcept {
        MaskCodedConcept::new("125040", "DCM", "Background")
    }
    pub fn artificial_intelligence() -> MaskCodedConcept {
        MaskCodedConcept::new("123110", "DCM", "Artificial Intelligence")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaskLabel {
    pub value: usize,
    pub name: String,
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub category: Option<MaskCodedConcept>,
    pub type_code: Option<MaskCodedConcept>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaskStoredPlane {
    U8(Vec<u8>),
    U16(Vec<u16>),
}

impl MaskStoredPlane {
    pub fn len(&self) -> usize {
        match self {
            Self::U8(v) => v.len(),
            Self::U16(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn value_at(&self, index: usize) -> usize {
        match self {
            Self::U8(v) => v[index] as usize,
            Self::U16(v) => v[index] as usize,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaskSegmentPlan {
    pub number: usize,
    pub label: MaskLabel,
    pub cielab: [u16; 3],
    pub category: MaskCodedConcept,
    pub type_code: MaskCodedConcept,
}

impl MaskSegmentPlan {
    pub fn segments(labels: &[MaskLabel]) -> Vec<Self> {
        let mut sorted: Vec<MaskLabel> = labels.iter().filter(|l| l.value > 0).cloned().collect();
        sorted.sort_by_key(|l| l.value);
        sorted
            .into_iter()
            .map(|label| {
                let cielab = MaskCieLab::dicom_value(label.red, label.green, label.blue);
                let category = label.category.clone().unwrap_or_else(MaskSegmentCodes::tissue);
                let type_code = label.type_code.clone().unwrap_or_else(MaskSegmentCodes::tissue);
                Self {
                    number: label.value,
                    label,
                    cielab,
                    category,
                    type_code,
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaskSegmentDescription {
    pub number: usize,
    pub name: String,
    pub cielab: Vec<u16>,
    pub category: Option<MaskCodedConcept>,
    pub type_code: Option<MaskCodedConcept>,
}

impl MaskSegmentDescription {
    pub fn to_label(&self) -> MaskLabel {
        let colour = MaskCieLab::rgb(&self.cielab).unwrap_or_else(|| Self::fallback_colour(self.number));
        let tissue = MaskSegmentCodes::tissue();
        let uncoded = self.category.as_ref() == Some(&tissue) && self.type_code.as_ref() == Some(&tissue);
        MaskLabel {
            value: self.number,
            name: if self.name.is_empty() {
                format!("Segment {}", self.number)
            } else {
                self.name.clone()
            },
            red: colour[0],
            green: colour[1],
            blue: colour[2],
            category: if uncoded { None } else { self.category.clone() },
            type_code: if uncoded { None } else { self.type_code.clone() },
        }
    }

    pub fn fallback_colour(number: usize) -> [f64; 3] {
        let hue = ((number as f64) * 0.618_033_988_75).fract() * 6.0;
        let x = 1.0 - ((hue % 2.0) - 1.0).abs();
        match hue as i32 {
            0 => [1.0, x, 0.0],
            1 => [x, 1.0, 0.0],
            2 => [0.0, 1.0, x],
            3 => [0.0, x, 1.0],
            4 => [x, 0.0, 1.0],
            _ => [1.0, 0.0, x],
        }
    }
}

/// One slice of a reference series for SEG frame matching (`MaskSourceSlice`).
#[derive(Debug, Clone, PartialEq)]
pub struct MaskSourceSlice {
    pub sop_instance_uid: Option<String>,
    pub sop_class_uid: Option<String>,
    pub frame_number: Option<usize>,
    pub origin: [f64; 3],
    pub orientation: [f64; 6],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaskFrameReference {
    pub sop_instance_uid: String,
    pub frame_numbers: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaskFramePlace {
    pub references: Vec<MaskFrameReference>,
    pub origin: Option<[f64; 3]>,
    pub orientation: Option<[f64; 6]>,
}

/// Matches each SEG frame to its source slice by SOP Instance UID (+ Frame Number),
/// falling back to 3D patient position & orientation (`MaskSliceMatcher`).
pub struct MaskSliceMatcher {
    pub slices: Vec<MaskSourceSlice>,
    by_instance: HashMap<String, Vec<usize>>,
}

impl MaskSliceMatcher {
    pub const POSITION_TOLERANCE: f64 = 0.05;
    pub const DIRECTION_TOLERANCE: f64 = 1e-3;

    pub fn new(slices: Vec<MaskSourceSlice>) -> Self {
        let mut by_instance: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, s) in slices.iter().enumerate() {
            if let Some(ref uid) = s.sop_instance_uid
                && !uid.is_empty()
            {
                by_instance.entry(uid.clone()).or_default().push(idx);
            }
        }
        Self { slices, by_instance }
    }

    pub fn slice_of(&self, frame: &MaskFramePlace) -> Option<usize> {
        let mut named = Vec::new();
        for r in &frame.references {
            if let Some(indices) = self.by_instance.get(&r.sop_instance_uid) {
                for &idx in indices {
                    let num = self.slices[idx].frame_number.unwrap_or(1);
                    if r.frame_numbers.is_empty() || r.frame_numbers.contains(&num) {
                        named.push(idx);
                    }
                }
            }
        }
        if named.len() == 1 {
            return Some(named[0]);
        }
        let origin = frame.origin?;
        let candidates: Vec<usize> = if named.is_empty() {
            (0..self.slices.len()).collect()
        } else {
            named
        };
        let mut best: Option<(usize, f64)> = None;
        for idx in candidates {
            let s = &self.slices[idx];
            if let Some(ori) = frame.orientation
                && !ori
                    .iter()
                    .zip(&s.orientation)
                    .all(|(a, b)| (a - b).abs() <= Self::DIRECTION_TOLERANCE)
            {
                continue;
            }
            let dx = s.origin[0] - origin[0];
            let dy = s.origin[1] - origin[1];
            let dz = s.origin[2] - origin[2];
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            if dist <= Self::POSITION_TOLERANCE && best.is_none_or(|(_, bd)| dist < bd) {
                best = Some((idx, dist));
            }
        }
        best.map(|(i, _)| i)
    }
}

/// Multi-layer non-overlapping segment placement (`MaskSegmentLayering`).
pub struct MaskSegmentLayering {
    pub columns: usize,
    pub rows: usize,
    pub slices: usize,
    pub maximum_layers: usize,
    pub is_wide: bool,
    pub overlapped: bool,
    layers: Vec<(Vec<u16>, Vec<usize>)>,
}

impl MaskSegmentLayering {
    pub fn new(
        columns: usize,
        rows: usize,
        slices: usize,
        largest_number: usize,
        maximum_layers: usize,
    ) -> Self {
        Self {
            columns,
            rows,
            slices,
            maximum_layers: maximum_layers.max(1),
            is_wide: largest_number > u8::MAX as usize,
            overlapped: false,
            layers: Vec::new(),
        }
    }

    pub fn fractional_threshold(maximum: usize) -> u8 {
        maximum.div_ceil(2).clamp(1, u8::MAX as usize) as u8
    }

    pub fn place(&mut self, segment: usize, frames: &[(usize, &[u8])], threshold: u8) -> usize {
        let plane = self.columns * self.rows;
        let valid: Vec<(usize, &[u8])> = frames
            .iter()
            .copied()
            .filter(|&(sl, px)| sl < self.slices && px.len() == plane)
            .collect();
        let target = self
            .layers
            .iter()
            .position(|(data, _)| !Self::overlaps(data, plane, segment, &valid, threshold));
        let index = match target {
            Some(i) => i,
            None if self.layers.len() < self.maximum_layers => {
                self.layers.push((vec![0u16; plane * self.slices], Vec::new()));
                self.layers.len() - 1
            }
            None => {
                self.overlapped = true;
                self.layers.len() - 1
            }
        };
        let (data, values) = &mut self.layers[index];
        let seg_u16 = segment.min(u16::MAX as usize) as u16;
        for &(sl, px) in &valid {
            let start = sl * plane;
            for (p, &val) in px.iter().enumerate() {
                if val >= threshold {
                    data[start + p] = seg_u16;
                }
            }
        }
        values.push(segment);
        index
    }

    fn overlaps(
        data: &[u16],
        plane: usize,
        number: usize,
        frames: &[(usize, &[u8])],
        threshold: u8,
    ) -> bool {
        let num = number.min(u16::MAX as usize) as u16;
        for &(sl, px) in frames {
            let start = sl * plane;
            for (p, &val) in px.iter().enumerate() {
                if val >= threshold {
                    let held = data[start + p];
                    if held != 0 && held != num {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn layers(&self) -> &[(Vec<u16>, Vec<usize>)] {
        &self.layers
    }

    /// Merges all layers into a single label volume (earlier layers preserved where non-zero,
    /// or last-wins when collapsed).
    pub fn flattened_labels(&self) -> Vec<u16> {
        let total = self.columns * self.rows * self.slices;
        let mut out = vec![0u16; total];
        for (data, _) in &self.layers {
            for (dst, &src) in out.iter_mut().zip(data) {
                if src != 0 {
                    *dst = src;
                }
            }
        }
        out
    }
}

/// Assembles LABELMAP planes while stripping background (`MaskLabelMapAssembly`).
pub struct MaskLabelMapAssembly {
    pub columns: usize,
    pub rows: usize,
    pub slices: usize,
    pub is_wide: bool,
    data: Vec<u16>,
}

impl MaskLabelMapAssembly {
    pub fn new(columns: usize, rows: usize, slices: usize, largest_number: usize) -> Self {
        Self {
            columns,
            rows,
            slices,
            is_wide: largest_number > u8::MAX as usize,
            data: vec![0u16; columns * rows * slices],
        }
    }

    pub fn place(&mut self, plane: &MaskStoredPlane, slice: usize, background: Option<usize>) -> bool {
        let count = self.columns * self.rows;
        if plane.len() != count || slice >= self.slices {
            return false;
        }
        let start = slice * count;
        for p in 0..count {
            let v = plane.value_at(p);
            if v == 0 || background == Some(v) {
                continue;
            }
            self.data[start + p] = v.min(u16::MAX as usize) as u16;
        }
        true
    }

    pub fn labels(&self) -> &[u16] {
        &self.data
    }
}

// ---------------------------------------------------------------------------
// DICOM SEG Codec (Writer & Reader via dicom-rs)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DicomSegKind {
    Binary,
    Fractional,
    LabelMap,
}

#[derive(Debug, Clone)]
pub struct DicomSegFrameData {
    pub segment_number: u16,
    pub place: MaskFramePlace,
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ParsedDicomSeg {
    pub sop_instance_uid: String,
    pub series_instance_uid: String,
    pub study_instance_uid: String,
    pub frame_of_reference_uid: String,
    pub content_label: String,
    pub kind: DicomSegKind,
    pub rows: usize,
    pub columns: usize,
    pub spacing: [f64; 3],
    pub max_fractional_value: u8,
    pub segments: Vec<MaskSegmentDescription>,
    pub frames: Vec<DicomSegFrameData>,
    /// Populated for LABELMAP segmentation objects (`rows * columns` u16 values per frame).
    pub labelmap_frames: Vec<(MaskFramePlace, MaskStoredPlane)>,
}

/// Packs 0/1 byte pixels into DICOM BINARY LSB-first bit-packed bytes.
pub fn pack_binary_bits(pixels: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; pixels.len().div_ceil(8)];
    for (i, &p) in pixels.iter().enumerate() {
        if p != 0 {
            out[i / 8] |= 1u8 << (i % 8);
        }
    }
    out
}

/// Unpacks DICOM BINARY LSB-first bit-packed bytes into `pixel_count` 0/1 bytes.
pub fn unpack_binary_bits(packed: &[u8], bit_offset: usize, pixel_count: usize) -> Vec<u8> {
    let mut out = vec![0u8; pixel_count];
    for (i, dst) in out.iter_mut().enumerate() {
        let bit_idx = bit_offset + i;
        let byte_idx = bit_idx / 8;
        if byte_idx < packed.len() && ((packed[byte_idx] >> (bit_idx % 8)) & 1) != 0 {
            *dst = 1;
        }
    }
    out
}

/// Source-series metadata used when exporting a DICOM SEG object so it attaches cleanly
/// to the patient, study, frame of reference, and source slices in any PACS/viewer.
#[derive(Debug, Clone)]
pub struct SegExportContext {
    pub patient_name: String,
    pub patient_id: String,
    pub study_instance_uid: String,
    pub series_instance_uid: String,
    pub frame_of_reference_uid: String,
    pub study_date: String,
    pub study_time: String,
    pub accession_number: String,
    pub spacing: [f64; 3],
    pub orientation: [f64; 6],
    pub slices: Vec<MaskSourceSlice>,
}

impl SegExportContext {
    /// Reads patient/study/slice UIDs and geometry from a `Series` on disk.
    pub fn from_series(series: &Series, spacing: [f64; 3]) -> Self {
        let mut ctx = Self {
            patient_name: String::new(),
            patient_id: String::new(),
            study_instance_uid: String::new(),
            series_instance_uid: series.uid.clone(),
            frame_of_reference_uid: String::new(),
            study_date: String::new(),
            study_time: String::new(),
            accession_number: String::new(),
            spacing,
            orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            slices: Vec::with_capacity(series.slices.len()),
        };
        for (idx, inst) in series.slices.iter().enumerate() {
            let mut sop_uid = None;
            let mut sop_class = None;
            let mut origin = [0.0, 0.0, idx as f64 * spacing[2]];
            let mut orientation = ctx.orientation;
            if let Ok(obj) = OpenFileOptions::new()
                .read_until(tags::PIXEL_DATA)
                .open_file(&inst.path)
            {
                if ctx.study_instance_uid.is_empty() {
                    ctx.patient_name = get_str(&obj, tags::PATIENT_NAME);
                    ctx.patient_id = get_str(&obj, tags::PATIENT_ID);
                    ctx.study_instance_uid = get_str(&obj, tags::STUDY_INSTANCE_UID);
                    ctx.frame_of_reference_uid = get_str(&obj, tags::FRAME_OF_REFERENCE_UID);
                    ctx.study_date = get_str(&obj, tags::STUDY_DATE);
                    ctx.study_time = get_str(&obj, tags::STUDY_TIME);
                    ctx.accession_number = get_str(&obj, tags::ACCESSION_NUMBER);
                }
                let s_uid = get_str(&obj, tags::SOP_INSTANCE_UID);
                if !s_uid.is_empty() {
                    sop_uid = Some(s_uid);
                }
                let c_uid = get_str(&obj, tags::SOP_CLASS_UID);
                if !c_uid.is_empty() {
                    sop_class = Some(c_uid);
                }
                if let Some(pos) = get_f64_vec(&obj, tags::IMAGE_POSITION_PATIENT)
                    && pos.len() >= 3
                {
                    origin = [pos[0], pos[1], pos[2]];
                }
                if let Some(ori) = get_f64_vec(&obj, tags::IMAGE_ORIENTATION_PATIENT)
                    && ori.len() >= 6
                {
                    orientation = [ori[0], ori[1], ori[2], ori[3], ori[4], ori[5]];
                    if idx == 0 {
                        ctx.orientation = orientation;
                    }
                }
            }
            ctx.slices.push(MaskSourceSlice {
                sop_instance_uid: sop_uid,
                sop_class_uid: sop_class,
                frame_number: (inst.frame > 0).then_some(inst.frame as usize + 1),
                origin,
                orientation,
            });
        }
        ctx
    }
}

/// Exports an `AnatomyOverlay` (e.g. TotalSegmentator or imported masks) as a standard
/// BINARY DICOM Segmentation Storage (`.dcm`) file.
pub fn export_anatomy_dicom_seg(
    ov: &AnatomyOverlay,
    ctx: &SegExportContext,
    out_path: &Path,
    content_label: &str,
) -> Result<()> {
    let plane_len = ov.width * ov.height;
    let labels: Vec<MaskLabel> = ov
        .structures
        .iter()
        .filter(|s| s.id > 0)
        .map(|s| MaskLabel {
            value: s.id as usize,
            name: s.name.clone(),
            red: s.color[0] as f64 / 255.0,
            green: s.color[1] as f64 / 255.0,
            blue: s.color[2] as f64 / 255.0,
            category: None,
            type_code: None,
        })
        .collect();
    let plans = MaskSegmentPlan::segments(&labels);
    if plans.is_empty() {
        bail!("No segmentation structures to export");
    }

    let mut frame_entries: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    for plan in &plans {
        let target_id = plan.number as u16;
        for z in 0..ov.depth {
            let start = z * plane_len;
            let slice_labels = &ov.labels[start..start + plane_len];
            if !slice_labels.contains(&target_id) {
                continue;
            }
            let bits: Vec<u8> = slice_labels
                .iter()
                .map(|&v| u8::from(v == target_id))
                .collect();
            frame_entries.push((plan.number, z, bits));
        }
    }
    if frame_entries.is_empty() {
        bail!("Segmentation overlay contains no non-empty slices");
    }

    write_binary_dicom_seg(
        ov.width,
        ov.height,
        &plans,
        &frame_entries,
        ctx,
        content_label,
        "AUTOMATIC",
        out_path,
    )
}

/// Exports painted `RoiBrushMask` ROIs (grouped by structure name across slices) as a standard
/// BINARY DICOM Segmentation Storage (`.dcm`) file.
pub fn export_brush_masks_dicom_seg(
    width: usize,
    height: usize,
    slice_masks: &[(usize, String, [u8; 3], RoiBrushMask)],
    ctx: &SegExportContext,
    out_path: &Path,
) -> Result<()> {
    if slice_masks.is_empty() {
        bail!("No painted Brush ROIs to export as DICOM SEG");
    }
    let plane_len = width * height;
    type BrushGroup = ([u8; 3], BTreeMap<usize, Vec<u8>>);
    let mut groups: BTreeMap<String, BrushGroup> = BTreeMap::new();
    for (slice_idx, name, color, mask) in slice_masks {
        if mask.is_empty() {
            continue;
        }
        let key = if name.trim().is_empty() {
            "Brush".to_string()
        } else {
            name.trim().to_string()
        };
        let entry = groups.entry(key).or_insert_with(|| (*color, BTreeMap::new()));
        let buf = entry.1.entry(*slice_idx).or_insert_with(|| vec![0u8; plane_len]);
        for (row, x0, x1) in mask.horizontal_runs() {
            if row >= 0 && (row as usize) < height {
                let lo = x0.max(0).min(width as i32) as usize;
                let hi = x1.max(0).min(width as i32) as usize;
                for x in lo..hi {
                    buf[row as usize * width + x] = 1;
                }
            }
        }
    }
    if groups.is_empty() {
        bail!("All painted Brush ROIs are empty");
    }

    let mut labels = Vec::with_capacity(groups.len());
    let mut frame_entries = Vec::new();
    for (idx, (name, (col, slices))) in groups.into_iter().enumerate() {
        let seg_num = idx + 1;
        labels.push(MaskLabel {
            value: seg_num,
            name,
            red: col[0] as f64 / 255.0,
            green: col[1] as f64 / 255.0,
            blue: col[2] as f64 / 255.0,
            category: None,
            type_code: None,
        });
        for (sl, px) in slices {
            if px.iter().any(|&b| b != 0) {
                frame_entries.push((seg_num, sl, px));
            }
        }
    }
    let plans = MaskSegmentPlan::segments(&labels);
    write_binary_dicom_seg(
        width,
        height,
        &plans,
        &frame_entries,
        ctx,
        "BRUSH_SEG",
        "MANUAL",
        out_path,
    )
}

#[allow(clippy::too_many_arguments)]
fn write_binary_dicom_seg(
    columns: usize,
    rows: usize,
    plans: &[MaskSegmentPlan],
    frame_entries: &[(usize, usize, Vec<u8>)],
    ctx: &SegExportContext,
    content_label: &str,
    algorithm_type: &str,
    out_path: &Path,
) -> Result<()> {
    let sop_uid = crate::sr_write::new_uid();
    let seg_series_uid = crate::sr_write::new_uid();
    let study_uid = if ctx.study_instance_uid.is_empty() {
        crate::sr_write::new_uid()
    } else {
        ctx.study_instance_uid.clone()
    };
    let for_uid = if ctx.frame_of_reference_uid.is_empty() {
        crate::sr_write::new_uid()
    } else {
        ctx.frame_of_reference_uid.clone()
    };
    let (date, time) = crate::sr_write::dicom_now();

    let mut obj = InMemDicomObject::new_empty();
    put_str(&mut obj, tags::SPECIFIC_CHARACTER_SET, VR::CS, "ISO_IR 192");
    put_str(&mut obj, tags::IMAGE_TYPE, VR::CS, r"DERIVED\PRIMARY");
    put_str(&mut obj, tags::SOP_CLASS_UID, VR::UI, SEGMENTATION_STORAGE_UID);
    put_str(&mut obj, tags::SOP_INSTANCE_UID, VR::UI, &sop_uid);
    put_str(
        &mut obj,
        tags::STUDY_DATE,
        VR::DA,
        if ctx.study_date.is_empty() { &date } else { &ctx.study_date },
    );
    put_str(
        &mut obj,
        tags::STUDY_TIME,
        VR::TM,
        if ctx.study_time.is_empty() { &time } else { &ctx.study_time },
    );
    put_str(&mut obj, tags::CONTENT_DATE, VR::DA, &date);
    put_str(&mut obj, tags::CONTENT_TIME, VR::TM, &time);
    put_str(&mut obj, tags::ACCESSION_NUMBER, VR::SH, &ctx.accession_number);
    put_str(&mut obj, tags::MODALITY, VR::CS, "SEG");
    put_str(&mut obj, tags::MANUFACTURER, VR::LO, "SekhmetX");
    put_str(&mut obj, tags::MANUFACTURER_MODEL_NAME, VR::LO, "SekhmetX");
    put_str(&mut obj, tags::SOFTWARE_VERSIONS, VR::LO, env!("CARGO_PKG_VERSION"));
    put_str(&mut obj, tags::PATIENT_NAME, VR::PN, &ctx.patient_name);
    put_str(&mut obj, tags::PATIENT_ID, VR::LO, &ctx.patient_id);
    put_str(&mut obj, tags::STUDY_INSTANCE_UID, VR::UI, &study_uid);
    put_str(&mut obj, tags::SERIES_INSTANCE_UID, VR::UI, &seg_series_uid);
    put_str(&mut obj, tags::FRAME_OF_REFERENCE_UID, VR::UI, &for_uid);
    put_str(&mut obj, tags::SERIES_DESCRIPTION, VR::LO, "Segmentation");
    put_str(&mut obj, tags::SERIES_NUMBER, VR::IS, "901");
    put_str(&mut obj, tags::INSTANCE_NUMBER, VR::IS, "1");
    put_str(&mut obj, TAG_CONTENT_LABEL, VR::CS, &sanitize_cs(content_label));
    put_str(&mut obj, TAG_CONTENT_DESCRIPTION, VR::LO, "SekhmetX Segmentation");
    put_str(&mut obj, TAG_CONTENT_CREATORS_NAME, VR::PN, "SekhmetX");
    put_str(&mut obj, TAG_SEGMENTATION_TYPE, VR::CS, "BINARY");

    // Image Pixel module for BINARY DICOM SEG
    put_u16(&mut obj, tags::SAMPLES_PER_PIXEL, 1);
    put_str(&mut obj, tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2");
    put_str(&mut obj, tags::NUMBER_OF_FRAMES, VR::IS, &frame_entries.len().to_string());
    put_u16(&mut obj, tags::ROWS, rows as u16);
    put_u16(&mut obj, tags::COLUMNS, columns as u16);
    put_u16(&mut obj, tags::BITS_ALLOCATED, 1);
    put_u16(&mut obj, tags::BITS_STORED, 1);
    put_u16(&mut obj, tags::HIGH_BIT, 0);
    put_u16(&mut obj, tags::PIXEL_REPRESENTATION, 0);
    put_str(&mut obj, tags::LOSSY_IMAGE_COMPRESSION, VR::CS, "00");

    // ReferencedSeriesSequence (PS 3.3 C.12.2)
    if !ctx.series_instance_uid.is_empty() {
        let mut inst_items = Vec::new();
        let mut seen_uids = std::collections::HashSet::new();
        for sl in &ctx.slices {
            if let Some(ref uid) = sl.sop_instance_uid
                && seen_uids.insert(uid.clone())
            {
                let mut item = InMemDicomObject::new_empty();
                let cls = sl
                    .sop_class_uid
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("1.2.840.10008.5.1.4.1.1.2");
                put_str(&mut item, TAG_REFERENCED_SOP_CLASS_UID, VR::UI, cls);
                put_str(&mut item, TAG_REFERENCED_SOP_INSTANCE_UID, VR::UI, uid);
                inst_items.push(item);
            }
        }
        if !inst_items.is_empty() {
            let mut series_item = InMemDicomObject::new_empty();
            put_str(&mut series_item, tags::SERIES_INSTANCE_UID, VR::UI, &ctx.series_instance_uid);
            series_item.put(seq(TAG_REFERENCED_INSTANCE_SEQ, inst_items));
            obj.put(seq(TAG_REFERENCED_SERIES_SEQ, vec![series_item]));
        }
    }

    // SegmentSequence (0062,0002)
    let mut seg_items = Vec::with_capacity(plans.len());
    for plan in plans {
        let mut item = InMemDicomObject::new_empty();
        put_u16(&mut item, TAG_SEGMENT_NUMBER, plan.number as u16);
        put_str(&mut item, TAG_SEGMENT_LABEL, VR::LO, &plan.label.name);
        put_str(&mut item, TAG_SEGMENT_ALGORITHM_TYPE, VR::CS, algorithm_type);
        if algorithm_type != "MANUAL" {
            put_str(&mut item, TAG_SEGMENT_ALGORITHM_NAME, VR::LO, "SekhmetX");
        }
        item.put(seq(
            TAG_SEGMENTED_PROPERTY_CATEGORY_CODE_SEQ,
            vec![code_item(&plan.category)],
        ));
        item.put(seq(
            TAG_SEGMENTED_PROPERTY_TYPE_CODE_SEQ,
            vec![code_item(&plan.type_code)],
        ));
        item.put(DataElement::new(
            TAG_RECOMMENDED_DISPLAY_CIELAB_VALUE,
            VR::US,
            PrimitiveValue::U16(plan.cielab.to_vec().into()),
        ));
        put_str(&mut item, TAG_TRACKING_ID, VR::UT, &plan.label.name);
        put_str(&mut item, TAG_TRACKING_UID, VR::UI, &crate::sr_write::new_uid());
        seg_items.push(item);
    }
    obj.put(seq(TAG_SEGMENT_SEQUENCE, seg_items));

    // SharedFunctionalGroupsSequence (5200,9229)
    let mut shared_item = InMemDicomObject::new_empty();
    {
        let mut ori_item = InMemDicomObject::new_empty();
        let ori_str = ctx
            .orientation
            .iter()
            .map(|v| format!("{v:.6}"))
            .collect::<Vec<_>>()
            .join("\\");
        put_str(&mut ori_item, tags::IMAGE_ORIENTATION_PATIENT, VR::DS, &ori_str);
        shared_item.put(seq(TAG_PLANE_ORIENTATION_SEQ, vec![ori_item]));

        let mut pm_item = InMemDicomObject::new_empty();
        put_str(
            &mut pm_item,
            tags::PIXEL_SPACING,
            VR::DS,
            &format!("{:.6}\\{:.6}", ctx.spacing[1], ctx.spacing[0]),
        );
        put_str(&mut pm_item, tags::SLICE_THICKNESS, VR::DS, &format!("{:.6}", ctx.spacing[2]));
        shared_item.put(seq(TAG_PIXEL_MEASURES_SEQ, vec![pm_item]));
    }
    obj.put(seq(TAG_SHARED_FUNCTIONAL_GROUPS_SEQ, vec![shared_item]));

    // PerFrameFunctionalGroupsSequence (5200,9230) & concatenated bit-packed PixelData
    let mut per_frame_items = Vec::with_capacity(frame_entries.len());
    let mut all_pixels = Vec::with_capacity(frame_entries.len() * rows * columns);
    for (seg_num, slice_idx, bits) in frame_entries {
        all_pixels.extend_from_slice(bits);
        let mut fg = InMemDicomObject::new_empty();

        // SegmentIdentificationSequence
        let mut sid = InMemDicomObject::new_empty();
        put_u16(&mut sid, TAG_REFERENCED_SEGMENT_NUMBER, *seg_num as u16);
        fg.put(seq(TAG_SEGMENT_IDENTIFICATION_SEQUENCE, vec![sid]));

        // PlanePositionSequence
        let origin = ctx
            .slices
            .get(*slice_idx)
            .map(|s| s.origin)
            .unwrap_or([0.0, 0.0, *slice_idx as f64 * ctx.spacing[2]]);
        let mut pos_item = InMemDicomObject::new_empty();
        put_str(
            &mut pos_item,
            tags::IMAGE_POSITION_PATIENT,
            VR::DS,
            &format!("{:.6}\\{:.6}\\{:.6}", origin[0], origin[1], origin[2]),
        );
        fg.put(seq(TAG_PLANE_POSITION_SEQ, vec![pos_item]));

        // DerivationImageSequence -> SourceImageSequence
        if let Some(src) = ctx.slices.get(*slice_idx)
            && let Some(ref src_uid) = src.sop_instance_uid
        {
            let mut src_item = InMemDicomObject::new_empty();
            let cls = src
                .sop_class_uid
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("1.2.840.10008.5.1.4.1.1.2");
            put_str(&mut src_item, TAG_REFERENCED_SOP_CLASS_UID, VR::UI, cls);
            put_str(&mut src_item, TAG_REFERENCED_SOP_INSTANCE_UID, VR::UI, src_uid);
            if let Some(fnum) = src.frame_number {
                put_str(&mut src_item, TAG_REFERENCED_FRAME_NUMBER, VR::IS, &fnum.to_string());
            }
            let mut deriv = InMemDicomObject::new_empty();
            deriv.put(seq(TAG_SOURCE_IMAGE_SEQ, vec![src_item]));
            fg.put(seq(TAG_DERIVATION_IMAGE_SEQ, vec![deriv]));
        }
        per_frame_items.push(fg);
    }
    obj.put(seq(TAG_PER_FRAME_FUNCTIONAL_GROUPS_SEQ, per_frame_items));

    let mut packed = pack_binary_bits(&all_pixels);
    if !packed.len().is_multiple_of(2) {
        packed.push(0);
    }
    obj.put(DataElement::new(
        tags::PIXEL_DATA,
        VR::OB,
        PrimitiveValue::U8(packed.into()),
    ));

    let file_obj = obj
        .with_meta(
            FileMetaTableBuilder::new()
                .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                .media_storage_sop_class_uid(SEGMENTATION_STORAGE_UID)
                .media_storage_sop_instance_uid(&sop_uid)
                .implementation_class_uid("2.25.20260405000001")
                .implementation_version_name("SEKHMETX"),
        )
        .context("Failed to build DICOM SEG file meta table")?;

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    file_obj
        .write_to_file(out_path)
        .with_context(|| format!("Failed to write DICOM SEG to {}", out_path.display()))?;
    Ok(())
}

/// Reads a DICOM Segmentation Storage (BINARY, FRACTIONAL, or LABELMAP) file.
pub fn read_dicom_seg(path: &Path) -> Result<ParsedDicomSeg> {
    let obj = OpenFileOptions::new()
        .open_file(path)
        .with_context(|| format!("Failed to open DICOM SEG {}", path.display()))?;
    let sop_class = get_str(&obj, tags::SOP_CLASS_UID);
    let modality = get_str(&obj, tags::MODALITY);
    let is_seg = sop_class == SEGMENTATION_STORAGE_UID
        || sop_class == LABEL_MAP_SEGMENTATION_STORAGE_UID
        || modality.eq_ignore_ascii_case("SEG");
    if !is_seg {
        bail!("File is not a DICOM Segmentation object (SOP Class: {sop_class}, Modality: {modality})");
    }

    let seg_type_str = get_str(&obj, TAG_SEGMENTATION_TYPE).to_ascii_uppercase();
    let kind = if sop_class == LABEL_MAP_SEGMENTATION_STORAGE_UID || seg_type_str == "LABELMAP" {
        DicomSegKind::LabelMap
    } else if seg_type_str == "FRACTIONAL" {
        DicomSegKind::Fractional
    } else {
        DicomSegKind::Binary
    };

    let rows = obj.element(tags::ROWS).ok().and_then(|e| e.to_int::<usize>().ok()).unwrap_or(0);
    let columns = obj.element(tags::COLUMNS).ok().and_then(|e| e.to_int::<usize>().ok()).unwrap_or(0);
    let num_frames = obj
        .element(tags::NUMBER_OF_FRAMES)
        .ok()
        .and_then(|e| e.to_int::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let bits_allocated = obj
        .element(tags::BITS_ALLOCATED)
        .ok()
        .and_then(|e| e.to_int::<u16>().ok())
        .unwrap_or(if kind == DicomSegKind::Binary { 1 } else { 8 });
    let max_fractional_value = obj
        .element(TAG_MAXIMUM_FRACTIONAL_VALUE)
        .ok()
        .and_then(|e| e.to_int::<u16>().ok())
        .unwrap_or(255)
        .clamp(1, 255) as u8;

    if rows == 0 || columns == 0 {
        bail!("DICOM SEG has invalid dimensions ({columns}x{rows})");
    }

    // Parse SegmentSequence
    let mut segments = Vec::new();
    if let Ok(seg_seq) = obj.element(TAG_SEGMENT_SEQUENCE)
        && let Some(items) = seg_seq.items()
    {
        for item in items {
            let number = item
                .element(TAG_SEGMENT_NUMBER)
                .ok()
                .and_then(|e| e.to_int::<usize>().ok())
                .unwrap_or(segments.len() + 1);
            let name = get_str(item, TAG_SEGMENT_LABEL);
            let cielab = item
                .element(TAG_RECOMMENDED_DISPLAY_CIELAB_VALUE)
                .ok()
                .and_then(|e| e.to_multi_int::<u16>().ok())
                .unwrap_or_default();
            let category = read_first_code(item, TAG_SEGMENTED_PROPERTY_CATEGORY_CODE_SEQ);
            let type_code = read_first_code(item, TAG_SEGMENTED_PROPERTY_TYPE_CODE_SEQ);
            segments.push(MaskSegmentDescription {
                number,
                name,
                cielab,
                category,
                type_code,
            });
        }
    }

    // Parse SharedFunctionalGroupsSequence defaults
    let mut shared_orientation: Option<[f64; 6]> = None;
    let mut spacing = [1.0, 1.0, 1.0];
    if let Ok(shared_el) = obj.element(TAG_SHARED_FUNCTIONAL_GROUPS_SEQ)
        && let Some(first) = shared_el.items().and_then(|s| s.first())
    {
        if let Some(ori) = read_seq_f64_vec(first, TAG_PLANE_ORIENTATION_SEQ, tags::IMAGE_ORIENTATION_PATIENT)
            && ori.len() >= 6
        {
            shared_orientation = Some([ori[0], ori[1], ori[2], ori[3], ori[4], ori[5]]);
        }
        if let Some(ps) = read_seq_f64_vec(first, TAG_PIXEL_MEASURES_SEQ, tags::PIXEL_SPACING)
            && ps.len() >= 2
        {
            spacing[0] = ps[1];
            spacing[1] = ps[0];
        }
        if let Some(st) = read_seq_f64_vec(first, TAG_PIXEL_MEASURES_SEQ, tags::SLICE_THICKNESS)
            && let Some(&dz) = st.first()
            && dz > 0.0
        {
            spacing[2] = dz;
        }
    }

    // Parse PerFrameFunctionalGroupsSequence
    let mut frame_meta: Vec<(u16, MaskFramePlace)> = Vec::with_capacity(num_frames);
    if let Ok(pfg) = obj.element(TAG_PER_FRAME_FUNCTIONAL_GROUPS_SEQ)
        && let Some(items) = pfg.items()
    {
        for item in items {
            let seg_num = item
                .element(TAG_SEGMENT_IDENTIFICATION_SEQUENCE)
                .ok()
                .and_then(|e| e.items())
                .and_then(|s| s.first())
                .and_then(|si| si.element(TAG_REFERENCED_SEGMENT_NUMBER).ok())
                .and_then(|e| e.to_int::<u16>().ok())
                .unwrap_or(1);
            let origin = read_seq_f64_vec(item, TAG_PLANE_POSITION_SEQ, tags::IMAGE_POSITION_PATIENT)
                .and_then(|v| (v.len() >= 3).then(|| [v[0], v[1], v[2]]));
            let orientation = read_seq_f64_vec(item, TAG_PLANE_ORIENTATION_SEQ, tags::IMAGE_ORIENTATION_PATIENT)
                .and_then(|v| (v.len() >= 6).then(|| [v[0], v[1], v[2], v[3], v[4], v[5]]))
                .or(shared_orientation);
            let mut refs = Vec::new();
            if let Ok(deriv_el) = item.element(TAG_DERIVATION_IMAGE_SEQ)
                && let Some(derivs) = deriv_el.items()
            {
                for d in derivs {
                    if let Ok(src_el) = d.element(TAG_SOURCE_IMAGE_SEQ)
                        && let Some(srcs) = src_el.items()
                    {
                        for s in srcs {
                            let uid = get_str(s, TAG_REFERENCED_SOP_INSTANCE_UID);
                            if !uid.is_empty() {
                                let fnums = s
                                    .element(TAG_REFERENCED_FRAME_NUMBER)
                                    .ok()
                                    .and_then(|e| e.to_multi_int::<usize>().ok())
                                    .unwrap_or_default();
                                refs.push(MaskFrameReference {
                                    sop_instance_uid: uid,
                                    frame_numbers: fnums,
                                });
                            }
                        }
                    }
                }
            }
            frame_meta.push((
                seg_num,
                MaskFramePlace {
                    references: refs,
                    origin,
                    orientation,
                },
            ));
        }
    }
    while frame_meta.len() < num_frames {
        frame_meta.push((
            1,
            MaskFramePlace {
                references: Vec::new(),
                origin: None,
                orientation: shared_orientation,
            },
        ));
    }

    // Extract raw PixelData bytes (uncompressed or decoded)
    let raw_bytes: Vec<u8> = obj
        .element(tags::PIXEL_DATA)
        .context("DICOM SEG is missing PixelData")?
        .to_bytes()
        .context("Failed to read DICOM SEG PixelData bytes")?
        .into_owned();

    let plane_px = rows * columns;
    let mut frames = Vec::new();
    let mut labelmap_frames = Vec::new();

    match kind {
        DicomSegKind::Binary => {
            if bits_allocated == 1 {
                let needed_bytes = (num_frames * plane_px).div_ceil(8);
                if raw_bytes.len() < needed_bytes {
                    bail!(
                        "Truncated BINARY DICOM SEG pixel data ({} bytes, expected at least {})",
                        raw_bytes.len(),
                        needed_bytes
                    );
                }
                for (i, (seg_num, place)) in frame_meta.into_iter().take(num_frames).enumerate() {
                    let pixels = unpack_binary_bits(&raw_bytes, i * plane_px, plane_px);
                    frames.push(DicomSegFrameData {
                        segment_number: seg_num,
                        place,
                        pixels,
                    });
                }
            } else {
                let needed = num_frames * plane_px;
                if raw_bytes.len() < needed {
                    bail!("Truncated 8-bit BINARY DICOM SEG pixel data");
                }
                for (i, (seg_num, place)) in frame_meta.into_iter().take(num_frames).enumerate() {
                    let pixels = raw_bytes[i * plane_px..(i + 1) * plane_px]
                        .iter()
                        .map(|&v| u8::from(v != 0))
                        .collect();
                    frames.push(DicomSegFrameData {
                        segment_number: seg_num,
                        place,
                        pixels,
                    });
                }
            }
        }
        DicomSegKind::Fractional => {
            let needed = num_frames * plane_px;
            if raw_bytes.len() < needed {
                bail!("Truncated FRACTIONAL DICOM SEG pixel data");
            }
            for (i, (seg_num, place)) in frame_meta.into_iter().take(num_frames).enumerate() {
                let pixels = raw_bytes[i * plane_px..(i + 1) * plane_px].to_vec();
                frames.push(DicomSegFrameData {
                    segment_number: seg_num,
                    place,
                    pixels,
                });
            }
        }
        DicomSegKind::LabelMap => {
            let bytes_per_px = if bits_allocated > 8 { 2 } else { 1 };
            let needed = num_frames * plane_px * bytes_per_px;
            if raw_bytes.len() < needed {
                bail!("Truncated LABELMAP DICOM SEG pixel data");
            }
            for (i, (_, place)) in frame_meta.into_iter().take(num_frames).enumerate() {
                let start = i * plane_px * bytes_per_px;
                let end = start + plane_px * bytes_per_px;
                let plane = if bytes_per_px == 2 {
                    let (chunks, _) = raw_bytes[start..end].as_chunks::<2>();
                    MaskStoredPlane::U16(chunks.iter().map(|&c| u16::from_le_bytes(c)).collect())
                } else {
                    MaskStoredPlane::U8(raw_bytes[start..end].to_vec())
                };
                labelmap_frames.push((place, plane));
            }
        }
    }

    Ok(ParsedDicomSeg {
        sop_instance_uid: get_str(&obj, tags::SOP_INSTANCE_UID),
        series_instance_uid: get_str(&obj, tags::SERIES_INSTANCE_UID),
        study_instance_uid: get_str(&obj, tags::STUDY_INSTANCE_UID),
        frame_of_reference_uid: get_str(&obj, tags::FRAME_OF_REFERENCE_UID),
        content_label: get_str(&obj, TAG_CONTENT_LABEL),
        kind,
        rows,
        columns,
        spacing,
        max_fractional_value,
        segments,
        frames,
        labelmap_frames,
    })
}

/// Loads a DICOM SEG `.dcm` file and aligns it onto `series` (matching source slices by
/// SOP Instance UID / Frame Number or 3D LPS position), returning an `AnatomyOverlay`
/// with per-segment sRGB colours and exact `cm³` volumes.
pub fn load_dicom_seg_overlay(
    path: &Path,
    series_key: (usize, usize),
    series: Option<&Series>,
    volume_spacing: [f64; 3],
) -> Result<AnatomyOverlay> {
    let seg = read_dicom_seg(path)?;
    let source_slices = series
        .map(|s| SegExportContext::from_series(s, volume_spacing).slices)
        .unwrap_or_default();
    let matcher = MaskSliceMatcher::new(source_slices.clone());

    let depth = if !source_slices.is_empty() {
        source_slices.len()
    } else if seg.kind == DicomSegKind::LabelMap {
        seg.labelmap_frames.len().max(1)
    } else {
        // Count unique z positions or frames per segment
        let mut by_seg: HashMap<u16, usize> = HashMap::new();
        for f in &seg.frames {
            *by_seg.entry(f.segment_number).or_insert(0) += 1;
        }
        by_seg.values().copied().max().unwrap_or(1).max(1)
    };

    let largest_num = seg
        .segments
        .iter()
        .map(|s| s.number)
        .max()
        .unwrap_or(1)
        .max(1);

    let labels: Vec<u16> = match seg.kind {
        DicomSegKind::LabelMap => {
            let mut asm = MaskLabelMapAssembly::new(seg.columns, seg.rows, depth, largest_num);
            for (idx, (place, plane)) in seg.labelmap_frames.iter().enumerate() {
                let target_slice = if !source_slices.is_empty() {
                    matcher.slice_of(place).unwrap_or(idx.min(depth - 1))
                } else {
                    idx.min(depth - 1)
                };
                asm.place(plane, target_slice, None);
            }
            asm.labels().to_vec()
        }
        DicomSegKind::Binary | DicomSegKind::Fractional => {
            let threshold = if seg.kind == DicomSegKind::Fractional {
                MaskSegmentLayering::fractional_threshold(seg.max_fractional_value as usize)
            } else {
                1
            };
            let mut by_seg: BTreeMap<usize, Vec<(usize, &[u8])>> = BTreeMap::new();
            let mut seg_frame_counter: HashMap<u16, usize> = HashMap::new();
            for f in &seg.frames {
                let fallback_idx = {
                    let c = seg_frame_counter.entry(f.segment_number).or_insert(0);
                    let cur = *c;
                    *c += 1;
                    cur.min(depth - 1)
                };
                let slice_idx = if !source_slices.is_empty() {
                    matcher.slice_of(&f.place).unwrap_or(fallback_idx)
                } else {
                    fallback_idx
                };
                by_seg
                    .entry(f.segment_number as usize)
                    .or_default()
                    .push((slice_idx, f.pixels.as_slice()));
            }
            let mut layering =
                MaskSegmentLayering::new(seg.columns, seg.rows, depth, largest_num, 8);
            for (seg_num, frames) in by_seg {
                layering.place(seg_num, &frames, threshold);
            }
            layering.flattened_labels()
        }
    };

    let mut counts: HashMap<u16, usize> = HashMap::new();
    for &id in &labels {
        if id != 0 {
            *counts.entry(id).or_insert(0) += 1;
        }
    }
    let voxel_cm3 = (volume_spacing[0] * volume_spacing[1] * volume_spacing[2]) / 1000.0;
    let mut desc_map: HashMap<usize, &MaskSegmentDescription> = HashMap::new();
    for s in &seg.segments {
        desc_map.insert(s.number, s);
    }

    let mut ids: Vec<u16> = counts.keys().copied().collect();
    ids.sort_unstable();
    let structures: Vec<AnatomyStructure> = ids
        .into_iter()
        .map(|id| {
            let lbl = desc_map
                .get(&(id as usize))
                .map(|d| d.to_label())
                .unwrap_or_else(|| {
                    let c = MaskSegmentDescription::fallback_colour(id as usize);
                    MaskLabel {
                        value: id as usize,
                        name: format!("Segment {id}"),
                        red: c[0],
                        green: c[1],
                        blue: c[2],
                        category: None,
                        type_code: None,
                    }
                });
            let vox = *counts.get(&id).unwrap_or(&0);
            AnatomyStructure {
                id,
                name: lbl.name,
                color: [
                    (lbl.red.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (lbl.green.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (lbl.blue.clamp(0.0, 1.0) * 255.0).round() as u8,
                ],
                visible: true,
                volume_cm3: vox as f64 * voxel_cm3,
            }
        })
        .collect();

    if structures.is_empty() {
        return Err(anyhow!("DICOM SEG contains no non-empty segments"));
    }

    Ok(AnatomyOverlay {
        series_key,
        width: seg.columns,
        height: seg.rows,
        depth,
        lps_to_ijk: None,
        labels,
        structures,
    })
}

// ---------------------------------------------------------------------------
// Small DICOM element helpers
// ---------------------------------------------------------------------------

fn put_str(obj: &mut InMemDicomObject, tag: Tag, vr: VR, value: &str) {
    obj.put(DataElement::new(tag, vr, PrimitiveValue::from(value)));
}

fn put_u16(obj: &mut InMemDicomObject, tag: Tag, value: u16) {
    obj.put(DataElement::new(tag, VR::US, PrimitiveValue::from(value)));
}

fn seq(tag: Tag, items: Vec<InMemDicomObject>) -> DataElement<InMemDicomObject> {
    DataElement::new(
        tag,
        VR::SQ,
        Value::Sequence(DataSetSequence::new(items, Length::UNDEFINED)),
    )
}

fn code_item(c: &MaskCodedConcept) -> InMemDicomObject {
    let mut item = InMemDicomObject::new_empty();
    put_str(&mut item, TAG_CODE_VALUE, VR::SH, &c.value);
    put_str(&mut item, TAG_CODING_SCHEME_DESIGNATOR, VR::SH, &c.scheme);
    put_str(&mut item, TAG_CODE_MEANING, VR::LO, &c.meaning);
    item
}

fn get_str(obj: &InMemDicomObject, tag: Tag) -> String {
    obj.element(tag)
        .ok()
        .and_then(|e| e.to_str().ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn get_f64_vec(obj: &InMemDicomObject, tag: Tag) -> Option<Vec<f64>> {
    obj.element(tag).ok()?.to_multi_float64().ok()
}

fn read_seq_f64_vec(obj: &InMemDicomObject, seq_tag: Tag, item_tag: Tag) -> Option<Vec<f64>> {
    let first = obj.element(seq_tag).ok()?.items()?.first()?;
    get_f64_vec(first, item_tag)
}

fn read_first_code(obj: &InMemDicomObject, seq_tag: Tag) -> Option<MaskCodedConcept> {
    let first = obj.element(seq_tag).ok()?.items()?.first()?;
    let value = get_str(first, TAG_CODE_VALUE);
    if value.is_empty() {
        return None;
    }
    Some(MaskCodedConcept {
        value,
        scheme: get_str(first, TAG_CODING_SCHEME_DESIGNATOR),
        meaning: get_str(first, TAG_CODE_MEANING),
    })
}

fn sanitize_cs(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == ' ' {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .take(16)
        .collect();
    if cleaned.trim().is_empty() {
        "SEGMENTATION".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AXIAL: [f64; 6] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

    #[test]
    fn cielab_round_trip_matches_isix_tests() {
        for (r, g, b) in [
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, 0.0, 1.0),
            (0.5, 0.25, 0.75),
            (1.0, 1.0, 1.0),
            (0.0, 0.0, 0.0),
            (0.2, 0.8, 0.4),
        ] {
            let lab = MaskCieLab::dicom_value(r, g, b);
            let back = MaskCieLab::rgb(&lab).expect("valid CIELab triplet");
            assert!((back[0] - r).abs() < 1e-3 && (back[1] - g).abs() < 1e-3 && (back[2] - b).abs() < 1e-3);
        }
        assert_eq!(MaskCieLab::dicom_value(1.0, 1.0, 1.0), [65535, 32896, 32896]);
        assert_eq!(MaskCieLab::dicom_value(0.0, 0.0, 0.0)[0], 0);
        assert_eq!(MaskCieLab::rgb(&[1, 2]), None);
    }

    #[test]
    fn segment_plan_and_description_match_isix_tests() {
        let liver = MaskCodedConcept::new("10200004", "SCT", "Liver");
        let labels = vec![
            MaskLabel {
                value: 7,
                name: "liver".into(),
                red: 1.0,
                green: 0.0,
                blue: 0.0,
                category: None,
                type_code: Some(liver.clone()),
            },
            MaskLabel {
                value: 2,
                name: "lesion".into(),
                red: 0.0,
                green: 1.0,
                blue: 0.0,
                category: None,
                type_code: None,
            },
        ];
        let segs = MaskSegmentPlan::segments(&labels);
        assert_eq!(segs.iter().map(|s| s.number).collect::<Vec<_>>(), vec![2, 7]);
        assert_eq!(segs[0].category, MaskSegmentCodes::tissue());
        assert_eq!(segs[0].type_code, MaskSegmentCodes::tissue());
        assert_eq!(segs[1].type_code, liver);

        let read: Vec<MaskLabel> = segs
            .iter()
            .map(|s| {
                MaskSegmentDescription {
                    number: s.number,
                    name: s.label.name.clone(),
                    cielab: s.cielab.to_vec(),
                    category: Some(s.category.clone()),
                    type_code: Some(s.type_code.clone()),
                }
                .to_label()
            })
            .collect();
        assert!(read[0].category.is_none() && read[0].type_code.is_none() && read[0].name == "lesion");
        assert_eq!(read[1].type_code, Some(liver));
        assert!((read[1].red - 1.0).abs() < 1e-3);
    }

    #[test]
    fn slice_matcher_matches_by_uid_frame_and_position() {
        let slices: Vec<MaskSourceSlice> = (0..4)
            .map(|i| MaskSourceSlice {
                sop_instance_uid: Some(format!("1.2.{i}")),
                sop_class_uid: None,
                frame_number: None,
                origin: [0.0, 0.0, i as f64 * 2.5],
                orientation: AXIAL,
            })
            .collect();
        let matcher = MaskSliceMatcher::new(slices);
        assert_eq!(
            matcher.slice_of(&MaskFramePlace {
                references: vec![MaskFrameReference {
                    sop_instance_uid: "1.2.3".into(),
                    frame_numbers: vec![],
                }],
                origin: None,
                orientation: None,
            }),
            Some(3)
        );
        // Position fallback within tolerance
        assert_eq!(
            matcher.slice_of(&MaskFramePlace {
                references: vec![MaskFrameReference {
                    sop_instance_uid: "9.9".into(),
                    frame_numbers: vec![],
                }],
                origin: Some([0.01, 0.0, 5.02]),
                orientation: Some(AXIAL),
            }),
            Some(2)
        );
        // Wrong orientation or midway between slices -> None
        assert_eq!(
            matcher.slice_of(&MaskFramePlace {
                references: vec![],
                origin: Some([0.0, 0.0, 5.0]),
                orientation: Some([1.0, 0.0, 0.0, 0.0, 0.0, -1.0]),
            }),
            None
        );

        // Multi-frame image matching by frame number
        let mf: Vec<MaskSourceSlice> = (0..3)
            .map(|i| MaskSourceSlice {
                sop_instance_uid: Some("1.5".into()),
                sop_class_uid: None,
                frame_number: Some(i + 1),
                origin: [0.0, 0.0, i as f64],
                orientation: AXIAL,
            })
            .collect();
        let mf_matcher = MaskSliceMatcher::new(mf);
        assert_eq!(
            mf_matcher.slice_of(&MaskFramePlace {
                references: vec![MaskFrameReference {
                    sop_instance_uid: "1.5".into(),
                    frame_numbers: vec![2],
                }],
                origin: None,
                orientation: None,
            }),
            Some(1)
        );
    }

    #[test]
    fn layering_and_labelmap_assembly_match_isix_tests() {
        let mut layering = MaskSegmentLayering::new(2, 2, 1, 6, 2);
        let p1 = layering.place(1, &[(0, &[1, 1, 0, 0])], 1);
        let p2 = layering.place(2, &[(0, &[0, 0, 1, 0])], 1);
        let p3 = layering.place(3, &[(0, &[0, 1, 1, 0])], 1);
        assert_eq!([p1, p2, p3], [0, 0, 1]);
        assert!(!layering.overlapped);
        let p4 = layering.place(4, &[(0, &[1, 1, 1, 1])], 1);
        assert_eq!(p4, 1);
        assert!(layering.overlapped);

        assert_eq!(MaskSegmentLayering::fractional_threshold(255), 128);
        assert_eq!(MaskSegmentLayering::fractional_threshold(100), 50);

        let mut asm = MaskLabelMapAssembly::new(2, 1, 3, 5);
        assert!(asm.place(&MaskStoredPlane::U8(vec![5, 1]), 2, Some(1)));
        assert!(asm.place(&MaskStoredPlane::U16(vec![3, 0]), 0, Some(1)));
        assert!(!asm.place(&MaskStoredPlane::U8(vec![1, 2, 3]), 1, None));
        assert_eq!(asm.labels(), &[3, 0, 0, 0, 5, 0]);
    }

    #[test]
    fn dicom_seg_write_and_read_round_trips_segments_colours_and_voxels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test_seg.dcm");

        // 4x3x2 volume: segment 1 (Liver) on slice 0, segment 2 (Lesion) on slices 0 and 1.
        let mut labels = vec![0u16; 4 * 3 * 2];
        labels[0] = 1;
        labels[1] = 1;
        labels[5] = 2;
        labels[12 + 5] = 2;
        labels[12 + 6] = 2;

        let ov = AnatomyOverlay {
            series_key: (0, 0),
            width: 4,
            height: 3,
            depth: 2,
            lps_to_ijk: None,
            labels,
            structures: vec![
                AnatomyStructure {
                    id: 1,
                    name: "Liver".into(),
                    color: [220, 60, 50],
                    visible: true,
                    volume_cm3: 0.004,
                },
                AnatomyStructure {
                    id: 2,
                    name: "Lesion".into(),
                    color: [40, 200, 90],
                    visible: true,
                    volume_cm3: 0.006,
                },
            ],
        };
        let ctx = SegExportContext {
            patient_name: "PHANTOM^TEST".into(),
            patient_id: "P001".into(),
            study_instance_uid: "2.25.100".into(),
            series_instance_uid: "2.25.200".into(),
            frame_of_reference_uid: "2.25.300".into(),
            study_date: "20261217".into(),
            study_time: "120000".into(),
            accession_number: "ACC1".into(),
            spacing: [1.0, 1.0, 2.0],
            orientation: AXIAL,
            slices: vec![
                MaskSourceSlice {
                    sop_instance_uid: Some("2.25.1001".into()),
                    sop_class_uid: Some("1.2.840.10008.5.1.4.1.1.2".into()),
                    frame_number: None,
                    origin: [0.0, 0.0, 0.0],
                    orientation: AXIAL,
                },
                MaskSourceSlice {
                    sop_instance_uid: Some("2.25.1002".into()),
                    sop_class_uid: Some("1.2.840.10008.5.1.4.1.1.2".into()),
                    frame_number: None,
                    origin: [0.0, 0.0, 2.0],
                    orientation: AXIAL,
                },
            ],
        };

        export_anatomy_dicom_seg(&ov, &ctx, &path, "TEST_SEG").unwrap();
        let parsed = read_dicom_seg(&path).unwrap();
        assert_eq!(parsed.kind, DicomSegKind::Binary);
        assert_eq!(parsed.columns, 4);
        assert_eq!(parsed.rows, 3);
        assert_eq!(parsed.segments.len(), 2);
        assert_eq!(parsed.segments[0].name, "Liver");
        assert_eq!(parsed.segments[1].name, "Lesion");
        // 1 frame for Liver (slice 0) + 2 frames for Lesion (slices 0 & 1)
        assert_eq!(parsed.frames.len(), 3);

        // Reload into an AnatomyOverlay and verify structures, colours & volumes
        let reloaded = load_dicom_seg_overlay(&path, (0, 0), None, [1.0, 1.0, 2.0]).unwrap();
        assert_eq!(reloaded.structures.len(), 2);
        assert_eq!(reloaded.structures[0].name, "Liver");
        assert!((reloaded.structures[0].volume_cm3 - 0.004).abs() < 1e-6);
        assert_eq!(reloaded.structures[1].name, "Lesion");
        assert!((reloaded.structures[1].volume_cm3 - 0.006).abs() < 1e-6);
        assert!((reloaded.structures[0].color[0] as i16 - 220).abs() <= 2);
    }
}

// Ported from IsiX:
// - Modules/IsiXDICOMFile/Sources/SecondaryCaptureExport.swift
// - Modules/IsiXDICOMFile/Sources/SecondaryCaptureExport+Derivation.swift
// - Modules/IsiXDICOMFile/Sources/SecondaryCaptureExport+PixelTransform.swift
// - Modules/IsiXDICOMFile/Sources/SecondaryCaptureExport+Radiograph.swift
// - Modules/IsiXDICOMFile/Tests/SecondaryCaptureTransformTests.swift

use std::collections::{BTreeMap, HashSet};

use dicom_core::{DataElement, PrimitiveValue, Tag, VR};
use dicom_object::InMemDicomObject;

use crate::imaging::radiograph_spacing::RadiographSpacing;

/// Secondary Capture Image Storage SOP Class UID (`1.2.840.10008.5.1.4.1.1.7`).
pub const SECONDARY_CAPTURE_STORAGE: &str = "1.2.840.10008.5.1.4.1.1.7";

/// Tolerance for comparing direction cosines written as text and read back in `f32`.
const ORIENTATION_TOLERANCE: f32 = 0.001;

/// Attributes that place frames in patient space besides `(0020,0032)` / `(0020,0037)`:
/// Shared & Per-Frame Functional Groups Sequences and NM Detector Information Sequence.
pub const FRAME_PLACEMENTS: [u32; 3] = [0x5200_9229, 0x5200_9230, 0x0054_0022];

/// Stored-value attributes in group `0028` kept for wider (>8-bit) monochrome exports.
#[allow(dead_code)]
pub const STORED_VALUE_ATTRIBUTES: [u32; 3] = [
    0x0028_0301, // Burned In Annotation
    0x0028_1040, // Pixel Intensity Relationship
    0x0028_1041, // Pixel Intensity Relationship Sign
];

/// Lossy compression history attributes in group `0028`, kept on every export.
pub const LOSSY_COMPRESSION_ATTRIBUTES: [u32; 3] = [
    0x0028_2110, // Lossy Image Compression
    0x0028_2112, // Lossy Image Compression Ratio
    0x0028_2114, // Lossy Image Compression Method
];

/// Both stored-value and lossy-compression attributes read before group `0028` is cleared.
pub const KEPT_ATTRIBUTES: [u32; 6] = [
    0x0028_0301,
    0x0028_1040,
    0x0028_1041,
    0x0028_2110,
    0x0028_2112,
    0x0028_2114,
];

/// Radiograph spacing and calibration attributes preserved/scaled in 16-bit exports.
pub const RADIOGRAPH_ATTRIBUTES: [u32; 5] = [
    0x0018_1164, // Imager Pixel Spacing
    0x0018_1114, // Estimated Radiographic Magnification Factor
    0x0028_0030, // Pixel Spacing
    0x0028_0A02, // Pixel Spacing Calibration Type
    0x0028_0A04, // Pixel Spacing Calibration Description
];

/// Display Shutter module attributes placed in the source pixel matrix.
pub const DISPLAY_SHUTTER: [u32; 11] = [
    0x0018_1600,
    0x0018_1602,
    0x0018_1604,
    0x0018_1606,
    0x0018_1608,
    0x0018_1610,
    0x0018_1612,
    0x0018_1620,
    0x0018_1622,
    0x0018_1623,
    0x0018_1624,
];

/// X-Ray Collimator module attributes placed in the source pixel matrix.
pub const COLLIMATOR: [u32; 8] = [
    0x0018_1700,
    0x0018_1702,
    0x0018_1704,
    0x0018_1706,
    0x0018_1708,
    0x0018_1710,
    0x0018_1712,
    0x0018_1720,
];

/// Radiograph detector field-of-view placement attributes placed in the source pixel matrix.
pub const FIELD_OF_VIEW_PLACEMENT: [u32; 3] = [
    0x0018_7030, // Field of View Origin
    0x0018_7032, // Field of View Rotation
    0x0018_7034, // Field of View Horizontal Flip
];

/// Slice geometry attributes that no longer apply on a reformatted or obliquely rotated plane.
pub const SOURCE_SLICE_GEOMETRY: [u32; 3] = [
    0x0018_0088, // Spacing Between Slices
    0x0018_1120, // Gantry/Detector Tilt
    0x0018_1100, // Reconstruction Diameter
];

/// Source Presentation LUT attributes removed on 8-bit screen captures.
pub const SOURCE_PRESENTATION_LUT: [u32; 2] = [
    0x2050_0010, // Presentation LUT Sequence
    0x2050_0020, // Presentation LUT Shape
];

/// Attributes removed after pixel data is written.
pub const CLOSING_REMOVALS: [u32; 5] = [
    0x0028_0106, // Smallest Image Pixel Value
    0x0028_0107, // Largest Image Pixel Value
    0x0002_0003, // Media Storage SOP Instance UID (if present in dataset)
    0x5200_9230, // Per-Frame Functional Groups Sequence
    0x0088_0200, // Icon Image Sequence
];

/// All attributes outside removed groups that only hold over the source's pixels in place.
pub fn placed_in_source_matrix() -> Vec<u32> {
    let mut out = Vec::with_capacity(
        DISPLAY_SHUTTER.len() + COLLIMATOR.len() + FIELD_OF_VIEW_PLACEMENT.len(),
    );
    out.extend_from_slice(&DISPLAY_SHUTTER);
    out.extend_from_slice(&COLLIMATOR);
    out.extend_from_slice(&FIELD_OF_VIEW_PLACEMENT);
    out
}

/// What a view shows of the image it is given as its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewContent {
    /// The source image itself.
    SourceImage,
    /// Other values on the source image's grid (thick slab, fusion, masked/filtered pixels).
    DerivedImage,
    /// A plane of its own (MPR, CPR, reslice, multi-view composition).
    OwnPlane,
}

/// How the exported pixels were mirrored, turned, or derived from the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelTransform {
    pub mirrored: bool,
    /// Quarter turns clockwise (`0..=3`).
    pub quarter_turns: i32,
    pub is_oblique: bool,
    pub is_derived: bool,
}

impl PixelTransform {
    /// The source's pixels, in place.
    pub const IDENTITY: Self = Self {
        mirrored: false,
        quarter_turns: 0,
        is_oblique: false,
        is_derived: false,
    };

    /// Pixels on a plane of their own (MPR, CPR, reslice).
    pub const REFORMATTED: Self = Self {
        mirrored: false,
        quarter_turns: 0,
        is_oblique: true,
        is_derived: false,
    };

    pub fn new(mirrored: bool, quarter_turns: i32, is_oblique: bool, is_derived: bool) -> Self {
        Self {
            mirrored,
            quarter_turns: quarter_turns.rem_euclid(4),
            is_oblique,
            is_derived,
        }
    }

    /// The pixels of a 2D view flipped and turned by `rotation` degrees clockwise.
    pub fn from_view(x_flipped: bool, y_flipped: bool, rotation: f32) -> Self {
        let whole = rotation.is_finite() && (rotation % 90.0) == 0.0;
        let turns = if whole {
            ((rotation / 90.0) % 4.0) as i32
        } else {
            0
        };
        match (x_flipped, y_flipped) {
            (false, false) => Self::new(false, turns, !whole, false),
            (true, false) => Self::new(true, -turns, !whole, false),
            (false, true) => Self::new(true, 2 - turns, !whole, false),
            (true, true) => Self::new(false, 2 + turns, !whole, false),
        }
    }

    pub fn from_view_content(
        x_flipped: bool,
        y_flipped: bool,
        rotation: f32,
        content: ViewContent,
    ) -> Self {
        match content {
            ViewContent::SourceImage => Self::from_view(x_flipped, y_flipped, rotation),
            ViewContent::DerivedImage => Self::from_view(x_flipped, y_flipped, rotation).derived(),
            ViewContent::OwnPlane => Self::REFORMATTED,
        }
    }

    pub fn derived(self) -> Self {
        Self::new(self.mirrored, self.quarter_turns, self.is_oblique, true)
    }

    #[allow(dead_code)]
    pub fn turned_clockwise(self) -> Self {
        Self::new(
            self.mirrored,
            self.quarter_turns + 1,
            self.is_oblique,
            self.is_derived,
        )
    }

    pub fn is_unmoved(self) -> bool {
        !self.mirrored && self.quarter_turns == 0 && !self.is_oblique
    }

    pub fn is_identity(self) -> bool {
        self == Self::IDENTITY
    }

    /// Transforms DICOM `PatientOrientation` (`0020,0020`) biped axis letters (`L/R/A/P/H/F`).
    /// Returns `None` after an oblique turn or if `value` is not two valid biped directions.
    pub fn patient_orientation(self, value: &str) -> Option<String> {
        if self.is_oblique {
            return None;
        }
        let parts: Vec<&str> = value.split('\\').map(str::trim).collect();
        if parts.len() != 2 {
            return None;
        }
        let mut rows = Self::direction(parts[0])?;
        let mut columns = Self::direction(parts[1])?;
        if self.mirrored {
            rows = Self::opposite(&rows);
        }
        for _ in 0..self.quarter_turns {
            let next_rows = Self::opposite(&columns);
            columns = rows;
            rows = next_rows;
        }
        Some(format!("{rows}\\{columns}"))
    }

    fn opposite_letter(c: char) -> Option<char> {
        match c {
            'L' => Some('R'),
            'R' => Some('L'),
            'A' => Some('P'),
            'P' => Some('A'),
            'H' => Some('F'),
            'F' => Some('H'),
            _ => None,
        }
    }

    fn direction(text: &str) -> Option<String> {
        if text.is_empty() {
            return None;
        }
        let mut axes = HashSet::new();
        for letter in text.chars() {
            let other = Self::opposite_letter(letter)?;
            if !axes.insert(letter.min(other)) {
                return None;
            }
        }
        Some(text.to_string())
    }

    fn opposite(dir: &str) -> String {
        dir.chars()
            .map(|c| Self::opposite_letter(c).unwrap_or(c))
            .collect()
    }
}

/// One metadata edit to apply to the dataset or file meta table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportEdit {
    Put(u32, String),
    PutMeta(u32, String),
    Remove(u32),
}

/// Description of the image pixels being exported.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportImage {
    pub width: usize,
    pub height: usize,
    pub samples_per_pixel: usize,
    pub bits_per_sample: usize,
    pub is_signed: bool,
    pub offset: i32,
    pub slope: f32,
    pub window_width: i32,
    pub window_level: i32,
    pub spacing_x: f64,
    pub spacing_y: f64,
    pub slice_thickness: f32,
    pub orientation: [f32; 6],
    pub position: Option<[f32; 3]>,
    pub slice_position: Option<f32>,
    pub transform: PixelTransform,
}

/// Source dataset attributes captured before group `0028` is replaced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportSource {
    pub modality: Option<String>,
    pub photometric_interpretation: Option<String>,
    pub rows: Option<usize>,
    pub columns: Option<usize>,
    pub patient_orientation: Option<String>,
    pub anatomical_orientation_type: Option<String>,
    pub has_image_position: Option<bool>,
    pub has_image_orientation: Option<bool>,
    pub image_orientation: Option<[f32; 6]>,
    pub kept_values: BTreeMap<u32, String>,
    pub image_type: Option<String>,
}

impl ExportSource {
    /// Reads all required source attributes from a DICOM dataset before export edits.
    pub fn from_dataset(ds: &InMemDicomObject) -> Self {
        let get_str = |t: u32| -> Option<String> {
            let tag = u32_to_tag(t);
            ds.element(tag)
                .ok()
                .and_then(|e| e.to_str().ok())
                .map(|s| s.to_string())
        };
        let get_usize = |t: u32| -> Option<usize> {
            let tag = u32_to_tag(t);
            ds.element(tag).ok().and_then(|e| e.to_int::<usize>().ok())
        };
        let placement = SecondaryCaptureExport::placement(|t| ds.element(u32_to_tag(t)).is_ok());
        let image_orientation = get_str(0x0020_0037).and_then(|s| {
            let vals: Vec<f32> = s
                .split('\\')
                .filter_map(|p| p.trim().parse::<f32>().ok())
                .collect();
            (vals.len() >= 6).then(|| [vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]])
        });
        let mut kept_values = BTreeMap::new();
        for &t in KEPT_ATTRIBUTES.iter().chain(RADIOGRAPH_ATTRIBUTES.iter()) {
            if let Some(v) = get_str(t) {
                kept_values.insert(t, v);
            }
        }
        Self {
            modality: get_str(0x0008_0060),
            photometric_interpretation: get_str(0x0028_0004),
            rows: get_usize(0x0028_0010),
            columns: get_usize(0x0028_0011),
            patient_orientation: get_str(0x0020_0020),
            anatomical_orientation_type: get_str(0x0010_2210),
            has_image_position: Some(placement.0),
            has_image_orientation: Some(placement.1),
            image_orientation,
            kept_values,
            image_type: get_str(0x0008_0008),
        }
    }
}

pub struct SecondaryCaptureExport;

impl SecondaryCaptureExport {
    /// Whether `samples_per_pixel` and `bits_per_sample` are supported for DICOM export.
    #[allow(dead_code)]
    pub fn refusal(samples_per_pixel: usize, bits_per_sample: usize) -> Option<String> {
        if samples_per_pixel != 1 && samples_per_pixel != 3 {
            return Some(format!(
                "DICOM Export: sample per pixel not supported: {samples_per_pixel}"
            ));
        }
        if samples_per_pixel == 3 && bits_per_sample != 8 {
            return Some(format!(
                "DICOM Export: for RGB images, only 8 bits per sample is supported: {bits_per_sample}"
            ));
        }
        if !matches!(bits_per_sample, 8 | 16 | 32) {
            return Some(format!(
                "DICOM Export: unknown bits per sample: {bits_per_sample}"
            ));
        }
        None
    }

    pub fn bit_layout(bits_per_sample: usize) -> Option<(usize, usize)> {
        match bits_per_sample {
            8 => Some((7, 8)),
            16 => Some((15, 16)),
            32 => Some((31, 32)),
            _ => None,
        }
    }

    /// Whether a source places its image in patient space by position and orientation.
    pub fn placement<F>(has: F) -> (bool, bool)
    where
        F: Fn(u32) -> bool,
    {
        let frames = FRAME_PLACEMENTS.iter().any(|&t| has(t));
        (frames || has(0x0020_0032), frames || has(0x0020_0037))
    }

    /// Removes synthetic position/orientation when the source has none.
    fn placed(mut image: ExportImage, source: &ExportSource) -> ExportImage {
        if source.has_image_position == Some(false) {
            image.position = None;
            image.slice_position = None;
        }
        if source.has_image_orientation == Some(false) {
            image.orientation = [0.0; 6];
        }
        image
    }

    /// Marks `image` as `PixelTransform::REFORMATTED` when the source has a 3D plane
    /// and the exported image has no plane or a different plane (not explained by `transform`).
    fn related(mut image: ExportImage, source: &ExportSource) -> ExportImage {
        let Some(theirs) = source.image_orientation else {
            return image;
        };
        if !theirs.iter().any(|&v| v != 0.0) {
            return image;
        }
        let ours = image.orientation;
        let gives_no_plane = !ours.iter().any(|&v| v != 0.0);
        let another_plane = !gives_no_plane
            && image.transform.is_unmoved()
            && (0..6).any(|i| (ours[i] - theirs[i]).abs() > ORIENTATION_TOLERANCE);
        if gives_no_plane || another_plane {
            image.transform = PixelTransform::REFORMATTED;
        }
        image
    }

    pub fn written(image: ExportImage, source: &ExportSource) -> ExportImage {
        Self::related(Self::placed(image, source), source)
    }

    pub fn kept_attributes_of(image: &ExportImage) -> &'static [u32] {
        if image.samples_per_pixel == 1 && image.bits_per_sample != 8 {
            &KEPT_ATTRIBUTES
        } else {
            &LOSSY_COMPRESSION_ATTRIBUTES
        }
    }

    pub fn photometric_interpretation(image: &ExportImage, source: &ExportSource) -> &'static str {
        if image.samples_per_pixel == 3 {
            return "RGB";
        }
        let inverted = source
            .photometric_interpretation
            .as_deref()
            .map(str::trim)
            == Some("MONOCHROME1");
        if image.bits_per_sample != 8 && inverted {
            "MONOCHROME1"
        } else {
            "MONOCHROME2"
        }
    }

    pub fn has_matrix(source: &ExportSource, image: &ExportImage) -> bool {
        source.rows == Some(image.height) && source.columns == Some(image.width)
    }

    pub fn is_in_place(source: &ExportSource, image: &ExportImage) -> bool {
        Self::has_matrix(source, image) && image.transform.is_identity()
    }

    /// DICOM attribute groups cleared before writing exported pixel metadata:
    /// always `0028` and `5200`, plus overlay groups `6000..=601E` when pixels are not in place.
    pub fn groups_removed(image: &ExportImage, source: &ExportSource) -> Vec<u16> {
        let mut groups = vec![0x0028, 0x5200];
        if !Self::is_in_place(source, &Self::written(image.clone(), source)) {
            let mut g = 0x6000u16;
            while g <= 0x601E {
                groups.push(g);
                g += 2;
            }
        }
        groups
    }

    pub fn writes_secondary_capture(modality_as_source: bool, samples_per_pixel: usize) -> bool {
        !modality_as_source || samples_per_pixel == 3
    }

    /// Radiograph detector calibration edits for 16-bit monochrome DX/MG/IO exports.
    /// Returns `None` when the detector grid cannot be reconstructed (forcing fallback to SC).
    pub fn radiograph_edits(image: &ExportImage, source: &ExportSource) -> Option<Vec<ExportEdit>> {
        let tags = &source.kept_values;
        let pair = |tag: u32| -> Option<[f64; 2]> {
            let values: Vec<&str> = tags.get(&tag)?.split('\\').collect();
            if values.len() != 2 {
                return None;
            }
            let row = values[0].trim().parse::<f64>().ok()?;
            let col = values[1].trim().parse::<f64>().ok()?;
            (row > 0.0 && col > 0.0 && row.is_finite() && col.is_finite()).then_some([row, col])
        };
        let detector = pair(0x0018_1164)?;
        if Self::is_in_place(source, image) {
            let mut out = Vec::new();
            for &tag in &RADIOGRAPH_ATTRIBUTES {
                if (tag >> 16) == 0x0028
                    && let Some(value) = tags.get(&tag)
                {
                    out.push(ExportEdit::Put(tag, value.clone()));
                }
            }
            return Some(out);
        }

        let pixel = pair(0x0028_0030);
        let calibration = tags.get(&0x0028_0A02).map(String::as_str);
        let uses_detector = RadiographSpacing::is_detector_spacing(pixel, Some(detector), calibration);
        let factor = tags
            .get(&0x0018_1114)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(1.0);
        if !(factor > 0.0
            && factor.is_finite()
            && image.spacing_y > 0.0
            && image.spacing_x > 0.0
            && image.spacing_y.is_finite()
            && image.spacing_x.is_finite())
        {
            return None;
        }
        let output = [image.spacing_y, image.spacing_x];
        let corrected =
            uses_detector && factor != 1.0 && source.has_image_position != Some(true);
        let original = if corrected {
            [detector[0] / factor, detector[1] / factor]
        } else {
            pixel.unwrap_or(detector)
        };
        let mut ratio = [detector[0] / original[0], detector[1] / original[1]];
        if image.transform.quarter_turns % 2 != 0 {
            ratio.swap(0, 1);
        }
        let fmt_pair = |v: [f64; 2]| format!("{}\\{}", fmt_g9(v[0]), fmt_g9(v[1]));
        let mut edits = vec![
            ExportEdit::Put(0x0018_1164, fmt_pair([output[0] * ratio[0], output[1] * ratio[1]])),
            ExportEdit::Put(0x0028_0030, fmt_pair(output)),
        ];
        if corrected {
            edits.push(ExportEdit::Put(0x0028_0A02, "GEOMETRY".to_string()));
            edits.push(ExportEdit::Put(
                0x0028_0A04,
                "Detector spacing divided by estimated radiographic magnification".to_string(),
            ));
        } else if let Some(cal) = calibration {
            edits.push(ExportEdit::Put(0x0028_0A02, cal.to_string()));
            if let Some(desc) = tags.get(&0x0028_0A04) {
                edits.push(ExportEdit::Put(0x0028_0A04, desc.clone()));
            }
        }
        Some(edits)
    }

    /// `ImageType` (`0008,0008`) for derived/changed exports, keeping values 3+ of the source.
    pub fn derived_image_type(
        image: &ExportImage,
        secondary_capture: bool,
        source: &ExportSource,
    ) -> Option<String> {
        if !secondary_capture && Self::is_in_place(source, image) {
            return None;
        }
        let mut values: Vec<&str> = source
            .image_type
            .as_deref()
            .unwrap_or("")
            .split('\\')
            .map(str::trim)
            .skip(2)
            .collect();
        while values.last().is_some_and(|v| v.is_empty()) {
            values.pop();
        }
        let mut out = vec!["DERIVED", "SECONDARY"];
        out.extend(values);
        Some(out.join("\\"))
    }

    /// Updated `PatientOrientation` (`0020,0020`) when pixels were moved from the source.
    pub fn moved_patient_orientation(
        image: &ExportImage,
        source: &ExportSource,
    ) -> Option<String> {
        if image.transform.is_unmoved() {
            return None;
        }
        let value = source.patient_orientation.as_deref()?;
        if source
            .anatomical_orientation_type
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase())
            .as_deref()
            == Some("QUADRUPED")
        {
            return Some(String::new());
        }
        Some(image.transform.patient_orientation(value).unwrap_or_default())
    }

    /// Computes all metadata edits for exporting `image` over `source`.
    pub fn image_edits(
        image: &ExportImage,
        instance_number: i32,
        modality_as_source: bool,
        source: &ExportSource,
    ) -> Vec<ExportEdit> {
        let image = Self::written(image.clone(), source);
        let source_modality = source.modality.as_deref();
        let mut edits = Vec::new();
        let radiograph = modality_as_source
            && image.samples_per_pixel == 1
            && image.bits_per_sample == 16
            && RadiographSpacing::applies(source_modality);
        let calibration = if radiograph {
            Self::radiograph_edits(&image, source)
        } else {
            None
        };
        let secondary_capture = (radiograph && calibration.is_none())
            || Self::writes_secondary_capture(modality_as_source, image.samples_per_pixel);
        if secondary_capture {
            edits.push(ExportEdit::Put(0x0008_0060, "SC".to_string()));
            edits.push(ExportEdit::PutMeta(
                0x0002_0002,
                SECONDARY_CAPTURE_STORAGE.to_string(),
            ));
            edits.push(ExportEdit::Put(
                0x0008_0016,
                SECONDARY_CAPTURE_STORAGE.to_string(),
            ));
        } else {
            edits.push(ExportEdit::Remove(0x0002_0002));
        }

        let (high_bit, bits_allocated) = Self::bit_layout(image.bits_per_sample).unwrap_or((0, 0));
        edits.extend([
            ExportEdit::Put(0x0008_1090, "SekhmetX".to_string()),
            ExportEdit::Put(0x0020_0013, instance_number.to_string()),
            ExportEdit::Put(0x0020_0012, "1".to_string()),
            ExportEdit::Put(0x0028_0010, (image.height as i32).to_string()),
            ExportEdit::Put(0x0028_0011, (image.width as i32).to_string()),
            ExportEdit::Put(0x0028_0002, (image.samples_per_pixel as i32).to_string()),
            ExportEdit::Put(
                0x0028_0004,
                Self::photometric_interpretation(&image, source).to_string(),
            ),
            ExportEdit::Put(
                0x0028_0103,
                if image.is_signed { "1" } else { "0" }.to_string(),
            ),
            ExportEdit::Put(0x0028_0102, high_bit.to_string()),
            ExportEdit::Put(0x0028_0100, bits_allocated.to_string()),
            ExportEdit::Put(0x0028_0101, bits_allocated.to_string()),
        ]);

        if let Some(cal_edits) = calibration {
            edits.extend(cal_edits);
        } else {
            edits.push(ExportEdit::Remove(0x0018_1164));
            edits.push(ExportEdit::Remove(0x0018_1114));
            if image.spacing_x != 0.0 && image.spacing_y != 0.0 {
                edits.push(ExportEdit::Put(
                    0x0028_0030,
                    format!("{:.6}\\{:.6}", image.spacing_y, image.spacing_x),
                ));
            }
        }

        edits.push(ExportEdit::Remove(0x0018_0050));
        if image.slice_thickness != 0.0 {
            edits.push(ExportEdit::Put(
                0x0018_0050,
                format!("{:.6}", image.slice_thickness),
            ));
        }

        edits.push(ExportEdit::Remove(0x0020_0037));
        let o = image.orientation;
        if o[0] != 0.0 || o[1] != 0.0 || o[2] != 0.0 {
            edits.push(ExportEdit::Put(
                0x0020_0037,
                format!(
                    "{:.6}\\{:.6}\\{:.6}\\{:.6}\\{:.6}\\{:.6}",
                    o[0], o[1], o[2], o[3], o[4], o[5]
                ),
            ));
        }

        edits.push(ExportEdit::Remove(0x0020_0032));
        if let Some(p) = image.position {
            edits.push(ExportEdit::Put(
                0x0020_0032,
                format!("{:.6}\\{:.6}\\{:.6}", p[0], p[1], p[2]),
            ));
        }

        edits.push(ExportEdit::Remove(0x0020_1041));
        if let Some(slice) = image.slice_position {
            edits.push(ExportEdit::Put(0x0020_1041, format!("{slice:.6}")));
        }

        edits.push(ExportEdit::Remove(0x0028_0006));
        if image.samples_per_pixel == 3 {
            edits.push(ExportEdit::Put(0x0028_0006, "0".to_string()));
        }

        // Pixel Data and private GEIIS pixel data removed before writing new pixels.
        edits.push(ExportEdit::Remove(0x7FE0_0010));
        edits.push(ExportEdit::Remove(0x0009_1110));

        if !Self::is_in_place(source, &image) {
            for tag in placed_in_source_matrix() {
                edits.push(ExportEdit::Remove(tag));
            }
        }
        if image.transform.is_oblique {
            for &tag in &SOURCE_SLICE_GEOMETRY {
                edits.push(ExportEdit::Remove(tag));
            }
        }
        if let Some(img_type) = Self::derived_image_type(&image, secondary_capture, source) {
            edits.push(ExportEdit::Put(0x0008_0008, img_type));
        }
        if let Some(pat_orient) = Self::moved_patient_orientation(&image, source) {
            edits.push(ExportEdit::Put(0x0020_0020, pat_orient));
        }

        let modality = if secondary_capture {
            Some("SC")
        } else {
            source_modality.map(str::trim)
        };
        let rescale_type = if modality == Some("CT") { "HU" } else { "US" };
        let window_edits = if image.window_width != -1 {
            vec![
                ExportEdit::Put(0x0028_1050, image.window_level.to_string()),
                ExportEdit::Put(0x0028_1051, image.window_width.to_string()),
            ]
        } else {
            Vec::new()
        };
        match image.bits_per_sample {
            32 => {
                edits.push(ExportEdit::Put(0x0028_1052, "0".to_string()));
                edits.push(ExportEdit::Put(0x0028_1053, "1".to_string()));
                edits.push(ExportEdit::Put(0x0028_1054, rescale_type.to_string()));
                edits.extend(window_edits);
            }
            16 => {
                edits.push(ExportEdit::Put(
                    0x0028_1052,
                    if image.is_signed {
                        "0".to_string()
                    } else {
                        image.offset.to_string()
                    },
                ));
                edits.push(ExportEdit::Put(0x0028_1053, format!("{:.6}", image.slope)));
                edits.push(ExportEdit::Put(0x0028_1054, rescale_type.to_string()));
                edits.extend(window_edits);
            }
            _ => {
                edits.push(ExportEdit::Remove(0x0028_1051));
                edits.push(ExportEdit::Remove(0x0028_1050));
                for &tag in &SOURCE_PRESENTATION_LUT {
                    edits.push(ExportEdit::Remove(tag));
                }
                if image.samples_per_pixel != 3 {
                    edits.push(ExportEdit::Put(0x0028_1052, "0".to_string()));
                    edits.push(ExportEdit::Put(0x0028_1053, "1".to_string()));
                    edits.push(ExportEdit::Put(0x0028_1054, "US".to_string()));
                } else {
                    edits.push(ExportEdit::Remove(0x0028_1052));
                    edits.push(ExportEdit::Remove(0x0028_1053));
                    edits.push(ExportEdit::Remove(0x0028_1055));
                }
            }
        }

        for &tag in Self::kept_attributes_of(&image) {
            if let Some(val) = source.kept_values.get(&tag) {
                edits.push(ExportEdit::Put(tag, val.clone()));
            }
        }
        edits
    }

    /// Applies `groups_removed`, `image_edits`, and `CLOSING_REMOVALS` to an in-memory
    /// DICOM dataset, returning the updated Media Storage SOP Class UID if changed.
    pub fn apply_to_dataset(
        ds: &mut InMemDicomObject,
        image: &ExportImage,
        instance_number: i32,
        modality_as_source: bool,
    ) -> Option<String> {
        let source = ExportSource::from_dataset(ds);
        let groups = Self::groups_removed(image, &source);
        let to_remove: Vec<Tag> = ds
            .tags()
            .filter(|t| groups.contains(&t.group()))
            .collect();
        for t in to_remove {
            ds.remove_element(t);
        }

        let mut meta_sop_class: Option<String> = None;
        for edit in Self::image_edits(image, instance_number, modality_as_source, &source) {
            match edit {
                ExportEdit::Remove(code) => {
                    ds.remove_element(u32_to_tag(code));
                }
                ExportEdit::PutMeta(0x0002_0002, val) => {
                    meta_sop_class = Some(val);
                }
                ExportEdit::PutMeta(_, _) => {}
                ExportEdit::Put(code, val) => {
                    put_typed_element(ds, code, &val);
                }
            }
        }
        for &code in &CLOSING_REMOVALS {
            ds.remove_element(u32_to_tag(code));
        }
        meta_sop_class
    }
}

fn u32_to_tag(code: u32) -> Tag {
    Tag((code >> 16) as u16, (code & 0xFFFF) as u16)
}

/// Formats a floating-point spacing with up to 9 significant digits, matching `%.9g`.
fn fmt_g9(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let abs = v.abs();
    let exp = abs.log10().floor() as i32;
    if (-4..9).contains(&exp) {
        let decimals = (8 - exp).max(0) as usize;
        let s = format!("{v:.decimals$}");
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        }
    } else {
        let s = format!("{v:.8e}");
        if let Some((mant, e)) = s.split_once('e') {
            let trimmed = mant.trim_end_matches('0').trim_end_matches('.');
            format!("{trimmed}e{e}")
        } else {
            s
        }
    }
}

fn put_typed_element(ds: &mut InMemDicomObject, code: u32, val: &str) {
    let tag = u32_to_tag(code);
    match code {
        // US tags (unsigned 16-bit integer)
        0x0028_0002
        | 0x0028_0006
        | 0x0028_0010
        | 0x0028_0011
        | 0x0028_0100
        | 0x0028_0101
        | 0x0028_0102
        | 0x0028_0103 => {
            if let Ok(n) = val.trim().parse::<u16>() {
                ds.put(DataElement::new(tag, VR::US, PrimitiveValue::from(n)));
            }
        }
        // SS tag
        0x0028_1041 => {
            if let Ok(n) = val.trim().parse::<i16>() {
                ds.put(DataElement::new(tag, VR::SS, PrimitiveValue::from(n)));
            }
        }
        // UI tags
        0x0008_0016 => {
            ds.put(DataElement::new(tag, VR::UI, PrimitiveValue::from(val)));
        }
        // IS tags
        0x0020_0012 | 0x0020_0013 => {
            ds.put(DataElement::new(tag, VR::IS, PrimitiveValue::from(val)));
        }
        // DS tags
        0x0018_0050
        | 0x0018_1114
        | 0x0018_1164
        | 0x0020_0032
        | 0x0020_0037
        | 0x0020_1041
        | 0x0028_0030
        | 0x0028_1050
        | 0x0028_1051
        | 0x0028_1052
        | 0x0028_1053
        | 0x0028_2112 => {
            ds.put(DataElement::new(tag, VR::DS, PrimitiveValue::from(val)));
        }
        // LO tags
        0x0008_1090 | 0x0028_0A04 | 0x0028_1054 => {
            ds.put(DataElement::new(tag, VR::LO, PrimitiveValue::from(val)));
        }
        // CS tags (Image Type, Modality, Photometric Interpretation, Patient Orientation,
        // Burned In Annotation, Calibration Type, Lossy Compression, etc.)
        _ => {
            ds.put(DataElement::new(tag, VR::CS, PrimitiveValue::from(val)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::image_plane::ImagePlaneCoordinates;

    fn all_views() -> Vec<(bool, bool, f32)> {
        let mut out = Vec::new();
        for x in [false, true] {
            for y in [false, true] {
                for r in [0.0f32, 90.0, 180.0, 270.0] {
                    out.push((x, y, r));
                }
            }
        }
        out
    }

    fn radiograph_dataset() -> BTreeMap<u32, String> {
        let pairs: &[(u32, &str)] = &[
            (0x0008_0016, "1.2.840.10008.5.1.4.1.1.1.1"),
            (0x0008_0060, "DX"),
            (0x0018_1164, "0.25\\0.25"),
            (0x0018_1600, "RECTANGULAR"),
            (0x0018_1602, "2"),
            (0x0018_1604, "7"),
            (0x0018_1606, "2"),
            (0x0018_1608, "5"),
            (0x0018_1700, "RECTANGULAR"),
            (0x0018_1702, "1"),
            (0x0018_1704, "8"),
            (0x0018_1706, "1"),
            (0x0018_1708, "6"),
            (0x0018_1147, "RECTANGLE"),
            (0x0018_1149, "430\\350"),
            (0x0018_7030, "0\\0"),
            (0x0018_7032, "0"),
            (0x0018_7034, "NO"),
            (0x0020_0020, "L\\F"),
            (0x0028_0004, "MONOCHROME1"),
            (0x0028_0010, "6"),
            (0x0028_0011, "8"),
            (0x0028_0301, "NO"),
            (0x0028_1040, "LOG"),
            (0x0028_1041, "-1"),
            (0x0028_2110, "00"),
            (0x2050_0020, "INVERSE"),
            (0x6000_0010, "6"),
            (0x6000_0011, "8"),
            (0x6000_0040, "G"),
            (0x6000_3000, "3c00"),
            (0x7FE0_0010, "pixels"),
        ];
        pairs.iter().map(|&(k, v)| (k, v.to_string())).collect()
    }

    fn source_of(ds: &BTreeMap<u32, String>) -> ExportSource {
        let placement = SecondaryCaptureExport::placement(|t| ds.contains_key(&t));
        let cosines = ds.get(&0x0020_0037).and_then(|s| {
            let v: Vec<f32> = s.split('\\').filter_map(|p| p.parse().ok()).collect();
            (v.len() == 6).then(|| [v[0], v[1], v[2], v[3], v[4], v[5]])
        });
        let mut kept_values = BTreeMap::new();
        for &t in KEPT_ATTRIBUTES.iter().chain(RADIOGRAPH_ATTRIBUTES.iter()) {
            if let Some(v) = ds.get(&t) {
                kept_values.insert(t, v.clone());
            }
        }
        ExportSource {
            modality: ds.get(&0x0008_0060).cloned(),
            photometric_interpretation: ds.get(&0x0028_0004).cloned(),
            rows: ds.get(&0x0028_0010).and_then(|s| s.parse().ok()),
            columns: ds.get(&0x0028_0011).and_then(|s| s.parse().ok()),
            patient_orientation: ds.get(&0x0020_0020).cloned(),
            anatomical_orientation_type: ds.get(&0x0010_2210).cloned(),
            has_image_position: Some(placement.0),
            has_image_orientation: Some(placement.1),
            image_orientation: cosines,
            kept_values,
            image_type: ds.get(&0x0008_0008).cloned(),
        }
    }

    fn written_over(image: &ExportImage, ds: &BTreeMap<u32, String>) -> BTreeMap<u32, String> {
        let source = source_of(ds);
        let removed_groups = SecondaryCaptureExport::groups_removed(image, &source);
        let mut out: BTreeMap<u32, String> = ds
            .iter()
            .filter(|&(&k, _)| !removed_groups.contains(&((k >> 16) as u16)))
            .map(|(&k, v)| (k, v.clone()))
            .collect();
        for edit in SecondaryCaptureExport::image_edits(image, 1, true, &source) {
            match edit {
                ExportEdit::Put(t, v) => {
                    out.insert(t, v);
                }
                ExportEdit::Remove(t) => {
                    out.remove(&t);
                }
                ExportEdit::PutMeta(_, _) => {}
            }
        }
        out
    }

    fn stored_image(transform: PixelTransform) -> ExportImage {
        ExportImage {
            width: 8,
            height: 6,
            samples_per_pixel: 1,
            bits_per_sample: 16,
            is_signed: false,
            offset: 0,
            slope: 1.0,
            window_width: -1,
            window_level: -1,
            spacing_x: 0.25,
            spacing_y: 0.25,
            slice_thickness: 0.0,
            orientation: if transform.mirrored {
                [-1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
            } else {
                [1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
            },
            position: Some([0.0, 0.0, 0.0]),
            slice_position: Some(0.0),
            transform,
        }
    }

    #[test]
    fn describes_the_views_pixels() {
        assert!(PixelTransform::from_view(false, false, 0.0).is_identity());
        assert!(PixelTransform::from_view(false, false, 360.0).is_identity());
        assert!(PixelTransform::from_view(false, false, -720.0).is_identity());
        assert!(PixelTransform::from_view(true, true, 180.0).is_identity());
        assert_eq!(
            PixelTransform::from_view(true, false, 0.0),
            PixelTransform::new(true, 0, false, false)
        );
        assert_eq!(
            PixelTransform::from_view(false, false, -90.0),
            PixelTransform::new(false, 3, false, false)
        );
        assert_eq!(
            PixelTransform::from_view(false, false, 90.0).turned_clockwise(),
            PixelTransform::from_view(false, false, 180.0)
        );
        for angle in [30.0f32, 90.5, -45.0, f32::NAN, f32::INFINITY] {
            let oblique = PixelTransform::from_view(false, false, angle);
            assert!(oblique.is_oblique && !oblique.is_identity());
        }
    }

    #[test]
    fn describes_what_the_view_shows() {
        for (x, y, rot) in all_views() {
            let moved = PixelTransform::from_view(x, y, rot);
            assert_eq!(
                PixelTransform::from_view_content(x, y, rot, ViewContent::SourceImage),
                moved
            );
            let derived = PixelTransform::from_view_content(x, y, rot, ViewContent::DerivedImage);
            assert!(derived.is_derived && !derived.is_identity());
            assert_eq!(derived.is_unmoved(), moved.is_unmoved());
            assert_eq!(derived.mirrored, moved.mirrored);
            assert_eq!(derived.quarter_turns, moved.quarter_turns);
            assert_eq!(
                derived.patient_orientation("L\\F"),
                moved.patient_orientation("L\\F")
            );
            assert_eq!(
                PixelTransform::from_view_content(x, y, rot, ViewContent::OwnPlane),
                PixelTransform::REFORMATTED
            );
        }
        assert!(PixelTransform::IDENTITY.derived().turned_clockwise().is_derived);
        assert!(PixelTransform::REFORMATTED.is_oblique && !PixelTransform::REFORMATTED.is_unmoved());
        assert_eq!(PixelTransform::REFORMATTED.patient_orientation("L\\F"), None);
    }

    #[test]
    fn turns_the_letters_of_patient_orientation() {
        let letters = |x: bool, y: bool, r: f32, val: &str| {
            PixelTransform::from_view(x, y, r).patient_orientation(val)
        };
        assert_eq!(letters(true, false, 0.0, "L\\F").as_deref(), Some("R\\F"));
        assert_eq!(letters(false, true, 0.0, "L\\F").as_deref(), Some("L\\H"));
        assert_eq!(letters(false, false, 90.0, "L\\F").as_deref(), Some("H\\L"));
        assert_eq!(letters(false, false, 180.0, "L\\F").as_deref(), Some("R\\H"));
        assert_eq!(letters(false, false, 270.0, "L\\F").as_deref(), Some("F\\R"));
        assert_eq!(letters(true, false, 0.0, "LP\\FA").as_deref(), Some("RA\\FA"));
        assert_eq!(letters(true, false, 0.0, " A \\ F ").as_deref(), Some("P\\F"));
        for bad in ["L", "L\\F\\A", "LR\\F", "LL\\F", "X\\F", "\\F", ""] {
            assert_eq!(letters(true, false, 0.0, bad), None, "{bad}");
        }
        assert_eq!(letters(false, false, 30.0, "L\\F"), None);
    }

    #[test]
    fn agrees_with_the_orientation_of_the_view() {
        let letters = |x: f32, y: f32, z: f32| -> String {
            let mut text = String::new();
            for (v, pos, neg) in [(x, 'L', 'R'), (y, 'P', 'A'), (z, 'H', 'F')] {
                if v.abs() > 0.5 {
                    text.push(if v > 0.0 { pos } else { neg });
                }
            }
            text
        };
        let coronal = [1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0];
        for (x, y, rot) in all_views() {
            let o = ImagePlaneCoordinates::corrected_orientation_standard(&coronal, rot, x, y);
            let t = PixelTransform::from_view(x, y, rot);
            let expected = format!("{}\\{}", letters(o[0], o[1], o[2]), letters(o[3], o[4], o[5]));
            assert_eq!(t.patient_orientation("L\\F").as_deref(), Some(expected.as_str()));
        }
    }

    #[test]
    fn preserves_and_scales_radiograph_spacing() {
        for modality in ["DX", "MG", "IO"] {
            for kind in 0..=2usize {
                let mut ds = radiograph_dataset();
                ds.insert(0x0008_0060, modality.to_string());
                if kind > 0 {
                    ds.insert(0x0018_1114, "2".to_string());
                }
                if kind == 2 {
                    ds.insert(0x0028_0030, "0.1\\0.1".to_string());
                    ds.insert(0x0028_0A02, "FIDUCIAL".to_string());
                    ds.insert(0x0028_0A04, "Reference marker".to_string());
                }
                let mut image = stored_image(PixelTransform::IDENTITY);
                image.spacing_x = [0.25, 0.125, 0.1][kind];
                image.spacing_y = image.spacing_x;
                let unchanged = written_over(&image, &ds);
                for &tag in &RADIOGRAPH_ATTRIBUTES {
                    assert_eq!(unchanged.get(&tag), ds.get(&tag));
                }

                image.width /= 2;
                image.spacing_x *= 2.0;
                let scaled = written_over(&image, &ds);
                assert_eq!(scaled.get(&0x0008_0060).map(String::as_str), Some(modality));
                let det: Vec<f32> = scaled[&0x0018_1164]
                    .split('\\')
                    .filter_map(|p| p.parse().ok())
                    .collect();
                assert_eq!(det, vec![0.25, 0.5]);
                let pix: Vec<f64> = scaled[&0x0028_0030]
                    .split('\\')
                    .filter_map(|p| p.parse().ok())
                    .collect();
                assert_eq!(pix, vec![image.spacing_y, image.spacing_x]);
                assert_eq!(
                    scaled.get(&0x0028_0A02).map(String::as_str),
                    [None, Some("GEOMETRY"), Some("FIDUCIAL")][kind]
                );
                if kind == 1 {
                    assert!(scaled.get(&0x0028_0A04).is_some_and(|s| !s.is_empty()));
                }
                if kind == 2 {
                    assert_eq!(
                        scaled.get(&0x0028_0A04).map(String::as_str),
                        Some("Reference marker")
                    );
                }

                let sc = SecondaryCaptureExport::image_edits(&image, 1, false, &source_of(&ds));
                assert!(sc.contains(&ExportEdit::Remove(0x0018_1164)));
                assert!(sc.contains(&ExportEdit::Remove(0x0018_1114)));

                ds.remove(&0x0018_1164);
                assert_eq!(
                    written_over(&image, &ds).get(&0x0008_0060).map(String::as_str),
                    Some("SC")
                );
            }
        }
    }

    #[test]
    fn mirrored_radiograph_loses_what_was_placed_in_its_pixels() {
        let ds = radiograph_dataset();
        let flipped = written_over(&stored_image(PixelTransform::from_view(true, false, 0.0)), &ds);
        assert!(DISPLAY_SHUTTER.iter().all(|t| !flipped.contains_key(t)));
        assert!(!flipped.keys().any(|&t| (0x6000..=0x601E).contains(&(t >> 16))));
        assert!(COLLIMATOR.iter().all(|t| !flipped.contains_key(t)));
        assert!(FIELD_OF_VIEW_PLACEMENT.iter().all(|t| !flipped.contains_key(t)));
        assert_eq!(flipped.get(&0x0018_1147).map(String::as_str), Some("RECTANGLE"));
        assert_eq!(flipped.get(&0x0018_1149).map(String::as_str), Some("430\\350"));
        assert_eq!(flipped.get(&0x0020_0020).map(String::as_str), Some("R\\F"));
        assert_eq!(flipped.get(&0x0028_1040).map(String::as_str), Some("LOG"));
        assert_eq!(flipped.get(&0x0028_1041).map(String::as_str), Some("-1"));
        assert_eq!(flipped.get(&0x0028_0301).map(String::as_str), Some("NO"));
        assert_eq!(flipped.get(&0x0028_2110).map(String::as_str), Some("00"));
        assert_eq!(flipped.get(&0x0028_0004).map(String::as_str), Some("MONOCHROME1"));
        assert_eq!(flipped.get(&0x2050_0020).map(String::as_str), Some("INVERSE"));
        assert_eq!(flipped.get(&0x0008_0060).map(String::as_str), Some("DX"));
        assert!(!flipped.contains_key(&0x0020_0032));
        assert!(!flipped.contains_key(&0x0020_0037));
        assert!(!flipped.contains_key(&0x0020_1041));

        let turned = written_over(&stored_image(PixelTransform::from_view(false, false, 90.0)), &ds);
        assert_eq!(turned.get(&0x0020_0020).map(String::as_str), Some("H\\L"));
        let oblique = written_over(&stored_image(PixelTransform::from_view(false, false, 30.0)), &ds);
        assert_eq!(oblique.get(&0x0020_0020).map(String::as_str), Some(""));

        let mut quadruped = ds.clone();
        quadruped.insert(0x0010_2210, "QUADRUPED".to_string());
        quadruped.insert(0x0020_0020, "LE\\CD".to_string());
        assert_eq!(
            written_over(&stored_image(PixelTransform::from_view(true, false, 0.0)), &quadruped)
                .get(&0x0020_0020)
                .map(String::as_str),
            Some("")
        );
    }

    #[test]
    fn radiograph_in_place_keeps_source_matrix_tags_and_screen_drops_stored_values() {
        let ds = radiograph_dataset();
        let same = written_over(&stored_image(PixelTransform::IDENTITY), &ds);
        assert!(placed_in_source_matrix().iter().all(|t| ds.get(t) == same.get(t)));
        assert_eq!(same.get(&0x6000_0010).map(String::as_str), Some("6"));
        assert_eq!(same.get(&0x0020_0020).map(String::as_str), Some("L\\F"));
        assert_eq!(same.get(&0x0028_1040).map(String::as_str), Some("LOG"));

        let mut picture = stored_image(PixelTransform::IDENTITY);
        picture.bits_per_sample = 8;
        let mut zoomed = picture.clone();
        zoomed.width = 16;
        zoomed.height = 12;
        let zoomed_out = written_over(&zoomed, &ds);
        assert!(placed_in_source_matrix().iter().all(|t| !zoomed_out.contains_key(t)));

        let screen = written_over(&picture, &ds);
        assert!(STORED_VALUE_ATTRIBUTES.iter().all(|t| !screen.contains_key(t)));
        assert_eq!(screen.get(&0x0028_2110).map(String::as_str), Some("00"));
        assert!(!screen.contains_key(&0x2050_0020));
    }

    #[test]
    fn every_export_keeps_lossy_compression_history() {
        let mut compressed = radiograph_dataset();
        compressed.insert(0x0028_2110, "01".to_string());
        compressed.insert(0x0028_2112, "10.5\\2".to_string());
        compressed.insert(0x0028_2114, "ISO_10918_1\\ISO_15444_1".to_string());
        for transform in [
            PixelTransform::IDENTITY,
            PixelTransform::from_view(true, false, 90.0),
            PixelTransform::REFORMATTED,
        ] {
            for (samples, bits) in [(1, 16), (1, 8), (3, 8), (1, 32)] {
                let mut image = stored_image(transform);
                image.samples_per_pixel = samples;
                image.bits_per_sample = bits;
                let out = written_over(&image, &compressed);
                assert_eq!(out.get(&0x0028_2110).map(String::as_str), Some("01"));
                assert_eq!(out.get(&0x0028_2112).map(String::as_str), Some("10.5\\2"));
                assert_eq!(
                    out.get(&0x0028_2114).map(String::as_str),
                    Some("ISO_10918_1\\ISO_15444_1")
                );
                let expects_stored_values = samples == 1 && bits != 8;
                assert_eq!(
                    out.get(&0x0028_1040).map(String::as_str) == Some("LOG"),
                    expects_stored_values
                );
            }
        }
    }

    #[test]
    fn derived_image_type_and_source_slice_geometry() {
        let slice_img = |transform: PixelTransform, width: usize, bits: usize| ExportImage {
            width,
            height: 64,
            samples_per_pixel: 1,
            bits_per_sample: bits,
            is_signed: false,
            offset: -1024,
            slope: 1.0,
            window_width: 400,
            window_level: 40,
            spacing_x: 1.0,
            spacing_y: 1.0,
            slice_thickness: 2.0,
            orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            position: Some([0.0, 0.0, 0.0]),
            slice_position: Some(0.0),
            transform,
        };
        let axial = ExportSource {
            modality: Some("CT".to_string()),
            photometric_interpretation: Some("MONOCHROME2".to_string()),
            rows: Some(64),
            columns: Some(64),
            has_image_position: Some(true),
            has_image_orientation: Some(true),
            image_orientation: Some([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
            image_type: Some("ORIGINAL\\PRIMARY\\AXIAL\\HELIX ".to_string()),
            ..Default::default()
        };
        let img_type_of = |edits: &[ExportEdit]| -> Option<String> {
            edits.iter().rev().find_map(|e| match e {
                ExportEdit::Put(0x0008_0008, v) => Some(v.clone()),
                _ => None,
            })
        };

        // In-place keeps original ImageType.
        let in_place = SecondaryCaptureExport::image_edits(
            &slice_img(PixelTransform::IDENTITY, 64, 16),
            1,
            true,
            &axial,
        );
        assert_eq!(img_type_of(&in_place), None);

        // Changed / derived / secondary-capture sets DERIVED\SECONDARY keeping values 3+.
        let made = [
            (slice_img(PixelTransform::from_view(true, false, 0.0), 64, 16), true),
            (slice_img(PixelTransform::IDENTITY.derived(), 64, 16), true),
            (slice_img(PixelTransform::REFORMATTED, 64, 16), true),
            (slice_img(PixelTransform::IDENTITY, 32, 16), true),
            (slice_img(PixelTransform::IDENTITY, 64, 8), false),
            (slice_img(PixelTransform::IDENTITY, 64, 16), false),
        ];
        for (img, mas) in made {
            let edits = SecondaryCaptureExport::image_edits(&img, 1, mas, &axial);
            assert_eq!(
                img_type_of(&edits).as_deref(),
                Some("DERIVED\\SECONDARY\\AXIAL\\HELIX")
            );
        }

        // Source without 3rd+ values gives DERIVED\SECONDARY.
        for ty in [None, Some(""), Some("ORIGINAL"), Some("ORIGINAL\\PRIMARY"), Some("ORIGINAL\\PRIMARY\\ ")] {
            let mut src = axial.clone();
            src.image_type = ty.map(str::to_string);
            let edits = SecondaryCaptureExport::image_edits(
                &slice_img(PixelTransform::REFORMATTED, 64, 16),
                1,
                true,
                &src,
            );
            assert_eq!(img_type_of(&edits).as_deref(), Some("DERIVED\\SECONDARY"));
        }

        // Source slice geometry dropped on oblique/reformatted planes, kept when mirrored/in-place.
        let own = SecondaryCaptureExport::image_edits(
            &slice_img(PixelTransform::REFORMATTED, 64, 16),
            1,
            true,
            &axial,
        );
        let turned = SecondaryCaptureExport::image_edits(
            &slice_img(PixelTransform::from_view(false, false, 30.0), 64, 16),
            1,
            true,
            &axial,
        );
        let mirrored = SecondaryCaptureExport::image_edits(
            &slice_img(PixelTransform::from_view(true, false, 0.0), 64, 16),
            1,
            true,
            &axial,
        );
        for &tag in &SOURCE_SLICE_GEOMETRY {
            assert!(own.contains(&ExportEdit::Remove(tag)));
            assert!(turned.contains(&ExportEdit::Remove(tag)));
            assert!(!mirrored.contains(&ExportEdit::Remove(tag)));
            assert!(!in_place.contains(&ExportEdit::Remove(tag)));
        }
    }
}

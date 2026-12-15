// SPDX-License-Identifier: LGPL-3.0-only
//! Blanking text burned into the pixels of an anonymised copy.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/deid/mask.rs` (`Rect`, `MaskPlan`,
//! `regions_union`, `apply_mask`, and its tests). This file stays under
//! Ruthos's licence. Ruthos's device templates, review screen and
//! verification pass are not ported: SekhmetX masks only what an ultrasound
//! file itself describes, its image regions, and blanks everything outside
//! them, where scanners burn in the patient's name, ID and date.

use anyhow::{bail, Result};
use dicom_pixeldata::{PhotometricInterpretation, PixelDecoder};

use crate::imaging::us_region::UsRegion;

/// A rectangle in pixel coordinates, inclusive of both corners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl Rect {
    pub fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
}

/// How a file's pixels are handled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaskPlan {
    /// Keep only the pixels inside these rectangles (ultrasound regions).
    KeepOnly(Vec<Rect>),
    /// Blank the pixels inside these rectangles.
    #[allow(dead_code)]
    Blank(Vec<Rect>),
}

impl MaskPlan {
    fn keep(&self, x: u32, y: u32) -> bool {
        match self {
            MaskPlan::KeepOnly(rects) => rects.iter().any(|r| r.contains(x, y)),
            MaskPlan::Blank(rects) => !rects.iter().any(|r| r.contains(x, y)),
        }
    }
}

/// The rectangles of the ultrasound regions, the area to keep.
pub fn regions_union(regions: &[UsRegion]) -> Vec<Rect> {
    regions
        .iter()
        .filter(|r| {
            r.region_location_max_x1 >= r.region_location_min_x0
                && r.region_location_max_y1 >= r.region_location_min_y0
                && r.region_location_min_x0 >= 0
                && r.region_location_min_y0 >= 0
        })
        .map(|r| Rect {
            x0: r.region_location_min_x0 as u32,
            y0: r.region_location_min_y0 as u32,
            x1: r.region_location_max_x1 as u32,
            y1: r.region_location_max_y1 as u32,
        })
        .collect()
}

/// Uncompressed masked samples and the attributes that describe them.
#[derive(Debug, Clone)]
pub struct MaskedPixels {
    pub data: Vec<u8>,
    pub rows: u32,
    pub columns: u32,
    pub frames: u32,
    pub samples_per_pixel: u16,
    pub bits_allocated: u16,
    pub bits_stored: u16,
    pub high_bit: u16,
    pub pixel_representation: u16,
    /// As the decoder delivered it (JPEG colour comes back as RGB).
    pub photometric: String,
}

/// Decode a file's pixel data and apply the plan to every frame.
pub fn apply_mask(obj: &dicom_object::DefaultDicomObject, plan: &MaskPlan) -> Result<MaskedPixels> {
    for f in 0..crate::dicom_index::get_int(obj, dicom_dictionary_std::tags::NUMBER_OF_FRAMES).unwrap_or(1).max(1) as u32 {
        crate::decode_guard::check_frame(obj, f)?;
    }
    let decoded = obj.decode_pixel_data()?;
    let rows = decoded.rows();
    let columns = decoded.columns();
    let frames = decoded.number_of_frames().max(1);
    let spp = decoded.samples_per_pixel().max(1);
    let bits_allocated = decoded.bits_allocated();
    let bps = (bits_allocated as usize).div_ceil(8);
    if bps == 0 || bps > 2 {
        bail!("{bits_allocated}-bit samples cannot be masked");
    }
    let photometric = decoded.photometric_interpretation().clone();
    let mut data = decoded.data().to_vec();
    let frame_len = rows as usize * columns as usize * spp as usize * bps;
    if data.len() < frame_len * frames as usize {
        bail!("pixel data holds {} bytes, expected {} for {frames} frames", data.len(), frame_len * frames as usize);
    }
    // Black is the minimum sample, except MONOCHROME1 where it is the maximum.
    let black: u16 = if photometric == PhotometricInterpretation::Monochrome1 {
        ((1u32 << decoded.bits_stored().clamp(1, 16)) - 1) as u16
    } else {
        0
    };
    let black_bytes = black.to_le_bytes();
    for f in 0..frames as usize {
        let base = f * frame_len;
        for y in 0..rows {
            for x in 0..columns {
                if plan.keep(x, y) {
                    continue;
                }
                let px = base + ((y as usize * columns as usize + x as usize) * spp as usize) * bps;
                for s in 0..spp as usize {
                    let at = px + s * bps;
                    data[at] = black_bytes[0];
                    if bps == 2 {
                        data[at + 1] = black_bytes[1];
                    }
                }
            }
        }
    }
    if data.len() % 2 == 1 {
        data.push(0);
    }
    // Colour from a compressed source is handed back as RGB.
    let photometric = if spp == 3 { "RGB".to_string() } else { photometric.to_string() };
    Ok(MaskedPixels {
        data,
        rows,
        columns,
        frames,
        samples_per_pixel: spp,
        bits_allocated,
        bits_stored: decoded.bits_stored(),
        high_bit: decoded.high_bit(),
        pixel_representation: match decoded.pixel_representation() {
            dicom_pixeldata::PixelRepresentation::Signed => 1,
            _ => 0,
        },
        photometric,
    })
}

/// Put masked pixels into a data set, uncompressed, with matching attributes.
pub fn store(ds: &mut dicom_object::InMemDicomObject, m: MaskedPixels) {
    use dicom_core::{DataElement, PrimitiveValue, VR};
    use dicom_dictionary_std::tags;
    let us = |ds: &mut dicom_object::InMemDicomObject, tag, v: u16| ds.put(DataElement::new(tag, VR::US, PrimitiveValue::from(v)));
    us(ds, tags::ROWS, m.rows as u16);
    us(ds, tags::COLUMNS, m.columns as u16);
    us(ds, tags::SAMPLES_PER_PIXEL, m.samples_per_pixel);
    us(ds, tags::BITS_ALLOCATED, m.bits_allocated);
    us(ds, tags::BITS_STORED, m.bits_stored);
    us(ds, tags::HIGH_BIT, m.high_bit);
    us(ds, tags::PIXEL_REPRESENTATION, m.pixel_representation);
    if m.samples_per_pixel == 3 {
        us(ds, tags::PLANAR_CONFIGURATION, 0);
    }
    ds.put(DataElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, PrimitiveValue::from(m.photometric.as_str())));
    if m.frames > 1 {
        ds.put(DataElement::new(tags::NUMBER_OF_FRAMES, VR::IS, PrimitiveValue::from(m.frames.to_string())));
    }
    ds.put(DataElement::new(tags::BURNED_IN_ANNOTATION, VR::CS, PrimitiveValue::from("NO")));
    let vr = if m.bits_allocated > 8 { VR::OW } else { VR::OB };
    ds.put(DataElement::new(tags::PIXEL_DATA, vr, PrimitiveValue::from(m.data)));
}

#[cfg(test)]
mod tests {
    use super::*;

    // From Ruthos mask.rs tests.
    #[test]
    fn keep_only_and_blank_are_complements() {
        let r = Rect { x0: 2, y0: 2, x1: 4, y1: 4 };
        let keep = MaskPlan::KeepOnly(vec![r]);
        let blank = MaskPlan::Blank(vec![r]);
        assert!(keep.keep(3, 3));
        assert!(!keep.keep(0, 0));
        assert!(!blank.keep(3, 3));
        assert!(blank.keep(0, 0));
    }

    /// An 8 × 6 ultrasound image with its region at columns 2–5, rows 2–4 and
    /// a bright "banner" at the top: the anonymised copy keeps the region,
    /// blanks the banner, and says the text is gone.
    #[test]
    fn an_anonymised_ultrasound_keeps_only_its_regions() {
        use dicom_core::value::{DataSetSequence, Value};
        use dicom_core::{DataElement, PrimitiveValue, VR};
        use dicom_dictionary_std::{tags, uids};
        use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
        let dir = tempfile::tempdir().unwrap();
        let (src, dst) = (dir.path().join("us.dcm"), dir.path().join("anon.dcm"));
        let mut region = InMemDicomObject::new_empty();
        for (t, v) in [
            (tags::REGION_LOCATION_MIN_X0, 2u32),
            (tags::REGION_LOCATION_MIN_Y0, 2),
            (tags::REGION_LOCATION_MAX_X1, 5),
            (tags::REGION_LOCATION_MAX_Y1, 4),
        ] {
            region.put(DataElement::new(t, VR::UL, PrimitiveValue::from(v)));
        }
        region.put(DataElement::new(tags::REGION_SPATIAL_FORMAT, VR::US, PrimitiveValue::from(1u16)));
        let mut o = InMemDicomObject::new_empty();
        let s = |o: &mut InMemDicomObject, t, vr, v: &str| o.put(DataElement::new(t, vr, PrimitiveValue::from(v)));
        s(&mut o, tags::PATIENT_NAME, VR::PN, "PHANTOM^US");
        s(&mut o, tags::MODALITY, VR::CS, "US");
        s(&mut o, tags::SOP_CLASS_UID, VR::UI, uids::ULTRASOUND_IMAGE_STORAGE);
        s(&mut o, tags::SOP_INSTANCE_UID, VR::UI, "2.25.31");
        s(&mut o, tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2");
        s(&mut o, tags::BURNED_IN_ANNOTATION, VR::CS, "YES");
        for (t, v) in [(tags::ROWS, 6u16), (tags::COLUMNS, 8), (tags::BITS_ALLOCATED, 8), (tags::BITS_STORED, 8), (tags::HIGH_BIT, 7), (tags::PIXEL_REPRESENTATION, 0), (tags::SAMPLES_PER_PIXEL, 1)] {
            o.put(DataElement::new(t, VR::US, PrimitiveValue::from(v)));
        }
        o.put(DataElement::new(
            tags::SEQUENCE_OF_ULTRASOUND_REGIONS,
            VR::SQ,
            Value::Sequence(DataSetSequence::from(vec![region])),
        ));
        o.put(DataElement::new(tags::PIXEL_DATA, VR::OB, PrimitiveValue::from(vec![200u8; 48])));
        o.with_meta(
            FileMetaTableBuilder::new()
                .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                .media_storage_sop_class_uid(uids::ULTRASOUND_IMAGE_STORAGE)
                .media_storage_sop_instance_uid("2.25.31"),
        )
        .unwrap()
        .write_to_file(&src)
        .unwrap();
        let (mut map, mut n) = (std::collections::HashMap::new(), 0usize);
        crate::export::anonymize_dicom_file(&src, &dst, &crate::export::AnonymizeOptions::default(), &mut map, &mut n).unwrap();
        let out = dicom_object::open_file(&dst).unwrap();
        let px = out.element(tags::PIXEL_DATA).unwrap().to_bytes().unwrap().to_vec();
        for y in 0..6 {
            for x in 0..8 {
                let inside = (2..=5).contains(&x) && (2..=4).contains(&y);
                assert_eq!(px[y * 8 + x], if inside { 200 } else { 0 }, "pixel {x},{y}");
            }
        }
        assert_eq!(out.element(tags::BURNED_IN_ANNOTATION).unwrap().to_str().unwrap().trim(), "NO");
        assert_ne!(out.element(tags::PATIENT_NAME).unwrap().to_str().unwrap().trim(), "PHANTOM^US");
    }
}

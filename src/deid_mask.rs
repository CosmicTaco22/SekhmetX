// SPDX-License-Identifier: LGPL-3.0-only
//! Blanking text burned into the pixels of an anonymised copy.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/deid/mask.rs` (`Rect`, `MaskPlan`,
//! `regions_union`, `apply_mask`, `MaskTemplate`, and its tests; template
//! storage after `crates/ruthos-core/src/teaching.rs`). This file stays under
//! Ruthos's licence.
//!
//! An ultrasound file with image regions keeps only those regions; the
//! scanner burns the patient's name, ID and date outside them. A device
//! template (rectangles the user drew over burned-in text, saved for one
//! maker, model and image size) is blanked as well, inside or outside the
//! regions. The verification pass is in `crate::deid_verify`.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use dicom_pixeldata::{PhotometricInterpretation, PixelDecoder};

use crate::imaging::us_region::UsRegion;

/// A rectangle in pixel coordinates, inclusive of both corners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Blank the pixels inside these rectangles (a device template).
    Blank(Vec<Rect>),
    /// Keep only the regions, and blank these rectangles as well: for
    /// machines whose region includes the header band.
    Combined { keep: Vec<Rect>, blank: Vec<Rect> },
}

impl MaskPlan {
    fn keep(&self, x: u32, y: u32) -> bool {
        match self {
            MaskPlan::KeepOnly(rects) => rects.iter().any(|r| r.contains(x, y)),
            MaskPlan::Blank(rects) => !rects.iter().any(|r| r.contains(x, y)),
            MaskPlan::Combined { keep, blank } => {
                keep.iter().any(|r| r.contains(x, y)) && !blank.iter().any(|r| r.contains(x, y))
            }
        }
    }

    /// The plan for a file: its regions to keep and rectangles to blank.
    pub fn of(keep: Vec<Rect>, blank: Vec<Rect>) -> Option<Self> {
        match (keep.is_empty(), blank.is_empty()) {
            (true, true) => None,
            (false, true) => Some(MaskPlan::KeepOnly(keep)),
            (true, false) => Some(MaskPlan::Blank(blank)),
            (false, false) => Some(MaskPlan::Combined { keep, blank }),
        }
    }
}

/// A device mask template: rectangles to blank for one machine and matrix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaskTemplate {
    pub manufacturer: String,
    pub model: String,
    pub columns: u32,
    pub rows: u32,
    pub rects: Vec<Rect>,
}

impl MaskTemplate {
    /// File stem the template is saved under.
    pub fn key(manufacturer: &str, model: &str, columns: u32, rows: u32) -> String {
        let clean = |s: &str| {
            s.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
                .collect::<String>()
                .trim_matches('-')
                .to_string()
        };
        format!("{}__{}__{columns}x{rows}", clean(manufacturer), clean(model))
    }

    fn own_key(&self) -> String {
        Self::key(&self.manufacturer, &self.model, self.columns, self.rows)
    }
}

/// Where templates are kept: one JSON file each.
fn template_dir() -> std::path::PathBuf {
    crate::crash_log::app_data_dir().join("mask_templates")
}

/// Every saved template (Ruthos `teaching::load_templates`).
pub fn load_templates() -> Vec<MaskTemplate> {
    let Ok(dir) = std::fs::read_dir(template_dir()) else { return Vec::new() };
    let mut out: Vec<MaskTemplate> = dir
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect();
    out.sort_by_key(MaskTemplate::own_key);
    out
}

/// Save a template, replacing the one for the same device and size.
pub fn save_template(t: &MaskTemplate) -> Result<std::path::PathBuf> {
    let dir = template_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.json", t.own_key()));
    std::fs::write(&path, serde_json::to_string_pretty(t)?)?;
    Ok(path)
}

/// Remove the template for a device and size; whether there was one.
pub fn remove_template(manufacturer: &str, model: &str, columns: u32, rows: u32) -> bool {
    std::fs::remove_file(template_dir().join(format!("{}.json", MaskTemplate::key(manufacturer, model, columns, rows)))).is_ok()
}

/// The template for a device and size among `templates`.
pub fn find_template<'a>(templates: &'a [MaskTemplate], manufacturer: &str, model: &str, columns: u32, rows: u32) -> Option<&'a MaskTemplate> {
    let key = MaskTemplate::key(manufacturer, model, columns, rows);
    templates.iter().find(|t| t.own_key() == key)
}

/// A file's maker, model, columns and rows, for its template.
pub fn device_of(obj: &dicom_object::InMemDicomObject) -> (String, String, u32, u32) {
    use dicom_dictionary_std::tags;
    let text = |t| obj.element(t).ok().and_then(|e| e.to_str().ok()).map(|s| s.trim().to_string()).unwrap_or_default();
    let num = |t| obj.element(t).ok().and_then(|e| e.to_int::<u32>().ok()).unwrap_or(0);
    (text(tags::MANUFACTURER), text(tags::MANUFACTURER_MODEL_NAME), num(tags::COLUMNS), num(tags::ROWS))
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

    /// Ruthos `combined_keeps_regions_and_blanks_the_band`.
    #[test]
    fn combined_keeps_regions_and_blanks_the_band() {
        let keep = Rect { x0: 0, y0: 0, x1: 9, y1: 9 };
        let band = Rect { x0: 0, y0: 0, x1: 9, y1: 1 };
        let plan = MaskPlan::Combined { keep: vec![keep], blank: vec![band] };
        assert!(plan.keep(5, 5));
        assert!(!plan.keep(5, 1), "the band inside the region is blanked");
        assert!(!plan.keep(12, 5), "outside the region is blanked");
        assert_eq!(MaskPlan::of(vec![], vec![]), None);
        assert_eq!(MaskPlan::of(vec![keep], vec![]), Some(MaskPlan::KeepOnly(vec![keep])));
        assert_eq!(MaskPlan::of(vec![], vec![band]), Some(MaskPlan::Blank(vec![band])));
    }

    /// Ruthos `template_key_is_filesystem_safe`.
    #[test]
    fn template_key_is_filesystem_safe() {
        assert_eq!(MaskTemplate::key("GEMS Ultrasound", "Vivid q", 636, 422), "gems-ultrasound__vivid-q__636x422");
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
        s(&mut o, tags::MANUFACTURER, VR::LO, "ACME");
        s(&mut o, tags::MANUFACTURER_MODEL_NAME, VR::LO, "Echo 1");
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

        // A template for this scanner blanks a band inside the region too;
        // one for another image size does not apply.
        let band = Rect { x0: 0, y0: 2, x1: 7, y1: 2 };
        let template = |columns| MaskTemplate { manufacturer: "ACME".into(), model: "Echo 1".into(), columns, rows: 6, rects: vec![band] };
        for (columns, used) in [(8, true), (10, false)] {
            let opts = crate::export::AnonymizeOptions { templates: vec![template(columns)], ..Default::default() };
            let got = crate::export::anonymize_dicom_file(&src, &dst, &opts, &mut map, &mut n).unwrap();
            assert_eq!(got.is_some(), used);
            let px = dicom_object::open_file(&dst).unwrap().element(tags::PIXEL_DATA).unwrap().to_bytes().unwrap().to_vec();
            assert_eq!(px[2 * 8 + 3], if used { 0 } else { 200 }, "the band, {columns} columns");
            assert_eq!(px[3 * 8 + 3], 200, "the rest of the region stays");
        }
    }
}

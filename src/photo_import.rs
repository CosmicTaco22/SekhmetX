// SPDX-License-Identifier: LGPL-3.0-only
//! Secondary Capture: turning ordinary pictures (JPEG, PNG) into DICOM.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/sc.rs` (`convert_pictures`, `load_rgb`,
//! `is_grayscale`, `build_object`, `to_person_name`, `normalise_date`, and its
//! tests), without the veterinary fields. This file stays under Ruthos's
//! licence.
//!
//! Clinical photos, endoscopy stills and scanned films arrive as JPEG or PNG.
//! Horos imports them as Secondary Capture objects after asking for the
//! patient; so does this. Pixels are stored as uncompressed 8-bit RGB (EXIF
//! orientation applied), or as greyscale when the picture has no colour, one
//! instance per picture, all in one series.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dicom_core::value::PrimitiveValue;
use dicom_core::{DataElement, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
use image::ImageDecoder;

/// What the user fills in before importing pictures.
#[derive(Debug, Clone, Default)]
pub struct PictureInfo {
    /// Free text; "Smith, Anna" or "Anna Smith" both work.
    pub patient_name: String,
    pub patient_id: String,
    /// `YYYY-MM-DD`, `DD/MM/YYYY` or `YYYYMMDD`, optional.
    pub birth_date: String,
    /// `M`, `F`, `O` or empty.
    pub sex: String,
    pub accession: String,
    pub study_description: String,
    pub series_description: String,
    /// DICOM modality, e.g. `XC` (external camera), `OT`, `ES`.
    pub modality: String,
    /// Add a series to this study instead of making a new one.
    pub existing_study_uid: Option<String>,
    /// Longest edge in pixels; larger pictures are scaled down.
    pub max_edge: Option<u32>,
}

/// Convert each picture and write the DICOM files into `out_dir`.
/// Returns the written paths in input order.
pub fn convert_pictures(pictures: &[PathBuf], info: &PictureInfo, out_dir: &Path) -> Result<Vec<PathBuf>> {
    if pictures.is_empty() {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(out_dir)?;
    let study_uid = info.existing_study_uid.clone().unwrap_or_else(crate::sr_write::new_uid);
    let series_uid = crate::sr_write::new_uid();
    let (today, time) = crate::sr_write::dicom_now();
    let mut out = Vec::with_capacity(pictures.len());
    for (i, path) in pictures.iter().enumerate() {
        let rgb = load_rgb(path, info.max_edge)?;
        let sop_uid = crate::sr_write::new_uid();
        let picture = if is_grayscale(&rgb) { Picture::Gray(to_gray(&rgb)) } else { Picture::Rgb(rgb) };
        let obj = build_object(&picture, info, &study_uid, &series_uid, &sop_uid, &today, &time, i as u32 + 1);
        let file_path = out_dir.join(format!("{sop_uid}.dcm"));
        obj.with_meta(
            FileMetaTableBuilder::new()
                .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                .media_storage_sop_class_uid(uids::SECONDARY_CAPTURE_IMAGE_STORAGE)
                .media_storage_sop_instance_uid(sop_uid.clone()),
        )?
        .write_to_file(&file_path)?;
        out.push(file_path);
    }
    Ok(out)
}

/// Decode a picture to 8-bit RGB with EXIF orientation applied and an
/// optional size cap.
pub fn load_rgb(path: &Path, max_edge: Option<u32>) -> Result<image::RgbImage> {
    let what = || path.display().to_string();
    let reader = image::ImageReader::open(path)?.with_guessed_format().with_context(what)?;
    let mut decoder = reader.into_decoder().with_context(what)?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).with_context(what)?;
    img.apply_orientation(orientation);
    if let Some(max) = max_edge {
        let (w, h) = (img.width(), img.height());
        let long = w.max(h);
        if long > max && long > 0 {
            let scale = max as f64 / long as f64;
            let nw = ((w as f64 * scale).round() as u32).max(1);
            let nh = ((h as f64 * scale).round() as u32).max(1);
            img = img.resize(nw, nh, image::imageops::FilterType::Triangle);
        }
    }
    Ok(img.to_rgb8())
}

/// Pixel payload chosen for a picture.
enum Picture {
    Rgb(image::RgbImage),
    /// Exported radiographs and scanned films are greyscale JPEGs; stored as
    /// MONOCHROME2 they take window/level and colour tables, at a third of the size.
    Gray(image::GrayImage),
}

/// True when practically every pixel has equal R, G and B.
pub fn is_grayscale(img: &image::RgbImage) -> bool {
    let n = (img.width() as usize) * (img.height() as usize);
    if n == 0 {
        return false;
    }
    let allowed_off = n / 1000; // 0.1% of pixels may carry JPEG chroma noise
    let mut off = 0usize;
    for p in img.pixels() {
        let [r, g, b] = p.0;
        if r.abs_diff(g) > 6 || g.abs_diff(b) > 6 || r.abs_diff(b) > 6 {
            off += 1;
            if off > allowed_off {
                return false;
            }
        }
    }
    true
}

fn to_gray(img: &image::RgbImage) -> image::GrayImage {
    let mut out = image::GrayImage::new(img.width(), img.height());
    for (src, dst) in img.pixels().zip(out.pixels_mut()) {
        let [r, g, b] = src.0;
        dst.0[0] = ((r as u16 + g as u16 + b as u16) / 3) as u8;
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn build_object(
    picture: &Picture,
    info: &PictureInfo,
    study_uid: &str,
    series_uid: &str,
    sop_uid: &str,
    today: &str,
    time: &str,
    instance_number: u32,
) -> InMemDicomObject {
    let (w, h, samples, photometric, mut pixels) = match picture {
        Picture::Rgb(rgb) => {
            let (w, h) = rgb.dimensions();
            (w, h, 3u16, "RGB", rgb.as_raw().clone())
        }
        Picture::Gray(gray) => {
            let (w, h) = gray.dimensions();
            (w, h, 1u16, "MONOCHROME2", gray.as_raw().clone())
        }
    };
    if pixels.len() % 2 == 1 {
        pixels.push(0);
    }
    let study_date = normalise_date("").unwrap_or_else(|| today.to_string());
    let mut obj = InMemDicomObject::new_empty();
    let mut put_str = |tag, vr, s: &str| {
        if !s.trim().is_empty() {
            obj.put(DataElement::new(tag, vr, PrimitiveValue::from(s.trim())));
        }
    };
    put_str(tags::SPECIFIC_CHARACTER_SET, VR::CS, "ISO_IR 192");
    put_str(tags::SOP_CLASS_UID, VR::UI, uids::SECONDARY_CAPTURE_IMAGE_STORAGE);
    put_str(tags::SOP_INSTANCE_UID, VR::UI, sop_uid);
    put_str(tags::STUDY_DATE, VR::DA, &study_date);
    put_str(tags::SERIES_DATE, VR::DA, &study_date);
    put_str(tags::CONTENT_DATE, VR::DA, &study_date);
    put_str(tags::STUDY_TIME, VR::TM, time);
    put_str(tags::SERIES_TIME, VR::TM, time);
    put_str(tags::CONTENT_TIME, VR::TM, time);
    put_str(tags::MODALITY, VR::CS, if info.modality.trim().is_empty() { "OT" } else { &info.modality });
    put_str(tags::CONVERSION_TYPE, VR::CS, "WSD");
    put_str(tags::MANUFACTURER, VR::LO, "SekhmetX");
    put_str(tags::STUDY_DESCRIPTION, VR::LO, &info.study_description);
    put_str(tags::ACCESSION_NUMBER, VR::SH, info.accession.trim());
    put_str(
        tags::SERIES_DESCRIPTION,
        VR::LO,
        if info.series_description.trim().is_empty() { "Pictures" } else { &info.series_description },
    );
    put_str(tags::PATIENT_NAME, VR::PN, &to_person_name(&info.patient_name));
    put_str(tags::PATIENT_ID, VR::LO, &info.patient_id);
    if let Some(d) = normalise_date(&info.birth_date) {
        put_str(tags::PATIENT_BIRTH_DATE, VR::DA, &d);
    }
    put_str(tags::PATIENT_SEX, VR::CS, &info.sex.to_ascii_uppercase());
    put_str(tags::STUDY_INSTANCE_UID, VR::UI, study_uid);
    put_str(tags::SERIES_INSTANCE_UID, VR::UI, series_uid);
    put_str(tags::STUDY_ID, VR::SH, "1");
    put_str(tags::SERIES_NUMBER, VR::IS, "9700");
    put_str(tags::INSTANCE_NUMBER, VR::IS, &instance_number.to_string());
    put_str(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, photometric);
    put_str(tags::BURNED_IN_ANNOTATION, VR::CS, "NO");
    if samples == 1 {
        put_str(tags::WINDOW_CENTER, VR::DS, "128");
        put_str(tags::WINDOW_WIDTH, VR::DS, "256");
    }
    let us = |obj: &mut InMemDicomObject, tag, v: u16| obj.put(DataElement::new(tag, VR::US, PrimitiveValue::from(v)));
    obj.put(DataElement::new(tags::IMAGE_TYPE, VR::CS, PrimitiveValue::from("DERIVED\\SECONDARY")));
    us(&mut obj, tags::SAMPLES_PER_PIXEL, samples);
    if samples == 3 {
        us(&mut obj, tags::PLANAR_CONFIGURATION, 0);
    }
    us(&mut obj, tags::ROWS, h as u16);
    us(&mut obj, tags::COLUMNS, w as u16);
    us(&mut obj, tags::BITS_ALLOCATED, 8);
    us(&mut obj, tags::BITS_STORED, 8);
    us(&mut obj, tags::HIGH_BIT, 7);
    us(&mut obj, tags::PIXEL_REPRESENTATION, 0);
    obj.put(DataElement::new(tags::PIXEL_DATA, VR::OB, PrimitiveValue::from(pixels)));
    obj
}

/// "Smith, Anna" -> "Smith^Anna"; "Anna" -> "Anna"; caret names pass through.
pub fn to_person_name(s: &str) -> String {
    let s = s.trim();
    if s.contains('^') {
        return s.to_string();
    }
    match s.split_once(',') {
        Some((family, given)) => format!("{}^{}", family.trim(), given.trim()),
        None => s.to_string(),
    }
}

/// Accepts `YYYY-MM-DD`, `YYYY/MM/DD`, `DD/MM/YYYY` or `YYYYMMDD`; returns DA.
pub fn normalise_date(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() != 8 {
        return None;
    }
    // Day-first (DD/MM/YYYY) when the last four digits look like a year and
    // the first two cannot be a year prefix.
    let separators = s.chars().filter(|c| !c.is_ascii_digit()).count();
    let (y, m, d) = if separators > 0
        && !s.starts_with(|c: char| c.is_ascii_digit() && s[..4].chars().all(|c| c.is_ascii_digit()))
    {
        (&digits[4..8], &digits[2..4], &digits[0..2])
    } else {
        (&digits[0..4], &digits[4..6], &digits[6..8])
    };
    let month: u32 = m.parse().ok()?;
    let day: u32 = d.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(format!("{y}{m}{d}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // From Ruthos sc.rs tests.
    #[test]
    fn names_and_dates() {
        assert_eq!(to_person_name("Smith, Anna"), "Smith^Anna");
        assert_eq!(to_person_name("Anna"), "Anna");
        assert_eq!(normalise_date("2024-03-09").as_deref(), Some("20240309"));
        assert_eq!(normalise_date("20240309").as_deref(), Some("20240309"));
        assert_eq!(normalise_date("09/03/2024").as_deref(), Some("20240309"));
        assert_eq!(normalise_date("2024-13-01"), None);
        assert_eq!(normalise_date(""), None);
    }

    // From Ruthos sc.rs tests: a colour PNG and a grey JPEG round trip.
    #[test]
    fn pictures_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let mut img = image::RgbImage::new(64, 48);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgb([x as u8 * 4, y as u8 * 5, 128]);
        }
        let png = dir.path().join("photo.png");
        img.save(&png).unwrap();
        let mut grey = image::RgbImage::new(40, 30);
        for (x, _y, p) in grey.enumerate_pixels_mut() {
            let v = (x * 6) as u8;
            *p = image::Rgb([v, v, v]);
        }
        assert!(is_grayscale(&grey));
        let jpg = dir.path().join("film.jpg");
        grey.save(&jpg).unwrap();
        let info = PictureInfo {
            patient_name: "Phantom, Photo".into(),
            patient_id: "P42".into(),
            modality: "XC".into(),
            study_description: "Skin lesion".into(),
            ..Default::default()
        };
        let files = convert_pictures(&[png, jpg], &info, &dir.path().join("out")).unwrap();
        assert_eq!(files.len(), 2);
        let colour = crate::frame::load_frame(&files[0], 0).unwrap();
        assert_eq!((colour.width, colour.height), (64, 48));
        assert!(matches!(colour.pixels, crate::frame::Pixels::Rgba(_)));
        let mono = crate::frame::load_frame(&files[1], 0).unwrap();
        let crate::frame::Pixels::Gray(px) = &mono.pixels else { panic!("a grey picture stays grey") };
        assert!(px[39] > px[0], "brighter to the right: {} {}", px[0], px[39]);
        let obj = dicom_object::open_file(&files[0]).unwrap();
        let get = |t| obj.element(t).unwrap().to_str().unwrap().trim_end_matches('\0').to_string();
        assert_eq!(get(tags::PATIENT_NAME), "Phantom^Photo");
        assert_eq!(get(tags::MODALITY), "XC");
        assert_eq!(get(tags::SOP_CLASS_UID), uids::SECONDARY_CAPTURE_IMAGE_STORAGE);
        let second = dicom_object::open_file(&files[1]).unwrap();
        assert_eq!(
            second.element(tags::SERIES_INSTANCE_UID).unwrap().to_str().unwrap(),
            obj.element(tags::SERIES_INSTANCE_UID).unwrap().to_str().unwrap(),
            "one series"
        );
    }
}

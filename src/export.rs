use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dicom_core::value::Value as DicomValue;
use dicom_core::{DataElement, PrimitiveValue, Tag, VR};
use dicom_dictionary_std::tags;
use dicom_object::{open_file, InMemDicomObject};

use crate::dicom_index::SliceRef;
use crate::frame::{load_frame, Frame};
use crate::imaging::clut::ColourTableBook;
use crate::imaging::convolution::FACTORY_CONVOLUTIONS;
use crate::imaging::Window;

/// Options controlling DICOM de-identification (`anonymize-export`).
#[derive(Clone, Debug)]
pub struct AnonymizeOptions {
    pub patient_name: String,
    pub patient_id: String,
    pub strip_private_tags: bool,
    pub regenerate_uids: bool,
    pub clear_dates: bool,
    /// Blank the pixels outside an ultrasound file's image regions, where the
    /// scanner burns in the patient's details (`crate::deid_mask`, from Ruthos).
    pub mask_outside_us_regions: bool,
    /// Attributes the user chose to blank after the check of the copy
    /// (`crate::deid_verify`), removed wherever they appear.
    pub blank_tags: Vec<Tag>,
    /// Device templates of burned-in text to blank (`crate::deid_mask`),
    /// applied to files of the same maker, model and image size.
    pub templates: Vec<crate::deid_mask::MaskTemplate>,
    /// A teaching copy (`crate::teaching`, from Ruthos): dates shifted by the
    /// case's offset instead of replaced, UIDs derived from the case secret,
    /// and the case title as the study description.
    pub teaching: Option<TeachingCopy>,
}

/// What a teaching copy takes from its case.
#[derive(Clone, Debug)]
pub struct TeachingCopy {
    pub secret: [u8; 32],
    pub shift: crate::teaching::DateShift,
    pub title: String,
}

impl Default for AnonymizeOptions {
    fn default() -> Self {
        Self {
            patient_name: "ANONYMIZED".to_string(),
            patient_id: "ANON0001".to_string(),
            strip_private_tags: true,
            regenerate_uids: true,
            clear_dates: true,
            mask_outside_us_regions: true,
            blank_tags: Vec::new(),
            templates: Vec::new(),
            teaching: None,
        }
    }
}

/// Renders a single `Frame` with the given presentation settings and writes a PNG file.
pub fn export_frame_png(
    frame: &Frame,
    window: Window,
    invert: bool,
    clut_name: &str,
    conv_idx: Option<usize>,
    out_path: &Path,
) -> Result<()> {
    let (w, h, rgba) = render_frame_rgba(frame, window, invert, clut_name, conv_idx);
    image::save_buffer(out_path, &rgba, w, h, image::ColorType::Rgba8)
        .with_context(|| format!("failed to write PNG {}", out_path.display()))
}

/// Renders `frame` as shown (window, invert, colour table, filter): width, height
/// and RGBA pixels.
pub fn render_frame_rgba(
    frame: &Frame,
    window: Window,
    invert: bool,
    clut_name: &str,
    conv_idx: Option<usize>,
) -> (u32, u32, Vec<u8>) {
    let display_frame = conv_idx
        .and_then(|i| FACTORY_CONVOLUTIONS.get(i))
        .map(|k| frame.with_convolution(&k.to_convolution()));
    let src = display_frame.as_ref().unwrap_or(frame);
    let clut = ColourTableBook::table_named(clut_name);
    let rgba = src.render_with_clut(window, invert != src.inverts, clut.as_ref());
    (src.width, src.height, rgba)
}

/// Exports `slices` as an animated GIF cine movie (`anonymize-export`), downscaling
/// frames to at most `512` px per side so files stay compact and responsive.
pub fn export_series_gif(
    slices: &[SliceRef],
    window: Option<Window>,
    invert: bool,
    clut_name: &str,
    conv_idx: Option<usize>,
    fps: f32,
    out_path: &Path,
) -> Result<usize> {
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame as GifFrame, RgbaImage};

    let file = std::fs::File::create(out_path)
        .with_context(|| format!("failed to create GIF {}", out_path.display()))?;
    let mut encoder = GifEncoder::new_with_speed(file, 10);
    encoder.set_repeat(Repeat::Infinite)?;

    let delay_ms = (1000.0 / fps.clamp(1.0, 60.0)).round() as u32;
    let clut = ColourTableBook::table_named(clut_name);
    let mut count = 0usize;

    for sref in slices {
        let Ok(raw_frame) = load_frame(&sref.path, sref.frame) else {
            continue;
        };
        let display_frame = conv_idx
            .and_then(|i| FACTORY_CONVOLUTIONS.get(i))
            .map(|k| raw_frame.with_convolution(&k.to_convolution()));
        let src = display_frame.as_ref().unwrap_or(&raw_frame);
        let w = window.unwrap_or_else(|| src.default_window());
        let rgba = src.render_with_clut(w, invert != src.inverts, clut.as_ref());
        let Some(img) = RgbaImage::from_raw(src.width, src.height, rgba) else {
            continue;
        };
        let resized = if src.width > 512 || src.height > 512 {
            let scale = 512.0 / src.width.max(src.height) as f32;
            let nw = ((src.width as f32 * scale).round() as u32).max(1);
            let nh = ((src.height as f32 * scale).round() as u32).max(1);
            image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let frame = GifFrame::from_parts(resized, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1));
        encoder.encode_frame(frame)?;
        count += 1;
    }
    Ok(count)
}

/// Writes an uncompressed 24-bit BGR RIFF AVI movie (zero external codecs/tools needed).
pub fn write_avi_rgb24(out_path: &Path, width: u32, height: u32, fps: u32, frames_rgba: &[Vec<u8>]) -> Result<()> {
    use std::io::Write;
    let fps = fps.clamp(1, 60);
    let n_frames = frames_rgba.len() as u32;
    if n_frames == 0 || width == 0 || height == 0 {
        anyhow::bail!("empty video");
    }
    let row_stride = (width * 3).div_ceil(4) * 4;
    let frame_bytes = row_stride * height;
    let usec_per_frame = 1_000_000 / fps;

    // Build hdrl LIST
    let mut avih = Vec::with_capacity(56);
    avih.extend_from_slice(&usec_per_frame.to_le_bytes());
    avih.extend_from_slice(&(frame_bytes * fps).to_le_bytes()); // max bytes/sec
    avih.extend_from_slice(&0u32.to_le_bytes());
    avih.extend_from_slice(&0x10u32.to_le_bytes()); // AVIF_HASINDEX
    avih.extend_from_slice(&n_frames.to_le_bytes());
    avih.extend_from_slice(&0u32.to_le_bytes());
    avih.extend_from_slice(&1u32.to_le_bytes()); // 1 stream
    avih.extend_from_slice(&frame_bytes.to_le_bytes());
    avih.extend_from_slice(&width.to_le_bytes());
    avih.extend_from_slice(&height.to_le_bytes());
    avih.extend_from_slice(&[0u8; 16]);

    let mut strh = Vec::with_capacity(56);
    strh.extend_from_slice(b"vids");
    strh.extend_from_slice(b"DIB ");
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&1u32.to_le_bytes()); // scale
    strh.extend_from_slice(&fps.to_le_bytes()); // rate
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&n_frames.to_le_bytes());
    strh.extend_from_slice(&frame_bytes.to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&[0u8; 8]); // rcFrame

    let mut strf = Vec::with_capacity(40);
    strf.extend_from_slice(&40u32.to_le_bytes());
    strf.extend_from_slice(&(width as i32).to_le_bytes());
    strf.extend_from_slice(&(height as i32).to_le_bytes());
    strf.extend_from_slice(&1u16.to_le_bytes()); // planes
    strf.extend_from_slice(&24u16.to_le_bytes()); // bpp
    strf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    strf.extend_from_slice(&frame_bytes.to_le_bytes());
    strf.extend_from_slice(&[0u8; 16]);

    let mut strl = Vec::new();
    strl.extend_from_slice(b"strl");
    strl.extend_from_slice(b"strh");
    strl.extend_from_slice(&(strh.len() as u32).to_le_bytes());
    strl.extend_from_slice(&strh);
    strl.extend_from_slice(b"strf");
    strl.extend_from_slice(&(strf.len() as u32).to_le_bytes());
    strl.extend_from_slice(&strf);

    let mut hdrl = Vec::new();
    hdrl.extend_from_slice(b"hdrl");
    hdrl.extend_from_slice(b"avih");
    hdrl.extend_from_slice(&(avih.len() as u32).to_le_bytes());
    hdrl.extend_from_slice(&avih);
    hdrl.extend_from_slice(b"LIST");
    hdrl.extend_from_slice(&(strl.len() as u32).to_le_bytes());
    hdrl.extend_from_slice(&strl);

    let movi_data_len = 4 + n_frames * (8 + frame_bytes);
    let idx1_len = n_frames * 16;
    let riff_len = 4 + (8 + hdrl.len() as u32) + (8 + movi_data_len) + (8 + idx1_len);

    let mut f = std::fs::File::create(out_path)
        .with_context(|| format!("failed to create AVI {}", out_path.display()))?;
    f.write_all(b"RIFF")?;
    f.write_all(&riff_len.to_le_bytes())?;
    f.write_all(b"AVI ")?;
    f.write_all(b"LIST")?;
    f.write_all(&(hdrl.len() as u32).to_le_bytes())?;
    f.write_all(&hdrl)?;
    f.write_all(b"LIST")?;
    f.write_all(&movi_data_len.to_le_bytes())?;
    f.write_all(b"movi")?;

    let mut bgr_buf = vec![0u8; frame_bytes as usize];
    for rgba in frames_rgba {
        bgr_buf.fill(0);
        for y in 0..height as usize {
            let src_y = (height as usize - 1) - y; // BMP/AVI bottom-up
            for x in 0..width as usize {
                let s = (src_y * width as usize + x) * 4;
                let d = y * row_stride as usize + x * 3;
                if s + 2 < rgba.len() && d + 2 < bgr_buf.len() {
                    bgr_buf[d] = rgba[s + 2];
                    bgr_buf[d + 1] = rgba[s + 1];
                    bgr_buf[d + 2] = rgba[s];
                }
            }
        }
        f.write_all(b"00db")?;
        f.write_all(&frame_bytes.to_le_bytes())?;
        f.write_all(&bgr_buf)?;
    }

    f.write_all(b"idx1")?;
    f.write_all(&idx1_len.to_le_bytes())?;
    let mut offset = 4u32;
    for _ in 0..n_frames {
        f.write_all(b"00db")?;
        f.write_all(&0x10u32.to_le_bytes())?; // AVIIF_KEYFRAME
        f.write_all(&offset.to_le_bytes())?;
        f.write_all(&frame_bytes.to_le_bytes())?;
        offset += 8 + frame_bytes;
    }
    Ok(())
}

/// Exports `slices` as an `.mp4` (via `ffmpeg` if installed on PATH) or pure-Rust `.avi` movie.
pub fn export_series_video(
    slices: &[SliceRef],
    window: Option<Window>,
    invert: bool,
    clut_name: &str,
    conv_idx: Option<usize>,
    fps: f32,
    out_path: &Path,
) -> Result<usize> {
    use image::RgbaImage;
    let clut = ColourTableBook::table_named(clut_name);
    let mut frames = Vec::new();
    let mut dims: Option<(u32, u32)> = None;

    for sref in slices {
        let Ok(raw_frame) = load_frame(&sref.path, sref.frame) else {
            continue;
        };
        let display_frame = conv_idx
            .and_then(|i| FACTORY_CONVOLUTIONS.get(i))
            .map(|k| raw_frame.with_convolution(&k.to_convolution()));
        let src = display_frame.as_ref().unwrap_or(&raw_frame);
        let w = window.unwrap_or_else(|| src.default_window());
        let rgba = src.render_with_clut(w, invert != src.inverts, clut.as_ref());
        let Some(img) = RgbaImage::from_raw(src.width, src.height, rgba) else {
            continue;
        };
        let (tw, th) = if let Some(d) = dims {
            d
        } else {
            let max_side = 512.0;
            let (nw, nh) = if src.width > 512 || src.height > 512 {
                let scale = max_side / src.width.max(src.height) as f32;
                (
                    (((src.width as f32 * scale).round() as u32) & !1).max(2),
                    (((src.height as f32 * scale).round() as u32) & !1).max(2),
                )
            } else {
                ((src.width & !1).max(2), (src.height & !1).max(2))
            };
            dims = Some((nw, nh));
            (nw, nh)
        };
        let resized = if img.width() != tw || img.height() != th {
            image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        frames.push(resized.into_raw());
    }
    let Some((tw, th)) = dims else {
        anyhow::bail!("no decodable frames to export");
    };
    let fps_u32 = fps.clamp(1.0, 60.0).round() as u32;
    let is_mp4 = out_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    if is_mp4 {
        let tmp = tempfile::TempDir::new()?;
        let avi_tmp = tmp.path().join("tmp.avi");
        write_avi_rgb24(&avi_tmp, tw, th, fps_u32, &frames)?;
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-y",
                "-i",
                &avi_tmp.to_string_lossy(),
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                &out_path.to_string_lossy(),
            ])
            .status();
        match status {
            Ok(s) if s.success() => return Ok(frames.len()),
            _ => {
                // Fallback: save as .avi beside the requested path so export never fails without ffmpeg
                let fallback = out_path.with_extension("avi");
                write_avi_rgb24(&fallback, tw, th, fps_u32, &frames)?;
                return Ok(frames.len());
            }
        }
    }
    write_avi_rgb24(out_path, tw, th, fps_u32, &frames)?;
    Ok(frames.len())
}

/// Exports every slice in `slices` as sequentially numbered PNGs inside `out_dir`.
pub fn export_series_png(
    slices: &[SliceRef],
    window: Option<Window>,
    invert: bool,
    clut_name: &str,
    conv_idx: Option<usize>,
    out_dir: &Path,
) -> Result<usize> {
    std::fs::create_dir_all(out_dir)?;
    let mut count = 0usize;
    for (idx, sl) in slices.iter().enumerate() {
        let frame = load_frame(&sl.path, sl.frame)?;
        let w = match window {
            Some(req) => frame.requested(req).unwrap_or(frame.full_window),
            None => frame.default_window(),
        };
        let file = out_dir.join(format!("slice_{:04}.png", idx + 1));
        export_frame_png(&frame, w, invert, clut_name, conv_idx, &file)?;
        count += 1;
    }
    Ok(count)
}

/// Generates a deterministic-looking valid DICOM UID under the SekhmetX OID root.
fn make_uid(counter: usize) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("2.25.{nanos}.{counter}")
}

fn map_uid(uid_map: &mut HashMap<String, String>, old: &str, counter: &mut usize) -> String {
    if let Some(existing) = uid_map.get(old) {
        return existing.clone();
    }
    *counter += 1;
    let new_uid = make_uid(*counter);
    uid_map.insert(old.to_string(), new_uid.clone());
    new_uid
}

/// Returns `true` if the DICOM file may contain burned-in patient text in pixel data
/// (e.g. ultrasound, secondary capture, or `BurnedInAnnotation = YES`).
pub fn has_likely_burned_in_text(src: &Path) -> bool {
    let Ok(obj) = open_file(src) else {
        return false;
    };
    if obj
        .element(tags::BURNED_IN_ANNOTATION)
        .ok()
        .and_then(|e| e.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("YES"))
    {
        return true;
    }
    if obj
        .element(tags::MODALITY)
        .ok()
        .and_then(|e| e.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("US"))
    {
        return true;
    }
    if obj
        .element(tags::SOP_CLASS_UID)
        .ok()
        .and_then(|e| e.to_str().ok())
        .is_some_and(|v| v.trim().starts_with("1.2.840.10008.5.1.4.1.1.7"))
    {
        return true;
    }
    false
}

#[allow(deprecated)]
fn anonymize_dataset(
    ds: &mut InMemDicomObject,
    opts: &AnonymizeOptions,
    uid_map: &mut HashMap<String, String>,
    uid_counter: &mut usize,
    is_root: bool,
) {
    // 1. Remove private tags (odd group numbers), curve (0x5000..=0x50FF) and
    //    overlay groups (0x6000..=0x60FF), and attributes the user chose to blank.
    let to_remove: Vec<Tag> = ds
        .tags()
        .filter(|t| {
            (opts.strip_private_tags && (t.group() & 1) == 1)
                || (t.group() & 0xFF00) == 0x6000
                || (t.group() & 0xFF00) == 0x5000
                || opts.blank_tags.contains(t)
        })
        .collect();
    for t in to_remove {
        ds.remove_element(t);
    }

    // 2. Replace core patient / institution / physician identifiers.
    let replace_if_present = |obj: &mut InMemDicomObject, tag: Tag, vr: VR, val: &str| {
        if obj.element(tag).is_ok() {
            obj.put(DataElement::new(tag, vr, PrimitiveValue::from(val)));
        }
    };

    if is_root || ds.element(tags::PATIENT_NAME).is_ok() {
        ds.put(DataElement::new(
            tags::PATIENT_NAME,
            VR::PN,
            PrimitiveValue::from(opts.patient_name.as_str()),
        ));
    }
    if is_root || ds.element(tags::PATIENT_ID).is_ok() {
        ds.put(DataElement::new(
            tags::PATIENT_ID,
            VR::LO,
            PrimitiveValue::from(opts.patient_id.as_str()),
        ));
    }

    replace_if_present(ds, tags::OTHER_PATIENT_I_DS, VR::LO, &opts.patient_id);
    replace_if_present(ds, tags::ACCESSION_NUMBER, VR::SH, "");
    replace_if_present(ds, tags::INSTITUTION_NAME, VR::LO, "ANONYMIZED");
    replace_if_present(ds, tags::REFERRING_PHYSICIAN_NAME, VR::PN, "");
    replace_if_present(ds, tags::PERFORMING_PHYSICIAN_NAME, VR::PN, "");
    replace_if_present(ds, tags::OPERATORS_NAME, VR::PN, "");
    replace_if_present(ds, tags::STUDY_ID, VR::SH, "ANON");

    // 3. Remove DICOM PS3.15 Annex E Basic Profile identifying / free-text attributes.
    let strip_tags = [
        tags::PATIENT_ADDRESS,
        tags::PATIENT_TELEPHONE_NUMBERS,
        tags::INSTITUTION_ADDRESS,
        tags::OTHER_PATIENT_NAMES,
        tags::PATIENT_MOTHER_BIRTH_NAME,
        tags::MEDICAL_RECORD_LOCATOR,
        tags::ETHNIC_GROUP,
        tags::OCCUPATION,
        tags::ADDITIONAL_PATIENT_HISTORY,
        tags::PATIENT_COMMENTS,
        tags::REQUESTING_PHYSICIAN,
        tags::NAME_OF_PHYSICIANS_READING_STUDY,
        tags::PHYSICIANS_OF_RECORD,
        tags::DEVICE_SERIAL_NUMBER,
        tags::STATION_NAME,
        tags::INSTITUTIONAL_DEPARTMENT_NAME,
        tags::PROTOCOL_NAME,
        tags::STUDY_DESCRIPTION,
        tags::SERIES_DESCRIPTION,
        tags::PERFORMED_PROCEDURE_STEP_DESCRIPTION,
        tags::REQUESTED_PROCEDURE_DESCRIPTION,
        tags::PATIENT_AGE,
        tags::PATIENT_SIZE,
        tags::PATIENT_WEIGHT,
        tags::PATIENT_SEX,
        tags::COUNTRY_OF_RESIDENCE,
        tags::REGION_OF_RESIDENCE,
        tags::PERSON_NAME,
        tags::PERSON_TELEPHONE_NUMBERS,
        tags::PERSON_ADDRESS,
    ];
    for t in strip_tags {
        ds.remove_element(t);
    }

    if let Some(t) = &opts.teaching {
        // Every date moved back by the case's offset; times kept; a value that
        // is not a date is not copied (Ruthos).
        let dated: Vec<(Tag, VR, String)> = ds
            .iter()
            .filter(|e| matches!(e.vr(), VR::DA | VR::DT) && !matches!(e.value(), DicomValue::Sequence(_)))
            .map(|e| (e.header().tag, e.vr(), e.to_str().map(|s| s.to_string()).unwrap_or_default()))
            .collect();
        for (tag, vr, value) in dated {
            let shifted: Vec<String> = value
                .split('\\')
                .filter(|v| !v.trim().is_empty())
                .filter_map(|v| if vr == VR::DA { t.shift.shift(v) } else { t.shift.shift_dt(v) })
                .collect();
            if shifted.is_empty() {
                ds.remove_element(tag);
            } else {
                ds.put(DataElement::new(tag, vr, PrimitiveValue::from(shifted.join("\\"))));
            }
        }
    } else if opts.clear_dates {
        for (t, vr, v) in [
            (tags::PATIENT_BIRTH_DATE, VR::DA, "19000101"),
            (tags::STUDY_DATE, VR::DA, "19000101"),
            (tags::SERIES_DATE, VR::DA, "19000101"),
            (tags::ACQUISITION_DATE, VR::DA, "19000101"),
            (tags::CONTENT_DATE, VR::DA, "19000101"),
            (tags::STUDY_TIME, VR::TM, "120000"),
            (tags::SERIES_TIME, VR::TM, "120000"),
            (tags::ACQUISITION_TIME, VR::TM, "120000"),
            (tags::CONTENT_TIME, VR::TM, "120000"),
        ] {
            replace_if_present(ds, t, vr, v);
        }
        // Every other date too (instance creation, calibration, procedure
        // steps…): the check of the copy refuses any original date.
        let dated: Vec<(Tag, VR)> = ds
            .iter()
            .filter(|e| matches!(e.vr(), VR::DA | VR::DT) && !matches!(e.value(), DicomValue::Sequence(_)))
            .map(|e| (e.header().tag, e.vr()))
            .collect();
        for (t, vr) in dated {
            let v = if vr == VR::DA { "19000101" } else { "19000101120000" };
            ds.put(DataElement::new(t, vr, PrimitiveValue::from(v)));
        }
    }

    // 4. Remap all non-standard UID elements (keeps 1.2.840.10008.* SOP Class / Transfer Syntax UIDs).
    if opts.regenerate_uids {
        let ui_tags: Vec<(Tag, String)> = ds
            .tags()
            .filter_map(|t| {
                let el = ds.element(t).ok()?;
                if el.vr() != VR::UI {
                    return None;
                }
                let s = el.to_str().ok()?.trim().to_string();
                if s.is_empty() || s.starts_with("1.2.840.10008.") {
                    return None;
                }
                Some((t, s))
            })
            .collect();
        for (t, old_uid) in ui_tags {
            let new_uid = match &opts.teaching {
                Some(tc) => crate::teaching::derive_uid(&tc.secret, &old_uid),
                None => map_uid(uid_map, &old_uid, uid_counter),
            };
            ds.put(DataElement::new(t, VR::UI, PrimitiveValue::from(new_uid.as_str())));
        }
    }

    // 5. Walk all nested sequences recursively.
    let seq_tags: Vec<Tag> = ds
        .tags()
        .filter(|&t| {
            ds.element(t)
                .ok()
                .is_some_and(|el| matches!(el.value(), DicomValue::Sequence(_)))
        })
        .collect();
    for t in seq_tags {
        if let Ok(el) = ds.take_element(t) {
            let vr = el.vr();
            if let DicomValue::Sequence(mut seq) = el.into_value() {
                for item in seq.items_mut() {
                    anonymize_dataset(item, opts, uid_map, uid_counter, false);
                }
                ds.put(DataElement::new(t, vr, DicomValue::Sequence(seq)));
            }
        }
    }

    if is_root {
        ds.put(DataElement::new(
            tags::PATIENT_IDENTITY_REMOVED,
            VR::CS,
            PrimitiveValue::from("YES"),
        ));
        let method = if opts.teaching.is_some() {
            "DICOM PS3.15 Annex E Basic Profile; dates shifted; SekhmetX teaching copy"
        } else {
            "DICOM PS3.15 Annex E Basic Profile"
        };
        ds.put(DataElement::new(tags::DEIDENTIFICATION_METHOD, VR::LO, PrimitiveValue::from(method)));
        if let Some(tc) = &opts.teaching {
            ds.put(DataElement::new(tags::LONGITUDINAL_TEMPORAL_INFORMATION_MODIFIED, VR::CS, PrimitiveValue::from("MODIFIED")));
            if !tc.title.trim().is_empty() {
                ds.put(DataElement::new(tags::STUDY_DESCRIPTION, VR::LO, PrimitiveValue::from(tc.title.trim())));
            }
        }
    }
}

/// De-identifies a single DICOM file following DICOM PS3.15 Annex E Basic
/// Profile and writes it to `dst`; the device whose blanking template was
/// applied, if any ("maker model").
#[allow(deprecated)]
pub fn anonymize_dicom_file(
    src: &Path,
    dst: &Path,
    opts: &AnonymizeOptions,
    uid_map: &mut HashMap<String, String>,
    uid_counter: &mut usize,
) -> Result<Option<String>> {
    let obj = open_file(src).with_context(|| format!("open DICOM {}", src.display()))?;
    let mut meta = obj.meta().clone();
    // Burned-in text, before the header goes: ultrasound keeps only its image
    // regions, and a device template blanks its rectangles.
    let keep = if opts.mask_outside_us_regions {
        crate::deid_mask::regions_union(&crate::frame::read_us_regions(&obj))
    } else {
        Vec::new()
    };
    let (maker, model, columns, rows) = crate::deid_mask::device_of(&obj);
    let template = crate::deid_mask::find_template(&opts.templates, &maker, &model, columns, rows);
    let blank = template.map(|t| t.rects.clone()).unwrap_or_default();
    let used = template.map(|t| format!("{} {}", t.manufacturer, t.model).trim().to_string());
    let masked = match crate::deid_mask::MaskPlan::of(keep, blank) {
        Some(plan) => Some(crate::deid_mask::apply_mask(&obj, &plan)?),
        None => None,
    };
    let mut ds = obj.into_inner();
    anonymize_dataset(&mut ds, opts, uid_map, uid_counter, true);
    if let Some(m) = masked {
        crate::deid_mask::store(&mut ds, m);
        meta.transfer_syntax = dicom_dictionary_std::uids::EXPLICIT_VR_LITTLE_ENDIAN.to_string();
    }

    let sop_instance_uid = if opts.regenerate_uids {
        ds.element(tags::SOP_INSTANCE_UID)
            .ok()
            .and_then(|el| el.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| meta.media_storage_sop_instance_uid.clone())
    } else {
        meta.media_storage_sop_instance_uid.clone()
    };
    let meta_builder = dicom_object::FileMetaTableBuilder::new()
        .transfer_syntax(&meta.transfer_syntax)
        .media_storage_sop_class_uid(&meta.media_storage_sop_class_uid)
        .media_storage_sop_instance_uid(&sop_instance_uid);
    let out_obj = ds.with_meta(meta_builder)?;

    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    out_obj
        .write_to_file(dst)
        .with_context(|| format!("write anonymized DICOM {}", dst.display()))?;
    Ok(used)
}

/// The result of an anonymized export: the files written, and what the
/// independent check (`crate::deid_verify`) found in them.
#[derive(Debug, Clone, Default)]
pub struct AnonymizedCopy {
    pub files: Vec<PathBuf>,
    pub findings: Vec<crate::deid_verify::Finding>,
    /// Devices whose blanking template was applied.
    pub templates_used: std::collections::BTreeSet<String>,
}

/// De-identifies all unique DICOM files in `slices` into `out_dir`, preserving
/// UID consistency, then reads every written file back and checks it against
/// the originals (Ruthos's independent verification pass).
pub fn anonymize_series(
    slices: &[SliceRef],
    out_dir: &Path,
    opts: &AnonymizeOptions,
) -> Result<AnonymizedCopy> {
    std::fs::create_dir_all(out_dir)?;
    let mut uid_map = HashMap::new();
    let mut uid_counter = 0usize;
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut copy = AnonymizedCopy::default();
    let mut ctx = crate::deid_verify::VerifyContext { no_private: opts.strip_private_tags, ..Default::default() };

    for (idx, sl) in slices.iter().enumerate() {
        if !seen_paths.insert(sl.path.clone()) {
            continue;
        }
        let dst = out_dir.join(format!("anon_{:04}.dcm", idx + 1));
        if let Some(device) = anonymize_dicom_file(&sl.path, &dst, opts, &mut uid_map, &mut uid_counter)? {
            copy.templates_used.insert(device);
        }
        if let Some(src) = crate::deid_verify::read_header(&sl.path) {
            let dates = opts.clear_dates || opts.teaching.is_some();
            ctx.absorb(crate::deid_verify::collect_context(&src, opts.regenerate_uids, dates));
        }
        copy.files.push(dst);
    }
    ctx.date_shift = opts.teaching.as_ref().map(|t| t.shift);
    // The user's own new name and ID are not a leak.
    ctx.tokens.retain(|t| {
        !crate::deid_verify::token_hit(t, &opts.patient_name) && !crate::deid_verify::token_hit(t, &opts.patient_id)
    });
    for f in &copy.files {
        copy.findings.extend(crate::deid_verify::verify_file(f, &ctx));
    }
    Ok(copy)
}

/// Exports `frame` as an uncompressed Explicit VR Little Endian DICOM image
/// derived from `source_path`, applying IsiX 6.1.5 `SecondaryCaptureExport` rules:
/// - preserves radiograph detector calibration (`0018,1164`, `0018,1114`, `0028,0030`,
///   `0028,0A02`, `0028,0A04`) on 16-bit monochrome DX/MG/IO exports (and rescales
///   the detector grid when resampled);
/// - marks changed, reformatted, or secondary-capture exports as `DERIVED\SECONDARY`;
/// - preserves lossy compression history (`0028,2110`, `0028,2112`, `0028,2114`);
/// - drops overlays (`6000..=601E`), display shutters, collimators, FOV placement,
///   and source slice geometry when they no longer apply to the exported pixels;
/// - writes `ImagePositionPatient` at the centre of the first pixel.
#[allow(clippy::too_many_arguments)]
pub fn export_frame_dicom(
    source_path: &Path,
    frame: &Frame,
    window: Window,
    transform: crate::secondary_capture::PixelTransform,
    modality_as_source: bool,
    instance_number: i32,
    out_path: &Path,
) -> Result<()> {
    use crate::frame::Pixels;
    use crate::secondary_capture::{ExportImage, SecondaryCaptureExport};

    let obj = open_file(source_path)
        .with_context(|| format!("open source DICOM {}", source_path.display()))?;
    let mut meta = obj.meta().clone();
    let mut ds = obj.into_inner();

    let (src_w, src_h) = (frame.width as usize, frame.height as usize);
    let apply_exact = !transform.is_oblique && !transform.is_unmoved();
    let odd_turn = apply_exact && (transform.quarter_turns % 2 != 0);
    let (out_w, out_h) = if odd_turn {
        (src_h, src_w)
    } else {
        (src_w, src_h)
    };
    let map_src = |ox: usize, oy: usize| -> usize {
        if !apply_exact {
            return oy * src_w + ox;
        }
        // Inverse of: mirror left-to-right (if mirrored), then turn clockwise by quarter_turns.
        let (mx, my) = match transform.quarter_turns.rem_euclid(4) {
            0 => (ox, oy),
            1 => (oy, src_h - 1 - ox),
            2 => (src_w - 1 - ox, src_h - 1 - oy),
            _ => (src_w - 1 - oy, ox),
        };
        let sx = if transform.mirrored { src_w - 1 - mx } else { mx };
        my * src_w + sx
    };

    let (samples_per_pixel, bits_per_sample, is_signed, offset, slope, pixel_bytes) =
        match &frame.pixels {
            Pixels::Gray(vals) => {
                // Quantize calibrated f32 values cleanly into 16-bit unsigned words
                // with an exact linear rescale (offset + stored * slope) so HU/intensities
                // round-trip accurately.
                let mut min_v = f32::INFINITY;
                let mut max_v = f32::NEG_INFINITY;
                for &v in vals {
                    if v.is_finite() {
                        min_v = min_v.min(v);
                        max_v = max_v.max(v);
                    }
                }
                if !min_v.is_finite() || !max_v.is_finite() {
                    min_v = 0.0;
                    max_v = 1.0;
                }
                let offset_i32 = min_v.floor() as i32;
                let span = (max_v - offset_i32 as f32).max(0.0);
                let slope_f32 = if span <= 65535.0 {
                    1.0f32
                } else {
                    span / 65535.0
                };
                let mut bytes = Vec::with_capacity(out_w * out_h * 2);
                for oy in 0..out_h {
                    for ox in 0..out_w {
                        let v = vals[map_src(ox, oy)];
                        let q = if v.is_finite() {
                            ((v - offset_i32 as f32) / slope_f32)
                                .round()
                                .clamp(0.0, 65535.0) as u16
                        } else {
                            0u16
                        };
                        bytes.extend_from_slice(&q.to_le_bytes());
                    }
                }
                (1usize, 16usize, false, offset_i32, slope_f32, bytes)
            }
            Pixels::Rgba(rgba) => {
                let mut rgb = Vec::with_capacity(out_w * out_h * 3);
                for oy in 0..out_h {
                    for ox in 0..out_w {
                        let base = map_src(ox, oy) * 4;
                        rgb.push(rgba[base]);
                        rgb.push(rgba[base + 1]);
                        rgb.push(rgba[base + 2]);
                    }
                }
                (3usize, 8usize, false, 0i32, 1.0f32, rgb)
            }
        };

    let (mut sp_y, mut sp_x) = frame.spacing.unwrap_or((0.0, 0.0));
    if odd_turn {
        std::mem::swap(&mut sp_y, &mut sp_x);
    }
    let image = ExportImage {
        width: out_w,
        height: out_h,
        samples_per_pixel,
        bits_per_sample,
        is_signed,
        offset,
        slope,
        window_width: window.width.round() as i32,
        window_level: window.level.round() as i32,
        spacing_x: sp_x,
        spacing_y: sp_y,
        slice_thickness: frame.slice_thickness.unwrap_or(0.0) as f32,
        orientation: if frame.is_3d_plane {
            [
                frame.orientation[0] as f32,
                frame.orientation[1] as f32,
                frame.orientation[2] as f32,
                frame.orientation[3] as f32,
                frame.orientation[4] as f32,
                frame.orientation[5] as f32,
            ]
        } else {
            [0.0; 6]
        },
        position: frame
            .is_3d_plane
            .then_some(frame.origin)
            .flatten()
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]),
        slice_position: frame
            .is_3d_plane
            .then_some(frame.slice_location)
            .flatten()
            .map(|v| v as f32),
        transform,
    };

    let new_sop_class =
        SecondaryCaptureExport::apply_to_dataset(&mut ds, &image, instance_number, modality_as_source);
    let new_sop_uid = make_uid(instance_number.max(1) as usize);
    let new_series_uid = make_uid(instance_number.max(1) as usize + 1000);
    ds.put(DataElement::new(
        tags::SOP_INSTANCE_UID,
        VR::UI,
        PrimitiveValue::from(new_sop_uid.as_str()),
    ));
    ds.put(DataElement::new(
        tags::SERIES_INSTANCE_UID,
        VR::UI,
        PrimitiveValue::from(new_series_uid.as_str()),
    ));
    let pixel_vr = if bits_per_sample == 16 { VR::OW } else { VR::OB };
    ds.put(DataElement::new(
        tags::PIXEL_DATA,
        pixel_vr,
        PrimitiveValue::U8(pixel_bytes.into()),
    ));

    let sop_class = new_sop_class
        .or_else(|| {
            ds.element(tags::SOP_CLASS_UID)
                .ok()
                .and_then(|e| e.to_str().ok())
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_else(|| meta.media_storage_sop_class_uid.clone());
    meta.transfer_syntax = dicom_dictionary_std::uids::EXPLICIT_VR_LITTLE_ENDIAN.to_string();
    let meta_builder = dicom_object::FileMetaTableBuilder::new()
        .transfer_syntax(&meta.transfer_syntax)
        .media_storage_sop_class_uid(&sop_class)
        .media_storage_sop_instance_uid(&new_sop_uid);
    let out_obj = ds.with_meta(meta_builder)?;

    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    out_obj
        .write_to_file(out_path)
        .with_context(|| format!("write exported DICOM {}", out_path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dicom_object::{FileDicomObject, InMemDicomObject};
    use dicom_object::mem::InMemElement;

    fn make_test_dicom(path: &Path) {
        let mut obj = InMemDicomObject::new_empty();
        obj.put(InMemElement::new(tags::PATIENT_NAME, VR::PN, PrimitiveValue::from("DOE^JANE")));
        obj.put(InMemElement::new(tags::PATIENT_ID, VR::LO, PrimitiveValue::from("123456")));
        obj.put(InMemElement::new(tags::PATIENT_BIRTH_DATE, VR::DA, PrimitiveValue::from("19850412")));
        obj.put(InMemElement::new(tags::PATIENT_ADDRESS, VR::LO, PrimitiveValue::from("123 Main St")));
        obj.put(InMemElement::new(tags::INSTITUTION_NAME, VR::LO, PrimitiveValue::from("General Hospital")));
        obj.put(InMemElement::new(tags::ACCESSION_NUMBER, VR::SH, PrimitiveValue::from("ACC999")));
        obj.put(InMemElement::new(tags::STUDY_INSTANCE_UID, VR::UI, PrimitiveValue::from("1.2.3.4.5")));
        obj.put(InMemElement::new(tags::SERIES_INSTANCE_UID, VR::UI, PrimitiveValue::from("1.2.3.4.6")));
        obj.put(InMemElement::new(tags::SOP_INSTANCE_UID, VR::UI, PrimitiveValue::from("1.2.3.4.7")));
        // Private tag (group 0x0009 is odd)
        obj.put(InMemElement::new(Tag(0x0009, 0x0010), VR::LO, PrimitiveValue::from("SECRET_VENDOR")));
        let file_obj: FileDicomObject<InMemDicomObject> = obj
            .with_meta(
                dicom_object::meta::FileMetaTableBuilder::new()
                    .transfer_syntax(dicom_dictionary_std::uids::EXPLICIT_VR_LITTLE_ENDIAN)
                    .media_storage_sop_class_uid("1.2.840.10008.5.1.4.1.1.2")
                    .media_storage_sop_instance_uid("1.2.3.4.7"),
            )
            .unwrap();
        file_obj.write_to_file(path).unwrap();
    }

    #[test]
    fn anonymize_dicom_strips_private_tags_and_patient_identifiers() {
        let dir = std::env::temp_dir().join(format!("sekhmetx-anon-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("orig.dcm");
        let dst = dir.join("anon.dcm");
        make_test_dicom(&src);

        let mut uid_map = HashMap::new();
        let mut counter = 0usize;
        let opts = AnonymizeOptions::default();
        anonymize_dicom_file(&src, &dst, &opts, &mut uid_map, &mut counter).unwrap();

        let out = open_file(&dst).unwrap();
        assert_eq!(out.element(tags::PATIENT_NAME).unwrap().to_str().unwrap(), "ANONYMIZED");
        assert_eq!(out.element(tags::PATIENT_ID).unwrap().to_str().unwrap(), "ANON0001");
        assert_eq!(out.element(tags::PATIENT_BIRTH_DATE).unwrap().to_str().unwrap(), "19000101");
        assert_eq!(out.element(tags::INSTITUTION_NAME).unwrap().to_str().unwrap(), "ANONYMIZED");
        assert!(out.element(tags::PATIENT_ADDRESS).is_err());
        assert!(out.element(Tag(0x0009, 0x0010)).is_err());
        assert_eq!(
            out.element(tags::PATIENT_IDENTITY_REMOVED).unwrap().to_str().unwrap(),
            "YES"
        );
        assert!(out.element(tags::DEIDENTIFICATION_METHOD).is_ok());
        assert_ne!(
            out.element(tags::STUDY_INSTANCE_UID).unwrap().to_str().unwrap(),
            "1.2.3.4.5"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The check of the copy (from Ruthos) finds the patient's name left in a
    /// comment and an original date nobody listed; blanking the comment passes.
    #[test]
    fn anonymized_copy_is_checked_and_blanking_passes() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("orig.dcm");
        make_test_dicom(&src);
        let mut obj = open_file(&src).unwrap();
        obj.put(InMemElement::new(tags::IMAGE_COMMENTS, VR::LT, PrimitiveValue::from("Jane, follow up")));
        obj.put(InMemElement::new(tags::INSTANCE_CREATION_DATE, VR::DA, PrimitiveValue::from("20240607")));
        obj.put(InMemElement::new(Tag(0x5000, 0x0005), VR::US, PrimitiveValue::from(2u16)));
        obj.write_to_file(&src).unwrap();
        let slice = SliceRef {
            path: src,
            frame: 0,
            instance: 1,
            position: None,
            orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            is_3d_plane: false,
            spacing: None,
            slice_location: None,
            frame_of_reference_uid: None,
        };
        let out = dir.path().join("out");
        let mut opts = AnonymizeOptions::default();
        let copy = anonymize_series(std::slice::from_ref(&slice), &out, &opts).unwrap();
        assert_eq!(copy.files.len(), 1);
        let comment = Tag(0x0020, 0x4000);
        assert_eq!(copy.findings.len(), 1, "only the comment: dates are all replaced, curves removed: {:?}", copy.findings);
        let f = &copy.findings[0];
        assert_eq!((f.tag, f.kind, f.matched.as_str(), f.overridable), (Some(comment), crate::deid_verify::FindingKind::Token, "JANE", true));
        opts.blank_tags.push(comment);
        let copy = anonymize_series(std::slice::from_ref(&slice), &out, &opts).unwrap();
        assert!(copy.findings.is_empty(), "{:?}", copy.findings);
    }

    /// A teaching copy (from Ruthos): the case's name and reference, every
    /// date moved back by the case offset (intervals kept), UIDs derived from
    /// the case secret (the same on a re-export), the title as description;
    /// and its check finds nothing.
    #[test]
    fn a_teaching_copy_shifts_dates_and_derives_uids() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("orig.dcm");
        make_test_dicom(&src);
        let mut obj = open_file(&src).unwrap();
        obj.put(InMemElement::new(tags::STUDY_DATE, VR::DA, PrimitiveValue::from("20240607")));
        obj.put(InMemElement::new(tags::ACQUISITION_DATE_TIME, VR::DT, PrimitiveValue::from("20240607101500+0100")));
        obj.write_to_file(&src).unwrap();
        let slice = SliceRef {
            path: src,
            frame: 0,
            instance: 1,
            position: None,
            orientation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            is_3d_plane: false,
            spacing: None,
            slice_location: None,
            frame_of_reference_uid: None,
        };
        let shift = crate::teaching::DateShift::new(1000, false);
        let opts = AnonymizeOptions {
            patient_name: "CASE^0001".into(),
            patient_id: "TEACH-2026-0001".into(),
            teaching: Some(TeachingCopy { secret: [5u8; 32], shift, title: "Pneumothorax".into() }),
            ..Default::default()
        };
        let out = dir.path().join("out");
        let copy = anonymize_series(std::slice::from_ref(&slice), &out, &opts).unwrap();
        assert!(copy.findings.is_empty(), "{:?}", copy.findings);
        let o = open_file(&copy.files[0]).unwrap();
        let text = |t| o.element(t).unwrap().to_str().unwrap().trim().to_string();
        assert_eq!(text(tags::PATIENT_NAME), "CASE^0001");
        assert_eq!(text(tags::PATIENT_ID), "TEACH-2026-0001");
        assert_eq!(text(tags::STUDY_DESCRIPTION), "Pneumothorax");
        assert_eq!(text(tags::STUDY_DATE), shift.shift("20240607").unwrap());
        assert_eq!(text(tags::PATIENT_BIRTH_DATE), shift.shift("19850412").unwrap(), "the age survives");
        assert_eq!(text(tags::ACQUISITION_DATE_TIME), format!("{}101500", shift.shift("20240607").unwrap()));
        assert_eq!(text(tags::STUDY_INSTANCE_UID), crate::teaching::derive_uid(&[5u8; 32], "1.2.3.4.5"));
        assert_eq!(text(tags::LONGITUDINAL_TEMPORAL_INFORMATION_MODIFIED), "MODIFIED");
        // Again: the same UIDs, so a corrected copy replaces the first.
        let again = anonymize_series(std::slice::from_ref(&slice), &out, &opts).unwrap();
        let o2 = open_file(&again.files[0]).unwrap();
        assert_eq!(o2.element(tags::SOP_INSTANCE_UID).unwrap().to_str().unwrap(), o.element(tags::SOP_INSTANCE_UID).unwrap().to_str().unwrap());
    }

    #[test]
    fn anonymize_dicom_strips_sequence_names_and_remaps_sequence_uids() {
        use dicom_core::value::DataSetSequence;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("seq_orig.dcm");
        let dst = dir.path().join("seq_anon.dcm");

        let mut item = InMemDicomObject::new_empty();
        item.put(InMemElement::new(tags::PATIENT_NAME, VR::PN, PrimitiveValue::from("SECRET^PATIENT")));
        item.put(InMemElement::new(tags::PERSON_NAME, VR::PN, PrimitiveValue::from("DR^SECRET")));
        item.put(InMemElement::new(tags::REFERENCED_SOP_INSTANCE_UID, VR::UI, PrimitiveValue::from("1.2.3.4.7")));
        item.put(InMemElement::new(Tag(0x0011, 0x0010), VR::LO, PrimitiveValue::from("NESTED_PRIVATE")));

        let mut obj = InMemDicomObject::new_empty();
        obj.put(InMemElement::new(tags::PATIENT_NAME, VR::PN, PrimitiveValue::from("DOE^JANE")));
        obj.put(InMemElement::new(tags::PATIENT_ID, VR::LO, PrimitiveValue::from("123456")));
        obj.put(InMemElement::new(tags::SOP_INSTANCE_UID, VR::UI, PrimitiveValue::from("1.2.3.4.7")));
        obj.put(DataElement::new(
            tags::REFERENCED_IMAGE_SEQUENCE,
            VR::SQ,
            DicomValue::Sequence(DataSetSequence::from(vec![item])),
        ));
        let file_obj: FileDicomObject<InMemDicomObject> = obj
            .with_meta(
                dicom_object::meta::FileMetaTableBuilder::new()
                    .transfer_syntax(dicom_dictionary_std::uids::EXPLICIT_VR_LITTLE_ENDIAN)
                    .media_storage_sop_class_uid("1.2.840.10008.5.1.4.1.1.2")
                    .media_storage_sop_instance_uid("1.2.3.4.7"),
            )
            .unwrap();
        file_obj.write_to_file(&src).unwrap();

        let mut uid_map = HashMap::new();
        let mut counter = 0usize;
        anonymize_dicom_file(&src, &dst, &AnonymizeOptions::default(), &mut uid_map, &mut counter).unwrap();

        let out = open_file(&dst).unwrap();
        let root_sop = out.element(tags::SOP_INSTANCE_UID).unwrap().to_str().unwrap().to_string();
        assert_ne!(root_sop, "1.2.3.4.7");
        let seq = out.element(tags::REFERENCED_IMAGE_SEQUENCE).unwrap().items().unwrap();
        assert_eq!(seq.len(), 1);
        let nested = &seq[0];
        assert_eq!(nested.element(tags::PATIENT_NAME).unwrap().to_str().unwrap(), "ANONYMIZED");
        assert!(nested.element(tags::PERSON_NAME).is_err());
        assert!(nested.element(Tag(0x0011, 0x0010)).is_err());
        assert_eq!(
            nested.element(tags::REFERENCED_SOP_INSTANCE_UID).unwrap().to_str().unwrap(),
            root_sop
        );
    }

    #[test]
    fn write_avi_rgb24_produces_valid_riff_header() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("cine.avi");
        let f0 = vec![128u8; 4 * 4 * 4];
        let f1 = vec![200u8; 4 * 4 * 4];
        write_avi_rgb24(&path, 4, 4, 15, &[f0, f1]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"AVI ");
        assert!(bytes.windows(4).any(|w| w == b"movi"));
        assert!(bytes.windows(4).any(|w| w == b"idx1"));
    }

    #[test]
    fn export_frame_dicom_preserves_radiograph_calibration_and_drops_stale_overlays_on_reformat() {
        let dir = tempfile::TempDir::new().unwrap();
        let dx_src = dir.path().join("dx.dcm");
        let dx_out = dir.path().join("dx_out.dcm");

        let mut obj = InMemDicomObject::new_empty();
        obj.put(InMemElement::new(tags::SOP_CLASS_UID, VR::UI, PrimitiveValue::from("1.2.840.10008.5.1.4.1.1.1.1")));
        obj.put(InMemElement::new(tags::SOP_INSTANCE_UID, VR::UI, PrimitiveValue::from("1.2.3.4.99")));
        obj.put(InMemElement::new(tags::STUDY_INSTANCE_UID, VR::UI, PrimitiveValue::from("1.2.3.4.10")));
        obj.put(InMemElement::new(tags::SERIES_INSTANCE_UID, VR::UI, PrimitiveValue::from("1.2.3.4.20")));
        obj.put(InMemElement::new(tags::MODALITY, VR::CS, PrimitiveValue::from("DX")));
        obj.put(InMemElement::new(tags::IMAGE_TYPE, VR::CS, PrimitiveValue::from("ORIGINAL\\PRIMARY\\PA")));
        obj.put(InMemElement::new(tags::ROWS, VR::US, PrimitiveValue::from(4u16)));
        obj.put(InMemElement::new(tags::COLUMNS, VR::US, PrimitiveValue::from(4u16)));
        obj.put(InMemElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, PrimitiveValue::from("MONOCHROME1")));
        obj.put(InMemElement::new(tags::IMAGER_PIXEL_SPACING, VR::DS, PrimitiveValue::from("0.25\\0.25")));
        obj.put(InMemElement::new(tags::ESTIMATED_RADIOGRAPHIC_MAGNIFICATION_FACTOR, VR::DS, PrimitiveValue::from("1.25")));
        obj.put(InMemElement::new(tags::LOSSY_IMAGE_COMPRESSION, VR::CS, PrimitiveValue::from("01")));
        obj.put(InMemElement::new(tags::LOSSY_IMAGE_COMPRESSION_RATIO, VR::DS, PrimitiveValue::from("8.0")));
        obj.put(InMemElement::new(tags::LOSSY_IMAGE_COMPRESSION_METHOD, VR::CS, PrimitiveValue::from("ISO_15444_1")));
        obj.put(InMemElement::new(Tag(0x0018, 0x1600), VR::CS, PrimitiveValue::from("RECTANGULAR")));
        obj.put(InMemElement::new(Tag(0x6000, 0x0010), VR::US, PrimitiveValue::from(4u16)));
        let file_obj: FileDicomObject<InMemDicomObject> = obj
            .with_meta(
                dicom_object::meta::FileMetaTableBuilder::new()
                    .transfer_syntax(dicom_dictionary_std::uids::EXPLICIT_VR_LITTLE_ENDIAN)
                    .media_storage_sop_class_uid("1.2.840.10008.5.1.4.1.1.1.1")
                    .media_storage_sop_instance_uid("1.2.3.4.99"),
            )
            .unwrap();
        file_obj.write_to_file(&dx_src).unwrap();

        let frame = Frame {
            width: 4,
            height: 4,
            pixels: crate::frame::Pixels::Gray(vec![100.0; 16]),
            stored_window: Some(Window::new(500.0, 1000.0)),
            full_window: Window::new(500.0, 1000.0),
            bits_window: None,
            inverts: true,
            voi_lut_applied: false,
            slope: 1.0,
            spacing: Some((0.2, 0.2)),
            pixel_ratio: 1.0,
            origin: None,
            orientation: crate::geometry::image_plane::ImagePlaneGeometry::DEFAULT_ORIENTATION,
            is_3d_plane: false,
            frame_of_reference_uid: None,
            slice_thickness: None,
            slice_location: None,
            value_unit: "",
            suv_factor: None,
            scale_basis: crate::scale_basis::ScaleBasis::MagnificationEstimated,
        };

        // Export mirrored 16-bit DX: keeps DX modality, MONOCHROME1, detector calibration
        // & lossy history, marks DERIVED\SECONDARY\PA, drops shutter and overlay.
        export_frame_dicom(
            &dx_src,
            &frame,
            Window::new(500.0, 1000.0),
            crate::secondary_capture::PixelTransform::from_view(true, false, 0.0),
            true,
            1,
            &dx_out,
        )
        .unwrap();

        let out = open_file(&dx_out).unwrap();
        let text = |t| out.element(t).unwrap().to_str().unwrap().trim().to_string();
        assert_eq!(text(tags::MODALITY), "DX");
        assert_eq!(text(tags::PHOTOMETRIC_INTERPRETATION), "MONOCHROME1");
        assert_eq!(text(tags::IMAGE_TYPE), "DERIVED\\SECONDARY\\PA");
        assert_eq!(text(tags::LOSSY_IMAGE_COMPRESSION), "01");
        assert_eq!(text(tags::LOSSY_IMAGE_COMPRESSION_RATIO), "8.0");
        assert_eq!(text(tags::LOSSY_IMAGE_COMPRESSION_METHOD), "ISO_15444_1");
        assert_eq!(text(tags::IMAGER_PIXEL_SPACING), "0.25\\0.25");
        assert_eq!(text(tags::PIXEL_SPACING), "0.2\\0.2");
        assert_eq!(text(tags::PIXEL_SPACING_CALIBRATION_TYPE), "GEOMETRY");
        assert!(out.element(Tag(0x0018, 0x1600)).is_err(), "shutter dropped");
        assert!(out.element(Tag(0x6000, 0x0010)).is_err(), "overlay dropped");
    }
}

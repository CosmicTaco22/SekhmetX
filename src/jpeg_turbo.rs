// SPDX-License-Identifier: LGPL-3.0-only
//! JPEG images that the pure-Rust decoder refuses, decoded with libjpeg-turbo 3.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only):
//! `crates/ruthos-dicom/src/jpeg.rs` (the libjpeg-turbo calls and the scan
//! header repair, with their tests) and `crates/ruthos-dicom/src/pixels.rs`
//! (`decode_jpeg_frame`: which fragment holds which frame). This file stays
//! under Ruthos's licence, LGPL-3.0-only.
//!
//! Radiography and older CT/angiography systems write 12-bit JPEG Extended
//! (Process 2 & 4), which the pure-Rust decoder does not read, and some
//! encoders write a sequential scan header that libjpeg rejects. SekhmetX
//! tries dicom-rs first and comes here only when it fails: the frame is decoded
//! and handed back as an uncompressed copy of the header, so windowing,
//! rescale and VOI LUT follow exactly the same path as every other image.

use std::ffi::CStr;

use anyhow::{bail, Context, Result};
use dicom_core::{DataElement, PrimitiveValue, VR};
use dicom_dictionary_std::tags;
use dicom_object::{DefaultDicomObject, FileMetaTableBuilder, InMemDicomObject};

/// Decoded samples at their native precision.
#[derive(Debug, Clone)]
pub enum JpegSamples {
    U8(Vec<u8>),
    U16(Vec<u16>),
}

#[derive(Debug, Clone)]
pub struct JpegImage {
    pub width: u32,
    pub height: u32,
    /// 1 (grey) or 3 (RGB, already converted from YCbCr).
    pub components: u32,
    /// 8, 12 or 16.
    pub precision: u32,
    pub samples: JpegSamples,
}

struct Handle(turbojpeg_sys::tjhandle);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle came from tj3Init and is destroyed once.
            unsafe { turbojpeg_sys::tj3Destroy(self.0) };
        }
    }
}

fn error_text(handle: &Handle, what: &str) -> anyhow::Error {
    // SAFETY: tj3GetErrorStr returns a NUL-terminated string owned by the handle.
    let msg = unsafe {
        let p = turbojpeg_sys::tj3GetErrorStr(handle.0);
        if p.is_null() {
            String::from("unknown error")
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    };
    anyhow::anyhow!("libjpeg-turbo {what}: {msg}")
}

/// Repair a scan header that some DICOM encoders write wrongly.
///
/// For sequential DCT frames (SOF0, SOF1) the standard requires the scan
/// parameters Ss = 0, Se = 63, Ah = Al = 0. Several modality encoders write
/// Se = 0, which libjpeg rejects as "Invalid SOS parameters for sequential
/// JPEG" while DCMTK's IJG decoder silently accepts it. Patch in place.
/// Progressive and lossless frames are left alone.
pub fn sanitize_sequential_sos(data: &mut [u8]) -> bool {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return false;
    }
    let mut i = 2usize;
    let mut sequential = false;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return false;
        }
        let marker = data[i + 1];
        if marker == 0xFF {
            i += 1; // fill byte
            continue;
        }
        match marker {
            0xD8 | 0x01 | 0xD0..=0xD7 => {
                i += 2; // standalone markers
                continue;
            }
            0xC0 | 0xC1 => sequential = true,
            0xC2 | 0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return false,
            _ => {}
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if marker == 0xDA {
            // SOS: FF DA | Lh Ll | Ns | (Cs, Td/Ta) * Ns | Ss | Se | AhAl
            if !sequential || i + 2 + len > data.len() || len < 6 {
                return false;
            }
            let ns = data[i + 4] as usize;
            let p = i + 5 + ns * 2;
            if p + 3 > data.len() {
                return false;
            }
            let (ss, se, ahal) = (data[p], data[p + 1], data[p + 2]);
            if ss == 0 && se == 63 && ahal == 0 {
                return false;
            }
            data[p] = 0;
            data[p + 1] = 63;
            data[p + 2] = 0;
            return true;
        }
        i += 2 + len;
    }
    false
}

/// Decode one JPEG codestream.
pub fn decode(data: &[u8]) -> Result<JpegImage> {
    if data.len() < 4 {
        bail!("JPEG codestream too short");
    }
    let mut patched = data.to_vec();
    sanitize_sequential_sos(&mut patched);
    decode_inner(&patched)
}

fn decode_inner(data: &[u8]) -> Result<JpegImage> {
    use turbojpeg_sys as tj;
    // SAFETY: plain FFI into libjpeg-turbo with buffers we own and sizes we
    // compute from the header the library itself reports.
    unsafe {
        let handle = Handle(tj::tj3Init(tj::TJINIT_TJINIT_DECOMPRESS as libc::c_int));
        if handle.0.is_null() {
            bail!("libjpeg-turbo could not initialise a decoder");
        }
        // Keep going on warnings (e.g. slightly truncated streams), like Horos does.
        tj::tj3Set(handle.0, tj::TJPARAM_TJPARAM_STOPONWARNING as libc::c_int, 0);

        if tj::tj3DecompressHeader(handle.0, data.as_ptr(), data.len() as _) != 0 {
            return Err(error_text(&handle, "header"));
        }
        let width = tj::tj3Get(handle.0, tj::TJPARAM_TJPARAM_JPEGWIDTH as libc::c_int);
        let height = tj::tj3Get(handle.0, tj::TJPARAM_TJPARAM_JPEGHEIGHT as libc::c_int);
        let precision = tj::tj3Get(handle.0, tj::TJPARAM_TJPARAM_PRECISION as libc::c_int);
        let colorspace = tj::tj3Get(handle.0, tj::TJPARAM_TJPARAM_COLORSPACE as libc::c_int);
        if width <= 0 || height <= 0 || width > 65535 || height > 65535 {
            bail!("JPEG reports size {width} x {height}");
        }
        let (width, height) = (width as u32, height as u32);
        let gray = colorspace == tj::TJCS_TJCS_GRAY as libc::c_int;
        let (pixel_format, components) = if gray {
            (tj::TJPF_TJPF_GRAY as libc::c_int, 1u32)
        } else {
            (tj::TJPF_TJPF_RGB as libc::c_int, 3u32)
        };
        let n = (width as usize) * (height as usize) * components as usize;

        let samples = match precision {
            8 => {
                let mut buf = vec![0u8; n];
                if tj::tj3Decompress8(handle.0, data.as_ptr(), data.len() as _, buf.as_mut_ptr(), 0, pixel_format)
                    != 0
                {
                    return Err(error_text(&handle, "8-bit decode"));
                }
                JpegSamples::U8(buf)
            }
            12 => {
                let mut buf = vec![0i16; n];
                if tj::tj3Decompress12(handle.0, data.as_ptr(), data.len() as _, buf.as_mut_ptr(), 0, pixel_format)
                    != 0
                {
                    return Err(error_text(&handle, "12-bit decode"));
                }
                // 12-bit samples are non-negative; reinterpret bit for bit so
                // signed lossless data survives the round trip too.
                JpegSamples::U16(buf.into_iter().map(|v| v as u16).collect())
            }
            16 => {
                let mut buf = vec![0u16; n];
                if tj::tj3Decompress16(handle.0, data.as_ptr(), data.len() as _, buf.as_mut_ptr(), 0, pixel_format)
                    != 0
                {
                    return Err(error_text(&handle, "16-bit decode"));
                }
                JpegSamples::U16(buf)
            }
            other => bail!("JPEG sample precision {other}"),
        };

        Ok(JpegImage { width, height, components, precision: precision as u32, samples })
    }
}

/// Transfer syntaxes handled by this module.
pub fn is_jpeg_transfer_syntax(uid: &str) -> bool {
    matches!(
        uid.trim_end_matches('\0'),
        "1.2.840.10008.1.2.4.50" // Baseline (Process 1)
            | "1.2.840.10008.1.2.4.51" // Extended (Process 2 & 4)
            | "1.2.840.10008.1.2.4.57" // Lossless, Non-Hierarchical (Process 14)
            | "1.2.840.10008.1.2.4.70" // Lossless, Process 14 SV1
    )
}

/// The JPEG codestream of one frame (Ruthos `decode_jpeg_frame`): one fragment
/// per frame, or a single frame split over several fragments.
fn frame_codestream(obj: &DefaultDicomObject, frame: u32) -> Result<Vec<u8>> {
    let element = obj.element(tags::PIXEL_DATA).context("no pixel data")?;
    let fragments = element.fragments().context("JPEG transfer syntax but the pixel data is not encapsulated")?;
    if fragments.is_empty() {
        bail!("no pixel data fragments");
    }
    let frames = crate::dicom_index::get_int(obj, tags::NUMBER_OF_FRAMES).unwrap_or(1).max(1) as usize;
    if fragments.len() == frames {
        fragments.get(frame as usize).map(|f| f.to_vec()).context("frame out of range")
    } else if frames == 1 {
        Ok(fragments.iter().flat_map(|f| f.iter().copied()).collect())
    } else {
        bail!("{} fragments for {frames} frames; frames split over fragments are not supported yet", fragments.len())
    }
}

/// Decode frame `frame` of a JPEG-compressed object with libjpeg-turbo and
/// return a one-frame uncompressed copy (Explicit VR Little Endian) carrying
/// the same header, ready for the ordinary dicom-rs path.
pub fn as_uncompressed(obj: &DefaultDicomObject, frame: u32) -> Result<DefaultDicomObject> {
    let ts = obj.meta().transfer_syntax().trim_end_matches('\0');
    if !is_jpeg_transfer_syntax(ts) {
        bail!("not a JPEG transfer syntax");
    }
    let img = decode(&frame_codestream(obj, frame)?)?;
    let rows = crate::dicom_index::get_int(obj, tags::ROWS).unwrap_or(0) as u32;
    let cols = crate::dicom_index::get_int(obj, tags::COLUMNS).unwrap_or(0) as u32;
    if (img.width, img.height) != (cols, rows) {
        bail!("JPEG is {} x {} but the header says {cols} x {rows}", img.width, img.height);
    }

    let mut out = InMemDicomObject::new_empty();
    for el in obj.iter() {
        if el.header().tag != tags::PIXEL_DATA {
            out.put(el.clone());
        }
    }
    let us = |out: &mut InMemDicomObject, tag, v: u16| {
        out.put(DataElement::new(tag, VR::US, PrimitiveValue::from(v)));
    };
    if out.element(tags::NUMBER_OF_FRAMES).is_ok() {
        out.put(DataElement::new(tags::NUMBER_OF_FRAMES, VR::IS, PrimitiveValue::from("1")));
    }
    if img.components == 3 {
        let rgb = match img.samples {
            JpegSamples::U8(v) => v,
            // High-precision colour is rare; scale to 8 bits (as Ruthos).
            JpegSamples::U16(v) => {
                let shift = img.precision.saturating_sub(8);
                v.into_iter().map(|s| (s >> shift) as u8).collect()
            }
        };
        us(&mut out, tags::SAMPLES_PER_PIXEL, 3);
        us(&mut out, tags::PLANAR_CONFIGURATION, 0);
        us(&mut out, tags::BITS_ALLOCATED, 8);
        us(&mut out, tags::BITS_STORED, 8);
        us(&mut out, tags::HIGH_BIT, 7);
        us(&mut out, tags::PIXEL_REPRESENTATION, 0);
        out.put(DataElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, PrimitiveValue::from("RGB")));
        out.put(DataElement::new(tags::PIXEL_DATA, VR::OB, PrimitiveValue::from(rgb)));
    } else {
        match img.samples {
            JpegSamples::U8(v) => {
                us(&mut out, tags::BITS_ALLOCATED, 8);
                us(&mut out, tags::BITS_STORED, 8);
                us(&mut out, tags::HIGH_BIT, 7);
                out.put(DataElement::new(tags::PIXEL_DATA, VR::OB, PrimitiveValue::from(v)));
            }
            JpegSamples::U16(v) => {
                us(&mut out, tags::BITS_ALLOCATED, 16);
                out.put(DataElement::new(tags::PIXEL_DATA, VR::OW, PrimitiveValue::U16(v.into())));
            }
        }
    }
    let sop_class = obj.meta().media_storage_sop_class_uid().trim_end_matches('\0').to_string();
    let sop_instance = obj.meta().media_storage_sop_instance_uid().trim_end_matches('\0').to_string();
    Ok(out.with_meta(
        FileMetaTableBuilder::new()
            .transfer_syntax("1.2.840.10008.1.2.1")
            .media_storage_sop_class_uid(sop_class)
            .media_storage_sop_instance_uid(sop_instance),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    // From Ruthos jpeg.rs tests.
    #[test]
    fn rejects_garbage() {
        assert!(decode(&[1, 2, 3, 4, 5, 6, 7, 8]).is_err());
    }

    // From Ruthos jpeg.rs tests.
    #[test]
    fn repairs_bad_sos_only_for_sequential() {
        // SOI, SOF1 (minimal), SOS with Se = 0.
        let mut seq = vec![
            0xFF, 0xD8, // SOI
            0xFF, 0xC1, 0x00, 0x0B, 0x0C, 0x00, 0x10, 0x00, 0x10, 0x01, 0x01, 0x11, 0x00, // SOF1
            0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, // SOS Ss=0 Se=0
            0x12, 0x34,
        ];
        assert!(sanitize_sequential_sos(&mut seq));
        assert_eq!(&seq[22..25], &[0, 63, 0]);
        assert!(!sanitize_sequential_sos(&mut seq)); // already fine

        let mut prog = seq.clone();
        prog[3] = 0xC2; // progressive: never touched
        prog[23] = 0;
        assert!(!sanitize_sequential_sos(&mut prog));
        assert_eq!(prog[23], 0);
    }

    #[test]
    fn only_the_jpeg_family_is_taken() {
        assert!(is_jpeg_transfer_syntax("1.2.840.10008.1.2.4.51\0"));
        assert!(is_jpeg_transfer_syntax("1.2.840.10008.1.2.4.70"));
        assert!(!is_jpeg_transfer_syntax("1.2.840.10008.1.2.4.90"));
        assert!(!is_jpeg_transfer_syntax("1.2.840.10008.1.2.1"));
    }
}

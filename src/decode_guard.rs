// SPDX-License-Identifier: LGPL-3.0-only
//! The decode guard: every frame passes here before a decoder sees it.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/guard.rs`, with its tests. This file stays under
//! Ruthos's licence, LGPL-3.0-only.
//!
//! Three decoders behind dicom-rs are C libraries (OpenJPEG, CharLS and, for
//! 12-bit JPEG, libjpeg-turbo) outside Rust's bounds checks, and an error
//! inside one ends the program instead of failing one image. A damaged or
//! crafted file can ask for a huge image, or describe its pixels one way in
//! the DICOM attributes and another in the compressed data. The guard refuses
//! both before any decoding, with an error for that image only:
//!
//! - the attributes must describe an image of a sane size (sides, samples per
//!   frame, frames) and layout;
//! - uncompressed pixel data must be at least as long as the attributes imply;
//! - compressed frames must not be enormous;
//! - for JPEG, JPEG 2000 and JPEG-LS the codec's own header must agree with
//!   the attributes, and an RLE frame's header must describe full segments
//!   (the RLE decoder in dicom-pixeldata indexes these unchecked and panics).
//!
//! Differences from Ruthos, chosen so that no image SekhmetX opened before is
//! refused now: uncompressed pixel data longer than needed is accepted (only
//! short data is dangerous); the bits-allocated value is left to the decoder;
//! a JPEG whose precision is below Bits Stored is accepted (fewer bits cannot
//! overrun a buffer); the limits are fixed (Ruthos has a Preferences pane).

use dicom_dictionary_std::tags;
use dicom_encoding::adapters::PixelDataObject;
use dicom_object::DefaultDicomObject;

use crate::dicom_index::get_int;

/// The guard's limits (Ruthos defaults, well above real images: a large
/// radiography plate is about 4300 × 3500, a mammogram 4000 × 5000).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Rows and Columns each at most this.
    pub side: u32,
    /// Rows × Columns × Samples per Pixel at most this.
    pub pixels: u64,
    pub frames: u32,
    /// One compressed frame's fragments together.
    pub fragment_bytes: u64,
}

pub const LIMITS: Limits = Limits {
    side: 16_384,
    pixels: 67_108_864,
    frames: 10_000,
    fragment_bytes: 512 * 1024 * 1024,
};

/// The message for a file whose compressed data disagrees with its attributes.
pub const MISMATCH: &str = "the image data does not match its description in the file";

/// What the attributes say about the pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PixelDescription {
    pub rows: u32,
    pub columns: u32,
    pub samples_per_pixel: u16,
    pub bits_allocated: u16,
    pub bits_stored: u16,
    pub number_of_frames: u32,
    pub transfer_syntax: String,
}

impl PixelDescription {
    pub fn of(obj: &DefaultDicomObject) -> Self {
        let int = |tag| get_int(obj, tag).unwrap_or(0).max(0);
        let bits_allocated = int(tags::BITS_ALLOCATED) as u16;
        Self {
            rows: int(tags::ROWS) as u32,
            columns: int(tags::COLUMNS) as u32,
            samples_per_pixel: get_int(obj, tags::SAMPLES_PER_PIXEL).unwrap_or(1).max(0) as u16,
            bits_allocated,
            bits_stored: get_int(obj, tags::BITS_STORED).unwrap_or(bits_allocated as i64).max(0) as u16,
            number_of_frames: get_int(obj, tags::NUMBER_OF_FRAMES).unwrap_or(1).max(1) as u32,
            transfer_syntax: obj.meta().transfer_syntax().trim_end_matches('\0').to_string(),
        }
    }
}

fn refuse(msg: impl Into<String>) -> anyhow::Error {
    anyhow::anyhow!(msg.into())
}

/// Check the attributes that describe the pixels.
pub fn check_attributes(d: &PixelDescription) -> anyhow::Result<()> {
    let l = LIMITS;
    let (rows, cols) = (d.rows, d.columns);
    if rows == 0 || cols == 0 || rows > l.side || cols > l.side {
        return Err(refuse(format!(
            "the image is {cols} × {rows} pixels; SekhmetX opens images up to {} pixels a side",
            l.side
        )));
    }
    let spp = d.samples_per_pixel.max(1) as u64;
    if spp != 1 && spp != 3 {
        return Err(refuse(format!("{spp} samples per pixel is not an image layout SekhmetX reads")));
    }
    let pixels = rows as u64 * cols as u64 * spp;
    if pixels > l.pixels {
        return Err(refuse(format!("a frame of {pixels} samples is larger than SekhmetX opens ({})", l.pixels)));
    }
    let frames = d.number_of_frames.max(1);
    if frames > l.frames {
        return Err(refuse(format!("{frames} frames is more than SekhmetX opens ({})", l.frames)));
    }
    if d.bits_allocated == 0 || d.bits_stored == 0 || d.bits_stored > d.bits_allocated {
        return Err(refuse(format!(
            "{} bits stored in {} bits allocated is not a valid layout",
            d.bits_stored, d.bits_allocated
        )));
    }
    Ok(())
}

/// Bytes uncompressed pixel data must hold for these attributes.
pub fn native_length(d: &PixelDescription) -> u64 {
    let samples =
        d.rows as u64 * d.columns as u64 * d.samples_per_pixel.max(1) as u64 * d.number_of_frames.max(1) as u64;
    if d.bits_allocated == 1 {
        samples.div_ceil(8)
    } else {
        samples * (d.bits_allocated as u64).div_ceil(8)
    }
}

/// Uncompressed pixel data must be at least as long as the attributes imply,
/// give or take one padding byte (Ruthos also refuses longer data).
pub fn check_native_length(d: &PixelDescription, actual: u64) -> anyhow::Result<()> {
    if actual + 1 < native_length(d) {
        return Err(refuse(format!("{MISMATCH} (the pixel data is shorter than the image it describes)")));
    }
    Ok(())
}

/// The kind of codestream a transfer syntax carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Jpeg,
    Jpeg2000,
    JpegLs,
    JpegXl,
    Rle,
    Other,
}

pub fn codec_of(transfer_syntax: &str) -> Codec {
    match transfer_syntax.trim_end_matches('\0') {
        "1.2.840.10008.1.2.4.50" | "1.2.840.10008.1.2.4.51" | "1.2.840.10008.1.2.4.57" | "1.2.840.10008.1.2.4.70" => {
            Codec::Jpeg
        }
        "1.2.840.10008.1.2.4.90"
        | "1.2.840.10008.1.2.4.91"
        | "1.2.840.10008.1.2.4.92"
        | "1.2.840.10008.1.2.4.93"
        | "1.2.840.10008.1.2.4.201"
        | "1.2.840.10008.1.2.4.202"
        | "1.2.840.10008.1.2.4.203" => Codec::Jpeg2000,
        "1.2.840.10008.1.2.4.80" | "1.2.840.10008.1.2.4.81" => Codec::JpegLs,
        "1.2.840.10008.1.2.4.110" | "1.2.840.10008.1.2.4.111" | "1.2.840.10008.1.2.4.112" => {
            Codec::JpegXl
        }
        "1.2.840.10008.1.2.5" => Codec::Rle,
        _ => Codec::Other,
    }
}

/// Width, height, components and precision from a codec header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodecHeader {
    pub width: u32,
    pub height: u32,
    pub components: u32,
    pub precision: u32,
}

fn be16(d: &[u8], i: usize) -> Option<u32> {
    Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]) as u32)
}

fn be32(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes([*d.get(i)?, *d.get(i + 1)?, *d.get(i + 2)?, *d.get(i + 3)?]))
}

/// The frame header of a JPEG (SOF0 to SOF15) or JPEG-LS (SOF55) stream:
/// walks marker segments from SOI, reading only their lengths, to the
/// first frame header.
fn sof(data: &[u8], jpeg_ls: bool) -> Option<CodecHeader> {
    if data.get(0..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut i = 2;
    // A real header comes within the first few kilobytes; a stream of
    // markers that never reaches one is not walked for ever.
    for _ in 0..512 {
        while *data.get(i)? == 0xFF && *data.get(i + 1)? == 0xFF {
            i += 1; // fill bytes
        }
        if *data.get(i)? != 0xFF {
            return None;
        }
        let marker = *data.get(i + 1)?;
        i += 2;
        if matches!(marker, 0x01 | 0xD0..=0xD8) {
            continue; // markers without a segment
        }
        if marker == 0xD9 || marker == 0xDA {
            return None; // end of image or start of scan before a frame header
        }
        let len = be16(data, i)? as usize;
        if len < 2 {
            return None;
        }
        let is_sof = if jpeg_ls {
            marker == 0xF7
        } else {
            (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC)
        };
        if is_sof {
            return Some(CodecHeader {
                precision: *data.get(i + 2)? as u32,
                height: be16(data, i + 3)?,
                width: be16(data, i + 5)?,
                components: *data.get(i + 7)? as u32,
            });
        }
        i += len;
    }
    None
}

pub fn jpeg_header(data: &[u8]) -> Option<CodecHeader> {
    sof(data, false)
}

pub fn jpeg_ls_header(data: &[u8]) -> Option<CodecHeader> {
    sof(data, true)
}

/// The SIZ marker of a JPEG 2000 codestream: image size less its offset, and
/// the component count. DICOM carries the bare codestream, which must start
/// with SOC (FF4F) and SIZ (FF51); a JP2 file wrapper is refused.
pub fn jpeg2000_header(data: &[u8]) -> Option<CodecHeader> {
    if data.get(0..4)? != [0xFF, 0x4F, 0xFF, 0x51] {
        return None;
    }
    let i = 4; // at Lsiz
    let xsiz = be32(data, i + 4)?;
    let ysiz = be32(data, i + 8)?;
    let xo = be32(data, i + 12)?;
    let yo = be32(data, i + 16)?;
    let csiz = be16(data, i + 36)?;
    let ssiz = *data.get(i + 38)? as u32;
    if xo > xsiz || yo > ysiz {
        return None;
    }
    Some(CodecHeader { width: xsiz - xo, height: ysiz - yo, components: csiz, precision: (ssiz & 0x7F) + 1 })
}

/// How many bytes a PackBits segment decodes to, stopping at `enough`.
fn packbits_length(segment: &[u8], enough: u64) -> u64 {
    let (mut i, mut out) = (0, 0u64);
    while i < segment.len() && out < enough {
        let h = segment[i] as i8;
        i += 1;
        if h >= 0 {
            let n = h as usize + 1;
            out += n.min(segment.len() - i) as u64;
            i += n;
        } else if h != -128 {
            if i >= segment.len() {
                break;
            }
            out += 1 + h.unsigned_abs() as u64;
            i += 1;
        }
    }
    out
}

/// An RLE frame: its 64-byte header (DICOM part 5, annex G) must describe the
/// segments the image needs, and each must hold a full plane.
fn check_rle(d: &PixelDescription, data: &[u8]) -> anyhow::Result<()> {
    let bad = |what: &str| refuse(format!("{MISMATCH} ({what})"));
    if !matches!(d.bits_allocated, 8 | 16) {
        return Err(bad("RLE needs 8 or 16 bits allocated"));
    }
    if data.len() < 64 {
        return Err(bad("the RLE header is cut short"));
    }
    let word = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
    let count = word(0);
    let needed = d.samples_per_pixel.max(1) as usize * (d.bits_allocated as usize / 8);
    if count > 15 || count < needed {
        return Err(bad("the wrong number of RLE segments"));
    }
    let plane = d.rows as u64 * d.columns as u64;
    for n in 0..needed {
        let start = word(4 + 4 * n);
        let end = if n + 1 < count { word(8 + 4 * n) } else { data.len() };
        let Some(segment) = data.get(start..end) else {
            return Err(bad("an RLE segment lies outside its frame"));
        };
        if packbits_length(segment, plane) < plane {
            return Err(bad("an RLE segment is too short for the image"));
        }
    }
    Ok(())
}

/// Validates a DICOM JPEG XL frame payload: either a bare JPEG XL codestream (`FF 0A`)
/// or an ISO BMFF JPEG XL container (`00 00 00 0C 4A 58 4C 20 0D 0A 87 0A`).
fn check_jpeg_xl(data: &[u8]) -> anyhow::Result<()> {
    const CONTAINER_SIG: [u8; 12] = [
        0x00, 0x00, 0x00, 0x0C, 0x4A, 0x58, 0x4C, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
    ];
    let is_codestream = data.len() >= 4 && data[0] == 0xFF && data[1] == 0x0A;
    let is_container = data.len() >= 12 && data[..12] == CONTAINER_SIG;
    if !is_codestream && !is_container {
        return Err(refuse(format!(
            "{MISMATCH} (no valid JPEG XL header in the compressed data)"
        )));
    }
    Ok(())
}

/// Check one frame's compressed data against the attributes.
pub fn check_codestream(d: &PixelDescription, codec: Codec, data: &[u8]) -> anyhow::Result<()> {
    if data.len() as u64 > LIMITS.fragment_bytes {
        return Err(refuse(format!(
            "a compressed frame of {} MB is larger than SekhmetX opens",
            data.len() / (1024 * 1024)
        )));
    }
    let header = match codec {
        Codec::Jpeg => jpeg_header(data),
        Codec::Jpeg2000 => jpeg2000_header(data),
        Codec::JpegLs => jpeg_ls_header(data),
        Codec::JpegXl => return check_jpeg_xl(data),
        Codec::Rle => return check_rle(d, data),
        Codec::Other => return Ok(()),
    };
    let Some(h) = header else {
        return Err(refuse(format!("{MISMATCH} (no image header in the compressed data)")));
    };
    let spp = d.samples_per_pixel.max(1) as u32;
    // A JPEG may give its height as 0 and define it later (DNL); the width
    // and components must still agree.
    let height_ok = h.height == d.rows || (codec == Codec::Jpeg && h.height == 0);
    if h.width != d.columns || !height_ok || h.components != spp {
        return Err(refuse(format!(
            "{MISMATCH} (the compressed image is {} × {} with {} components, the file says {} × {} with {spp})",
            h.width, h.height, h.components, d.columns, d.rows
        )));
    }
    Ok(())
}

/// Check a file's pixel data before decoding frame `frame`: the attributes,
/// then the uncompressed length or that frame's compressed data.
pub fn check_frame(obj: &DefaultDicomObject, frame: u32) -> anyhow::Result<()> {
    let d = PixelDescription::of(obj);
    check_attributes(&d)?;
    let Ok(element) = obj.element(tags::PIXEL_DATA) else {
        return Ok(()); // no pixels: the decoder reports that itself
    };
    let codec = codec_of(&d.transfer_syntax);
    match element.fragments() {
        None => {
            let len = element.value().primitive().map(|p| p.calculate_byte_len() as u64).unwrap_or(0);
            check_native_length(&d, len)
        }
        Some(fragments) => {
            let total: u64 = fragments.iter().map(|f| f.len() as u64).sum();
            if total > LIMITS.fragment_bytes * d.number_of_frames.max(1) as u64 {
                return Err(refuse("the compressed image data is larger than SekhmetX opens"));
            }
            if codec == Codec::Other {
                return Ok(());
            }
            // Part 5 gives each RLE frame exactly one fragment.
            if codec == Codec::Rle && fragments.len() != d.number_of_frames.max(1) as usize {
                return Err(refuse(format!("{MISMATCH} (RLE needs one fragment per frame)")));
            }
            // Check what the decoder will be given: it finds a frame through
            // the object's own offset table, so ask the same code.
            let data = obj
                .frame_pixel_data(frame)
                .ok_or_else(|| refuse(format!("{MISMATCH} (frame {frame} is not in the image data)")))?;
            check_codestream(&d, codec, &data)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(cols: u32, rows: u32, spp: u16, bits: u16, frames: u32) -> PixelDescription {
        PixelDescription {
            rows,
            columns: cols,
            samples_per_pixel: spp,
            bits_allocated: bits,
            bits_stored: bits,
            number_of_frames: frames,
            ..Default::default()
        }
    }

    /// A minimal JPEG prefix: SOI, an APP0 segment, then SOFn.
    fn jpeg(marker: u8, w: u16, h: u16, comps: u8, precision: u8) -> Vec<u8> {
        let mut d = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x4A, 0x46];
        d.extend_from_slice(&[0xFF, marker, 0x00, 0x08 + 3 * comps, precision]);
        d.extend_from_slice(&h.to_be_bytes());
        d.extend_from_slice(&w.to_be_bytes());
        d.push(comps);
        for c in 0..comps {
            d.extend_from_slice(&[c + 1, 0x11, 0]);
        }
        d
    }

    fn j2k(w: u32, h: u32, xo: u32, yo: u32, comps: u16) -> Vec<u8> {
        let mut d = vec![0xFF, 0x4F, 0xFF, 0x51, 0x00, 41, 0x00, 0x00];
        for v in [w, h, xo, yo, w, h, 0, 0] {
            d.extend_from_slice(&v.to_be_bytes());
        }
        d.extend_from_slice(&comps.to_be_bytes());
        for _ in 0..comps {
            d.extend_from_slice(&[7, 1, 1]);
        }
        d
    }

    // Ruthos guard.rs tests, adapted to SekhmetX's differences (see the top).
    #[test]
    fn a_jpeg_claiming_a_huge_image_is_refused() {
        let m = desc(512, 512, 1, 8, 1);
        let huge = jpeg(0xC0, 65_535, 65_535, 1, 8);
        assert_eq!(jpeg_header(&huge).unwrap().width, 65_535);
        let e = check_codestream(&m, Codec::Jpeg, &huge).unwrap_err().to_string();
        assert!(e.contains(MISMATCH), "{e}");
        assert!(check_codestream(&m, Codec::Jpeg, &jpeg(0xC0, 512, 512, 1, 8)).is_ok());
        // DHT (C4) is not a frame header.
        assert!(jpeg_header(&jpeg(0xC4, 1, 1, 1, 8)).is_none());
        // Height 0 (defined later by DNL) is allowed; components must agree.
        assert!(check_codestream(&m, Codec::Jpeg, &jpeg(0xC0, 512, 0, 1, 8)).is_ok());
        assert!(check_codestream(&m, Codec::Jpeg, &jpeg(0xC0, 512, 512, 3, 8)).is_err());
    }

    #[test]
    fn jpeg_2000_and_jpeg_ls_headers_must_agree() {
        let m = desc(300, 200, 1, 16, 1);
        assert!(check_codestream(&m, Codec::Jpeg2000, &j2k(300, 200, 0, 0, 1)).is_ok());
        // With an offset the image is the size less the offset.
        assert!(check_codestream(&m, Codec::Jpeg2000, &j2k(310, 210, 10, 10, 1)).is_ok());
        assert!(check_codestream(&m, Codec::Jpeg2000, &j2k(4000, 200, 0, 0, 1)).is_err());
        assert!(check_codestream(&m, Codec::Jpeg2000, &j2k(300, 200, 0, 0, 3)).is_err());
        let ls = jpeg(0xF7, 300, 200, 1, 16);
        assert!(check_codestream(&m, Codec::JpegLs, &ls).is_ok());
        assert!(check_codestream(&m, Codec::JpegLs, &jpeg(0xF7, 301, 200, 1, 16)).is_err());
        // A JP2 file wrapper is not DICOM and is refused.
        let mut jp2 = vec![0, 0, 0, 12, b'j', b'P', b' ', b' ', 13, 10, 0x87, 10];
        jp2.extend(j2k(300, 200, 0, 0, 1));
        assert!(check_codestream(&m, Codec::Jpeg2000, &jp2).is_err());
        // Garbage is refused, not trusted.
        assert!(check_codestream(&m, Codec::Jpeg2000, &[1, 2, 3]).is_err());
    }

    #[test]
    fn rle_headers_must_describe_full_segments() {
        let m = desc(4, 2, 1, 8, 1);
        // One segment: a literal run of 8 bytes.
        let frame = |count: u32, offset: u32, body: &[u8]| {
            let mut d = vec![0u8; 64];
            d[0..4].copy_from_slice(&count.to_le_bytes());
            d[4..8].copy_from_slice(&offset.to_le_bytes());
            d.extend_from_slice(body);
            d
        };
        let good = [7u8, 1, 2, 3, 4, 5, 6, 7, 8];
        assert!(check_codestream(&m, Codec::Rle, &frame(1, 64, &good)).is_ok());
        // A replicate run counts for its full length: -7 gives 8 bytes.
        assert!(check_codestream(&m, Codec::Rle, &frame(1, 64, &[0xF9, 9])).is_ok());
        // What Ruthos's fuzzer found: a segment that decodes short of the image.
        let short = check_codestream(&m, Codec::Rle, &frame(1, 64, &[3, 1, 2, 3, 4])).unwrap_err();
        assert!(short.to_string().contains("too short"), "{short}");
        // A literal run cut off by the end of the data.
        assert!(check_codestream(&m, Codec::Rle, &frame(1, 64, &[7, 1, 2])).is_err());
        // A header cut short, a huge count, no segments, offsets outside.
        assert!(check_codestream(&m, Codec::Rle, &[1, 0, 0]).is_err());
        assert!(check_codestream(&m, Codec::Rle, &frame(u32::MAX, 64, &good)).is_err());
        assert!(check_codestream(&m, Codec::Rle, &frame(0, 64, &good)).is_err());
        assert!(check_codestream(&m, Codec::Rle, &frame(1, 5000, &good)).is_err());
        // 12 bits allocated has no RLE form, and 16 needs two segments.
        assert!(check_codestream(&desc(4, 2, 1, 12, 1), Codec::Rle, &frame(1, 64, &good)).is_err());
        assert!(check_codestream(&desc(4, 2, 1, 16, 1), Codec::Rle, &frame(1, 64, &good)).is_err());
    }

    #[test]
    fn attributes_must_describe_a_sane_image() {
        assert!(check_attributes(&desc(4300, 3500, 1, 16, 1)).is_ok(), "a large DR plate");
        assert!(check_attributes(&desc(4096, 5120, 1, 16, 1)).is_ok(), "a mammogram");
        assert!(check_attributes(&desc(512, 512, 1, 16, 600)).is_ok(), "a CBCT");
        assert!(check_attributes(&desc(800, 600, 3, 8, 400)).is_ok(), "an ultrasound loop");
        assert!(check_attributes(&desc(20_000, 10, 1, 8, 1)).is_err());
        assert!(check_attributes(&desc(16_384, 16_384, 1, 8, 1)).is_err(), "too many pixels");
        assert!(check_attributes(&desc(10, 10, 4, 8, 1)).is_err());
        assert!(check_attributes(&desc(10, 10, 1, 8, 20_000)).is_err());
        assert!(check_attributes(&desc(0, 10, 1, 8, 1)).is_err());
        let mut bad = desc(10, 10, 1, 8, 1);
        bad.bits_stored = 12;
        assert!(check_attributes(&bad).is_err());
    }

    #[test]
    fn native_pixel_data_must_not_be_short() {
        let m = desc(10, 10, 1, 16, 2);
        assert_eq!(native_length(&m), 400);
        assert!(check_native_length(&m, 400).is_ok());
        assert!(check_native_length(&m, 399).is_ok(), "a padding byte");
        assert!(check_native_length(&m, 300).is_err(), "short");
        assert!(check_native_length(&m, 800).is_ok(), "longer is accepted in SekhmetX");
        assert_eq!(native_length(&desc(10, 10, 1, 1, 1)), 13, "1-bit data rounds up");
    }

    #[test]
    fn jpeg_xl_transfer_syntaxes_and_guard_signatures() {
        use dicom_encoding::TransferSyntaxIndex;
        let ts_uids = [
            "1.2.840.10008.1.2.4.110", // JPEG XL Lossless
            "1.2.840.10008.1.2.4.111", // JPEG XL JPEG Recompression
            "1.2.840.10008.1.2.4.112", // JPEG XL
        ];
        for uid in ts_uids {
            assert_eq!(codec_of(uid), Codec::JpegXl);
            let ts = dicom_transfer_syntax_registry::TransferSyntaxRegistry
                .get(uid)
                .expect("JPEG XL transfer syntax registered in dicom-rs");
            assert!(ts.can_decode_all(), "JPEG XL codec {uid} should be decodable");
        }
        let d = desc(64, 64, 1, 16, 1);
        // Bare JPEG XL codestream signature (FF 0A ...)
        assert!(check_codestream(&d, Codec::JpegXl, &[0xFF, 0x0A, 0x10, 0x20]).is_ok());
        // ISO BMFF JPEG XL container signature
        assert!(
            check_codestream(
                &d,
                Codec::JpegXl,
                &[0x00, 0x00, 0x00, 0x0C, 0x4A, 0x58, 0x4C, 0x20, 0x0D, 0x0A, 0x87, 0x0A]
            )
            .is_ok()
        );
        // Corrupt / truncated payloads are refused before reaching the decoder.
        assert!(check_codestream(&d, Codec::JpegXl, &[0xFF, 0xD8, 0xFF, 0xE0]).is_err());
        assert!(check_codestream(&d, Codec::JpegXl, &[0xFF, 0x0A]).is_err());
    }
}

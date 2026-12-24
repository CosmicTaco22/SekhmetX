// SPDX-License-Identifier: LGPL-3.0-or-later
//! Pixel-verified lossless DICOM archive compression & compression audit report.
//!
//! Compresses uncompressed local DICOM studies into standard **DICOM RLE Lossless**
//! (`1.2.840.10008.1.2.5`, PS3.5 Annex G) and **verifies every single decoded pixel
//! bit-for-bit** before atomically replacing the source file. If even a single pixel
//! differs, or if the compressed file is not smaller than the original, the original
//! file is left untouched.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use dicom_core::value::{PixelFragmentSequence, Value};
use dicom_core::{DataElement, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{FileDicomObject, InMemDicomObject, open_file};
use dicom_pixeldata::PixelDecoder;

/// Standard DICOM RLE Lossless Transfer Syntax UID (`1.2.840.10008.1.2.5`).
pub const RLE_LOSSLESS_UID: &str = uids::RLE_LOSSLESS;

/// Outcome of compressing and verifying a single DICOM file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileCompressionOutcome {
    CompressedVerified { before: u64, after: u64 },
    SkippedAlreadyCompressed { bytes: u64 },
    SkippedNoSavings { bytes: u64 },
    SkippedUnsupported { reason: String, bytes: u64 },
    FailedVerification { reason: String },
}

/// Aggregated lossless compression & verification audit report for a study folder.
#[derive(Debug, Clone, Default)]
pub struct CompressionReport {
    pub files_scanned: usize,
    pub files_compressed: usize,
    pub files_verified: usize,
    pub files_skipped: usize,
    pub files_failed: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub errors: Vec<String>,
}

impl CompressionReport {
    pub fn bytes_saved(&self) -> u64 {
        self.bytes_before.saturating_sub(self.bytes_after)
    }

    pub fn saved_percent(&self) -> f64 {
        if self.bytes_before == 0 {
            0.0
        } else {
            (self.bytes_saved() as f64 / self.bytes_before as f64) * 100.0
        }
    }

    pub fn format_summary(&self, es: bool) -> String {
        let mb_before = self.bytes_before as f64 / (1024.0 * 1024.0);
        let mb_after = self.bytes_after as f64 / (1024.0 * 1024.0);
        let mb_saved = self.bytes_saved() as f64 / (1024.0 * 1024.0);
        if es {
            format!(
                "Compresión sin pérdida (verificada píxel a píxel):\n\
                 - Archivos analizados: {}\n\
                 - Comprimidos y verificados (100% idénticos): {} / {}\n\
                 - Omitidos (ya comprimidos o sin ahorro): {}\n\
                 - Fallos: {}\n\
                 - Tamaño: {:.2} MB → {:.2} MB (ahorro {:.2} MB / {:.1}%)",
                self.files_scanned,
                self.files_verified,
                self.files_compressed,
                self.files_skipped,
                self.files_failed,
                mb_before,
                mb_after,
                mb_saved,
                self.saved_percent()
            )
        } else {
            format!(
                "Lossless Archive Compression (pixel-by-pixel verified):\n\
                 - Files scanned: {}\n\
                 - Compressed & verified (bit-exact): {} / {}\n\
                 - Skipped (already compressed or no savings): {}\n\
                 - Failures: {}\n\
                 - Size: {:.2} MB → {:.2} MB (saved {:.2} MB / {:.1}%)",
                self.files_scanned,
                self.files_verified,
                self.files_compressed,
                self.files_skipped,
                self.files_failed,
                mb_before,
                mb_after,
                mb_saved,
                self.saved_percent()
            )
        }
    }
}

/// PackBits RLE encoder per DICOM PS3.5 Annex G.3.2 (single byte-plane segment).
fn encode_packbits_segment(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() / 2 + 16);
    let n = input.len();
    let mut i = 0usize;
    while i < n {
        // Check for a run of >= 3 identical bytes (max run length = 128).
        let mut run = 1usize;
        while i + run < n && run < 128 && input[i + run] == input[i] {
            run += 1;
        }
        if run >= 3 {
            out.push((257usize - run) as u8); // -(run - 1) in two's complement
            out.push(input[i]);
            i += run;
        } else {
            // Literal run (max 128 bytes), stop before any run of >= 3 identical bytes.
            let start = i;
            let mut lit = 0usize;
            while i < n && lit < 128 {
                if i + 2 < n && input[i] == input[i + 1] && input[i] == input[i + 2] {
                    break;
                }
                i += 1;
                lit += 1;
            }
            if lit == 0 {
                // Edge case: 1 or 2 remaining bytes
                lit = (n - i).min(2);
                i += lit;
            }
            out.push((lit - 1) as u8);
            out.extend_from_slice(&input[start..start + lit]);
        }
    }
    if out.len() % 2 == 1 {
        out.push(0); // DICOM RLE segments must be even-length
    }
    out
}

/// Encodes one uncompressed frame into a DICOM RLE Lossless fragment (64-byte header + byte-plane segments).
/// Supports 8-bit and 16-bit grayscale (1 spp) or RGB (3 spp, planar=0).
pub fn encode_dicom_rle_frame(raw: &[u8], bits_allocated: u16, samples_per_pixel: u16) -> Result<Vec<u8>> {
    let bytes_per_sample = match bits_allocated {
        8 => 1usize,
        16 => 2usize,
        other => return Err(anyhow!("RLE Lossless supports 8/16-bit pixels (got {other})")),
    };
    let spp = samples_per_pixel as usize;
    if spp != 1 && spp != 3 {
        return Err(anyhow!("Unsupported SamplesPerPixel={spp}"));
    }
    let stride = bytes_per_sample * spp;
    if stride == 0 || !raw.len().is_multiple_of(stride) {
        return Err(anyhow!("Pixel byte length {} not divisible by stride {stride}", raw.len()));
    }
    let n_pixels = raw.len() / stride;
    let n_segments = bytes_per_sample * spp;
    if n_segments > 15 {
        return Err(anyhow!("Too many RLE segments ({n_segments})"));
    }

    // DICOM PS3.5 G.2: for each sample, segments are ordered MSB first to LSB last.
    let mut segments: Vec<Vec<u8>> = Vec::with_capacity(n_segments);
    let mut plane = vec![0u8; n_pixels];
    for s in 0..spp {
        for b in (0..bytes_per_sample).rev() {
            // Little-endian input: byte index b (1 = MSB, 0 = LSB for 16-bit)
            for p in 0..n_pixels {
                plane[p] = raw[p * stride + s * bytes_per_sample + b];
            }
            segments.push(encode_packbits_segment(&plane));
        }
    }

    // 64-byte RLE header: u32 num_segments + 15 × u32 byte offsets (little-endian).
    let mut header = [0u32; 16];
    header[0] = n_segments as u32;
    let mut offset = 64u32;
    for (idx, seg) in segments.iter().enumerate() {
        header[idx + 1] = offset;
        offset = offset.checked_add(seg.len() as u32).ok_or_else(|| anyhow!("RLE frame exceeds 4 GiB"))?;
    }

    let mut out = Vec::with_capacity(offset as usize);
    for w in header {
        out.extend_from_slice(&w.to_le_bytes());
    }
    for seg in segments {
        out.extend_from_slice(&seg);
    }
    Ok(out)
}

/// Compresses a single uncompressed DICOM file to RLE Lossless (`1.2.840.10008.1.2.5`) and
/// verifies every single decoded pixel bit-for-bit against the original before replacing `path`.
pub fn recompress_dicom_file_verified(path: &Path) -> FileCompressionOutcome {
    let before = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let obj = match open_file(path) {
        Ok(o) => o,
        Err(e) => {
            return FileCompressionOutcome::SkippedUnsupported {
                reason: format!("Not a readable DICOM file: {e}"),
                bytes: before,
            };
        }
    };

    let ts = obj.meta().transfer_syntax.trim_end_matches('\0');
    let is_uncompressed = matches!(
        ts,
        uids::IMPLICIT_VR_LITTLE_ENDIAN | uids::EXPLICIT_VR_LITTLE_ENDIAN
    );
    if !is_uncompressed {
        return FileCompressionOutcome::SkippedAlreadyCompressed { bytes: before };
    }

    let bits_alloc = obj.element(tags::BITS_ALLOCATED).ok().and_then(|e| e.to_int::<u16>().ok()).unwrap_or(0);
    let spp = obj.element(tags::SAMPLES_PER_PIXEL).ok().and_then(|e| e.to_int::<u16>().ok()).unwrap_or(1);
    let rows = obj.element(tags::ROWS).ok().and_then(|e| e.to_int::<usize>().ok()).unwrap_or(0);
    let cols = obj.element(tags::COLUMNS).ok().and_then(|e| e.to_int::<usize>().ok()).unwrap_or(0);
    let n_frames = obj
        .element(tags::NUMBER_OF_FRAMES)
        .ok()
        .and_then(|e| e.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    if rows == 0 || cols == 0 || (bits_alloc != 8 && bits_alloc != 16) || (spp != 1 && spp != 3) {
        return FileCompressionOutcome::SkippedUnsupported {
            reason: format!("Unsupported pixel layout {cols}x{rows} bits={bits_alloc} spp={spp}"),
            bytes: before,
        };
    }

    // Decode reference pixels BEFORE compression (owned copy so we can verify bit-for-bit after writing).
    let raw_bytes: Vec<u8> = match obj.decode_pixel_data() {
        Ok(d) => d.data().to_vec(),
        Err(e) => {
            return FileCompressionOutcome::SkippedUnsupported {
                reason: format!("Could not decode source pixels: {e}"),
                bytes: before,
            };
        }
    };
    let frame_bytes = rows * cols * (spp as usize) * (bits_alloc as usize / 8);
    if raw_bytes.len() < frame_bytes * n_frames {
        return FileCompressionOutcome::SkippedUnsupported {
            reason: "Pixel buffer shorter than expected frame geometry".into(),
            bytes: before,
        };
    }

    let mut fragments: Vec<Vec<u8>> = Vec::with_capacity(n_frames);
    for f in 0..n_frames {
        let slice = &raw_bytes[f * frame_bytes..(f + 1) * frame_bytes];
        match encode_dicom_rle_frame(slice, bits_alloc, spp) {
            Ok(frag) => fragments.push(frag),
            Err(e) => {
                return FileCompressionOutcome::SkippedUnsupported {
                    reason: e.to_string(),
                    bytes: before,
                };
            }
        }
    }

    // Build new FileDicomObject with RLE Lossless transfer syntax and encapsulated pixel sequence.
    let mut meta = obj.meta().clone();
    meta.transfer_syntax = RLE_LOSSLESS_UID.to_string();
    let mut new_ds: InMemDicomObject = obj.into_inner();
    new_ds.remove_element(tags::PIXEL_DATA);
    new_ds.put(DataElement::new(
        tags::PIXEL_DATA,
        VR::OB,
        Value::PixelSequence(PixelFragmentSequence::new(vec![], fragments)),
    ));
    let new_file = FileDicomObject::new_empty_with_meta(meta);
    let mut assembled = new_file;
    for el in new_ds.into_iter() {
        assembled.put(el);
    }

    let tmp_path = path.with_extension("dcm.rle_tmp");
    if let Err(e) = assembled.write_to_file(&tmp_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return FileCompressionOutcome::FailedVerification {
            reason: format!("Failed to write temporary RLE file: {e}"),
        };
    }

    let after = std::fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(u64::MAX);
    if after >= before {
        let _ = std::fs::remove_file(&tmp_path);
        return FileCompressionOutcome::SkippedNoSavings { bytes: before };
    }

    // Mandatory pixel-by-pixel verification: re-open and decode the newly written file!
    let verify = (|| -> Result<()> {
        let reopened = open_file(&tmp_path).context("re-open compressed file")?;
        let decoded = reopened.decode_pixel_data().context("decode compressed pixels")?;
        if decoded.data() != raw_bytes.as_slice() {
            return Err(anyhow!(
                "Pixel mismatch detected ({} vs {} bytes) — original preserved!",
                decoded.data().len(),
                raw_bytes.len()
            ));
        }
        Ok(())
    })();

    match verify {
        Ok(()) => {
            if let Err(e) = std::fs::rename(&tmp_path, path) {
                let _ = std::fs::remove_file(&tmp_path);
                return FileCompressionOutcome::FailedVerification {
                    reason: format!("Verified OK, but atomic replace failed: {e}"),
                };
            }
            FileCompressionOutcome::CompressedVerified { before, after }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            FileCompressionOutcome::FailedVerification {
                reason: e.to_string(),
            }
        }
    }
}

/// Recursively compresses and pixel-verifies all uncompressed DICOM files in `paths`.
pub fn compress_study_files_verified(paths: &[PathBuf]) -> CompressionReport {
    let mut rep = CompressionReport::default();
    let mut unique: Vec<PathBuf> = paths.to_vec();
    unique.sort();
    unique.dedup();

    for path in unique {
        if !path.is_file() {
            continue;
        }
        rep.files_scanned += 1;
        match recompress_dicom_file_verified(&path) {
            FileCompressionOutcome::CompressedVerified { before, after } => {
                rep.files_compressed += 1;
                rep.files_verified += 1;
                rep.bytes_before += before;
                rep.bytes_after += after;
            }
            FileCompressionOutcome::SkippedAlreadyCompressed { bytes }
            | FileCompressionOutcome::SkippedNoSavings { bytes }
            | FileCompressionOutcome::SkippedUnsupported { bytes, .. } => {
                rep.files_skipped += 1;
                rep.bytes_before += bytes;
                rep.bytes_after += bytes;
            }
            FileCompressionOutcome::FailedVerification { reason } => {
                let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                rep.files_failed += 1;
                rep.bytes_before += bytes;
                rep.bytes_after += bytes;
                rep.errors.push(format!("{}: {reason}", path.display()));
            }
        }
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use dicom_core::{PrimitiveValue, dicom_value};
    use dicom_object::FileMetaTableBuilder;

    #[test]
    fn rle_lossless_recompression_verifies_every_pixel_bit_for_bit_and_saves_space() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slice.dcm");

        // Build a synthetic 64×64 16-bit CT slice with large constant background + smooth anatomy
        let (w, h) = (64u16, 64u16);
        let mut pixels = Vec::with_capacity((w as usize) * (h as usize) * 2);
        for y in 0..h {
            for x in 0..w {
                let val: u16 = if (x as i32 - 32).pow(2) + (y as i32 - 32).pow(2) < 225 {
                    1400 + (x + y) % 8
                } else {
                    0
                };
                pixels.extend_from_slice(&val.to_le_bytes());
            }
        }

        let mut obj = InMemDicomObject::new_empty();
        obj.put(DataElement::new(tags::SOP_CLASS_UID, VR::UI, dicom_value!(Str, uids::CT_IMAGE_STORAGE)));
        obj.put(DataElement::new(tags::SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, "1.2.826.0.1.3680043.8.498.111")));
        obj.put(DataElement::new(tags::ROWS, VR::US, dicom_value!(U16, [h])));
        obj.put(DataElement::new(tags::COLUMNS, VR::US, dicom_value!(U16, [w])));
        obj.put(DataElement::new(tags::SAMPLES_PER_PIXEL, VR::US, dicom_value!(U16, [1u16])));
        obj.put(DataElement::new(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, dicom_value!(Str, "MONOCHROME2")));
        obj.put(DataElement::new(tags::BITS_ALLOCATED, VR::US, dicom_value!(U16, [16u16])));
        obj.put(DataElement::new(tags::BITS_STORED, VR::US, dicom_value!(U16, [16u16])));
        obj.put(DataElement::new(tags::HIGH_BIT, VR::US, dicom_value!(U16, [15u16])));
        obj.put(DataElement::new(tags::PIXEL_REPRESENTATION, VR::US, dicom_value!(U16, [0u16])));
        obj.put(DataElement::new(tags::PIXEL_DATA, VR::OW, Value::Primitive(PrimitiveValue::U8(pixels.clone().into()))));

        let file = obj
            .with_meta(
                FileMetaTableBuilder::new()
                    .media_storage_sop_class_uid(uids::CT_IMAGE_STORAGE)
                    .media_storage_sop_instance_uid("1.2.826.0.1.3680043.8.498.111")
                    .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN),
            )
            .unwrap();
        file.write_to_file(&path).unwrap();

        let report = compress_study_files_verified(std::slice::from_ref(&path));
        assert_eq!(report.files_scanned, 1);
        assert_eq!(report.files_compressed, 1);
        assert_eq!(report.files_verified, 1);
        assert_eq!(report.files_failed, 0);
        assert!(report.bytes_after < report.bytes_before);

        // Double-check the replaced file decodes bit-identically and has RLE Lossless TS
        let reopened = open_file(&path).unwrap();
        assert_eq!(reopened.meta().transfer_syntax.trim_end_matches('\0'), RLE_LOSSLESS_UID);
        let decoded = reopened.decode_pixel_data().unwrap();
        assert_eq!(decoded.data(), pixels.as_slice());
    }
}

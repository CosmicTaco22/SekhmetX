// SPDX-License-Identifier: LGPL-3.0-only
// Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
// `crates/ruthos-net/src/scp.rs` (`STORAGE_ABSTRACT_SYNTAXES`,
// `write_instance`, `safe_filename`). This file stays under Ruthos's licence.
//! The storage classes offered for C-GET, and writing a received image.

use std::path::{Path, PathBuf};

use dicom_dictionary_std::{tags, uids};
use dicom_encoding::transfer_syntax::TransferSyntaxIndex;
use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
use dicom_transfer_syntax_registry::TransferSyntaxRegistry;

/// Storage SOP classes announced explicitly.
#[allow(deprecated)]
pub(crate) const STORAGE_ABSTRACT_SYNTAXES: &[&str] = &[
    uids::COMPUTED_RADIOGRAPHY_IMAGE_STORAGE,
    uids::DIGITAL_X_RAY_IMAGE_STORAGE_FOR_PRESENTATION,
    uids::DIGITAL_X_RAY_IMAGE_STORAGE_FOR_PROCESSING,
    uids::DIGITAL_MAMMOGRAPHY_X_RAY_IMAGE_STORAGE_FOR_PRESENTATION,
    uids::DIGITAL_MAMMOGRAPHY_X_RAY_IMAGE_STORAGE_FOR_PROCESSING,
    uids::DIGITAL_INTRA_ORAL_X_RAY_IMAGE_STORAGE_FOR_PRESENTATION,
    uids::DIGITAL_INTRA_ORAL_X_RAY_IMAGE_STORAGE_FOR_PROCESSING,
    uids::CT_IMAGE_STORAGE,
    uids::ENHANCED_CT_IMAGE_STORAGE,
    uids::MR_IMAGE_STORAGE,
    uids::ENHANCED_MR_IMAGE_STORAGE,
    uids::ULTRASOUND_IMAGE_STORAGE,
    uids::ULTRASOUND_MULTI_FRAME_IMAGE_STORAGE,
    uids::ULTRASOUND_IMAGE_STORAGE_RETIRED,
    uids::ULTRASOUND_MULTI_FRAME_IMAGE_STORAGE_RETIRED,
    uids::SECONDARY_CAPTURE_IMAGE_STORAGE,
    uids::MULTI_FRAME_GRAYSCALE_BYTE_SECONDARY_CAPTURE_IMAGE_STORAGE,
    uids::MULTI_FRAME_GRAYSCALE_WORD_SECONDARY_CAPTURE_IMAGE_STORAGE,
    uids::MULTI_FRAME_TRUE_COLOR_SECONDARY_CAPTURE_IMAGE_STORAGE,
    uids::X_RAY_ANGIOGRAPHIC_IMAGE_STORAGE,
    uids::X_RAY_RADIOFLUOROSCOPIC_IMAGE_STORAGE,
    uids::NUCLEAR_MEDICINE_IMAGE_STORAGE,
    uids::POSITRON_EMISSION_TOMOGRAPHY_IMAGE_STORAGE,
    uids::SEGMENTATION_STORAGE,
    uids::ENCAPSULATED_PDF_STORAGE,
    uids::GRAYSCALE_SOFTCOPY_PRESENTATION_STATE_STORAGE,
    uids::BASIC_TEXT_SR_STORAGE,
    uids::ENHANCED_SR_STORAGE,
    uids::VERIFICATION,
];

/// Write a received data set as a DICOM file in `out_dir`, through a
/// `.part` temporary so a folder scanner never sees half a file.
pub(crate) fn write_instance(data: &[u8], ts_uid: &str, sop_instance_uid: &str, out_dir: &Path) -> anyhow::Result<PathBuf> {
    let ts_uid = ts_uid.to_string();
    let ts = TransferSyntaxRegistry.get(&ts_uid).ok_or_else(|| anyhow::anyhow!("unknown transfer syntax {ts_uid}"))?;
    let obj = InMemDicomObject::read_dataset_with_ts(data, ts)?;
    let sop_class = obj.element(tags::SOP_CLASS_UID)?.to_str()?.trim_end_matches('\0').to_string();
    let sop_instance = obj
        .element(tags::SOP_INSTANCE_UID)
        .ok()
        .and_then(|e| e.to_str().ok().map(|s| s.trim_end_matches('\0').to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| sop_instance_uid.to_string());
    let meta = FileMetaTableBuilder::new()
        .media_storage_sop_class_uid(sop_class)
        .media_storage_sop_instance_uid(sop_instance.clone())
        .transfer_syntax(ts_uid)
        .implementation_class_uid(crate::dicomdir_write::IMPLEMENTATION_CLASS)
        .implementation_version_name("SEKHMETX")
        .build()?;
    let file = obj.with_exact_meta(meta);
    let name = safe_filename(&sop_instance);
    std::fs::create_dir_all(out_dir)?;
    let final_path = out_dir.join(format!("{name}.dcm"));
    let part_path = out_dir.join(format!("{name}.part"));
    file.write_to_file(&part_path)?;
    std::fs::rename(&part_path, &final_path)?;
    Ok(final_path)
}

fn safe_filename(s: &str) -> String {
    let cleaned: String =
        s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' }).collect();
    if cleaned.is_empty() { format!("instance-{}", std::process::id()) } else { cleaned }
}

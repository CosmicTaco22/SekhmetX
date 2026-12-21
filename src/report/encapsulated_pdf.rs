// SPDX-License-Identifier: LGPL-3.0-or-later
//! DICOM Encapsulated PDF Storage (`1.2.840.10008.5.1.4.1.1.104.1`) writer (`0.9.49`).
//!
//! Wraps a rendered PDF report inside a standards-compliant DICOM Part 10 `.dcm`
//! object (Modality `DOC`, Explicit VR Little Endian) carrying the active study's
//! Patient/Study metadata and `StudyInstanceUID` so it can be archived directly in
//! PACS or reopened alongside the study.

use std::path::Path;

use anyhow::Result;
use chrono::Local;
use dicom_core::header::Length;
use dicom_core::value::{DataSetSequence, Value};
use dicom_core::{DataElement, PrimitiveValue, Tag, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{FileDicomObject, FileMetaTableBuilder, InMemDicomObject};

/// Standard DICOM SOP Class UID for Encapsulated PDF Storage (PS3.4).
pub const ENCAPSULATED_PDF_SOP_CLASS_UID: &str = "1.2.840.10008.5.1.4.1.1.104.1";

/// Metadata copied from the Report Editor and active study into the DICOM header.
#[derive(Debug, Clone)]
pub struct EncapsulatedPdfMeta {
    pub patient_name: String,
    pub patient_id: String,
    /// Birth date formatted as `YYYYMMDD` (non-digits stripped automatically).
    pub birth_date: String,
    /// Study date formatted as `YYYYMMDD` (non-digits stripped automatically).
    pub study_date: String,
    pub study_description: String,
    pub accession: String,
    /// Existing study UID if reporting on a loaded study; a fresh 2.25 UID is generated if empty.
    pub study_uid: Option<String>,
    pub document_title: String,
}

fn dicom_date_digits(raw: &str) -> String {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 8 {
        digits[..8].to_string()
    } else {
        digits
    }
}

/// Generates a globally unique ISO/IEC 9834-8 `2.25.<u128>` DICOM UID using OS CSPRNG.
fn new_dicom_uid() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    // Set RFC 4122 v4 bits so the derived 2.25 UID is valid and collision-free.
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    format!("2.25.{}", u128::from_be_bytes(bytes))
}

fn put_str(obj: &mut InMemDicomObject, tag: Tag, vr: VR, val: &str) {
    obj.put(DataElement::new(tag, vr, PrimitiveValue::from(val)));
}

/// Builds a DICOM Part 10 Encapsulated PDF object containing `pdf_bytes`.
pub fn build_encapsulated_pdf_dicom(
    pdf_bytes: &[u8],
    meta: &EncapsulatedPdfMeta,
) -> Result<FileDicomObject<InMemDicomObject>> {
    let now = Local::now();
    let date_now = now.format("%Y%m%d").to_string();
    let time_now = now.format("%H%M%S").to_string();
    let dt_now = now.format("%Y%m%d%H%M%S").to_string();

    let study_uid = meta
        .study_uid
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(new_dicom_uid);
    let series_uid = new_dicom_uid();
    let sop_uid = new_dicom_uid();

    let mut obj = InMemDicomObject::new_empty();
    put_str(&mut obj, tags::SPECIFIC_CHARACTER_SET, VR::CS, "ISO_IR 192");
    put_str(&mut obj, tags::SOP_CLASS_UID, VR::UI, ENCAPSULATED_PDF_SOP_CLASS_UID);
    put_str(&mut obj, tags::SOP_INSTANCE_UID, VR::UI, &sop_uid);
    put_str(&mut obj, tags::STUDY_INSTANCE_UID, VR::UI, &study_uid);
    put_str(&mut obj, tags::SERIES_INSTANCE_UID, VR::UI, &series_uid);

    put_str(&mut obj, tags::PATIENT_NAME, VR::PN, meta.patient_name.trim());
    put_str(&mut obj, tags::PATIENT_ID, VR::LO, meta.patient_id.trim());
    put_str(&mut obj, tags::PATIENT_BIRTH_DATE, VR::DA, &dicom_date_digits(&meta.birth_date));
    put_str(&mut obj, tags::PATIENT_SEX, VR::CS, "");

    let st_date = dicom_date_digits(&meta.study_date);
    put_str(
        &mut obj,
        tags::STUDY_DATE,
        VR::DA,
        if st_date.is_empty() { &date_now } else { &st_date },
    );
    put_str(&mut obj, tags::STUDY_TIME, VR::TM, &time_now);
    put_str(&mut obj, tags::ACCESSION_NUMBER, VR::SH, meta.accession.trim());
    put_str(&mut obj, tags::STUDY_DESCRIPTION, VR::LO, meta.study_description.trim());
    put_str(&mut obj, tags::REFERRING_PHYSICIAN_NAME, VR::PN, "");
    put_str(&mut obj, tags::STUDY_ID, VR::SH, "");

    put_str(&mut obj, tags::MODALITY, VR::CS, "DOC");
    put_str(&mut obj, tags::CONVERSION_TYPE, VR::CS, "WSD");
    put_str(&mut obj, tags::SERIES_NUMBER, VR::IS, "900");
    put_str(&mut obj, tags::SERIES_DESCRIPTION, VR::LO, meta.document_title.trim());
    put_str(&mut obj, tags::SERIES_DATE, VR::DA, &date_now);
    put_str(&mut obj, tags::SERIES_TIME, VR::TM, &time_now);
    put_str(&mut obj, tags::INSTANCE_NUMBER, VR::IS, "1");
    put_str(&mut obj, tags::CONTENT_DATE, VR::DA, &date_now);
    put_str(&mut obj, tags::CONTENT_TIME, VR::TM, &time_now);
    put_str(&mut obj, tags::ACQUISITION_DATE_TIME, VR::DT, &dt_now);

    put_str(&mut obj, tags::MANUFACTURER, VR::LO, "SekhmetX");
    put_str(&mut obj, tags::SOFTWARE_VERSIONS, VR::LO, env!("CARGO_PKG_VERSION"));

    // Encapsulated Document IOD attributes (PS3.3 C.24.2)
    put_str(&mut obj, tags::BURNED_IN_ANNOTATION, VR::CS, "YES");
    put_str(&mut obj, tags::DOCUMENT_TITLE, VR::ST, meta.document_title.trim());
    put_str(&mut obj, tags::MIME_TYPE_OF_ENCAPSULATED_DOCUMENT, VR::LO, "application/pdf");
    obj.put(DataElement::new(
        tags::CONCEPT_NAME_CODE_SEQUENCE,
        VR::SQ,
        Value::Sequence(DataSetSequence::new(Vec::<InMemDicomObject>::new(), Length::UNDEFINED)),
    ));
    obj.put(DataElement::new(
        tags::ENCAPSULATED_DOCUMENT_LENGTH,
        VR::UL,
        PrimitiveValue::from(pdf_bytes.len() as u32),
    ));

    // DICOM PS3.5 requires even byte length for OB values.
    let mut padded = pdf_bytes.to_vec();
    if padded.len() % 2 == 1 {
        padded.push(0u8);
    }
    obj.put(DataElement::new(
        tags::ENCAPSULATED_DOCUMENT,
        VR::OB,
        PrimitiveValue::U8(padded.into()),
    ));

    let file_obj = obj.with_meta(
        FileMetaTableBuilder::new()
            .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
            .media_storage_sop_class_uid(ENCAPSULATED_PDF_SOP_CLASS_UID)
            .media_storage_sop_instance_uid(&sop_uid),
    )?;
    Ok(file_obj)
}

/// Writes `pdf_bytes` as a DICOM Part 10 Encapsulated PDF file at `path`.
pub fn write_encapsulated_pdf_dicom(
    path: &Path,
    pdf_bytes: &[u8],
    meta: &EncapsulatedPdfMeta,
) -> Result<()> {
    let file_obj = build_encapsulated_pdf_dicom(pdf_bytes, meta)?;
    file_obj.write_to_file(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_encapsulated_pdf_dicom_part10_with_metadata() {
        let sample_pdf = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\n%%EOF\n"; // odd length (35 bytes)
        assert_eq!(sample_pdf.len() % 2, 1);

        let meta = EncapsulatedPdfMeta {
            patient_name: "DOE^JANE".into(),
            patient_id: "PAT-001".into(),
            birth_date: "1980-05-14".into(),
            study_date: "2026-12-21".into(),
            study_description: "CT CHEST".into(),
            accession: "ACC-42".into(),
            study_uid: Some("1.2.826.0.1.3680043.8.498.12345".into()),
            document_title: "Radiology Report".into(),
        };

        let tmp = tempfile::NamedTempFile::new().unwrap();
        write_encapsulated_pdf_dicom(tmp.path(), sample_pdf, &meta).unwrap();

        let read_back = dicom_object::open_file(tmp.path()).unwrap();
        assert_eq!(
            read_back.element(tags::SOP_CLASS_UID).unwrap().to_str().unwrap().trim_end_matches('\0'),
            ENCAPSULATED_PDF_SOP_CLASS_UID
        );
        assert_eq!(
            read_back.element(tags::MODALITY).unwrap().to_str().unwrap().trim_end_matches('\0'),
            "DOC"
        );
        assert_eq!(
            read_back.element(tags::MIME_TYPE_OF_ENCAPSULATED_DOCUMENT).unwrap().to_str().unwrap().trim_end_matches('\0'),
            "application/pdf"
        );
        assert_eq!(
            read_back.element(tags::STUDY_INSTANCE_UID).unwrap().to_str().unwrap().trim_end_matches('\0'),
            "1.2.826.0.1.3680043.8.498.12345"
        );
        let len = read_back.element(tags::ENCAPSULATED_DOCUMENT_LENGTH).unwrap().to_int::<u32>().unwrap() as usize;
        assert_eq!(len, sample_pdf.len());
        let bytes = read_back.element(tags::ENCAPSULATED_DOCUMENT).unwrap().to_bytes().unwrap();
        assert_eq!(&bytes[..len], sample_pdf);
    }
}

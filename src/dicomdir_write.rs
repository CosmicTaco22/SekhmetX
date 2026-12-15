// SPDX-License-Identifier: LGPL-3.0-only
//! Writing a DICOMDIR: the index of a set of DICOM files on a disc or USB
//! stick (PS3.10), so a study copied there opens in any viewer.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/dicomdir.rs` (the writing half: `valid_file_id_part`,
//! `file_id`, `record_type`, `pending_records`, `to_bytes`, and the file-ID
//! test). This file stays under Ruthos's licence. Records point at each other
//! by byte offset, which dicom-rs does not keep, so the bytes are written here.
//! SekhmetX reads DICOMDIRs through dicom-rs (`crate::dicom_index`).

use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Result};

/// The name the standard gives the file.
pub const FILE_NAME: &str = "DICOMDIR";
const MEDIA_STORAGE_DIRECTORY: &str = "1.2.840.10008.1.3.10";
const EXPLICIT_LE: &str = "1.2.840.10008.1.2.1";
pub(crate) const IMPLEMENTATION_CLASS: &str = "1.2.826.0.1.3680043.10.1465.1";
const IMPLEMENTATION_VERSION: &str = "SEKHMETX";
/// What the standard allows in a file written here.
const MOST_FILE_ID_PARTS: usize = 8;
const MOST_FILE_ID_LENGTH: usize = 8;

const ITEM: u32 = 0xFFFE_E000;
const FILE_SET_ID: u32 = 0x0004_1130;
const FIRST_ROOT: u32 = 0x0004_1200;
const LAST_ROOT: u32 = 0x0004_1202;
const CONSISTENCY: u32 = 0x0004_1212;
const RECORDS: u32 = 0x0004_1220;
const NEXT: u32 = 0x0004_1400;
const IN_USE: u32 = 0x0004_1410;
const LOWER: u32 = 0x0004_1420;
const RECORD_TYPE: u32 = 0x0004_1430;
const FILE_ID: u32 = 0x0004_1500;
const SOP_CLASS_IN_FILE: u32 = 0x0004_1510;
const SOP_INSTANCE_IN_FILE: u32 = 0x0004_1511;
const TRANSFER_SYNTAX_IN_FILE: u32 = 0x0004_1512;
const CHARACTER_SET: u32 = 0x0008_0005;
const STUDY_DATE: u32 = 0x0008_0020;
const STUDY_TIME: u32 = 0x0008_0030;
const ACCESSION: u32 = 0x0008_0050;
const MODALITY: u32 = 0x0008_0060;
const STUDY_DESCRIPTION: u32 = 0x0008_1030;
const SERIES_DESCRIPTION: u32 = 0x0008_103E;
const PATIENT_NAME: u32 = 0x0010_0010;
const PATIENT_ID: u32 = 0x0010_0020;
const STUDY_UID: u32 = 0x0020_000D;
const SERIES_UID: u32 = 0x0020_000E;
const STUDY_ID: u32 = 0x0020_0010;
const SERIES_NUMBER: u32 = 0x0020_0011;
const INSTANCE_NUMBER: u32 = 0x0020_0013;

/// What a DICOMDIR lists.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DicomDir {
    pub file_set_id: String,
    pub patients: Vec<DirPatient>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirPatient {
    pub name: String,
    pub id: String,
    pub studies: Vec<DirStudy>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirStudy {
    pub uid: String,
    pub id: String,
    pub date: String,
    pub time: String,
    pub accession: String,
    pub description: String,
    pub series: Vec<DirSeries>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirSeries {
    pub uid: String,
    pub modality: String,
    pub number: String,
    pub description: String,
    pub files: Vec<DirFile>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirFile {
    /// Relative to the folder holding the DICOMDIR.
    pub path: PathBuf,
    pub sop_class: String,
    pub sop_instance: String,
    pub transfer_syntax: String,
    pub instance_number: Option<i64>,
}

/// True when a name fits the standard's file ID rules.
pub fn valid_file_id_part(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= MOST_FILE_ID_LENGTH
        && part.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

fn file_id(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for c in path.components() {
        let part = match c {
            Component::Normal(p) => p.to_str().unwrap_or(""),
            _ => "",
        };
        if !valid_file_id_part(part) {
            bail!("{} is not a DICOM file ID", path.display());
        }
        parts.push(part);
    }
    if parts.is_empty() || parts.len() > MOST_FILE_ID_PARTS {
        bail!("{} is not a DICOM file ID", path.display());
    }
    Ok(parts.join("\\"))
}

fn tag_bytes(out: &mut Vec<u8>, tag: u32) {
    out.extend_from_slice(&((tag >> 16) as u16).to_le_bytes());
    out.extend_from_slice(&(tag as u16).to_le_bytes());
}

fn put_short(out: &mut Vec<u8>, tag: u32, vr: &[u8; 2], value: &[u8]) {
    tag_bytes(out, tag);
    out.extend_from_slice(vr);
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    out.extend_from_slice(value);
}

/// A text value, cut to what its VR holds and padded to an even length.
fn put_text(out: &mut Vec<u8>, tag: u32, vr: &[u8; 2], value: &str, most: usize) {
    let cut: String = value.chars().take(most).collect();
    let mut bytes = cut.into_bytes();
    if bytes.len() % 2 == 1 {
        bytes.push(if vr == b"UI" { 0 } else { b' ' });
    }
    put_short(out, tag, vr, &bytes);
}

fn put_u32(out: &mut Vec<u8>, tag: u32, value: u32) {
    put_short(out, tag, b"UL", &value.to_le_bytes());
}

/// The record type for a stored object.
fn record_type(sop_class: &str) -> &'static str {
    const STORAGE: &str = "1.2.840.10008.5.1.4.1.1.";
    let Some(rest) = sop_class.strip_prefix(STORAGE) else {
        return "IMAGE";
    };
    if rest == "88.59" {
        "KEY OBJECT DOC"
    } else if rest.starts_with("88.") {
        "SR DOCUMENT"
    } else if rest.starts_with("11.") {
        "PRESENTATION"
    } else if rest.starts_with("104.") {
        "ENCAP DOC"
    } else {
        "IMAGE"
    }
}

struct Pending {
    kind: &'static str,
    keys: Vec<u8>,
    next: Option<usize>,
    lower: Option<usize>,
}

fn character_set(keys: &mut Vec<u8>, values: &[&str]) {
    if values.iter().any(|v| !v.is_ascii()) {
        put_text(keys, CHARACTER_SET, b"CS", "ISO_IR 192", 16);
    }
}

fn link(pending: &mut [Pending], parent: Option<usize>, previous: &mut Option<usize>, index: usize) {
    match *previous {
        Some(p) => pending[p].next = Some(index),
        None => {
            if let Some(parent) = parent {
                pending[parent].lower = Some(index);
            }
        }
    }
    *previous = Some(index);
}

fn pending_records(set: &DicomDir) -> Result<(Vec<Pending>, Option<usize>)> {
    let mut out: Vec<Pending> = Vec::new();
    let mut last_patient = None;
    for patient in &set.patients {
        let mut keys = Vec::new();
        character_set(&mut keys, &[&patient.name, &patient.id]);
        put_text(&mut keys, PATIENT_NAME, b"PN", &patient.name, 64);
        put_text(&mut keys, PATIENT_ID, b"LO", &patient.id, 64);
        let p = out.len();
        out.push(Pending { kind: "PATIENT", keys, next: None, lower: None });
        link(&mut out, None, &mut last_patient, p);

        let mut last_study = None;
        for study in &patient.studies {
            let mut keys = Vec::new();
            character_set(&mut keys, &[&study.description, &study.accession, &study.id]);
            put_text(&mut keys, STUDY_DATE, b"DA", &study.date, 8);
            put_text(&mut keys, STUDY_TIME, b"TM", &study.time, 16);
            put_text(&mut keys, ACCESSION, b"SH", &study.accession, 16);
            put_text(&mut keys, STUDY_DESCRIPTION, b"LO", &study.description, 64);
            put_text(&mut keys, STUDY_UID, b"UI", &study.uid, 64);
            put_text(&mut keys, STUDY_ID, b"SH", &study.id, 16);
            let s = out.len();
            out.push(Pending { kind: "STUDY", keys, next: None, lower: None });
            link(&mut out, Some(p), &mut last_study, s);

            let mut last_series = None;
            for series in &study.series {
                let mut keys = Vec::new();
                character_set(&mut keys, &[&series.description]);
                put_text(&mut keys, MODALITY, b"CS", &series.modality, 16);
                put_text(&mut keys, SERIES_DESCRIPTION, b"LO", &series.description, 64);
                put_text(&mut keys, SERIES_UID, b"UI", &series.uid, 64);
                put_text(&mut keys, SERIES_NUMBER, b"IS", &series.number, 12);
                let e = out.len();
                out.push(Pending { kind: "SERIES", keys, next: None, lower: None });
                link(&mut out, Some(s), &mut last_series, e);

                let mut last_file = None;
                for (n, file) in series.files.iter().enumerate() {
                    let mut keys = Vec::new();
                    put_text(&mut keys, FILE_ID, b"CS", &file_id(&file.path)?, 80);
                    put_text(&mut keys, SOP_CLASS_IN_FILE, b"UI", &file.sop_class, 64);
                    put_text(&mut keys, SOP_INSTANCE_IN_FILE, b"UI", &file.sop_instance, 64);
                    put_text(&mut keys, TRANSFER_SYNTAX_IN_FILE, b"UI", &file.transfer_syntax, 64);
                    let number = file.instance_number.unwrap_or(n as i64 + 1).to_string();
                    put_text(&mut keys, INSTANCE_NUMBER, b"IS", &number, 12);
                    let f = out.len();
                    out.push(Pending { kind: record_type(&file.sop_class), keys, next: None, lower: None });
                    link(&mut out, Some(e), &mut last_file, f);
                }
            }
        }
    }
    Ok((out, last_patient))
}

fn record_size(p: &Pending) -> usize {
    let kind = p.kind.len() + p.kind.len() % 2;
    // Item header, the two links, the in-use flag and the type.
    8 + 12 + 10 + 12 + 8 + kind + p.keys.len()
}

fn file_meta(instance_uid: &str) -> Vec<u8> {
    let mut group = Vec::new();
    tag_bytes(&mut group, 0x0002_0001);
    group.extend_from_slice(b"OB\0\0");
    group.extend_from_slice(&2u32.to_le_bytes());
    group.extend_from_slice(&[0, 1]);
    put_text(&mut group, 0x0002_0002, b"UI", MEDIA_STORAGE_DIRECTORY, 64);
    put_text(&mut group, 0x0002_0003, b"UI", instance_uid, 64);
    put_text(&mut group, 0x0002_0010, b"UI", EXPLICIT_LE, 64);
    put_text(&mut group, 0x0002_0012, b"UI", IMPLEMENTATION_CLASS, 64);
    put_text(&mut group, 0x0002_0013, b"SH", IMPLEMENTATION_VERSION, 16);
    let mut out = vec![0u8; 128];
    out.extend_from_slice(b"DICM");
    put_u32(&mut out, 0x0002_0000, group.len() as u32);
    out.extend_from_slice(&group);
    out
}

/// The bytes of a DICOMDIR for `set`, whose files' paths must already be valid
/// file IDs.
pub fn to_bytes(set: &DicomDir) -> Result<Vec<u8>> {
    let (pending, last_patient) = pending_records(set)?;
    let mut out = file_meta(&crate::sr_write::new_uid());
    let mut head = Vec::new();
    put_text(&mut head, FILE_SET_ID, b"CS", &set.file_set_id, 16);
    let links_at = head.len();
    put_u32(&mut head, FIRST_ROOT, 0);
    put_u32(&mut head, LAST_ROOT, 0);
    put_short(&mut head, CONSISTENCY, b"US", &0u16.to_le_bytes());
    tag_bytes(&mut head, RECORDS);
    head.extend_from_slice(b"SQ\0\0");
    let sizes: Vec<usize> = pending.iter().map(record_size).collect();
    let body: usize = sizes.iter().sum();
    if body > u32::MAX as usize / 2 {
        bail!("too many files for one DICOMDIR");
    }
    head.extend_from_slice(&(body as u32).to_le_bytes());
    let start = out.len() + head.len();
    let mut offsets = Vec::with_capacity(pending.len());
    let mut at = start;
    for size in &sizes {
        offsets.push(at as u32);
        at += size;
    }
    let offset_of = |i: Option<usize>| i.map_or(0, |i| offsets[i]);
    if !pending.is_empty() {
        head[links_at + 8..links_at + 12].copy_from_slice(&offsets[0].to_le_bytes());
        head[links_at + 20..links_at + 24].copy_from_slice(&offset_of(last_patient).to_le_bytes());
    }
    out.extend_from_slice(&head);
    for (p, size) in pending.iter().zip(&sizes) {
        tag_bytes(&mut out, ITEM);
        out.extend_from_slice(&((size - 8) as u32).to_le_bytes());
        put_u32(&mut out, NEXT, offset_of(p.next));
        put_short(&mut out, IN_USE, b"US", &0xFFFFu16.to_le_bytes());
        put_u32(&mut out, LOWER, offset_of(p.lower));
        put_text(&mut out, RECORD_TYPE, b"CS", p.kind, 16);
        out.extend_from_slice(&p.keys);
    }
    Ok(out)
}

/// A study's header values, read from one of its files.
fn header(path: &Path) -> Result<std::collections::HashMap<&'static str, String>> {
    use dicom_dictionary_std::tags;
    let obj = dicom_object::OpenFileOptions::new().read_until(tags::PIXEL_DATA).open_file(path)?;
    let mut out = std::collections::HashMap::new();
    for (key, tag) in [
        ("class", tags::SOP_CLASS_UID),
        ("instance", tags::SOP_INSTANCE_UID),
        ("number", tags::INSTANCE_NUMBER),
        ("time", tags::STUDY_TIME),
        ("study_id", tags::STUDY_ID),
        ("series_number", tags::SERIES_NUMBER),
    ] {
        if let Some(v) = obj.element(tag).ok().and_then(|e| e.to_str().ok().map(|s| s.to_string())) {
            out.insert(key, v.trim_end_matches(['\0', ' ']).trim().to_string());
        }
    }
    out.insert("ts", obj.meta().transfer_syntax().trim_end_matches('\0').to_string());
    Ok(out)
}

/// Copy `study` into `dest` as `DICOM/PT000001/ST000001/SE00000n/IM00000n`
/// with a DICOMDIR beside it, ready for a disc or a USB stick. Returns how
/// many files were written.
pub fn export_study(study: &crate::dicom_index::Study, dest: &Path) -> Result<usize> {
    let st_dir = PathBuf::from("DICOM").join("PT000001").join("ST000001");
    let mut dir_study = DirStudy {
        uid: study.uid.clone(),
        date: study.date.replace('-', ""),
        accession: study.accession.clone(),
        description: study.description.clone(),
        ..Default::default()
    };
    let mut count = 0usize;
    for (sn, se) in study.series.iter().enumerate() {
        let se_dir = st_dir.join(format!("SE{:06}", sn + 1));
        std::fs::create_dir_all(dest.join(&se_dir))?;
        let mut files = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut series_number = se.number.to_string();
        for sl in &se.slices {
            if !seen.insert(sl.path.clone()) {
                continue; // one file, several frames
            }
            let h = header(&sl.path)?;
            if dir_study.time.is_empty() {
                dir_study.time = h.get("time").cloned().unwrap_or_default();
                dir_study.id = h.get("study_id").cloned().unwrap_or_default();
            }
            if let Some(n) = h.get("series_number").filter(|n| !n.is_empty()) {
                series_number = n.clone();
            }
            let rel = se_dir.join(format!("IM{:06}", files.len() + 1));
            std::fs::copy(&sl.path, dest.join(&rel))?;
            files.push(DirFile {
                path: rel,
                sop_class: h.get("class").cloned().unwrap_or_default(),
                sop_instance: h.get("instance").cloned().unwrap_or_default(),
                transfer_syntax: h.get("ts").cloned().unwrap_or_default(),
                instance_number: h.get("number").and_then(|n| n.parse().ok()),
            });
            count += 1;
        }
        dir_study.series.push(DirSeries {
            uid: se.uid.clone(),
            modality: se.modality.clone(),
            number: series_number,
            description: se.description.clone(),
            files,
        });
    }
    // Measurement reports and key-image documents beside the images.
    let images: Vec<PathBuf> = study.series.iter().flat_map(|se| se.slices.iter().map(|sl| sl.path.clone())).collect();
    for (n, doc) in crate::sr_write::documents_beside(&images, &study.uid).iter().enumerate() {
        use dicom_dictionary_std::tags;
        let obj = dicom_object::OpenFileOptions::new().read_until(tags::PIXEL_DATA).open_file(doc)?;
        let text = |t| obj.element(t).ok().and_then(|e| e.to_str().ok()).map(|s| s.trim_end_matches(['\0', ' ']).to_string()).unwrap_or_default();
        let se_dir = st_dir.join(format!("SE{:06}", study.series.len() + n + 1));
        std::fs::create_dir_all(dest.join(&se_dir))?;
        let rel = se_dir.join("IM000001");
        std::fs::copy(doc, dest.join(&rel))?;
        dir_study.series.push(DirSeries {
            uid: text(tags::SERIES_INSTANCE_UID),
            modality: text(tags::MODALITY),
            number: text(tags::SERIES_NUMBER),
            description: text(tags::SERIES_DESCRIPTION),
            files: vec![DirFile {
                path: rel,
                sop_class: text(tags::SOP_CLASS_UID),
                sop_instance: text(tags::SOP_INSTANCE_UID),
                transfer_syntax: obj.meta().transfer_syntax().trim_end_matches('\0').to_string(),
                instance_number: Some(1),
            }],
        });
        count += 1;
    }
    let set = DicomDir {
        file_set_id: "SEKHMETX".into(),
        patients: vec![DirPatient {
            name: study.patient_name.clone(),
            id: study.patient_id.clone(),
            studies: vec![dir_study],
        }],
    };
    std::fs::write(dest.join(FILE_NAME), to_bytes(&set)?)?;
    Ok(count)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // From Ruthos dicomdir.rs tests.
    #[test]
    fn file_ids_keep_to_the_rules() {
        assert!(valid_file_id_part("IM000001"));
        assert!(!valid_file_id_part("IM0000001"));
        assert!(!valid_file_id_part("im1"));
        let mut set = DicomDir::default();
        set.patients.push(DirPatient {
            studies: vec![DirStudy {
                series: vec![DirSeries {
                    files: vec![DirFile { path: PathBuf::from("DICOM/im1"), ..Default::default() }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        });
        assert!(to_bytes(&set).is_err());
    }

    /// What is written reads back through dicom-rs: four linked records, the
    /// file reference, and accents kept (UTF-8 declared).
    #[test]
    fn written_dicomdir_reads_back() {
        use dicom_dictionary_std::tags;
        let set = DicomDir {
            file_set_id: "PHANTOM".into(),
            patients: vec![DirPatient {
                name: "Phantom^Jos\u{e9}".into(),
                id: "P1".into(),
                studies: vec![DirStudy {
                    uid: "2.25.7".into(),
                    date: "20261015".into(),
                    description: "CT".into(),
                    series: vec![DirSeries {
                        uid: "2.25.8".into(),
                        modality: "CT".into(),
                        number: "2".into(),
                        description: "Axial".into(),
                        files: vec![DirFile {
                            path: PathBuf::from("DICOM").join("SE000001").join("IM000001"),
                            sop_class: "1.2.840.10008.5.1.4.1.1.2".into(),
                            sop_instance: "2.25.9".into(),
                            transfer_syntax: EXPLICIT_LE.into(),
                            instance_number: Some(1),
                        }],
                    }],
                    ..Default::default()
                }],
            }],
        };
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(FILE_NAME);
        std::fs::write(&p, to_bytes(&set).unwrap()).unwrap();
        let obj = dicom_object::open_file(&p).unwrap();
        let records = obj.element(tags::DIRECTORY_RECORD_SEQUENCE).unwrap().items().unwrap().to_vec();
        let kinds: Vec<String> = records
            .iter()
            .map(|r| r.element(tags::DIRECTORY_RECORD_TYPE).unwrap().to_str().unwrap().trim().to_string())
            .collect();
        assert_eq!(kinds, ["PATIENT", "STUDY", "SERIES", "IMAGE"]);
        let file = records[3].element(tags::REFERENCED_FILE_ID).unwrap().to_str().unwrap().to_string();
        assert_eq!(file.trim(), "DICOM\\SE000001\\IM000001");
        let name = records[0].element(tags::PATIENT_NAME).unwrap().to_str().unwrap().to_string();
        assert_eq!(name.trim(), "Phantom^Jos\u{e9}");
    }

    /// A two-image study exported with a DICOMDIR opens again through
    /// Two small synthetic images in `dir`, scanned as one study.
    pub(crate) fn two_image_study(dir: &Path) -> crate::dicom_index::Study {
        use dicom_core::{DataElement, PrimitiveValue, VR};
        use dicom_dictionary_std::{tags, uids};
        use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
        for i in 1..=2u16 {
            let mut o = InMemDicomObject::new_empty();
            let s = |o: &mut InMemDicomObject, t, vr, v: &str| o.put(DataElement::new(t, vr, PrimitiveValue::from(v)));
            s(&mut o, tags::PATIENT_NAME, VR::PN, "PHANTOM^DIR");
            s(&mut o, tags::PATIENT_ID, VR::LO, "D1");
            s(&mut o, tags::STUDY_INSTANCE_UID, VR::UI, "2.25.20");
            s(&mut o, tags::SERIES_INSTANCE_UID, VR::UI, "2.25.21");
            s(&mut o, tags::SOP_CLASS_UID, VR::UI, uids::SECONDARY_CAPTURE_IMAGE_STORAGE);
            s(&mut o, tags::SOP_INSTANCE_UID, VR::UI, &format!("2.25.22{i}"));
            s(&mut o, tags::MODALITY, VR::CS, "OT");
            s(&mut o, tags::INSTANCE_NUMBER, VR::IS, &i.to_string());
            s(&mut o, tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2");
            for (t, v) in [(tags::ROWS, 4u16), (tags::COLUMNS, 4), (tags::BITS_ALLOCATED, 8), (tags::BITS_STORED, 8), (tags::HIGH_BIT, 7), (tags::PIXEL_REPRESENTATION, 0), (tags::SAMPLES_PER_PIXEL, 1)] {
                o.put(DataElement::new(t, VR::US, PrimitiveValue::from(v)));
            }
            o.put(DataElement::new(tags::PIXEL_DATA, VR::OB, PrimitiveValue::from(vec![i as u8; 16])));
            o.with_meta(
                FileMetaTableBuilder::new()
                    .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                    .media_storage_sop_class_uid(uids::SECONDARY_CAPTURE_IMAGE_STORAGE)
                    .media_storage_sop_instance_uid(format!("2.25.22{i}")),
            )
            .unwrap()
            .write_to_file(dir.join(format!("img{i}.dcm")))
            .unwrap();
        }
        let (done, total) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
        let index = crate::dicom_index::scan(&[dir.to_path_buf()], &done, &total);
        assert_eq!(index.studies.len(), 1);
        index.studies.into_iter().next().unwrap()
    }

    /// SekhmetX's own folder/DICOMDIR reader, with the same study and images.
    #[test]
    fn an_exported_study_opens_from_its_dicomdir() {
        let src = tempfile::tempdir().unwrap();
        let study = two_image_study(src.path());
        let (done, total) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
        let out = tempfile::tempdir().unwrap();
        assert_eq!(export_study(&study, out.path()).unwrap(), 2);
        assert!(out.path().join("DICOM/PT000001/ST000001/SE000001/IM000002").is_file());
        let back = crate::dicom_index::scan(&[out.path().join(FILE_NAME)], &done, &total);
        assert_eq!(back.studies.len(), 1);
        assert_eq!(back.studies[0].uid, "2.25.20");
        let images: usize = back.studies[0].series.iter().map(|s| s.slices.len()).sum();
        assert_eq!(images, 2);
    }
}

// SPDX-License-Identifier: LGPL-3.0-only
//! Measurements saved as a DICOM Structured Report (TID 1500, "Imaging
//! Measurement Report") and key images as a Key Object Selection document
//! (TID 2010), so they travel with the study to a PACS or another viewer.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/sr.rs` (the writing half: content items,
//! measurement groups, evidence, `decimal`) and `crates/ruthos-core/src/
//! structured.rs` (`outline`). This file stays under Ruthos's licence.
//! `read_outlines` reads such reports back (Ruthos `sr.rs`, reading half):
//! each measured value with an outline and the image it was drawn on.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dicom_core::header::Length;
use dicom_core::value::{DataSetSequence, PrimitiveValue, Value};
use dicom_core::{DataElement, Tag, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{FileMetaTableBuilder, InMemDicomObject, OpenFileOptions};

pub const COMPREHENSIVE_SR: &str = "1.2.840.10008.5.1.4.1.1.88.33";
pub const KEY_OBJECT_SELECTION: &str = "1.2.840.10008.5.1.4.1.1.88.59";
/// SekhmetX's own codes, for what no public scheme names.
pub const SCHEME: &str = "99SEKHMETX";

type Obj = InMemDicomObject;

/// A coded concept.
#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub value: String,
    pub scheme: String,
    pub meaning: String,
}

pub fn code(value: &str, scheme: &str, meaning: &str) -> Code {
    Code { value: value.into(), scheme: scheme.into(), meaning: meaning.into() }
}

fn dcm(value: &str, meaning: &str) -> Code {
    code(value, "DCM", meaning)
}

/// An outline on an image, in pixels from the top-left corner of the image.
#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    /// Open, or closed when its last point repeats its first.
    Polyline(Vec<[f32; 2]>),
    /// The ends of the major axis, then of the minor.
    Ellipse([[f32; 2]; 4]),
}

/// An image a measurement was taken on.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageRef {
    pub sop_class: String,
    pub sop_instance: String,
    pub series_uid: String,
    /// From 1, for a multi-frame image.
    pub frame: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SrMeasurement {
    /// Its name, also its tracking identifier.
    pub name: String,
    pub concept: Code,
    pub value: f64,
    /// UCUM.
    pub unit: String,
    pub image: Option<ImageRef>,
    pub outline: Option<Outline>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SrReport {
    pub measurements: Vec<SrMeasurement>,
}

/// A new UID under the root 2.25: the time in nanoseconds and a counter,
/// made into one integer (as `crate::export` does).
pub fn new_uid() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed) as u128;
    format!("2.25.{}", nanos * 1000 + std::process::id() as u128 % 1000 * 1_000_000_000_000 + n)
}

/// Today's date and the time now (UTC) as DICOM DA and TM.
pub fn dicom_now() -> (String, String) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (format!("{y:04}{m:02}{d:02}"), format!("{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60))
}

// ------------------------------------------------------------ building

fn string(obj: &mut Obj, tag: Tag, vr: VR, value: &str) {
    obj.put(DataElement::new(tag, vr, PrimitiveValue::from(value)));
}

fn sequence(tag: Tag, items: Vec<Obj>) -> DataElement<InMemDicomObject> {
    DataElement::new(tag, VR::SQ, Value::Sequence(DataSetSequence::new(items, Length::UNDEFINED)))
}

fn code_item(c: &Code) -> Obj {
    let mut o = Obj::new_empty();
    string(&mut o, tags::CODE_VALUE, VR::SH, &c.value);
    string(&mut o, tags::CODING_SCHEME_DESIGNATOR, VR::SH, &c.scheme);
    string(&mut o, tags::CODE_MEANING, VR::LO, &c.meaning);
    o
}

/// A content item: how it relates to its parent, its type, and its name.
fn item(relation: &str, value_type: &str, concept: Option<&Code>) -> Obj {
    let mut o = Obj::new_empty();
    string(&mut o, tags::RELATIONSHIP_TYPE, VR::CS, relation);
    string(&mut o, tags::VALUE_TYPE, VR::CS, value_type);
    if let Some(c) = concept {
        o.put(sequence(tags::CONCEPT_NAME_CODE_SEQUENCE, vec![code_item(c)]));
    }
    o
}

fn with_children(mut o: Obj, children: Vec<Obj>) -> Obj {
    if !children.is_empty() {
        o.put(sequence(tags::CONTENT_SEQUENCE, children));
    }
    o
}

fn container(relation: &str, concept: &Code, children: Vec<Obj>) -> Obj {
    let mut o = item(relation, "CONTAINER", Some(concept));
    string(&mut o, tags::CONTINUITY_OF_CONTENT, VR::CS, "SEPARATE");
    with_children(o, children)
}

fn text(relation: &str, concept: &Code, value: &str) -> Obj {
    let mut o = item(relation, "TEXT", Some(concept));
    string(&mut o, tags::TEXT_VALUE, VR::UT, value);
    o
}

fn coded(relation: &str, concept: &Code, value: &Code) -> Obj {
    let mut o = item(relation, "CODE", Some(concept));
    o.put(sequence(tags::CONCEPT_CODE_SEQUENCE, vec![code_item(value)]));
    o
}

fn uid_item(relation: &str, concept: &Code, uid: &str) -> Obj {
    let mut o = item(relation, "UIDREF", Some(concept));
    string(&mut o, tags::UID, VR::UI, uid);
    o
}

fn image_item(relation: &str, concept: Option<&Code>, r: &ImageRef) -> Obj {
    let mut o = item(relation, "IMAGE", concept);
    let mut sop = Obj::new_empty();
    string(&mut sop, tags::REFERENCED_SOP_CLASS_UID, VR::UI, &r.sop_class);
    string(&mut sop, tags::REFERENCED_SOP_INSTANCE_UID, VR::UI, &r.sop_instance);
    if let Some(f) = r.frame {
        string(&mut sop, tags::REFERENCED_FRAME_NUMBER, VR::IS, &f.to_string());
    }
    o.put(sequence(tags::REFERENCED_SOP_SEQUENCE, vec![sop]));
    o
}

fn num(relation: &str, concept: &Code, value: f64, unit: &str, children: Vec<Obj>) -> Obj {
    let mut o = item(relation, "NUM", Some(concept));
    let mut measured = Obj::new_empty();
    string(&mut measured, tags::NUMERIC_VALUE, VR::DS, &decimal(value));
    measured.put(sequence(tags::MEASUREMENT_UNITS_CODE_SEQUENCE, vec![code_item(&code(unit, "UCUM", unit))]));
    o.put(sequence(tags::MEASURED_VALUE_SEQUENCE, vec![measured]));
    with_children(o, children)
}

/// A value as a plain decimal of at most 16 characters, as a DS holds,
/// to six places; an exponent only for numbers too large or small for that.
pub fn decimal(value: f64) -> String {
    let plain = format!("{value:.6}");
    let plain = plain.trim_end_matches('0').trim_end_matches('.');
    let plain = if plain == "-0" { "0" } else { plain };
    // Ruthos asks for two significant digits, which also sent whole numbers
    // such as 3 to an exponent; here only values under 0.001 need them.
    let significant = plain.trim_start_matches(['-', '0', '.']).len();
    if plain.len() <= 16 && (value == 0.0 || (value.abs() >= 1e-3 && significant >= 1) || significant >= 2) {
        plain.to_string()
    } else {
        format!("{value:.6e}")
    }
}

fn outline_item(outline: &Outline, image: &ImageRef) -> Obj {
    let (kind, points): (&str, Vec<[f32; 2]>) = match outline {
        Outline::Polyline(p) => ("POLYLINE", p.clone()),
        Outline::Ellipse(p) => ("ELLIPSE", p.to_vec()),
    };
    let mut o = item("INFERRED FROM", "SCOORD", Some(&dcm("111030", "Image Region")));
    o.put(DataElement::new(
        tags::GRAPHIC_DATA,
        VR::FL,
        PrimitiveValue::F32(points.iter().flatten().copied().collect()),
    ));
    string(&mut o, tags::GRAPHIC_TYPE, VR::CS, kind);
    with_children(o, vec![image_item("SELECTED FROM", None, image)])
}

fn measurement_group(m: &SrMeasurement) -> Obj {
    let mut evidence = Vec::new();
    match (&m.outline, &m.image) {
        (Some(outline), Some(image)) => evidence.push(outline_item(outline, image)),
        (None, Some(image)) => {
            evidence.push(image_item("INFERRED FROM", Some(&dcm("121112", "Source of Measurement")), image))
        }
        _ => {}
    }
    let children = vec![
        text("HAS OBS CONTEXT", &dcm("112039", "Tracking Identifier"), &m.name),
        uid_item("HAS OBS CONTEXT", &dcm("112040", "Tracking Unique Identifier"), &new_uid()),
        num("CONTAINS", &m.concept, m.value, &m.unit, evidence),
    ];
    container("CONTAINS", &dcm("125007", "Measurement Group"), children)
}

/// The study's references, as Current Requested Procedure Evidence wants them.
fn evidence(study_uid: &str, images: &[&ImageRef]) -> Option<DataElement<InMemDicomObject>> {
    let mut series: Vec<(String, Vec<Obj>)> = Vec::new();
    for r in images {
        let mut sop = Obj::new_empty();
        string(&mut sop, tags::REFERENCED_SOP_CLASS_UID, VR::UI, &r.sop_class);
        string(&mut sop, tags::REFERENCED_SOP_INSTANCE_UID, VR::UI, &r.sop_instance);
        let i = match series.iter().position(|(uid, _)| *uid == r.series_uid) {
            Some(i) => i,
            None => {
                series.push((r.series_uid.clone(), Vec::new()));
                series.len() - 1
            }
        };
        if !series[i].1.iter().any(|o| o == &sop) {
            series[i].1.push(sop);
        }
    }
    if series.is_empty() {
        return None;
    }
    let series_items = series
        .into_iter()
        .map(|(uid, sops)| {
            let mut s = Obj::new_empty();
            string(&mut s, tags::SERIES_INSTANCE_UID, VR::UI, &uid);
            s.put(sequence(tags::REFERENCED_SOP_SEQUENCE, sops));
            s
        })
        .collect();
    let mut study = Obj::new_empty();
    string(&mut study, tags::STUDY_INSTANCE_UID, VR::UI, study_uid);
    study.put(sequence(tags::REFERENCED_SERIES_SEQUENCE, series_items));
    Some(sequence(tags::CURRENT_REQUESTED_PROCEDURE_EVIDENCE_SEQUENCE, vec![study]))
}

/// Patient and study attributes copied from an image of the study
/// (Ruthos `seg::write::COPIED`, without the veterinary ones).
const COPIED: &[Tag] = &[
    tags::PATIENT_NAME,
    tags::PATIENT_ID,
    tags::PATIENT_BIRTH_DATE,
    tags::PATIENT_SEX,
    tags::PATIENT_AGE,
    tags::PATIENT_WEIGHT,
    tags::STUDY_INSTANCE_UID,
    tags::STUDY_DATE,
    tags::STUDY_TIME,
    tags::STUDY_ID,
    tags::STUDY_DESCRIPTION,
    tags::ACCESSION_NUMBER,
    tags::REFERRING_PHYSICIAN_NAME,
];

/// The patient, study and document headers both kinds of document share.
fn document(template: &Path, sop_class: &str, modality: &str, series_number: &str, description: &str) -> Result<(Obj, String)> {
    let source = OpenFileOptions::new()
        .read_until(tags::PIXEL_DATA)
        .open_file(template)
        .with_context(|| format!("could not read {}", template.display()))?;
    let mut obj = Obj::new_empty();
    string(&mut obj, tags::SPECIFIC_CHARACTER_SET, VR::CS, "ISO_IR 192");
    for tag in COPIED {
        if let Ok(element) = source.element(*tag) {
            obj.put(element.clone());
        }
    }
    // Required even when empty.
    for (tag, vr) in [
        (tags::PATIENT_NAME, VR::PN),
        (tags::PATIENT_ID, VR::LO),
        (tags::PATIENT_BIRTH_DATE, VR::DA),
        (tags::PATIENT_SEX, VR::CS),
        (tags::STUDY_DATE, VR::DA),
        (tags::STUDY_TIME, VR::TM),
        (tags::STUDY_ID, VR::SH),
        (tags::ACCESSION_NUMBER, VR::SH),
        (tags::REFERRING_PHYSICIAN_NAME, VR::PN),
    ] {
        if obj.get(tag).is_none() {
            string(&mut obj, tag, vr, "");
        }
    }
    let (date, time) = dicom_now();
    let sop = new_uid();
    string(&mut obj, tags::SOP_CLASS_UID, VR::UI, sop_class);
    string(&mut obj, tags::SOP_INSTANCE_UID, VR::UI, &sop);
    string(&mut obj, tags::MODALITY, VR::CS, modality);
    string(&mut obj, tags::SERIES_INSTANCE_UID, VR::UI, &new_uid());
    string(&mut obj, tags::SERIES_NUMBER, VR::IS, series_number);
    string(&mut obj, tags::SERIES_DESCRIPTION, VR::LO, description);
    string(&mut obj, tags::SERIES_DATE, VR::DA, &date);
    string(&mut obj, tags::SERIES_TIME, VR::TM, &time);
    string(&mut obj, tags::INSTANCE_NUMBER, VR::IS, "1");
    string(&mut obj, tags::CONTENT_DATE, VR::DA, &date);
    string(&mut obj, tags::CONTENT_TIME, VR::TM, &time);
    string(&mut obj, tags::MANUFACTURER, VR::LO, "SekhmetX");
    string(&mut obj, tags::SOFTWARE_VERSIONS, VR::LO, env!("CARGO_PKG_VERSION"));
    obj.put(sequence(tags::REFERENCED_PERFORMED_PROCEDURE_STEP_SEQUENCE, Vec::new()));
    Ok((obj, sop))
}

fn write(obj: Obj, sop_class: &str, sop: &str, folder: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let file = folder.join(format!("{sop}.dcm"));
    obj.with_meta(
        FileMetaTableBuilder::new()
            .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
            .media_storage_sop_class_uid(sop_class)
            .media_storage_sop_instance_uid(sop),
    )?
    .write_to_file(&file)?;
    Ok(file)
}

fn study_uid_of(obj: &Obj) -> String {
    obj.get(tags::STUDY_INSTANCE_UID)
        .and_then(|e| e.to_str().ok())
        .map(|s| s.trim_end_matches('\0').to_string())
        .unwrap_or_default()
}

/// Write a measurement report for the study `template` belongs to.
pub fn write_sr(template: &Path, report: &SrReport, folder: &Path) -> Result<PathBuf> {
    let (mut obj, sop) = document(template, COMPREHENSIVE_SR, "SR", "9600", "SekhmetX measurement report")?;
    let study_uid = study_uid_of(&obj);
    string(&mut obj, tags::COMPLETION_FLAG, VR::CS, "COMPLETE");
    string(&mut obj, tags::VERIFICATION_FLAG, VR::CS, "UNVERIFIED");
    obj.put(sequence(tags::PERFORMED_PROCEDURE_CODE_SEQUENCE, Vec::new()));
    let mut scheme = Obj::new_empty();
    string(&mut scheme, tags::CODING_SCHEME_DESIGNATOR, VR::SH, SCHEME);
    string(&mut scheme, tags::CODING_SCHEME_NAME, VR::ST, "SekhmetX measurements");
    string(&mut scheme, tags::CODING_SCHEME_RESPONSIBLE_ORGANIZATION, VR::ST, "SekhmetX project");
    obj.put(sequence(tags::CODING_SCHEME_IDENTIFICATION_SEQUENCE, vec![scheme]));
    let images: Vec<&ImageRef> = report.measurements.iter().filter_map(|m| m.image.as_ref()).collect();
    if let Some(e) = evidence(&study_uid, &images) {
        obj.put(e);
    }
    let mut library_group = Vec::new();
    for r in &images {
        let entry = image_item("CONTAINS", None, r);
        if !library_group.contains(&entry) {
            library_group.push(entry);
        }
    }
    let mut content = vec![
        coded(
            "HAS CONCEPT MOD",
            &dcm("121049", "Language of Content Item and Descendants"),
            &code("en", "RFC5646", "English"),
        ),
        coded("HAS OBS CONTEXT", &dcm("121005", "Observer Type"), &dcm("121007", "Device")),
        uid_item("HAS OBS CONTEXT", &dcm("121012", "Device Observer UID"), &new_uid()),
        text("HAS OBS CONTEXT", &dcm("121013", "Device Observer Name"), "SekhmetX"),
        coded("HAS CONCEPT MOD", &dcm("121058", "Procedure reported"), &code("363679005", "SCT", "Imaging procedure")),
    ];
    if !library_group.is_empty() {
        content.push(container(
            "CONTAINS",
            &dcm("111028", "Image Library"),
            vec![container("CONTAINS", &dcm("126200", "Image Library Group"), library_group)],
        ));
    }
    content.push(container(
        "CONTAINS",
        &dcm("126010", "Imaging Measurements"),
        report.measurements.iter().map(measurement_group).collect(),
    ));
    string(&mut obj, tags::VALUE_TYPE, VR::CS, "CONTAINER");
    obj.put(sequence(tags::CONCEPT_NAME_CODE_SEQUENCE, vec![code_item(&dcm("126000", "Imaging Measurement Report"))]));
    string(&mut obj, tags::CONTINUITY_OF_CONTENT, VR::CS, "SEPARATE");
    let mut template_id = Obj::new_empty();
    string(&mut template_id, tags::MAPPING_RESOURCE, VR::CS, "DCMR");
    string(&mut template_id, tags::TEMPLATE_IDENTIFIER, VR::CS, "1500");
    obj.put(sequence(tags::CONTENT_TEMPLATE_SEQUENCE, vec![template_id]));
    obj.put(sequence(tags::CONTENT_SEQUENCE, content));
    write(obj, COMPREHENSIVE_SR, &sop, folder)
}

/// Write a Key Object Selection document naming the key images.
pub fn write_kos(template: &Path, images: &[ImageRef], folder: &Path) -> Result<PathBuf> {
    let (mut obj, sop) = document(template, KEY_OBJECT_SELECTION, "KO", "9601", "SekhmetX key images")?;
    let study_uid = study_uid_of(&obj);
    let refs: Vec<&ImageRef> = images.iter().collect();
    if let Some(e) = evidence(&study_uid, &refs) {
        obj.put(e);
    }
    string(&mut obj, tags::VALUE_TYPE, VR::CS, "CONTAINER");
    obj.put(sequence(tags::CONCEPT_NAME_CODE_SEQUENCE, vec![code_item(&dcm("113000", "Of Interest"))]));
    string(&mut obj, tags::CONTINUITY_OF_CONTENT, VR::CS, "SEPARATE");
    let mut template_id = Obj::new_empty();
    string(&mut template_id, tags::MAPPING_RESOURCE, VR::CS, "DCMR");
    string(&mut template_id, tags::TEMPLATE_IDENTIFIER, VR::CS, "2010");
    obj.put(sequence(tags::CONTENT_TEMPLATE_SEQUENCE, vec![template_id]));
    let mut content = vec![text("CONTAINS", &dcm("113012", "Key Object Description"), "Key images chosen in SekhmetX")];
    content.extend(images.iter().map(|r| image_item("CONTAINS", None, r)));
    obj.put(sequence(tags::CONTENT_SEQUENCE, content));
    write(obj, KEY_OBJECT_SELECTION, &sop, folder)
}

/// The reference to one image (frame from 0), read from its header.
pub fn image_ref(path: &Path, frame: u32) -> Result<ImageRef> {
    let obj = OpenFileOptions::new().read_until(tags::PIXEL_DATA).open_file(path)?;
    let s = |tag| {
        obj.element(tag)
            .ok()
            .and_then(|e| e.to_str().ok())
            .map(|v| v.trim_end_matches(['\0', ' ']).to_string())
            .unwrap_or_default()
    };
    let frames = s(tags::NUMBER_OF_FRAMES).trim().parse::<u32>().unwrap_or(1);
    Ok(ImageRef {
        sop_class: s(tags::SOP_CLASS_UID),
        sop_instance: s(tags::SOP_INSTANCE_UID),
        series_uid: s(tags::SERIES_INSTANCE_UID),
        frame: (frames > 1).then_some(frame + 1),
    })
}

// ------------------------------------------------------------- reading

/// A measurement found in a report: the image it was drawn on (SOP Instance
/// UID, frame from 0), its outline and the value's unit.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundOutline {
    pub sop_instance: String,
    pub frame: u32,
    pub outline: Outline,
    pub unit: String,
}

fn text_of(o: &Obj, tag: Tag) -> String {
    o.get(tag).and_then(|e| e.to_str().ok()).map(|s| s.trim_end_matches(['\0', ' ']).to_string()).unwrap_or_default()
}

fn items_of(o: &Obj, tag: Tag) -> Vec<Obj> {
    o.get(tag).and_then(|e| e.items()).map(|i| i.to_vec()).unwrap_or_default()
}

/// Walk the content tree: every NUM item with an SCOORD (and the IMAGE it was
/// selected from) under it.
fn walk(items: &[Obj], out: &mut Vec<FoundOutline>) {
    for it in items {
        let children = items_of(it, tags::CONTENT_SEQUENCE);
        if text_of(it, tags::VALUE_TYPE) == "NUM" {
            let unit = items_of(it, tags::MEASURED_VALUE_SEQUENCE)
                .first()
                .and_then(|m| items_of(m, tags::MEASUREMENT_UNITS_CODE_SEQUENCE).first().map(|u| text_of(u, tags::CODE_VALUE)))
                .unwrap_or_default();
            for c in &children {
                if text_of(c, tags::VALUE_TYPE) != "SCOORD" {
                    continue;
                }
                let pts: Vec<f32> = c.get(tags::GRAPHIC_DATA).and_then(|e| e.to_multi_float32().ok()).unwrap_or_default();
                let pairs: Vec<[f32; 2]> = pts.chunks_exact(2).map(|p| [p[0], p[1]]).collect();
                let outline = match (text_of(c, tags::GRAPHIC_TYPE).as_str(), pairs.len()) {
                    ("POLYLINE", 2..) => Outline::Polyline(pairs),
                    ("ELLIPSE", 4) => Outline::Ellipse([pairs[0], pairs[1], pairs[2], pairs[3]]),
                    _ => continue,
                };
                for image in items_of(c, tags::CONTENT_SEQUENCE) {
                    if let Some(sop) = items_of(&image, tags::REFERENCED_SOP_SEQUENCE).first() {
                        let frame = text_of(sop, tags::REFERENCED_FRAME_NUMBER).trim().parse::<u32>().map_or(0, |f| f.saturating_sub(1));
                        out.push(FoundOutline {
                            sop_instance: text_of(sop, tags::REFERENCED_SOP_INSTANCE_UID),
                            frame,
                            outline: outline.clone(),
                            unit: unit.clone(),
                        });
                    }
                }
            }
        }
        walk(&children, out);
    }
}

/// The measurements with outlines in a measurement report file.
pub fn read_outlines(path: &Path) -> Result<Vec<FoundOutline>> {
    let obj = dicom_object::open_file(path)?;
    let mut out = Vec::new();
    walk(&items_of(&obj, tags::CONTENT_SEQUENCE), &mut out);
    Ok(out)
}

/// The document files of a study (measurement reports, key-image documents,
/// presentation states) lying beside its images. The library indexes only
/// images, so these are found by looking in the images' folders.
pub fn documents_beside(image_files: &[PathBuf], study_uid: &str) -> Vec<PathBuf> {
    let dirs: std::collections::BTreeSet<PathBuf> = image_files.iter().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
    let images: std::collections::HashSet<&PathBuf> = image_files.iter().collect();
    let mut out = Vec::new();
    for d in dirs {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_file() || images.contains(&p) {
                continue;
            }
            let Ok(obj) = OpenFileOptions::new().read_until(tags::PIXEL_DATA).open_file(&p) else { continue };
            let text = |t| obj.element(t).ok().and_then(|e| e.to_str().ok()).map(|s| s.trim_end_matches(['\0', ' ']).to_string()).unwrap_or_default();
            let class = text(tags::SOP_CLASS_UID);
            let document = class.starts_with("1.2.840.10008.5.1.4.1.1.88.") || class.starts_with("1.2.840.10008.5.1.4.1.1.11.");
            if document && text(tags::STUDY_INSTANCE_UID) == study_uid {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_uids_are_well_formed() {
        let (d, t) = dicom_now();
        assert_eq!((d.len(), t.len()), (8, 6));
        assert!(d.starts_with("20"), "{d}");
        let (a, b) = (new_uid(), new_uid());
        assert_ne!(a, b);
        assert!(a.len() <= 64 && a.starts_with("2.25.") && a[5..].chars().all(|c| c.is_ascii_digit()), "{a}");
    }

    // From Ruthos sr.rs tests, plus whole numbers (see `decimal`).
    #[test]
    fn decimals_fit_a_ds() {
        assert_eq!(decimal(4.988295000000001), "4.988295");
        assert_eq!(decimal(50.856), "50.856");
        assert_eq!(decimal(40.0), "40");
        assert_eq!(decimal(-0.0000001), "-1.000000e-7");
        assert_eq!(decimal(0.0), "0");
        assert!(decimal(1.0e20).len() <= 16);
        assert_eq!(decimal(3.0), "3");
        assert_eq!(decimal(-0.0), "0");
    }

    /// A report and a key-image document written from a small image, read
    /// back: right classes, study kept, values and references present.
    #[test]
    fn writes_a_measurement_report_and_key_images() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("img.dcm");
        let mut o = Obj::new_empty();
        string(&mut o, tags::PATIENT_NAME, VR::PN, "PHANTOM^SR");
        string(&mut o, tags::STUDY_INSTANCE_UID, VR::UI, "2.25.10");
        string(&mut o, tags::SERIES_INSTANCE_UID, VR::UI, "2.25.11");
        string(&mut o, tags::SOP_CLASS_UID, VR::UI, uids::CT_IMAGE_STORAGE);
        string(&mut o, tags::SOP_INSTANCE_UID, VR::UI, "2.25.12");
        o.with_meta(
            FileMetaTableBuilder::new()
                .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
                .media_storage_sop_class_uid(uids::CT_IMAGE_STORAGE)
                .media_storage_sop_instance_uid("2.25.12"),
        )
        .unwrap()
        .write_to_file(&src)
        .unwrap();
        let r = image_ref(&src, 0).unwrap();
        assert_eq!((r.sop_instance.as_str(), r.series_uid.as_str(), r.frame), ("2.25.12", "2.25.11", None));
        let report = SrReport {
            measurements: vec![SrMeasurement {
                name: "Length".into(),
                concept: code("410668003", "SCT", "Length"),
                value: 42.5,
                unit: "mm".into(),
                image: Some(r.clone()),
                outline: Some(Outline::Polyline(vec![[1.0, 2.0], [30.0, 40.0]])),
            }],
        };
        let out = dir.path().join("out");
        let sr = write_sr(&src, &report, &out).unwrap();
        let found = read_outlines(&sr).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].sop_instance.as_str(), found[0].frame, found[0].unit.as_str()), ("2.25.12", 0, "mm"));
        assert_eq!(found[0].outline, Outline::Polyline(vec![[1.0, 2.0], [30.0, 40.0]]));
        let kos = write_kos(&src, std::slice::from_ref(&r), &out).unwrap();
        // Both are found beside an image of the study in their folder.
        let img_there = out.join("img.dcm");
        std::fs::copy(&src, &img_there).unwrap();
        assert_eq!(documents_beside(std::slice::from_ref(&img_there), "2.25.10"), {
            let mut v = vec![sr.clone(), kos.clone()];
            v.sort();
            v
        });
        assert!(documents_beside(std::slice::from_ref(&img_there), "2.25.99").is_empty());
        for (file, class, modality) in [(sr, COMPREHENSIVE_SR, "SR"), (kos, KEY_OBJECT_SELECTION, "KO")] {
            let back = dicom_object::open_file(&file).unwrap();
            let get = |t| back.element(t).unwrap().to_str().unwrap().trim_end_matches('\0').to_string();
            assert_eq!(get(tags::SOP_CLASS_UID), class);
            assert_eq!(get(tags::MODALITY), modality);
            assert_eq!(get(tags::STUDY_INSTANCE_UID), "2.25.10");
            assert_eq!(get(tags::PATIENT_NAME), "PHANTOM^SR");
        }
    }
}

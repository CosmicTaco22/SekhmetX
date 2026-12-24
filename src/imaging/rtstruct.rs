// SPDX-License-Identifier: LGPL-3.0-or-later
//! DICOM RT Structure Set (`RTSTRUCT`, SOP Class `1.2.840.10008.5.1.4.1.1.481.3`)
//! reader and writer (`0.9.50`).
//!
//! Exports closed planar ROIs in exact 3D patient LPS coordinates `(x, y, z)` mm
//! and imports RTSTRUCT contours back onto matching slices.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use chrono::Local;
use dicom_core::header::Length;
use dicom_core::value::{DataSetSequence, Value};
use dicom_core::{DataElement, PrimitiveValue, Tag, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{FileMetaTableBuilder, InMemDicomObject, open_file};

/// Standard DICOM SOP Class UID for RT Structure Set Storage (PS3.4).
pub const RTSTRUCT_SOP_CLASS_UID: &str = "1.2.840.10008.5.1.4.1.1.481.3";

const TAG_STRUCTURE_SET_LABEL: Tag = Tag(0x3006, 0x0002);
const TAG_STRUCTURE_SET_DATE: Tag = Tag(0x3006, 0x0008);
const TAG_STRUCTURE_SET_TIME: Tag = Tag(0x3006, 0x0009);
const TAG_STRUCTURE_SET_ROI_SEQ: Tag = Tag(0x3006, 0x0020);
const TAG_ROI_NUMBER: Tag = Tag(0x3006, 0x0022);
const TAG_REF_FOR_UID: Tag = Tag(0x3006, 0x0024);
const TAG_ROI_NAME: Tag = Tag(0x3006, 0x0026);
const TAG_ROI_GEN_ALGO: Tag = Tag(0x3006, 0x0036);
const TAG_ROI_CONTOUR_SEQ: Tag = Tag(0x3006, 0x0039);
const TAG_ROI_DISPLAY_COLOR: Tag = Tag(0x3006, 0x002A);
const TAG_CONTOUR_SEQ: Tag = Tag(0x3006, 0x0040);
const TAG_CONTOUR_IMAGE_SEQ: Tag = Tag(0x3006, 0x0016);
const TAG_CONTOUR_GEOM_TYPE: Tag = Tag(0x3006, 0x0042);
const TAG_NUM_CONTOUR_POINTS: Tag = Tag(0x3006, 0x0046);
const TAG_CONTOUR_DATA: Tag = Tag(0x3006, 0x0050);
const TAG_RT_ROI_OBS_SEQ: Tag = Tag(0x3006, 0x0080);
const TAG_OBSERVATION_NUMBER: Tag = Tag(0x3006, 0x0082);
const TAG_REF_ROI_NUMBER: Tag = Tag(0x3006, 0x0084);
const TAG_RT_ROI_INTERP_TYPE: Tag = Tag(0x3006, 0x00A4);
const TAG_ROI_INTERPRETER: Tag = Tag(0x3006, 0x00A6);

/// Study / patient metadata written into the RTSTRUCT header.
#[derive(Clone, Debug)]
pub struct RtStructMeta {
    pub patient_name: String,
    pub patient_id: String,
    pub birth_date: String,
    pub study_uid: String,
    pub study_date: String,
    pub study_description: String,
    pub frame_of_reference_uid: String,
    pub label: String,
}

/// One planar closed contour on a slice in 3D patient LPS coordinates (mm).
#[derive(Clone, Debug, PartialEq)]
pub struct RtContourSlice {
    pub sop_class_uid: String,
    pub sop_instance_uid: String,
    pub points_lps: Vec<[f64; 3]>,
}

/// One named structure ROI containing one or more planar contours.
#[derive(Clone, Debug, PartialEq)]
pub struct RtRoi {
    pub number: i32,
    pub name: String,
    pub color: [u8; 3],
    pub contours: Vec<RtContourSlice>,
}

fn new_dicom_uid() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    format!("2.25.{}", u128::from_be_bytes(bytes))
}

fn put_str(obj: &mut InMemDicomObject, tag: Tag, vr: VR, val: &str) {
    obj.put(DataElement::new(tag, vr, PrimitiveValue::from(val)));
}

fn dicom_date_digits(raw: &str) -> String {
    let d: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if d.len() >= 8 { d[..8].to_string() } else { d }
}

/// Writes `rois` as a standards-compliant DICOM Part 10 `RTSTRUCT` file at `path`.
pub fn write_rtstruct(path: &Path, meta: &RtStructMeta, rois: &[RtRoi]) -> Result<()> {
    if rois.is_empty() {
        bail!("no closed ROIs to export to RTSTRUCT");
    }
    let now = Local::now();
    let date_now = now.format("%Y%m%d").to_string();
    let time_now = now.format("%H%M%S").to_string();

    let study_uid = if meta.study_uid.trim().is_empty() {
        new_dicom_uid()
    } else {
        meta.study_uid.trim().to_string()
    };
    let for_uid = if meta.frame_of_reference_uid.trim().is_empty() {
        new_dicom_uid()
    } else {
        meta.frame_of_reference_uid.trim().to_string()
    };
    let series_uid = new_dicom_uid();
    let sop_uid = new_dicom_uid();

    let mut obj = InMemDicomObject::new_empty();
    put_str(&mut obj, tags::SPECIFIC_CHARACTER_SET, VR::CS, "ISO_IR 192");
    put_str(&mut obj, tags::SOP_CLASS_UID, VR::UI, RTSTRUCT_SOP_CLASS_UID);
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
    put_str(&mut obj, tags::STUDY_DESCRIPTION, VR::LO, meta.study_description.trim());
    put_str(&mut obj, tags::MODALITY, VR::CS, "RTSTRUCT");
    put_str(&mut obj, tags::SERIES_NUMBER, VR::IS, "901");
    put_str(&mut obj, tags::SERIES_DESCRIPTION, VR::LO, meta.label.trim());
    put_str(&mut obj, tags::INSTANCE_NUMBER, VR::IS, "1");
    put_str(&mut obj, tags::MANUFACTURER, VR::LO, "SekhmetX");
    put_str(&mut obj, tags::SOFTWARE_VERSIONS, VR::LO, env!("CARGO_PKG_VERSION"));

    let ss_label: String = if meta.label.trim().is_empty() {
        "SekhmetX".into()
    } else {
        meta.label.trim().chars().take(16).collect()
    };
    put_str(&mut obj, TAG_STRUCTURE_SET_LABEL, VR::SH, &ss_label);
    put_str(&mut obj, TAG_STRUCTURE_SET_DATE, VR::DA, &date_now);
    put_str(&mut obj, TAG_STRUCTURE_SET_TIME, VR::TM, &time_now);

    let mut ss_roi_items = Vec::with_capacity(rois.len());
    let mut roi_contour_items = Vec::with_capacity(rois.len());
    let mut obs_items = Vec::with_capacity(rois.len());

    for roi in rois {
        let num_str = roi.number.to_string();
        let mut s_item = InMemDicomObject::new_empty();
        put_str(&mut s_item, TAG_ROI_NUMBER, VR::IS, &num_str);
        put_str(&mut s_item, TAG_REF_FOR_UID, VR::UI, &for_uid);
        put_str(&mut s_item, TAG_ROI_NAME, VR::LO, roi.name.trim());
        put_str(&mut s_item, TAG_ROI_GEN_ALGO, VR::CS, "MANUAL");
        ss_roi_items.push(s_item);

        let mut contour_items = Vec::with_capacity(roi.contours.len());
        for c in &roi.contours {
            if c.points_lps.len() < 3 {
                continue;
            }
            let mut c_item = InMemDicomObject::new_empty();
            if !c.sop_instance_uid.is_empty() {
                let mut img_ref = InMemDicomObject::new_empty();
                put_str(
                    &mut img_ref,
                    tags::REFERENCED_SOP_CLASS_UID,
                    VR::UI,
                    if c.sop_class_uid.is_empty() {
                        uids::CT_IMAGE_STORAGE
                    } else {
                        &c.sop_class_uid
                    },
                );
                put_str(
                    &mut img_ref,
                    tags::REFERENCED_SOP_INSTANCE_UID,
                    VR::UI,
                    &c.sop_instance_uid,
                );
                c_item.put(DataElement::new(
                    TAG_CONTOUR_IMAGE_SEQ,
                    VR::SQ,
                    Value::Sequence(DataSetSequence::new(vec![img_ref], Length::UNDEFINED)),
                ));
            }
            put_str(&mut c_item, TAG_CONTOUR_GEOM_TYPE, VR::CS, "CLOSED_PLANAR");
            put_str(
                &mut c_item,
                TAG_NUM_CONTOUR_POINTS,
                VR::IS,
                &c.points_lps.len().to_string(),
            );
            let mut data_parts = Vec::with_capacity(c.points_lps.len() * 3);
            for &[x, y, z] in &c.points_lps {
                data_parts.push(format!("{x:.4}"));
                data_parts.push(format!("{y:.4}"));
                data_parts.push(format!("{z:.4}"));
            }
            put_str(&mut c_item, TAG_CONTOUR_DATA, VR::DS, &data_parts.join("\\"));
            contour_items.push(c_item);
        }

        let mut rc_item = InMemDicomObject::new_empty();
        put_str(&mut rc_item, TAG_REF_ROI_NUMBER, VR::IS, &num_str);
        put_str(
            &mut rc_item,
            TAG_ROI_DISPLAY_COLOR,
            VR::IS,
            &format!("{}\\{}\\{}", roi.color[0], roi.color[1], roi.color[2]),
        );
        rc_item.put(DataElement::new(
            TAG_CONTOUR_SEQ,
            VR::SQ,
            Value::Sequence(DataSetSequence::new(contour_items, Length::UNDEFINED)),
        ));
        roi_contour_items.push(rc_item);

        let mut obs_item = InMemDicomObject::new_empty();
        put_str(&mut obs_item, TAG_OBSERVATION_NUMBER, VR::IS, &num_str);
        put_str(&mut obs_item, TAG_REF_ROI_NUMBER, VR::IS, &num_str);
        put_str(&mut obs_item, TAG_RT_ROI_INTERP_TYPE, VR::CS, "ORGAN");
        put_str(&mut obs_item, TAG_ROI_INTERPRETER, VR::PN, "");
        obs_items.push(obs_item);
    }

    obj.put(DataElement::new(
        TAG_STRUCTURE_SET_ROI_SEQ,
        VR::SQ,
        Value::Sequence(DataSetSequence::new(ss_roi_items, Length::UNDEFINED)),
    ));
    obj.put(DataElement::new(
        TAG_ROI_CONTOUR_SEQ,
        VR::SQ,
        Value::Sequence(DataSetSequence::new(roi_contour_items, Length::UNDEFINED)),
    ));
    obj.put(DataElement::new(
        TAG_RT_ROI_OBS_SEQ,
        VR::SQ,
        Value::Sequence(DataSetSequence::new(obs_items, Length::UNDEFINED)),
    ));

    let meta_table = FileMetaTableBuilder::new()
        .transfer_syntax(uids::EXPLICIT_VR_LITTLE_ENDIAN)
        .media_storage_sop_class_uid(RTSTRUCT_SOP_CLASS_UID)
        .media_storage_sop_instance_uid(&sop_uid)
        .implementation_class_uid("2.25.2764472320987654321")
        .implementation_version_name(format!("SEKHMETX_{}", env!("CARGO_PKG_VERSION")))
        .build()?;
    let file_obj = obj.with_exact_meta(meta_table);
    file_obj.write_to_file(path)?;
    Ok(())
}

/// Reads all named ROIs and 3D LPS contours from a DICOM `RTSTRUCT` file.
pub fn read_rtstruct(path: &Path) -> Result<Vec<RtRoi>> {
    let obj = open_file(path).with_context(|| format!("could not open RTSTRUCT {}", path.display()))?;

    let mut names: HashMap<i32, String> = HashMap::new();
    if let Ok(elem) = obj.element(TAG_STRUCTURE_SET_ROI_SEQ)
        && let Some(items) = elem.items()
    {
        for item in items {
            let num = item
                .element(TAG_ROI_NUMBER)
                .ok()
                .and_then(|e| e.to_str().ok())
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0);
            let name = item
                .element(TAG_ROI_NAME)
                .ok()
                .and_then(|e| e.to_str().ok())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| format!("ROI {num}"));
            names.insert(num, name);
        }
    }

    let mut out = Vec::new();
    let rc_elem = obj
        .element(TAG_ROI_CONTOUR_SEQ)
        .context("RTSTRUCT is missing ROIContourSequence (3006,0039)")?;
    let Some(rc_items) = rc_elem.items() else {
        return Ok(out);
    };
    for rc in rc_items {
        let num = rc
            .element(TAG_REF_ROI_NUMBER)
            .ok()
            .and_then(|e| e.to_str().ok())
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or((out.len() + 1) as i32);
        let name = names
            .get(&num)
            .cloned()
            .unwrap_or_else(|| format!("ROI {num}"));
        let color = rc
            .element(TAG_ROI_DISPLAY_COLOR)
            .ok()
            .and_then(|e| e.to_str().ok())
            .map(|s| {
                let parts: Vec<u8> = s
                    .split('\\')
                    .filter_map(|p| p.trim().parse::<u8>().ok())
                    .collect();
                if parts.len() >= 3 {
                    [parts[0], parts[1], parts[2]]
                } else {
                    [255, 200, 60]
                }
            })
            .unwrap_or([255, 200, 60]);

        let mut contours = Vec::new();
        if let Ok(c_seq) = rc.element(TAG_CONTOUR_SEQ)
            && let Some(c_items) = c_seq.items()
        {
            for ci in c_items {
                let Ok(data_el) = ci.element(TAG_CONTOUR_DATA) else {
                    continue;
                };
                let vals: Vec<f64> = if let Ok(multi) = data_el.to_multi_float64() {
                    multi
                } else if let Ok(s) = data_el.to_str() {
                    s.split('\\')
                        .filter_map(|p| p.trim().parse::<f64>().ok())
                        .collect()
                } else {
                    continue;
                };
                let pts: Vec<[f64; 3]> = vals.as_chunks::<3>().0.to_vec();
                if pts.len() < 3 {
                    continue;
                }
                let mut sop_class_uid = String::new();
                let mut sop_instance_uid = String::new();
                if let Ok(img_seq) = ci.element(TAG_CONTOUR_IMAGE_SEQ)
                    && let Some(first_img) = img_seq.items().and_then(|v| v.first())
                {
                    if let Ok(sc) = first_img.element(tags::REFERENCED_SOP_CLASS_UID)
                        && let Ok(s) = sc.to_str()
                    {
                        sop_class_uid = s.trim().to_string();
                    }
                    if let Ok(si) = first_img.element(tags::REFERENCED_SOP_INSTANCE_UID)
                        && let Ok(s) = si.to_str()
                    {
                        sop_instance_uid = s.trim().to_string();
                    }
                }
                contours.push(RtContourSlice {
                    sop_class_uid,
                    sop_instance_uid,
                    points_lps: pts,
                });
            }
        }
        if !contours.is_empty() {
            out.push(RtRoi {
                number: num,
                name,
                color,
                contours,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtstruct_write_and_read_roundtrip_preserves_rois_colors_and_lps_points() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("structures.dcm");
        let meta = RtStructMeta {
            patient_name: "PHANTOM^TEST".into(),
            patient_id: "P42".into(),
            birth_date: "1980-05-12".into(),
            study_uid: "1.2.840.10008.999.1".into(),
            study_date: "2026-12-24".into(),
            study_description: "CT CHEST".into(),
            frame_of_reference_uid: "1.2.840.10008.999.2".into(),
            label: "Lesions".into(),
        };
        let rois = vec![
            RtRoi {
                number: 1,
                name: "Liver Lesion".into(),
                color: [220, 40, 40],
                contours: vec![RtContourSlice {
                    sop_class_uid: uids::CT_IMAGE_STORAGE.into(),
                    sop_instance_uid: "1.2.840.10008.999.10".into(),
                    points_lps: vec![
                        [10.0, 20.0, -50.0],
                        [25.5, 20.0, -50.0],
                        [25.5, 35.5, -50.0],
                        [10.0, 35.5, -50.0],
                    ],
                }],
            },
            RtRoi {
                number: 2,
                name: "Spleen".into(),
                color: [40, 180, 220],
                contours: vec![RtContourSlice {
                    sop_class_uid: uids::CT_IMAGE_STORAGE.into(),
                    sop_instance_uid: "1.2.840.10008.999.11".into(),
                    points_lps: vec![
                        [-30.0, 10.0, -55.0],
                        [-15.0, 10.0, -55.0],
                        [-22.0, 28.0, -55.0],
                    ],
                }],
            },
        ];

        write_rtstruct(&path, &meta, &rois).unwrap();
        let loaded = read_rtstruct(&path).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "Liver Lesion");
        assert_eq!(loaded[0].color, [220, 40, 40]);
        assert_eq!(loaded[0].contours.len(), 1);
        assert_eq!(loaded[0].contours[0].points_lps.len(), 4);
        assert!((loaded[0].contours[0].points_lps[1][0] - 25.5).abs() < 1e-3);
        assert_eq!(loaded[1].name, "Spleen");
        assert_eq!(loaded[1].color, [40, 180, 220]);
    }
}

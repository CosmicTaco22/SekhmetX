// SPDX-License-Identifier: LGPL-3.0-only
//! The independent check of an anonymized copy.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-dicom/src/deid/verify.rs` (`VerifyContext`,
//! `collect_context`, `token_hit`, `verify_file`, `check_dataset` and its
//! tests). This file stays under Ruthos's licence.
//!
//! Each written file is read back from disk through a fresh parse and checked
//! for anything identifying from the originals: a private, overlay or curve
//! attribute, a sensitive word (names, IDs, institution, station, staff) in
//! any text at any depth, an original UID, or an original date.
//!
//! Differences from Ruthos (see `DEVIATIONS.md`): Ruthos builds its teaching
//! copy from an allowlist and also refuses any attribute not on it; SekhmetX's
//! anonymizer removes a list of attributes instead, so that check is left out.
//! UIDs and dates are checked only when the export replaced them, and
//! private attributes only when it removed them. Dates are replaced in an
//! ordinary anonymized copy and shifted in a teaching copy, where, as in
//! Ruthos, a correctly shifted date that lands on another original date is
//! not a leak (`is_expected_shift`).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use dicom_core::value::Value;
use dicom_core::{Tag, VR};
use dicom_dictionary_std::tags;
use dicom_object::InMemDicomObject;

const OTHER_PATIENT_IDS: Tag = Tag(0x0010, 0x1000);
const OTHER_PATIENT_IDS_SEQUENCE: Tag = Tag(0x0010, 0x1002);
const SOP_CLASSES_SUPPORTED: Tag = Tag(0x0008, 0x115A);

/// UIDs that name a type rather than a thing, and so are copied as they are
/// (Ruthos `allowlist::is_type_uid`).
pub fn is_type_uid(tag: Tag) -> bool {
    matches!(
        tag,
        tags::SOP_CLASS_UID
            | tags::REFERENCED_SOP_CLASS_UID
            | tags::TRANSFER_SYNTAX_UID
            | tags::IMPLEMENTATION_CLASS_UID
            | tags::MEDIA_STORAGE_SOP_CLASS_UID
            | tags::CODING_SCHEME_UID
            | SOP_CLASSES_SUPPORTED
    )
}

/// What the check looks for, collected from the original files.
#[derive(Debug, Clone, Default)]
pub struct VerifyContext {
    /// Sensitive words: name parts, IDs, institution, station, staff.
    pub tokens: Vec<String>,
    /// Every instance UID of the originals (empty when UIDs were kept).
    pub original_uids: HashSet<String>,
    /// Every DA value of the originals, `YYYYMMDD` (empty when dates were kept).
    pub original_dates: HashSet<String>,
    /// Whether private attributes must be gone.
    pub no_private: bool,
    /// The original dates of each date attribute (DA, and the date part of DT).
    pub dates_by_tag: HashMap<Tag, HashSet<String>>,
    /// The shift a teaching copy applies.
    pub date_shift: Option<crate::teaching::DateShift>,
}

impl VerifyContext {
    /// Merge another original file's values in.
    pub fn absorb(&mut self, other: VerifyContext) {
        for t in other.tokens {
            if !self.tokens.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                self.tokens.push(t);
            }
        }
        self.original_uids.extend(other.original_uids);
        self.original_dates.extend(other.original_dates);
        self.no_private |= other.no_private;
        for (tag, dates) in other.dates_by_tag {
            self.dates_by_tag.entry(tag).or_default().extend(dates);
        }
        if self.date_shift.is_none() {
            self.date_shift = other.date_shift;
        }
    }

    /// Whether `digits` in attribute `tag` is exactly the shifted value of
    /// one of that attribute's own original dates (Ruthos).
    fn is_expected_shift(&self, tag: Tag, digits: &str) -> bool {
        let Some(shift) = self.date_shift else { return false };
        self.dates_by_tag.get(&tag).is_some_and(|orig| orig.iter().any(|o| shift.shift(o).is_some_and(|d| d == digits)))
    }
}

/// What kind of thing was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    Private,
    Curve,
    Overlay,
    Token,
    Uid,
    Date,
    Unreadable,
}

impl FindingKind {
    pub fn label(self) -> &'static str {
        use crate::i18n::l;
        match self {
            FindingKind::Private => l("private attribute present", "atributo privado presente"),
            FindingKind::Curve => l("curve attribute present", "atributo de curva presente"),
            FindingKind::Overlay => l("overlay attribute present", "atributo de superposición presente"),
            FindingKind::Token => l("identifying word", "palabra identificativa"),
            FindingKind::Uid => l("original UID", "UID original"),
            FindingKind::Date => l("original date", "fecha original"),
            FindingKind::Unreadable => l("cannot be read back", "no se puede volver a leer"),
        }
    }
}

/// One thing the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub file: String,
    /// Attribute path such as `(0008,103E)` or `(0008,1140)[0]/(0008,1155)`.
    pub path: String,
    /// The attribute itself (the last one in `path`), for blanking.
    pub tag: Option<Tag>,
    pub kind: FindingKind,
    /// The matched word, UID or date, if any.
    pub matched: String,
    /// A word in a descriptive text, which the user may blank or accept;
    /// never for the patient's name or ID, UIDs, dates or removed attributes.
    pub overridable: bool,
}

const STRING_VRS: [VR; 10] = [VR::PN, VR::LO, VR::SH, VR::ST, VR::LT, VR::UT, VR::CS, VR::AE, VR::UC, VR::UR];

fn text_of(obj: &InMemDicomObject, tag: Tag) -> Vec<String> {
    obj.get(tag)
        .and_then(|e| e.value().to_multi_str().ok().map(|v| v.to_vec()))
        .unwrap_or_default()
}

/// Collect sensitive words, UIDs and dates from an original file.
/// `uids` and `dates`: whether the copy replaced them (and so must not hold them).
pub fn collect_context(src: &InMemDicomObject, uids: bool, dates: bool) -> VerifyContext {
    let mut ctx = VerifyContext::default();
    fn push_words(tokens: &mut Vec<String>, s: &str) {
        for part in s.split(['^', ' ', ',', '=']) {
            let p = part.trim();
            if !p.is_empty() && !tokens.iter().any(|t| t.eq_ignore_ascii_case(p)) {
                tokens.push(p.to_string());
            }
        }
    }
    for tag in [
        tags::PATIENT_NAME,
        tags::RESPONSIBLE_PERSON,
        tags::OTHER_PATIENT_NAMES,
        tags::REFERRING_PHYSICIAN_NAME,
        tags::PERFORMING_PHYSICIAN_NAME,
        tags::NAME_OF_PHYSICIANS_READING_STUDY,
        tags::OPERATORS_NAME,
        tags::PHYSICIANS_OF_RECORD,
        tags::INSTITUTION_ADDRESS,
    ] {
        for v in text_of(src, tag) {
            push_words(&mut ctx.tokens, &v);
        }
    }
    for tag in [
        tags::PATIENT_ID,
        OTHER_PATIENT_IDS,
        tags::ACCESSION_NUMBER,
        tags::INSTITUTION_NAME,
        tags::STATION_NAME,
        tags::DEVICE_SERIAL_NUMBER,
    ] {
        for v in text_of(src, tag) {
            let v = v.trim();
            if !v.is_empty() && !ctx.tokens.iter().any(|t| t.eq_ignore_ascii_case(v)) {
                ctx.tokens.push(v.to_string());
            }
        }
    }
    if let Some(seq) = src.get(OTHER_PATIENT_IDS_SEQUENCE).and_then(|e| e.value().items()) {
        for item in seq {
            for v in text_of(item, tags::PATIENT_ID) {
                ctx.tokens.push(v.trim().to_string());
            }
        }
    }
    // Manufacturer and model are kept by design, so a word equal to either
    // would fail every copy; drop such words (a station named after the
    // vendor, typically).
    let retained: Vec<String> = [tags::MANUFACTURER, tags::MANUFACTURER_MODEL_NAME]
        .iter()
        .flat_map(|t| text_of(src, *t))
        .map(|v| v.trim().to_string())
        .collect();
    ctx.tokens.retain(|t| !retained.iter().any(|r| r.eq_ignore_ascii_case(t) || token_hit(t, r)));
    collect_uids_and_dates(src, &mut ctx);
    if !uids {
        ctx.original_uids.clear();
    }
    if !dates {
        ctx.original_dates.clear();
        ctx.dates_by_tag.clear();
    }
    ctx
}

fn collect_uids_and_dates(obj: &InMemDicomObject, ctx: &mut VerifyContext) {
    for e in obj.iter() {
        let tag = e.header().tag;
        match e.value() {
            Value::Sequence(seq) => {
                for item in seq.items() {
                    collect_uids_and_dates(item, ctx);
                }
            }
            Value::Primitive(_) => match e.vr() {
                VR::UI if !is_type_uid(tag) => {
                    for u in e.value().to_multi_str().map(|v| v.to_vec()).unwrap_or_default() {
                        let u = u.trim_end_matches('\0').trim().to_string();
                        // Standard DICOM UIDs (1.2.840.10008…) name types and are kept.
                        if !u.is_empty() && !u.starts_with("1.2.840.10008.") {
                            ctx.original_uids.insert(u);
                        }
                    }
                }
                VR::DA | VR::DT => {
                    for d in e.value().to_multi_str().map(|v| v.to_vec()).unwrap_or_default() {
                        let digits: String = d.chars().filter(|c| c.is_ascii_digit()).take(8).collect();
                        if digits.len() == 8 {
                            if e.vr() == VR::DA {
                                ctx.original_dates.insert(digits.clone());
                            }
                            ctx.dates_by_tag.entry(tag).or_default().insert(digits);
                        }
                    }
                }
                _ => {}
            },
            Value::PixelSequence(_) => {}
        }
    }
}

/// Whether a sensitive word appears in a text. Words of three characters or
/// fewer are skipped; four to six must match as whole words.
pub fn token_hit(token: &str, text: &str) -> bool {
    let n = token.chars().count();
    if n <= 3 {
        return false;
    }
    let hay = text.to_lowercase();
    let needle = token.to_lowercase();
    if n > 6 {
        return hay.contains(&needle);
    }
    hay.split(|c: char| !c.is_alphanumeric()).any(|w| w == needle)
}

/// The header of an original file (pixel data not read), for the context.
pub fn read_header(path: &Path) -> Option<InMemDicomObject> {
    dicom_object::OpenFileOptions::new()
        .read_until(tags::PIXEL_DATA)
        .open_file(path)
        .ok()
        .map(|o| o.into_inner())
}

/// Read a written copy back and check everything in it.
pub fn verify_file(path: &Path, ctx: &VerifyContext) -> Vec<Finding> {
    let file = path.display().to_string();
    let obj = match dicom_object::OpenFileOptions::new().read_until(tags::PIXEL_DATA).open_file(path) {
        Ok(o) => o,
        Err(e) => {
            return vec![Finding {
                file,
                path: String::new(),
                tag: None,
                kind: FindingKind::Unreadable,
                matched: e.to_string(),
                overridable: false,
            }];
        }
    };
    let mut out = Vec::new();
    // File meta information: the media storage SOP instance UID must be new.
    let msi = obj.meta().media_storage_sop_instance_uid.trim_end_matches('\0').trim().to_string();
    if ctx.original_uids.contains(&msi) {
        out.push(Finding {
            file: file.clone(),
            path: "(0002,0003)".into(),
            tag: Some(Tag(0x0002, 0x0003)),
            kind: FindingKind::Uid,
            matched: msi,
            overridable: false,
        });
    }
    check_dataset(&obj, "", &file, ctx, &mut out);
    out
}

pub fn check_dataset(obj: &InMemDicomObject, prefix: &str, file: &str, ctx: &VerifyContext, out: &mut Vec<Finding>) {
    for e in obj.iter() {
        let tag = e.header().tag;
        let path = format!("{prefix}({:04X},{:04X})", tag.group(), tag.element());
        let removed = if tag.group() % 2 == 1 && ctx.no_private {
            Some(FindingKind::Private)
        } else if (0x5000..=0x50FF).contains(&tag.group()) {
            Some(FindingKind::Curve)
        } else if (0x6000..=0x60FF).contains(&tag.group()) {
            Some(FindingKind::Overlay)
        } else {
            None
        };
        if let Some(kind) = removed {
            out.push(Finding { file: file.into(), path, tag: Some(tag), kind, matched: String::new(), overridable: false });
            continue;
        }
        match e.value() {
            Value::Sequence(seq) => {
                for (i, item) in seq.items().iter().enumerate() {
                    check_dataset(item, &format!("{path}[{i}]/"), file, ctx, out);
                }
            }
            Value::PixelSequence(_) => {}
            Value::Primitive(_) => {
                let vr = e.vr();
                // Only text, UIDs and dates are checked: turning pixel data
                // into text would cost much and find nothing.
                if !(vr == VR::UI || vr == VR::DA || vr == VR::DT || STRING_VRS.contains(&vr)) {
                    continue;
                }
                let values: Vec<String> = e.value().to_multi_str().map(|v| v.to_vec()).unwrap_or_default();
                let mut push = |kind, matched: String, overridable| {
                    out.push(Finding { file: file.into(), path: path.clone(), tag: Some(tag), kind, matched, overridable });
                };
                if vr == VR::UI {
                    for u in &values {
                        let u = u.trim_end_matches('\0').trim();
                        if ctx.original_uids.contains(u) {
                            push(FindingKind::Uid, u.to_string(), false);
                        }
                    }
                } else if vr == VR::DA || vr == VR::DT {
                    for d in &values {
                        let digits: String = d.chars().filter(|c| c.is_ascii_digit()).take(8).collect();
                        if ctx.original_dates.contains(&digits) && !ctx.is_expected_shift(tag, &digits) {
                            push(FindingKind::Date, digits, false);
                        }
                    }
                } else {
                    let identity = matches!(tag, tags::PATIENT_NAME | tags::PATIENT_ID);
                    for v in &values {
                        for t in &ctx.tokens {
                            if token_hit(t, v) {
                                push(FindingKind::Token, t.clone(), !identity);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dicom_core::{DataElement, PrimitiveValue};

    /// Verifying a large native image is quick: pixel data is skipped
    /// (Ruthos `pixel_data_is_not_turned_into_text`).
    #[test]
    fn pixel_data_is_not_turned_into_text() {
        let mut obj = InMemDicomObject::new_empty();
        obj.put(DataElement::new(tags::PIXEL_DATA, VR::OB, PrimitiveValue::U8(vec![7u8; 40_000_000].into())));
        obj.put(DataElement::new(tags::PATIENT_NAME, VR::PN, PrimitiveValue::from("ASHBY^REX")));
        let mut ctx = VerifyContext::default();
        ctx.tokens.push("Ashby".into());
        let start = std::time::Instant::now();
        let mut out = Vec::new();
        check_dataset(&obj, "", "f", &ctx, &mut out);
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "took {:?}", start.elapsed());
        assert!(out.iter().any(|f| f.matched == "Ashby" && !f.overridable), "names are still checked: {out:?}");
    }

    /// Ruthos `a_shift_landing_on_another_original_date_is_not_a_leak`.
    #[test]
    fn a_shift_landing_on_another_original_date_is_not_a_leak() {
        use crate::teaching::DateShift;
        let el = |tag, v: &str| DataElement::new(tag, VR::DA, PrimitiveValue::from(v));
        let mut src = InMemDicomObject::new_empty();
        src.put(el(tags::SERIES_DATE, "20150401"));
        src.put(el(tags::CONTENT_DATE, "20240607"));
        let mut ctx = collect_context(&src, true, true);
        // The offset that moves 2024-06-07 onto 2015-04-01.
        let offset = (365..=3650).find(|d| DateShift::new(*d, false).shift("20240607").as_deref() == Some("20150401")).unwrap();
        let shift = DateShift::new(offset, false);
        ctx.date_shift = Some(shift);
        let dates = |out: &[Finding]| out.iter().filter(|f| f.kind == FindingKind::Date).count();
        let mut good = InMemDicomObject::new_empty();
        good.put(el(tags::CONTENT_DATE, "20150401"));
        good.put(el(tags::SERIES_DATE, &shift.shift("20150401").unwrap()));
        let mut out = Vec::new();
        check_dataset(&good, "", "f", &ctx, &mut out);
        assert_eq!(dates(&out), 0, "the content date is correctly shifted: {out:?}");
        let mut leak = InMemDicomObject::new_empty();
        leak.put(el(tags::SERIES_DATE, "20150401"));
        let mut out = Vec::new();
        check_dataset(&leak, "", "f", &ctx, &mut out);
        assert_eq!(dates(&out), 1, "an unshifted series date is still a leak");
    }

    /// Ruthos `token_rules`.
    #[test]
    fn token_rules() {
        assert!(!token_hit("Bob", "Bob is here"));
        assert!(token_hit("Ashby", "The Ashby clinic"));
        assert!(!token_hit("Ashby", "Ashbyville"));
        assert!(token_hit("Hughes", "mrs hughes reports"));
        assert!(token_hit("985141001234567", "chip 985141001234567 found"));
    }

    #[test]
    fn context_and_findings() {
        let s = |tag, vr, v: &str| DataElement::new(tag, vr, PrimitiveValue::from(v));
        let mut src = InMemDicomObject::new_empty();
        src.put(s(tags::PATIENT_NAME, VR::PN, "DOE^JANE"));
        src.put(s(tags::PATIENT_ID, VR::LO, "MRN12345"));
        src.put(s(tags::STATION_NAME, VR::SH, "ACME"));
        src.put(s(tags::MANUFACTURER, VR::LO, "ACME Medical"));
        src.put(s(tags::STUDY_DATE, VR::DA, "20240607"));
        src.put(s(tags::SOP_INSTANCE_UID, VR::UI, "2.25.99"));
        src.put(s(tags::SOP_CLASS_UID, VR::UI, "1.2.840.10008.5.1.4.1.1.2"));
        let ctx = collect_context(&src, true, true);
        assert!(ctx.tokens.contains(&"JANE".to_string()) && ctx.tokens.contains(&"MRN12345".to_string()));
        assert!(!ctx.tokens.iter().any(|t| t == "ACME"), "the vendor's name is kept by design");
        assert!(ctx.original_uids.contains("2.25.99") && ctx.original_uids.len() == 1);
        assert!(ctx.original_dates.contains("20240607"));
        assert!(collect_context(&src, false, false).original_uids.is_empty());

        let mut copy = InMemDicomObject::new_empty();
        copy.put(s(tags::PATIENT_NAME, VR::PN, "ANONYMIZED"));
        copy.put(s(tags::IMAGE_COMMENTS, VR::LT, "for Jane Doe, MRN12345"));
        copy.put(s(tags::CONTENT_DATE, VR::DA, "20240607"));
        copy.put(s(tags::SOP_INSTANCE_UID, VR::UI, "2.25.100"));
        copy.put(s(tags::SOP_CLASS_UID, VR::UI, "1.2.840.10008.5.1.4.1.1.2"));
        copy.put(s(Tag(0x6000, 0x0022), VR::LO, "overlay"));
        let mut out = Vec::new();
        check_dataset(&copy, "", "f", &ctx, &mut out);
        let kinds: Vec<_> = out.iter().map(|f| (f.kind, f.overridable)).collect();
        assert!(kinds.contains(&(FindingKind::Token, true)), "words in a comment can be blanked: {out:?}");
        assert!(kinds.contains(&(FindingKind::Date, false)));
        assert!(kinds.contains(&(FindingKind::Overlay, false)));
        assert!(!kinds.iter().any(|k| k.0 == FindingKind::Uid), "a new UID is fine");
        assert_eq!(out.iter().filter(|f| f.kind == FindingKind::Token).count(), 2, "JANE and MRN12345 (DOE is too short to check)");
    }
}

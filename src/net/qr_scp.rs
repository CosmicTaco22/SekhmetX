//! Answering other machines' searches of this library (Query/Retrieve SCP).
//!
//! Ported from IsiX `Modules/IsiXDICOMNetwork/Sources/SCPQueryMatching.swift`
//! (`SCPRequestCheck`, `wildcardPredicate`, the per-level keys, date and time
//! ranges) and `SCPResponseIdentifiers.swift` (what each answer holds), with
//! the tests of `Tests/SCPQueryMatchingTests.swift`. IsiX turns the keys into
//! Core Data predicates on Horos's database; here they are matched directly
//! against SekhmetX's library (`crate::dicom_index`). Image-level answers read
//! each file's header for its SOP UIDs.

use dicom_core::{DataElement, PrimitiveValue, Tag, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::InMemDicomObject;

use crate::dicom_index::{Index, Series, Study};

/// What a request may be (IsiX `SCPRequestCheck`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Find,
    Retrieve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    SopClassNotSupported,
    MissingLevel,
    UnknownLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Patient,
    Study,
    Series,
    Image,
}

/// The study-root model and a known level (IsiX: the first 49 bytes of the
/// level, upper-cased, must start with PATIENT, STUDY, SERIES or IMAGE).
pub fn check(service: Service, sop_class: &str, level: Option<&str>) -> (Outcome, Option<Level>) {
    let ok_class = match service {
        Service::Find => sop_class == uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_FIND,
        Service::Retrieve => {
            sop_class == uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_MOVE || sop_class == uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_GET
        }
    };
    if !ok_class {
        return (Outcome::SopClassNotSupported, None);
    }
    let Some(level) = level else { return (Outcome::MissingLevel, None) };
    let upper: String = level.chars().take(49).take_while(|c| *c != '\0').collect::<String>().to_ascii_uppercase();
    for (name, l) in [("PATIENT", Level::Patient), ("STUDY", Level::Study), ("SERIES", Level::Series), ("IMAGE", Level::Image)] {
        if !upper.is_empty() && upper.starts_with(name) {
            return (Outcome::Accepted, Some(l));
        }
    }
    (Outcome::UnknownLevel, None)
}

fn glob(pattern: &[char], text: &[char]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|i| glob(rest, &text[i..])),
        Some(('?', rest)) => !text.is_empty() && glob(rest, &text[1..]),
        Some((c, rest)) => text.first().is_some_and(|t| t == c) && glob(rest, &text[1..]),
    }
}

/// Whether `value` matches a DICOM wildcard key (IsiX `wildcardPredicate`,
/// case- and accent-insensitive): a `*` inside the key is a pattern; a
/// leading or trailing `*` means ends with / begins with / contains; no `*`
/// means it begins and ends with the key; an empty or `*` key matches all.
pub fn wildcard_matches(key: &str, value: &str) -> bool {
    let fold = crate::smart_album::fold;
    let (k, v) = (fold(key), fold(value));
    let chars: Vec<char> = k.chars().collect();
    if chars.len() > 3 && chars[1..chars.len() - 1].contains(&'*') {
        return glob(&chars, &v.chars().collect::<Vec<_>>());
    }
    let core = k.replace('*', "");
    if core.is_empty() {
        return true;
    }
    let (first, last) = (k.starts_with('*'), k.ends_with('*'));
    match (first, last) {
        (true, true) => v.contains(&core),
        (true, false) => v.ends_with(&core),
        (false, true) => v.starts_with(&core),
        (false, false) => v.starts_with(&core) && v.ends_with(&core),
    }
}

/// Whether an 8-digit date (or 6-digit time) is inside a key: `X`, `X-`,
/// `-Y` or `X-Y`; an empty key matches all, a value missing matches only it.
pub fn range_matches(key: &str, value: &str) -> bool {
    let key = key.trim();
    if key.is_empty() {
        return true;
    }
    let v: String = value.chars().filter(|c| c.is_ascii_digit()).collect();
    if v.is_empty() {
        return false;
    }
    let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    match key.split_once('-') {
        Some((a, b)) => {
            let (a, b) = (digits(a), digits(b));
            let n = v.len().min(8);
            (a.is_empty() || v[..n.min(v.len())] >= a[..a.len().min(n)]) && (b.is_empty() || v[..n.min(v.len())] <= b[..b.len().min(n)])
        }
        None => {
            let k = digits(key);
            v.starts_with(&k[..k.len().min(v.len())])
        }
    }
}

/// The DICOM form of a library name ("DOE, JOHN" was "DOE^JOHN").
fn dicom_name(name: &str) -> String {
    name.replace(", ", "^")
}

fn text_of(obj: &InMemDicomObject, tag: Tag) -> Option<String> {
    obj.element(tag).ok().and_then(|e| e.to_str().ok()).map(|s| s.trim_end_matches(['\0', ' ']).trim().to_string())
}

fn study_modalities(st: &Study) -> Vec<String> {
    let mut m: Vec<String> = st.series.iter().map(|s| s.modality.trim().to_ascii_uppercase()).filter(|m| !m.is_empty()).collect();
    m.sort();
    m.dedup();
    m
}

/// Whether a study fits the study-level keys of the request.
pub fn study_matches(st: &Study, q: &InMemDicomObject) -> bool {
    let key = |t| text_of(q, t).filter(|s| !s.is_empty());
    if let Some(k) = key(tags::PATIENT_NAME)
        && !wildcard_matches(&k.replace('^', " "), &st.patient_name.replace(", ", " ").replace('^', " "))
    {
        return false;
    }
    for (t, v) in [(tags::PATIENT_ID, &st.patient_id), (tags::ACCESSION_NUMBER, &st.accession), (tags::STUDY_DESCRIPTION, &st.description)] {
        if let Some(k) = key(t)
            && !wildcard_matches(&k, v)
        {
            return false;
        }
    }
    if let Some(k) = key(tags::STUDY_INSTANCE_UID)
        && !k.split('\\').any(|u| u.trim() == st.uid)
    {
        return false;
    }
    for t in [tags::MODALITIES_IN_STUDY, tags::MODALITY] {
        if let Some(k) = key(t) {
            let wanted: Vec<String> = k.split('\\').map(|m| m.trim().to_ascii_uppercase()).filter(|m| !m.is_empty()).collect();
            let have = study_modalities(st);
            if !wanted.is_empty() && !wanted.iter().any(|w| have.iter().any(|h| wildcard_matches(w, h))) {
                return false;
            }
        }
    }
    if let Some(k) = key(tags::STUDY_DATE)
        && !range_matches(&k, &st.date)
    {
        return false;
    }
    if let Some(k) = key(tags::PATIENT_BIRTH_DATE)
        && !range_matches(&k, &st.birth_date)
    {
        return false;
    }
    true
}

/// Whether a series fits the series-level keys.
pub fn series_matches(st: &Study, se: &Series, q: &InMemDicomObject) -> bool {
    let key = |t| text_of(q, t).filter(|s| !s.is_empty());
    if let Some(k) = key(tags::STUDY_INSTANCE_UID)
        && k != st.uid
    {
        return false;
    }
    if let Some(k) = key(tags::SERIES_INSTANCE_UID)
        && !k.split('\\').any(|u| u.trim() == se.uid)
    {
        return false;
    }
    if let Some(k) = key(tags::SERIES_DESCRIPTION)
        && !wildcard_matches(&k, &se.description)
    {
        return false;
    }
    if let Some(k) = key(tags::SERIES_NUMBER)
        && k.parse::<i64>().ok() != Some(se.number)
    {
        return false;
    }
    if let Some(k) = key(tags::MODALITY)
        && !wildcard_matches(&k, &se.modality)
    {
        return false;
    }
    true
}

fn files(se: &Series) -> Vec<std::path::PathBuf> {
    let mut seen = std::collections::HashSet::new();
    se.slices.iter().filter(|s| seen.insert(s.path.clone())).map(|s| s.path.clone()).collect()
}

/// One answer: the requested keys filled from the library, and the files it
/// stands for (for a C-MOVE).
pub struct Answer {
    pub identifier: InMemDicomObject,
    pub files: Vec<std::path::PathBuf>,
}

fn put(o: &mut InMemDicomObject, tag: Tag, vr: VR, v: &str) {
    o.put(DataElement::new(tag, vr, PrimitiveValue::from(v)));
}

/// The answers to a request at `level` (IsiX `SCPLocalQuery` and
/// `SCPResponseIdentifiers`): each requested key with its value here; the
/// level, and the UIDs a retrieve needs, always.
pub fn answers(index: &Index, level: Level, q: &InMemDicomObject) -> Vec<Answer> {
    let asked = |t: Tag| q.element(t).is_ok();
    let mut out = Vec::new();
    let level_text = match level {
        Level::Patient | Level::Study => "STUDY",
        Level::Series => "SERIES",
        Level::Image => "IMAGE",
    };
    for st in index.studies.iter().filter(|st| study_matches(st, q) || level != Level::Study && level != Level::Patient) {
        if matches!(level, Level::Study | Level::Patient) {
            let mut o = InMemDicomObject::new_empty();
            put(&mut o, tags::QUERY_RETRIEVE_LEVEL, VR::CS, level_text);
            put(&mut o, tags::STUDY_INSTANCE_UID, VR::UI, &st.uid);
            let n_files: usize = st.series.iter().map(|s| files(s).len()).sum();
            for (t, vr, v) in [
                (tags::PATIENT_NAME, VR::PN, dicom_name(&st.patient_name)),
                (tags::PATIENT_ID, VR::LO, st.patient_id.clone()),
                (tags::PATIENT_BIRTH_DATE, VR::DA, st.birth_date.clone()),
                (tags::STUDY_DATE, VR::DA, st.date.chars().filter(|c| c.is_ascii_digit()).collect()),
                (tags::STUDY_DESCRIPTION, VR::LO, st.description.clone()),
                (tags::ACCESSION_NUMBER, VR::SH, st.accession.clone()),
                (tags::MODALITIES_IN_STUDY, VR::CS, study_modalities(st).join("\\")),
                (tags::NUMBER_OF_STUDY_RELATED_SERIES, VR::IS, st.series.len().to_string()),
                (tags::NUMBER_OF_STUDY_RELATED_INSTANCES, VR::IS, n_files.to_string()),
            ] {
                if asked(t) {
                    put(&mut o, t, vr, &v);
                }
            }
            out.push(Answer { identifier: o, files: st.series.iter().flat_map(files).collect() });
            continue;
        }
        if text_of(q, tags::STUDY_INSTANCE_UID).filter(|s| !s.is_empty()).is_some_and(|u| !u.split('\\').any(|x| x.trim() == st.uid)) {
            continue;
        }
        for se in st.series.iter().filter(|se| series_matches(st, se, q) || level == Level::Image) {
            if level == Level::Series {
                let mut o = InMemDicomObject::new_empty();
                put(&mut o, tags::QUERY_RETRIEVE_LEVEL, VR::CS, level_text);
                put(&mut o, tags::STUDY_INSTANCE_UID, VR::UI, &st.uid);
                put(&mut o, tags::SERIES_INSTANCE_UID, VR::UI, &se.uid);
                for (t, vr, v) in [
                    (tags::MODALITY, VR::CS, se.modality.clone()),
                    (tags::SERIES_NUMBER, VR::IS, se.number.to_string()),
                    (tags::SERIES_DESCRIPTION, VR::LO, se.description.clone()),
                    (tags::NUMBER_OF_SERIES_RELATED_INSTANCES, VR::IS, files(se).len().to_string()),
                ] {
                    if asked(t) {
                        put(&mut o, t, vr, &v);
                    }
                }
                out.push(Answer { identifier: o, files: files(se) });
                continue;
            }
            if text_of(q, tags::SERIES_INSTANCE_UID).filter(|s| !s.is_empty()).is_some_and(|u| !u.split('\\').any(|x| x.trim() == se.uid)) {
                continue;
            }
            let wanted_sop: Option<Vec<String>> = text_of(q, tags::SOP_INSTANCE_UID).filter(|s| !s.is_empty()).map(|s| s.split('\\').map(|x| x.trim().to_string()).collect());
            for path in files(se) {
                let Some(h) = crate::deid_verify::read_header(&path) else { continue };
                let sop = text_of(&h, tags::SOP_INSTANCE_UID).unwrap_or_default();
                if wanted_sop.as_ref().is_some_and(|w| !w.contains(&sop)) {
                    continue;
                }
                let number = text_of(&h, tags::INSTANCE_NUMBER).unwrap_or_default();
                if let Some(k) = text_of(q, tags::INSTANCE_NUMBER).filter(|s| !s.is_empty())
                    && k.parse::<i64>().ok() != number.parse::<i64>().ok()
                {
                    continue;
                }
                let mut o = InMemDicomObject::new_empty();
                put(&mut o, tags::QUERY_RETRIEVE_LEVEL, VR::CS, level_text);
                put(&mut o, tags::STUDY_INSTANCE_UID, VR::UI, &st.uid);
                put(&mut o, tags::SERIES_INSTANCE_UID, VR::UI, &se.uid);
                put(&mut o, tags::SOP_INSTANCE_UID, VR::UI, &sop);
                if asked(tags::SOP_CLASS_UID) {
                    put(&mut o, tags::SOP_CLASS_UID, VR::UI, &text_of(&h, tags::SOP_CLASS_UID).unwrap_or_default());
                }
                if asked(tags::INSTANCE_NUMBER) {
                    put(&mut o, tags::INSTANCE_NUMBER, VR::IS, &number);
                }
                out.push(Answer { identifier: o, files: vec![path] });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IsiX `aRequestNeedsTheStudyRootModelAndALevel`.
    #[test]
    fn a_request_needs_the_study_root_model_and_a_level() {
        let find = uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_FIND;
        assert_eq!(check(Service::Find, find, Some("STUDY")).0, Outcome::Accepted);
        assert_eq!(check(Service::Find, "1.2.840.10008.5.1.4.1.2.1.1", Some("STUDY")).0, Outcome::SopClassNotSupported);
        assert_eq!(check(Service::Retrieve, find, Some("STUDY")).0, Outcome::SopClassNotSupported);
        assert_eq!(check(Service::Retrieve, uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_GET, Some("STUDY")).0, Outcome::Accepted);
        assert_eq!(check(Service::Find, find, None).0, Outcome::MissingLevel);
        assert_eq!(check(Service::Find, find, Some("study")), (Outcome::Accepted, Some(Level::Study)));
        assert_eq!(check(Service::Find, find, Some("STUDYX")).0, Outcome::Accepted);
        assert_eq!(check(Service::Find, find, Some("WORKLIST")).0, Outcome::UnknownLevel);
        assert_eq!(check(Service::Find, find, Some("")).0, Outcome::UnknownLevel);
    }

    /// IsiX `wildcardsChooseTheComparison`, as matches.
    #[test]
    fn wildcards_choose_the_comparison() {
        assert!(wildcard_matches("AB*", "ABC") && !wildcard_matches("AB*", "CAB"));
        assert!(wildcard_matches("*AB", "CAB") && !wildcard_matches("*AB", "ABC"));
        assert!(wildcard_matches("*AB*", "XABY"));
        assert!(wildcard_matches("A*BC", "AXYBC") && !wildcard_matches("A*BC", "AXYBD"));
        assert!(wildcard_matches("AB", "AB") && wildcard_matches("AB", "ABXAB") && !wildcard_matches("AB", "ABX"));
        assert!(wildcard_matches("*", "anything") && wildcard_matches("", "anything"));
        assert!(wildcard_matches("doe*", "DOE^JOHN") && wildcard_matches("*perez*", "Gómez Pérez"));
    }

    /// IsiX `dateRangesBoundTheFetch`, as matches.
    #[test]
    fn date_ranges_bound_the_answer() {
        assert!(range_matches("20260101-20261231", "20260615"));
        assert!(!range_matches("20260101-20261231", "20270101"));
        assert!(range_matches("20260101-", "20300101") && !range_matches("20260101-", "20251231"));
        assert!(range_matches("-20260101", "20251231") && !range_matches("-20260101", "20260102"));
        assert!(range_matches("20260615", "20260615") && !range_matches("20260615", "20260616"));
        assert!(range_matches("", "") && !range_matches("20260615", ""));
    }

    #[test]
    fn studies_series_and_their_answers() {
        let dir = tempfile::tempdir().unwrap();
        let study = crate::dicomdir_write::tests::two_image_study(dir.path());
        let index = Index { studies: vec![study], ..Default::default() };
        let q = |pairs: &[(Tag, VR, &str)]| {
            let mut o = InMemDicomObject::new_empty();
            for (t, vr, v) in pairs {
                put(&mut o, *t, *vr, v);
            }
            o
        };
        let found = answers(&index, Level::Study, &q(&[(tags::PATIENT_NAME, VR::PN, "PHANTOM*"), (tags::NUMBER_OF_STUDY_RELATED_INSTANCES, VR::IS, "")]));
        assert_eq!(found.len(), 1);
        assert_eq!(text_of(&found[0].identifier, tags::STUDY_INSTANCE_UID).as_deref(), Some("2.25.20"));
        assert_eq!(text_of(&found[0].identifier, tags::NUMBER_OF_STUDY_RELATED_INSTANCES).as_deref(), Some("2"));
        assert_eq!(found[0].files.len(), 2);
        assert!(answers(&index, Level::Study, &q(&[(tags::PATIENT_ID, VR::LO, "ZZ*")])).is_empty());
        let series = answers(&index, Level::Series, &q(&[(tags::STUDY_INSTANCE_UID, VR::UI, "2.25.20"), (tags::MODALITY, VR::CS, "")]));
        assert_eq!(series.len(), 1);
        assert_eq!(text_of(&series[0].identifier, tags::MODALITY).as_deref(), Some("OT"));
        let images = answers(&index, Level::Image, &q(&[(tags::STUDY_INSTANCE_UID, VR::UI, "2.25.20"), (tags::SOP_INSTANCE_UID, VR::UI, "2.25.222")]));
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].files.len(), 1);
    }
}

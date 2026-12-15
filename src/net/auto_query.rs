//! Automatic searches: a saved PACS search run every so many minutes, with
//! what it finds retrieved when asked (Horos's "auto query/retrieve").
//!
//! Ported from IsiX `Modules/IsiXDICOMNetwork/Sources/AutoRetrieveChoice.swift`
//! (`AutoRetrieveRules`, `RecentAutoRetrieves`, `AutoRetrieveChoice.choose`,
//! `counts`, `addIfNotHere`, `newestFirst`) and the scheduling idea of
//! `AutoQueryScheduler.swift`, with tests from `Tests/AutoRetrieveChoiceTests.swift`.
//! Differences (see `DEVIATIONS.md`): the retrieve inventory is not ported, so
//! a study counts as here by its file count in the library, and "in transfer"
//! is the set of retrieves this session has started; IsiX's preference
//! storage and countdown display are replaced by a saved list and a
//! once-a-second check in the app.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// A study the search found (IsiX `AutoQueryStudy`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AutoStudy {
    pub uid: String,
    pub patient_id: Option<String>,
    pub accession: Option<String>,
    pub images: Option<i64>,
    pub modality: Option<String>,
    pub description: Option<String>,
    /// For ordering only (YYYYMMDD as a number, HHMMSS as a number).
    pub date: Option<i64>,
    pub time: Option<i64>,
}

/// The rules for what is retrieved (IsiX `AutoRetrieveRules`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub skip_duplicate_accessions: bool,
    pub skip_recent: bool,
    pub skip_mammography: bool,
    pub maximum: usize,
    pub zero_images_unknown: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self { skip_duplicate_accessions: true, skip_recent: true, skip_mammography: false, maximum: 10, zero_images_unknown: true }
    }
}

/// What was retrieved in the last hour (IsiX `RecentAutoRetrieves`).
#[derive(Debug, Clone, Default)]
pub struct Recent {
    entries: Vec<(i64, Option<String>, Option<i64>)>,
}

impl Recent {
    /// Whether a study was retrieved in the last hour (same accession and
    /// image count), or, with `skip_mammography`, is a breast study while
    /// anything was. Entries older than an hour are forgotten.
    pub fn skips(&mut self, study: &AutoStudy, skip_mammography: bool, now: i64) -> bool {
        self.entries.retain(|(t, ..)| *t - now > -3600);
        let mut skip = false;
        for (_, accession, images) in &self.entries {
            if skip_mammography {
                let d = study.description.clone().unwrap_or_default().to_lowercase();
                if d.starts_with("mg ") || d.starts_with("us seins") {
                    skip = true;
                }
            }
            if accession.is_some() && *accession == study.accession && images.unwrap_or(0) == study.images.unwrap_or(0) {
                skip = true;
            }
        }
        skip
    }

    pub fn remember(&mut self, study: &AutoStudy, now: i64) {
        self.entries.push((now, study.accession.clone(), if study.accession.is_none() { None } else { study.images }));
    }
}

/// A saved automatic search (IsiX `AutoQueryInstance`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Instance {
    pub name: String,
    pub node: String,
    pub patient: String,
    pub modality: String,
    /// A date choice of `super::query_window::tag`.
    pub date_choice: i32,
    pub every_minutes: u32,
    pub auto_retrieve: bool,
    pub previous: usize,
    pub same_modality: bool,
    pub same_description: bool,
    pub enabled: bool,
}

impl Default for Instance {
    fn default() -> Self {
        Self {
            name: String::new(),
            node: String::new(),
            patient: String::new(),
            modality: String::new(),
            date_choice: super::query_window::tag::TODAY,
            every_minutes: 15,
            auto_retrieve: true,
            previous: 0,
            same_modality: true,
            same_description: false,
            enabled: true,
        }
    }
}

const IGNORED_MODALITIES: [&str; 4] = ["SR", "SC", "PR", "KO"];

/// Whether `other` counts as an earlier study of `study` (IsiX `counts`).
pub fn counts_as_earlier(instance: &Instance, other: &AutoStudy, study: &AutoStudy) -> bool {
    let mut found = false;
    if instance.same_modality {
        let modalities = study.modality.clone().unwrap_or_default();
        let others: Vec<String> = other.modality.clone().unwrap_or_default().split('\\').map(str::to_string).collect();
        for m in modalities.split('\\') {
            if !IGNORED_MODALITIES.contains(&m) && others.iter().any(|o| o == m) {
                found = true;
            }
        }
    }
    if instance.same_description
        && let (Some(d), Some(od)) = (&study.description, &other.description)
        && od.contains(d.as_str())
    {
        found = true;
    }
    found
}

/// Newest first; undated last; ties keep their order (IsiX `newestFirst`).
pub fn newest_first(studies: Vec<AutoStudy>) -> Vec<AutoStudy> {
    let mut v: Vec<(usize, AutoStudy)> = studies.into_iter().enumerate().collect();
    let newer = |a: Option<i64>, b: Option<i64>| -> Option<bool> {
        match (a, b) {
            (Some(a), Some(b)) => (a != b).then_some(a > b),
            (None, None) => None,
            (Some(_), None) => Some(true),
            (None, Some(_)) => Some(false),
        }
    };
    v.sort_by(|(ia, a), (ib, b)| {
        let first = newer(a.date, b.date).or_else(|| newer(a.time, b.time));
        match first {
            Some(true) => std::cmp::Ordering::Less,
            Some(false) => std::cmp::Ordering::Greater,
            None => ia.cmp(ib),
        }
    });
    v.into_iter().map(|(_, s)| s).collect()
}

/// What the app answers for the choice.
pub trait Library {
    /// Files of the study in the library.
    fn local_files(&mut self, uid: &str) -> i64;
    /// The node's studies of a patient (for the earlier studies).
    fn studies_of_patient(&mut self, patient_id: &str) -> Vec<AutoStudy>;
    /// Claim a retrieve: false when it is already in transfer.
    fn claim(&mut self, uid: &str) -> bool;
}

fn add_if_not_here(study: &AutoStudy, here: i64, rules: &Rules, lib: &mut dyn Library, chosen: &mut Vec<AutoStudy>) {
    let mut total = study.images.unwrap_or(0);
    if (study.images.is_none() || (rules.zero_images_unknown && total == 0)) && here == 0 {
        total = 1;
    }
    if here < total && lib.claim(&study.uid) {
        chosen.push(study.clone());
    }
}

/// The studies to retrieve of what a run found (IsiX `AutoRetrieveChoice.choose`).
pub fn choose(instance: &Instance, rules: &Rules, found: &[AutoStudy], lib: &mut dyn Library, recent: &mut Recent, now: i64) -> Vec<AutoStudy> {
    let mut chosen: Vec<AutoStudy> = Vec::new();
    for study in found {
        let mut add = true;
        if rules.skip_duplicate_accessions && chosen.iter().any(|c| c.accession.is_some() && c.accession == study.accession) {
            add = false;
        }
        if rules.skip_recent && recent.skips(study, rules.skip_mammography, now) {
            add = false;
        }
        if add {
            let here = lib.local_files(&study.uid);
            add_if_not_here(study, here, rules, lib, &mut chosen);
            if rules.skip_recent {
                recent.remember(study, now);
            }
        }
        if chosen.len() >= rules.maximum {
            break;
        }
    }
    if chosen.is_empty() || instance.previous == 0 {
        return chosen;
    }
    let mut earlier = Vec::new();
    for study in chosen.clone() {
        let related = newest_first(lib.studies_of_patient(study.patient_id.as_deref().unwrap_or("")));
        let mut left = instance.previous;
        for other in related {
            if other.uid == study.uid || left == 0 {
                continue;
            }
            if counts_as_earlier(instance, &other, &study) {
                let here = lib.local_files(&other.uid);
                add_if_not_here(&other, here, rules, lib, &mut earlier);
                left -= 1;
            }
        }
    }
    chosen.extend(earlier);
    chosen
}

/// Whether an instance is due, `elapsed_secs` after its last run.
pub fn due(instance: &Instance, elapsed_secs: u64) -> bool {
    instance.enabled && instance.every_minutes > 0 && elapsed_secs >= u64::from(instance.every_minutes) * 60
}

/// A study found on a PACS as the choice sees it.
pub fn from_result(r: &super::StudyQueryResult) -> AutoStudy {
    let opt = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
    AutoStudy {
        uid: r.study_uid.clone(),
        patient_id: opt(&r.patient_id),
        accession: opt(&r.accession_number),
        images: (r.num_instances > 0).then_some(i64::from(r.num_instances)),
        modality: opt(&r.modalities),
        description: opt(&r.description),
        date: r.study_date.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().ok(),
        time: None,
    }
}

/// The library and node during one run (for the app).
pub struct RunLibrary<'a> {
    pub local: &'a std::collections::HashMap<String, i64>,
    pub in_transfer: &'a mut HashSet<String>,
    pub patient_query: &'a mut dyn FnMut(&str) -> Vec<AutoStudy>,
}

impl Library for RunLibrary<'_> {
    fn local_files(&mut self, uid: &str) -> i64 {
        *self.local.get(uid).unwrap_or(&0)
    }
    fn studies_of_patient(&mut self, patient_id: &str) -> Vec<AutoStudy> {
        (self.patient_query)(patient_id)
    }
    fn claim(&mut self, uid: &str) -> bool {
        self.in_transfer.insert(uid.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn study(uid: &str, images: Option<i64>, accession: Option<&str>) -> AutoStudy {
        AutoStudy { uid: uid.into(), images, accession: accession.map(str::to_string), ..Default::default() }
    }

    #[derive(Default)]
    struct StandIn {
        local: HashMap<String, i64>,
        patients: HashMap<String, Vec<AutoStudy>>,
        asked: Vec<String>,
        in_transfer: HashSet<String>,
    }

    impl Library for StandIn {
        fn local_files(&mut self, uid: &str) -> i64 {
            *self.local.get(uid).unwrap_or(&0)
        }
        fn studies_of_patient(&mut self, p: &str) -> Vec<AutoStudy> {
            self.asked.push(p.into());
            self.patients.get(p).cloned().unwrap_or_default()
        }
        fn claim(&mut self, uid: &str) -> bool {
            self.in_transfer.insert(uid.into())
        }
    }

    fn uids(v: &[AutoStudy]) -> Vec<&str> {
        v.iter().map(|s| s.uid.as_str()).collect()
    }

    fn plain(max: usize) -> Rules {
        Rules { skip_duplicate_accessions: false, skip_recent: false, skip_mammography: false, maximum: max, zero_images_unknown: false }
    }

    #[test]
    fn the_most_studies_and_the_duplicate_accession_numbers() {
        let found = [study("1.1", None, Some("A1")), study("1.2", None, Some("A1")), study("1.3", None, None), study("1.4", None, None), study("1.5", None, Some("A2"))];
        let inst = Instance { auto_retrieve: true, ..Default::default() };
        let run = |rules: Rules| uids(&choose(&inst, &rules, &found, &mut StandIn::default(), &mut Recent::default(), 0)).iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(run(plain(3)), ["1.1", "1.2", "1.3"]);
        assert_eq!(run(Rules { skip_duplicate_accessions: true, ..plain(3) }), ["1.1", "1.3", "1.4"]);
        // A maximum of 0 still lets the first study through, as before.
        assert_eq!(run(plain(0)), ["1.1"]);
    }

    #[test]
    fn what_is_here_or_in_transfer_is_not_retrieved_again() {
        let found = [study("1.1", Some(10), None), study("1.2", Some(10), None), study("1.3", None, None)];
        let mut lib = StandIn { local: HashMap::from([("1.1".into(), 10), ("1.3".into(), 4)]), ..Default::default() };
        lib.in_transfer.insert("1.2".into());
        let got = choose(&Instance::default(), &plain(10), &found, &mut lib, &mut Recent::default(), 0);
        assert!(got.is_empty(), "{:?}", uids(&got));
    }

    #[test]
    fn a_study_retrieved_in_the_last_hour_is_skipped() {
        let mut recent = Recent::default();
        let start = 1000;
        let ct = AutoStudy { description: Some("CT HEAD".into()), ..study("1.1", Some(10), Some("A1")) };
        assert!(!recent.skips(&ct, true, start));
        recent.remember(&ct, start);
        recent.remember(&study("1.9", Some(3), None), start);
        assert_eq!(recent.entries.last().unwrap().2, None);
        let soon = start + 30 * 60;
        assert!(recent.skips(&ct, false, soon));
        assert!(!recent.skips(&study("1.1", Some(11), Some("A1")), false, soon));
        let mg = |d: &str| AutoStudy { description: Some(d.into()), ..study("1.2", Some(10), Some("A2")) };
        assert!(!recent.skips(&mg("MG BILATERAL"), false, soon));
        assert!(recent.skips(&mg("MG bilateral"), true, soon));
        assert!(recent.skips(&AutoStudy { description: Some("US seins droit".into()), ..study("1.3", None, Some("A3")) }, true, soon));
        let later = start + 61 * 60;
        assert!(!recent.skips(&ct, true, later));
        assert!(recent.entries.is_empty());
    }

    #[test]
    fn the_earlier_studies_of_the_patient_come_after_newest_first() {
        let s = |uid: &str, m: &str, d: &str, date: Option<i64>, time: Option<i64>| AutoStudy {
            uid: uid.into(),
            patient_id: Some("P1".into()),
            modality: Some(m.into()),
            description: Some(d.into()),
            date,
            time,
            ..Default::default()
        };
        let current = AutoStudy { accession: Some("C".into()), ..s("2.0", "CT\\SR", "CT HEAD", Some(500), None) };
        let history = vec![
            s("2.1", "MR", "MR KNEE", Some(100), None),
            s("2.2", "SR", "x", Some(400), None),
            s("2.3", "CT", "y", Some(300), None),
            s("2.4", "CT", "y", None, None),
            s("2.5", "MR", "CT HEAD WITHOUT", Some(300), Some(50)),
            s("2.0", "CT", "CT HEAD", Some(500), None),
        ];
        let lib = |local: &[(&str, i64)]| StandIn {
            local: local.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            patients: HashMap::from([("P1".into(), history.clone())]),
            ..Default::default()
        };
        let inst = |previous, m, d| Instance { previous, same_modality: m, same_description: d, ..Default::default() };
        let run = |i: Instance, l: &mut StandIn| uids(&choose(&i, &plain(10), std::slice::from_ref(&current), l, &mut Recent::default(), 0)).iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(run(inst(2, true, true), &mut lib(&[("2.3", 0)])), ["2.0", "2.5", "2.3"]);
        assert_eq!(run(inst(5, true, false), &mut lib(&[("2.3", 10)])), ["2.0", "2.4"]);
        let mut d = lib(&[]);
        assert_eq!(run(inst(1, false, true), &mut d), ["2.0", "2.5"]);
        assert_eq!(d.asked, ["P1"]);
        let mut none = lib(&[]);
        assert_eq!(run(inst(0, true, false), &mut none), ["2.0"]);
        assert!(none.asked.is_empty());
    }

    #[test]
    fn newest_first_puts_studies_without_a_date_last_and_keeps_ties() {
        let s = |uid: &str, date: Option<i64>, time: Option<i64>| AutoStudy { uid: uid.into(), date, time, ..Default::default() };
        let sorted = newest_first(vec![s("a", Some(1), None), s("b", None, None), s("c", Some(2), Some(1)), s("d", Some(2), Some(5)), s("e", Some(2), None), s("f", Some(1), None)]);
        assert_eq!(uids(&sorted), ["d", "c", "e", "a", "f", "b"]);
    }

    #[test]
    fn an_instance_is_due_after_its_interval() {
        let i = Instance { every_minutes: 15, ..Default::default() };
        assert!(!due(&i, 899) && due(&i, 900));
        assert!(!due(&Instance { enabled: false, ..i.clone() }, 10_000));
        assert!(!due(&Instance { every_minutes: 0, ..i }, 10_000));
    }
}

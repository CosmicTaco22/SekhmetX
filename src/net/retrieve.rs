// SPDX-License-Identifier: LGPL-3.0-or-later
//! PACS retrieve concurrency guard, progress rules, fallback planning, and persistent inventory.
//!
//! Ported from IsiX `RetrieveMoveQueue.swift`, `RetrieveFallback.swift`,
//! `RetrieveRules.swift`, `RetrieveInventoryRecord.swift`,
//! `RetrieveInventory.swift`, and `RetrieveInventoryStore.swift`.

#![allow(dead_code)]
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Tracks active C-MOVE / C-GET operations per node identity so a node already
/// moving is not started concurrently a second time (IsiX `RetrieveOperationsUnderWay`).
#[derive(Debug, Default)]
pub struct RetrieveOperationsUnderWay {
    active: Mutex<HashSet<String>>,
}

impl RetrieveOperationsUnderWay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn contains(&self, node_key: &str) -> bool {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).contains(node_key)
    }

    pub fn running_count(&self) -> usize {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn insert(&self, node_key: &str) -> bool {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).insert(node_key.to_string())
    }

    pub fn remove(&self, node_key: &str) -> bool {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).remove(node_key)
    }

    /// Runs `op` while `node_key` is marked active; returns `None` if already active.
    pub fn run<T>(&self, node_key: &str, op: impl FnOnce() -> T) -> Option<T> {
        if !self.insert(node_key) {
            return None;
        }
        struct Guard<'a> {
            owner: &'a RetrieveOperationsUnderWay,
            key: String,
        }
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.owner.remove(&self.key);
            }
        }
        let _guard = Guard { owner: self, key: node_key.to_string() };
        Some(op())
    }
}

/// WADO-URI transfer syntax parameter mapping (IsiX `WADOURITransferSyntax`).
pub fn wado_uri_transfer_syntax(setting_code: i32) -> (&'static str, u8) {
    match setting_code {
        0 => ("&transferSyntax=1.2.840.10008.1.2.1", 100),
        1 => ("&transferSyntax=1.2.840.10008.1.2.4.90", 100),
        2 => ("&transferSyntax=1.2.840.10008.1.2.4.91", 90),
        3 => ("&transferSyntax=1.2.840.10008.1.2.4.91", 70),
        4 => ("&transferSyntax=1.2.840.10008.1.2.4.91", 50),
        5 => ("&transferSyntax=1.2.840.10008.1.2.4.70", 100),
        6 => ("&transferSyntax=1.2.840.10008.1.2.4.51", 90),
        7 => ("&transferSyntax=1.2.840.10008.1.2.4.51", 70),
        8 => ("&transferSyntax=1.2.840.10008.1.2.4.51", 50),
        9 => ("&transferSyntax=1.2.840.10008.1.2", 100),
        10 => ("&transferSyntax=1.2.840.10008.1.2.5", 100),
        11 => ("&transferSyntax=1.2.840.10008.1.2.2", 100),
        13 => ("&transferSyntax=1.2.840.10008.1.2.4.80", 100),
        14 => ("&transferSyntax=1.2.840.10008.1.2.4.81", 90),
        15 => ("&transferSyntax=1.2.840.10008.1.2.4.81", 70),
        16 => ("&transferSyntax=1.2.840.10008.1.2.4.81", 50),
        _ => ("&transferSyntax=*&useOrig=true", 100),
    }
}

/// Study-wide progress mapping for a per-series/image partial retrieve (IsiX `RetrievePartProgress`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetrievePartProgress {
    pub before: usize,
    pub asked: usize,
    pub whole: usize,
}

impl RetrievePartProgress {
    pub fn new(before: usize, asked: usize, whole: usize) -> Self {
        Self { before, asked, whole: whole.max(before + asked) }
    }

    pub fn parts(here: usize, asked: &[usize]) -> Vec<Self> {
        let whole = here + asked.iter().sum::<usize>();
        let mut before = here;
        asked
            .iter()
            .map(|&count| {
                let p = Self::new(before, count, whole);
                before += count;
                p
            })
            .collect()
    }

    pub fn of_whole(self, accounted: u32, finished: u32) -> Option<(usize, usize)> {
        if self.whole == 0 {
            return None;
        }
        let share = if accounted > 0 {
            f64::from(finished.min(accounted)) / f64::from(accounted)
        } else {
            0.0
        };
        let done = (self.before + (self.asked as f64 * share).floor() as usize).min(self.whole);
        Some((done, self.whole))
    }
}

/// Monotonic C-MOVE/C-GET progress bar tracker (IsiX `RetrieveProgress`).
#[derive(Debug, Clone, Default)]
pub struct RetrieveProgress {
    pub peer_counts: bool,
    pub listing_shown: bool,
    pub shown: f64,
}

impl RetrieveProgress {
    pub fn update(
        &mut self,
        counted: bool,
        mut accounted: u32,
        mut finished: u32,
        arrivals: impl FnOnce() -> Option<(u32, u32)>,
    ) -> Option<(u32, u32)> {
        if accounted > 0 {
            self.peer_counts = true;
        } else if !self.peer_counts
            && let Some((received, asked)) = arrivals()
            && received > 0
            && asked > 0
        {
            accounted = asked;
            finished = received.min(asked);
            self.listing_shown = true;
        }
        if !counted && accounted == 0 {
            return None;
        }
        let fraction = Self::fraction(accounted, finished);
        if self.listing_shown && fraction < self.shown {
            return None;
        }
        self.shown = fraction;
        Some((accounted, finished))
    }

    pub fn fraction(accounted: u32, finished: u32) -> f64 {
        if accounted > 0 { f64::from(finished) / f64::from(accounted) } else { 0.0 }
    }
}

/// Fallback scope after an IMAGE-level pass leaves instances missing (IsiX `RetrieveFallback`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetrieveFallback {
    Whole,
    Series(Vec<String>),
    Nothing,
}

/// One instance listed by a PACS IMAGE-level query (IsiX `RetrieveListedInstance`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrieveListedInstance {
    pub sop_instance_uid: String,
    pub series_instance_uid: String,
    pub sop_class_uid: Option<String>,
    pub instance_number: Option<String>,
    #[serde(default = "yes")]
    pub offered: bool,
}

fn yes() -> bool {
    true
}

/// Persistent retrieve inventory manifest (IsiX `RetrieveInventoryRecord` + `RetrieveInventory`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrieveInventoryRecord {
    pub version: u32,
    pub study_uid: String,
    pub series_uid: String,
    /// SOP Instance UID -> Series Instance UID expected from the peer.
    pub expected: BTreeMap<String, String>,
    pub inventory_confirmed: bool,
    /// SOP Instance UID -> receive count.
    #[serde(default)]
    pub received: BTreeMap<String, usize>,
    /// SOP Instance UIDs imported into the local library.
    #[serde(default)]
    pub imported: BTreeSet<String>,
    /// SOP Instance UIDs permanently failed by the peer.
    #[serde(default)]
    pub peer_failed: BTreeSet<String>,
    /// SOP Instance UIDs deferred by the peer (e.g. 0xA702 out of resources — retryable).
    #[serde(default)]
    pub peer_deferred: BTreeSet<String>,
    /// SOP Instance UIDs of SOP Classes not offered for receive.
    #[serde(default)]
    pub unoffered: BTreeSet<String>,
    /// SOP Instance UIDs rejected over HTTP/WADO.
    #[serde(default)]
    pub http_rejected: BTreeSet<String>,
    /// SOP Instance UID -> TLS untrusted server reason.
    #[serde(default)]
    pub tls_untrusted: BTreeMap<String, String>,
    /// Derived SOP Instance UID -> referenced original SOP Instance UIDs (e.g. lossy transcode).
    #[serde(default)]
    pub derived: BTreeMap<String, Vec<String>>,
    /// Peer-reported `NumberOfStudyRelatedInstances` / `NumberOfSeriesRelatedInstances`.
    #[serde(default)]
    pub reported: usize,
    pub updated_epoch_secs: u64,
}

impl RetrieveInventoryRecord {
    pub fn new(study_uid: &str, series_uid: Option<&str>) -> Self {
        Self {
            version: 1,
            study_uid: study_uid.trim().to_string(),
            series_uid: series_uid.unwrap_or("").trim().to_string(),
            expected: BTreeMap::new(),
            inventory_confirmed: false,
            received: BTreeMap::new(),
            imported: BTreeSet::new(),
            peer_failed: BTreeSet::new(),
            peer_deferred: BTreeSet::new(),
            unoffered: BTreeSet::new(),
            http_rejected: BTreeSet::new(),
            tls_untrusted: BTreeMap::new(),
            derived: BTreeMap::new(),
            reported: 0,
            updated_epoch_secs: now_epoch_secs(),
        }
    }

    pub fn record_listing(&mut self, instances: &[RetrieveListedInstance], confirmed: bool) {
        for inst in instances {
            if inst.sop_instance_uid.trim().is_empty() {
                continue;
            }
            self.expected
                .insert(inst.sop_instance_uid.clone(), inst.series_instance_uid.clone());
            if !inst.offered {
                self.unoffered.insert(inst.sop_instance_uid.clone());
            }
        }
        self.inventory_confirmed = confirmed;
        self.touch();
    }

    pub fn record_received(&mut self, sop_uid: &str) {
        let uid = sop_uid.trim().to_string();
        if uid.is_empty() {
            return;
        }
        *self.received.entry(uid.clone()).or_insert(0) += 1;
        self.tls_untrusted.remove(&uid);
        self.peer_deferred.remove(&uid);
        self.touch();
    }

    pub fn record_imported(&mut self, sop_uid: &str) {
        let uid = sop_uid.trim().to_string();
        if !uid.is_empty() {
            self.imported.insert(uid);
            self.touch();
        }
    }

    pub fn record_peer_failed(&mut self, sop_uid: &str) {
        let uid = sop_uid.trim().to_string();
        if !uid.is_empty() {
            self.peer_deferred.remove(&uid);
            self.peer_failed.insert(uid);
            self.touch();
        }
    }

    pub fn record_peer_deferred(&mut self, sop_uid: &str) {
        let uid = sop_uid.trim().to_string();
        if !uid.is_empty() && !self.peer_failed.contains(&uid) {
            self.peer_deferred.insert(uid);
            self.touch();
        }
    }

    pub fn record_derived(&mut self, derived_uid: &str, original_uids: Vec<String>) {
        if !derived_uid.trim().is_empty() {
            self.derived.insert(derived_uid.trim().to_string(), original_uids);
            self.touch();
        }
    }

    /// Expected SOP Instance UIDs that are neither received, imported, derived-satisfied,
    /// permanently peer-failed, nor unoffered.
    pub fn missing_instances(&self) -> Vec<String> {
        let derived_originals: HashSet<&str> = self
            .derived
            .values()
            .flat_map(|v| v.iter().map(String::as_str))
            .collect();
        self.expected
            .keys()
            .filter(|uid| {
                !self.received.contains_key(*uid)
                    && !self.imported.contains(*uid)
                    && !derived_originals.contains(uid.as_str())
                    && !self.peer_failed.contains(*uid)
                    && !self.unoffered.contains(*uid)
            })
            .cloned()
            .collect()
    }

    /// Decides what to ask for next after an IMAGE-level pass (IsiX `RetrieveFallback`).
    pub fn fallback_plan(&self) -> RetrieveFallback {
        if !self.inventory_confirmed || !self.series_uid.is_empty() {
            return RetrieveFallback::Whole;
        }
        let missing = self.missing_instances();
        if missing.is_empty() {
            return RetrieveFallback::Nothing;
        }
        let have_any = !self.received.is_empty() || !self.imported.is_empty() || !self.derived.is_empty();
        if !have_any {
            return RetrieveFallback::Whole;
        }
        let mut series = Vec::new();
        let mut seen = HashSet::new();
        for uid in &missing {
            if let Some(se) = self.expected.get(uid)
                && !se.is_empty()
                && seen.insert(se.clone())
            {
                series.push(se.clone());
            }
        }
        if series.is_empty() {
            RetrieveFallback::Whole
        } else {
            RetrieveFallback::Series(series)
        }
    }

    pub fn is_complete(&self) -> bool {
        if self.inventory_confirmed {
            self.missing_instances().is_empty()
        } else if self.reported > 0 {
            self.received.len().max(self.imported.len()) >= self.reported
        } else {
            !self.received.is_empty() || !self.imported.is_empty()
        }
    }

    fn touch(&mut self) {
        self.updated_epoch_secs = now_epoch_secs();
    }
}

/// On-disk JSON store for retrieve inventory manifests (IsiX `RetrieveInventoryStore`).
pub struct RetrieveInventoryStore {
    root: PathBuf,
}

impl RetrieveInventoryStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn manifest_path(&self, study_uid: &str, series_uid: Option<&str>) -> PathBuf {
        let safe = |s: &str| {
            s.chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
                .collect::<String>()
        };
        let name = match series_uid.map(str::trim).filter(|s| !s.is_empty()) {
            Some(se) => format!("{}__{}.json", safe(study_uid), safe(se)),
            None => format!("{}.json", safe(study_uid)),
        };
        self.root.join(name)
    }

    pub fn save(&self, record: &RetrieveInventoryRecord) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.root)
            .with_context(|| format!("could not create retrieve manifests dir {}", self.root.display()))?;
        let path = self.manifest_path(
            &record.study_uid,
            (!record.series_uid.is_empty()).then_some(record.series_uid.as_str()),
        );
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_vec_pretty(record)?;
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &path)?;
        Ok(path)
    }

    pub fn load(&self, study_uid: &str, series_uid: Option<&str>) -> Result<Option<RetrieveInventoryRecord>> {
        let path = self.manifest_path(study_uid, series_uid);
        if !Path::new(&path).exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        let rec = serde_json::from_slice(&bytes)?;
        Ok(Some(rec))
    }
}

/// Ported from IsiX `Modules/IsiXImaging/Sources/ViewerSeriesList/DatabaseRefreshPlan.swift`
/// (`DatabaseRefreshPlan.movieOrder`, commit `c8f06a8d`).
///
/// Refresh a 4D movie only when it has strictly grown, every proposed phase has the same
/// frame count, frames are unique across phases, and every originally displayed phase is
/// still identifiable by its frames. Preserves the operator's phase order even if newly
/// arrived files sort ahead of existing ones, appending newly completed phases at the end.
pub fn movie_order<F: Eq + std::hash::Hash>(displayed: &[Vec<F>], proposed: &[Vec<F>]) -> Option<Vec<usize>> {
    if displayed.len() <= 1 || proposed.len() < displayed.len() {
        return None;
    }
    let length = proposed.first()?.len();
    if length == 0 || !proposed.iter().all(|p| p.len() == length) {
        return None;
    }
    let displayed_total: usize = displayed.iter().map(Vec::len).sum();
    if proposed.len() * length <= displayed_total {
        return None;
    }

    let mut phase_of: std::collections::HashMap<&F, usize> = std::collections::HashMap::new();
    for (idx, frames) in proposed.iter().enumerate() {
        for frame in frames {
            if phase_of.insert(frame, idx).is_some() {
                return None;
            }
        }
    }

    let mut order = Vec::with_capacity(proposed.len());
    let mut matched = HashSet::with_capacity(displayed.len());
    for frames in displayed {
        let first = frames.first()?;
        let phase = *phase_of.get(first)?;
        if !matched.insert(phase) {
            return None;
        }
        if !frames.iter().all(|f| phase_of.remove(f) == Some(phase)) {
            return None;
        }
        order.push(phase);
    }
    for idx in 0..proposed.len() {
        if !matched.contains(&idx) {
            order.push(idx);
        }
    }
    Some(order)
}

fn now_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_or_partial_movie_update_keeps_current_movie() {
        let displayed = vec![vec![1, 2], vec![3, 4]];
        assert_eq!(movie_order(&displayed, &displayed), None);
        assert_eq!(movie_order(&displayed, &[vec![1, 2, 5], vec![3, 4]]), None);
        assert_eq!(movie_order(&displayed, &[vec![1, 2, 3, 4, 5]]), None);
        assert_eq!(movie_order(&displayed, &[vec![1, 2, 5], vec![3, 6, 7]]), None);
        assert_eq!(movie_order(&displayed, &[vec![1, 3, 5], vec![2, 4, 6]]), None);
        assert_eq!(movie_order(&displayed, &[vec![1, 2, 5], vec![3, 4, 5]]), None);
    }

    #[test]
    fn movie_growth_preserves_phase_identity_and_appends_new_times() {
        let displayed = vec![vec![3, 4], vec![1, 2]];
        assert_eq!(
            movie_order(&displayed, &[vec![1, 5, 2], vec![6, 3, 4]]),
            Some(vec![1, 0])
        );
        assert_eq!(
            movie_order(&displayed, &[vec![5, 6], vec![3, 4], vec![1, 2]]),
            Some(vec![1, 2, 0])
        );
    }

    #[test]
    fn retrieve_operations_under_way_prevents_concurrent_duplicate_on_same_node() {
        let ops = RetrieveOperationsUnderWay::new();
        assert!(ops.insert("pacs-1"));
        assert!(!ops.insert("pacs-1"));
        assert!(ops.contains("pacs-1"));
        assert_eq!(ops.running_count(), 1);
        assert!(ops.run("pacs-1", || 42).is_none());
        assert_eq!(ops.run("pacs-2", || 99), Some(99));
        assert!(!ops.contains("pacs-2"));
        assert!(ops.remove("pacs-1"));
        assert_eq!(ops.running_count(), 0);
    }

    #[test]
    fn retrieve_part_progress_and_monotonic_bar_match_isix() {
        let parts = RetrievePartProgress::parts(10, &[20, 30]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], RetrievePartProgress { before: 10, asked: 20, whole: 60 });
        assert_eq!(parts[1], RetrievePartProgress { before: 30, asked: 30, whole: 60 });
        assert_eq!(parts[0].of_whole(20, 10), Some((20, 60)));
        assert_eq!(parts[1].of_whole(30, 30), Some((60, 60)));

        let mut bar = RetrieveProgress::default();
        // Peer has not reported counts yet: use confirmed listing arrivals.
        assert_eq!(bar.update(false, 0, 0, || Some((5, 10))), Some((10, 5)));
        assert!(bar.listing_shown);
        // Peer reports lower fraction than listing already showed: never step back.
        assert_eq!(bar.update(true, 10, 2, || None), None);
        // Advancing past 0.5 updates the bar.
        assert_eq!(bar.update(true, 10, 7, || None), Some((10, 7)));
    }

    #[test]
    fn inventory_tracks_missing_derived_and_fallback_and_persists() {
        let mut inv = RetrieveInventoryRecord::new("1.2.3", None);
        inv.record_listing(
            &[
                RetrieveListedInstance { sop_instance_uid: "i1".into(), series_instance_uid: "s1".into(), sop_class_uid: None, instance_number: Some("1".into()), offered: true },
                RetrieveListedInstance { sop_instance_uid: "i2".into(), series_instance_uid: "s2".into(), sop_class_uid: None, instance_number: Some("2".into()), offered: true },
                RetrieveListedInstance { sop_instance_uid: "i3".into(), series_instance_uid: "s2".into(), sop_class_uid: None, instance_number: Some("3".into()), offered: false },
            ],
            true,
        );
        // Nothing arrived yet -> Whole fallback.
        assert_eq!(inv.fallback_plan(), RetrieveFallback::Whole);

        // Series 1 arrived -> only series 2 needs fallback (i3 is unoffered).
        inv.record_received("i1");
        assert_eq!(inv.missing_instances(), vec!["i2".to_string()]);
        assert_eq!(inv.fallback_plan(), RetrieveFallback::Series(vec!["s2".into()]));

        // Lossy transcode of i2 arrives under a new UID referencing i2 -> complete!
        inv.record_derived("i2.lossy", vec!["i2".into()]);
        assert!(inv.missing_instances().is_empty());
        assert_eq!(inv.fallback_plan(), RetrieveFallback::Nothing);
        assert!(inv.is_complete());

        let dir = tempfile::tempdir().unwrap();
        let store = RetrieveInventoryStore::new(dir.path().to_path_buf());
        store.save(&inv).unwrap();
        let loaded = store.load("1.2.3", None).unwrap().unwrap();
        assert_eq!(loaded, inv);
    }
}

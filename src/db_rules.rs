//! IsiX 6.1.5 database rules (`IsiXDatabase`):
//! - `StudyOpening`: tracks unread / not-opened studies (`is_not_opened`, manual `Mark::Opened` /
//!   `Mark::NotOpened`, cleanup-safe `last_opened`).
//! - `RecentStudies`: latest-first list of recently opened studies per library, deduplicated with
//!   configurable cap and automatic pruning of removed studies.
//! - `CopiedFilesJournal`: crash-safe batch journal of files copied into the managed library folder
//!   awaiting indexing, so interrupted imports resume cleanly on the next launch.
//! - `SamePatientStudies`: merges same-patient local studies with distant/federated list entries
//!   without duplicating distant rows.
//!
//! Ported from IsiX 6.1.5 (`StudyOpening.swift`, `RecentStudies.swift`, `CopiedFilesJournal.swift`,
//! `StudyListRules.swift`) under LGPL-3.0-or-later.

#![allow(dead_code)]

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

// ============================================================================
// StudyOpening (`StudyOpening.swift`)
// ============================================================================

/// Manual menu command for a study selection's opened state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudyOpenMark {
    Opened,
    NotOpened,
}

/// Rules deciding whether a study counts as not opened and how manual marks update timestamps.
/// Timestamps are Unix epoch seconds (`i64`).
pub struct StudyOpening;

impl StudyOpening {
    /// True when the study is unread: either opened before its newest series arrived
    /// (`date_opened < date_added`), or never opened and added at or after `counting_start`.
    pub fn is_not_opened(
        date_opened: Option<i64>,
        date_added: Option<i64>,
        counting_start: Option<i64>,
    ) -> bool {
        let Some(added) = date_added else {
            return false;
        };
        if let Some(opened) = date_opened {
            return opened < added;
        }
        let Some(start) = counting_start else {
            return false;
        };
        added >= start
    }

    /// The single contextual menu command for a selection: `Opened` if any selected study is not
    /// opened, `NotOpened` if all are opened, or `None` if nothing is selected.
    pub fn mark_for_selection(not_opened_flags: &[bool]) -> Option<StudyOpenMark> {
        if not_opened_flags.is_empty() {
            return None;
        }
        if not_opened_flags.contains(&true) {
            Some(StudyOpenMark::Opened)
        } else {
            Some(StudyOpenMark::NotOpened)
        }
    }

    /// Computes the new `date_opened` timestamp after applying `mark`.
    ///
    /// - `Opened`: `max(now, date_added)` so the study reads as opened even if the clock moved back.
    /// - `NotOpened`: `None` if that already reads as not opened; otherwise `date_added - 1` for
    ///   studies added before `counting_start` (or `None` when `date_added` is missing).
    pub fn date_opened_after(
        mark: StudyOpenMark,
        now: i64,
        date_added: Option<i64>,
        counting_start: Option<i64>,
    ) -> Option<i64> {
        match mark {
            StudyOpenMark::Opened => match date_added {
                Some(added) if added > now => Some(added),
                _ => Some(now),
            },
            StudyOpenMark::NotOpened => {
                let added = date_added?;
                if Self::is_not_opened(None, Some(added), counting_start) {
                    None
                } else {
                    Some(added - 1)
                }
            }
        }
    }

    /// Cleanup-safe last-opened timestamp: later of `study` and `series`, ignoring a synthetic
    /// pre-`date_added` study mark when no series timestamp exists.
    pub fn last_opened(
        study: Option<i64>,
        series: Option<i64>,
        date_added: Option<i64>,
    ) -> Option<i64> {
        let latest = match (study, series) {
            (Some(a), Some(b)) => a.max(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => return None,
        };
        if series.is_none()
            && let Some(added) = date_added
            && latest < added
        {
            return None;
        }
        Some(latest)
    }
}

// ============================================================================
// RecentStudies (`RecentStudies.swift`)
// ============================================================================

/// One entry in the Recent Studies list.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecentStudyEntry {
    pub study_uid: String,
    pub database: String,
    pub album: Option<String>,
}

/// Latest-first list of recently opened studies across databases (`RecentStudies.swift`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecentStudies {
    entries: Vec<RecentStudyEntry>,
}

impl RecentStudies {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn entries(&self) -> &[RecentStudyEntry] {
        &self.entries
    }

    /// Places `(study_uid, database)` first, keeping its prior album if `album` is `None`,
    /// and trims oldest entries beyond `limit`.
    pub fn add(
        &mut self,
        study_uid: impl Into<String>,
        database: impl Into<String>,
        album: Option<String>,
        limit: usize,
    ) {
        let study_uid = study_uid.into();
        let database = database.into();
        let former_album = self
            .entries
            .iter()
            .find(|e| e.study_uid == study_uid && e.database == database)
            .and_then(|e| e.album.clone());
        self.entries
            .retain(|e| !(e.study_uid == study_uid && e.database == database));
        self.entries.insert(
            0,
            RecentStudyEntry {
                study_uid,
                database,
                album: album.or(former_album),
            },
        );
        self.entries.truncate(limit);
    }

    /// Resolves entries belonging to `database` in recency order, pruning entries whose study no
    /// longer exists in `database` while keeping entries from other databases untouched.
    pub fn shown<T, F>(&mut self, database: Option<&str>, mut resolve: F) -> Vec<T>
    where
        F: FnMut(&RecentStudyEntry) -> Option<T>,
    {
        let Some(db) = database else {
            return Vec::new();
        };
        let mut shown = Vec::new();
        let mut kept = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            if entry.database != db {
                kept.push(entry);
            } else if let Some(found) = resolve(&entry) {
                kept.push(entry);
                shown.push(found);
            }
        }
        self.entries = kept;
        shown
    }

    /// Album the study was last opened from in `database`, if any.
    pub fn album_of(&self, study_uid: &str, database: Option<&str>) -> Option<&str> {
        let db = database?;
        self.entries
            .iter()
            .find(|e| e.study_uid == study_uid && e.database == db)
            .and_then(|e| e.album.as_deref())
    }
}

// ============================================================================
// CopiedFilesJournal (`CopiedFilesJournal.swift`)
// ============================================================================

static ACTIVE_RUN_ENTRIES: LazyLock<Mutex<HashSet<PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// One recorded batch file inside `COPIED.noindex`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JournalEntry {
    pub path: PathBuf,
}

/// Contents of a journal batch read back from disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalBatch {
    pub preset: String,
    pub files: Vec<PathBuf>,
}

/// Crash-safe journal of files copied into the managed library folder awaiting indexing.
#[derive(Clone, Debug)]
pub struct CopiedFilesJournal {
    pub folder: PathBuf,
    pub data_folder: PathBuf,
}

impl CopiedFilesJournal {
    pub const FOLDER_NAME: &'static str = "COPIED.noindex";
    const GROWING_EXT: &'static str = "copied";

    pub fn new(database_folder: &Path, data_folder: &Path) -> Self {
        Self {
            folder: database_folder.join(Self::FOLDER_NAME),
            data_folder: data_folder.to_path_buf(),
        }
    }

    /// Stores `file` relative to `data_folder` when inside it, so moving/renaming the library
    /// folder still resolves every file cleanly.
    pub fn kept(&self, file: &Path) -> String {
        if let Ok(rel) = file.strip_prefix(&self.data_folder) {
            return rel.to_string_lossy().into_owned();
        }
        if let (Ok(cf), Ok(cd)) = (fs::canonicalize(file), fs::canonicalize(&self.data_folder))
            && let Ok(rel) = cf.strip_prefix(&cd)
        {
            return rel.to_string_lossy().into_owned();
        }
        file.to_string_lossy().into_owned()
    }

    pub fn complete(&self, kept: &str) -> PathBuf {
        let p = Path::new(kept);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.data_folder.join(p)
        }
    }

    /// Records a batch of copied files atomically. Returns `None` if `files` is empty or write fails.
    pub fn record(&self, files: &[PathBuf], preset: &str) -> Option<JournalEntry> {
        if files.is_empty() {
            return None;
        }
        fs::create_dir_all(&self.folder).ok()?;
        let path = self.unique_batch_path();
        let mut body = String::new();
        body.push_str(&preset.replace('\n', " "));
        body.push('\n');
        for f in files {
            let name = self.kept(f).replace('\n', " ");
            body.push_str(&name);
            body.push('\n');
        }
        {
            let mut active = ACTIVE_RUN_ENTRIES.lock().ok()?;
            active.insert(path.clone());
        }
        let write_ok = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .and_then(|mut file| file.write_all(body.as_bytes()))
            .is_ok();
        if write_ok {
            Some(JournalEntry { path })
        } else {
            if let Ok(mut active) = ACTIVE_RUN_ENTRIES.lock() {
                active.remove(&path);
            }
            None
        }
    }

    /// Marks an earlier run's entry as adopted by this run so it is retried once.
    pub fn adopt(&self, entry: &JournalEntry) {
        if let Ok(mut active) = ACTIVE_RUN_ENTRIES.lock() {
            active.insert(entry.path.clone());
        }
    }

    /// Strikes out a batch once indexed or disposed of, removing `COPIED.noindex` when empty.
    pub fn clear(&self, entry: &JournalEntry) {
        let _ = fs::remove_file(&entry.path);
        if let Ok(mut active) = ACTIVE_RUN_ENTRIES.lock() {
            active.remove(&entry.path);
        }
        let _ = fs::remove_dir(&self.folder);
    }

    /// Lists batches left behind by earlier runs (excluding active ones of this process), oldest first.
    pub fn entries_left_by_earlier_runs(&self) -> Vec<JournalEntry> {
        let Ok(read_dir) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let active = ACTIVE_RUN_ENTRIES
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        let mut found: Vec<(std::time::SystemTime, PathBuf)> = read_dir
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e == Self::GROWING_EXT)
                    && !active.contains(p)
            })
            .map(|p| {
                let mtime = fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                (mtime, p)
            })
            .collect();
        found.sort_by_key(|(mtime, _)| *mtime);
        found
            .into_iter()
            .map(|(_, path)| JournalEntry { path })
            .collect()
    }

    /// Reads a batch back from disk, deduplicating paths and keeping only files that still exist.
    pub fn read(&self, entry: &JournalEntry) -> Option<JournalBatch> {
        let raw = fs::read_to_string(&entry.path).ok()?;
        let mut lines = raw.lines();
        let preset = lines.next()?.to_string();
        let mut seen = HashSet::new();
        let mut present = Vec::new();
        for line in lines {
            if line.is_empty() {
                continue;
            }
            let full = self.complete(line);
            if seen.insert(full.clone()) && full.exists() {
                present.push(full);
            }
        }
        Some(JournalBatch {
            preset,
            files: present,
        })
    }

    /// Returns files from `batch` that are not yet present in `indexed`.
    pub fn to_index(batch: &JournalBatch, indexed: &HashSet<PathBuf>) -> Vec<PathBuf> {
        batch
            .files
            .iter()
            .filter(|p| !indexed.contains(*p))
            .cloned()
            .collect()
    }

    /// A batch may be struck out only when indexing ran to completion without cancellation.
    pub const fn is_indexed(ran: bool, cancelled: bool) -> bool {
        ran && !cancelled
    }

    fn unique_batch_path(&self) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        self.folder
            .join(format!("batch_{pid}_{ts}_{n}.{}", Self::GROWING_EXT))
    }
}

// ============================================================================
// SamePatientStudies (`StudyListRules.swift`)
// ============================================================================

/// Merges a patient's local library studies with distant/federated list rows without duplicating
/// studies already represented by a distant row (`SamePatientStudies.rows`).
pub struct SamePatientStudies;

impl SamePatientStudies {
    pub fn rows<R, FPat, FDist, FFed, FUid>(
        listed: Vec<R>,
        fetched: Option<Vec<R>>,
        patient_uid: FPat,
        is_distant: FDist,
        is_federated: FFed,
        study_uid: FUid,
    ) -> Vec<R>
    where
        FPat: Fn(&R) -> Option<&str>,
        FDist: Fn(&R) -> bool,
        FFed: Fn(&R) -> bool,
        FUid: Fn(&R) -> Option<&str>,
    {
        let Some(fetched) = fetched else {
            return listed;
        };
        let kept: Vec<R> = listed
            .into_iter()
            .filter(|r| {
                is_distant(r)
                    || is_federated(r)
                    || patient_uid(r).is_none_or(|p| p.trim().is_empty())
            })
            .collect();
        let distant_uids: HashSet<String> = kept
            .iter()
            .filter(|r| is_distant(r))
            .filter_map(|r| study_uid(r).filter(|u| !u.is_empty()).map(str::to_string))
            .collect();
        let mut out: Vec<R> = if distant_uids.is_empty() {
            fetched
        } else {
            fetched
                .into_iter()
                .filter(|r| {
                    study_uid(r).is_none_or(|u| u.is_empty() || !distant_uids.contains(u))
                })
                .collect()
        };
        out.extend(kept);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn study_opening_marks_unread_and_protects_cleanup_timestamp() {
        let start = 1_000;
        // Never opened, added before counting started -> counts as opened.
        assert!(!StudyOpening::is_not_opened(None, Some(900), Some(start)));
        // Never opened, added at/after counting started -> unread.
        assert!(StudyOpening::is_not_opened(None, Some(1_000), Some(start)));
        // Opened before a newer series arrived -> unread again.
        assert!(StudyOpening::is_not_opened(
            Some(1_200),
            Some(1_300),
            Some(start)
        ));
        // Opened after latest series arrived -> opened.
        assert!(!StudyOpening::is_not_opened(
            Some(1_400),
            Some(1_300),
            Some(start)
        ));

        // Contextual menu mark.
        assert_eq!(StudyOpening::mark_for_selection(&[]), None);
        assert_eq!(
            StudyOpening::mark_for_selection(&[false, true]),
            Some(StudyOpenMark::Opened)
        );
        assert_eq!(
            StudyOpening::mark_for_selection(&[false, false]),
            Some(StudyOpenMark::NotOpened)
        );

        // Marking a pre-counting-start study as NotOpened writes date_added - 1 so it reads unread,
        // while last_opened ignores that synthetic mark when no series timestamp exists.
        let synthetic = StudyOpening::date_opened_after(
            StudyOpenMark::NotOpened,
            2_000,
            Some(900),
            Some(start),
        );
        assert_eq!(synthetic, Some(899));
        assert!(StudyOpening::is_not_opened(
            synthetic,
            Some(900),
            Some(start)
        ));
        assert_eq!(StudyOpening::last_opened(synthetic, None, Some(900)), None);
        assert_eq!(
            StudyOpening::last_opened(synthetic, Some(1_500), Some(900)),
            Some(1_500)
        );
    }

    #[test]
    fn recent_studies_orders_deduplicates_keeps_other_dbs_and_prunes_missing() {
        let mut recent = RecentStudies::new();
        recent.add("S1", "dbA", Some("Chest".into()), 3);
        recent.add("S2", "dbB", None, 3);
        recent.add("S1", "dbA", None, 3); // Moves S1 first, keeps album "Chest".
        assert_eq!(recent.entries().len(), 2);
        assert_eq!(recent.entries()[0].study_uid, "S1");
        assert_eq!(recent.album_of("S1", Some("dbA")), Some("Chest"));

        // Prunes deleted study from dbA without touching dbB's entry.
        recent.add("S3", "dbA", None, 3);
        let shown = recent.shown(Some("dbA"), |e| (e.study_uid == "S1").then_some(e.study_uid.clone()));
        assert_eq!(shown, vec!["S1".to_string()]);
        assert_eq!(recent.entries().len(), 2); // S1 (dbA) + S2 (dbB)
    }

    #[test]
    fn copied_files_journal_records_reads_deduplicates_and_clears() {
        let base = std::env::temp_dir().join(format!(
            "sekhmetx_journal_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let data = base.join("studies");
        fs::create_dir_all(&data).unwrap();
        let f1 = data.join("a.dcm");
        let f2 = data.join("b.dcm");
        fs::write(&f1, b"x").unwrap();
        fs::write(&f2, b"y").unwrap();

        let journal = CopiedFilesJournal::new(&base, &data);
        let entry = journal
            .record(&[f1.clone(), f1.clone(), f2.clone()], "default")
            .unwrap();
        // While active in this run, entries_left_by_earlier_runs skips it.
        assert!(journal.entries_left_by_earlier_runs().is_empty());

        let batch = journal.read(&entry).unwrap();
        assert_eq!(batch.preset, "default");
        assert_eq!(batch.files, vec![f1.clone(), f2.clone()]);

        let indexed: HashSet<PathBuf> = [f1.clone()].into_iter().collect();
        assert_eq!(CopiedFilesJournal::to_index(&batch, &indexed), vec![f2]);
        assert!(CopiedFilesJournal::is_indexed(true, false));
        assert!(!CopiedFilesJournal::is_indexed(true, true));

        journal.clear(&entry);
        assert!(!entry.path.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn same_patient_studies_deduplicates_distant_but_keeps_federated() {
        #[derive(Clone, Debug, PartialEq)]
        struct Row {
            uid: &'static str,
            pat: Option<&'static str>,
            distant: bool,
            federated: bool,
        }
        let listed = vec![
            Row { uid: "U1", pat: Some("P1"), distant: true, federated: false },
            Row { uid: "U2", pat: Some("P1"), distant: false, federated: true },
            Row { uid: "U3", pat: None, distant: false, federated: false },
        ];
        let fetched = vec![
            Row { uid: "U1", pat: Some("P1"), distant: false, federated: false },
            Row { uid: "U2", pat: Some("P1"), distant: false, federated: false },
            Row { uid: "U4", pat: Some("P1"), distant: false, federated: false },
        ];
        let merged = SamePatientStudies::rows(
            listed,
            Some(fetched),
            |r| r.pat,
            |r| r.distant,
            |r| r.federated,
            |r| Some(r.uid),
        );
        // Fetched U1 dropped (covered by distant U1); fetched U2 kept beside federated U2; U4 kept; U3 (no patient) kept.
        let uids: Vec<(&str, bool, bool)> = merged
            .iter()
            .map(|r| (r.uid, r.distant, r.federated))
            .collect();
        assert_eq!(
            uids,
            vec![
                ("U2", false, false),
                ("U4", false, false),
                ("U1", true, false),
                ("U2", false, true),
                ("U3", false, false),
            ]
        );
    }
}

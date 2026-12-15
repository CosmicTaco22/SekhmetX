//! The autorouting (`super::routing`, from IsiX) over SekhmetX's library and
//! PACS client: which files arrived, what the library knows about their
//! patients, and sending through `super::pacs_ops`.
//!
//! The patient is identified by Patient ID and name together (IsiX uses
//! Horos's patient UID, built from name, ID and birth date).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::pacs_ops::Listener;
use super::routing::{self, Catalog, Delivery, Order, Queue, RoutedFile, RoutedStudy, RoutingRule, SendResult};
use super::PacsNode;
use crate::dicom_index::{Index, Study};
use crate::smart_album::SmartRule;

fn patient_uid(st: &Study) -> String {
    format!("{}|{}", st.patient_id.trim(), st.patient_name.trim())
}

fn study_seconds(date: &str) -> Option<i64> {
    let (y, m, d) = crate::teaching::parse_da(date)?;
    Some(crate::teaching::days_from_civil(y, m, d) * 86_400)
}

/// A library study as the routing sees it.
pub fn routed_study(st: &Study) -> RoutedStudy {
    let mut modalities: Vec<String> = st.series.iter().map(|s| s.modality.trim().to_ascii_uppercase()).filter(|m| !m.is_empty()).collect();
    modalities.sort();
    modalities.dedup();
    RoutedStudy {
        id: st.uid.clone(),
        study_uid: (!st.uid.is_empty()).then(|| st.uid.clone()),
        patient_id: (!st.patient_id.trim().is_empty()).then(|| st.patient_id.trim().to_string()),
        patient_uid: Some(patient_uid(st)),
        patient_name: st.patient_name.clone(),
        study_name: st.description.clone(),
        modality: modalities.join("\\"),
        date: study_seconds(&st.date),
    }
}

/// Every file of a study, once each.
pub fn study_files(st: &Study, imported: bool) -> Vec<RoutedFile> {
    let study = routed_study(st);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for se in &st.series {
        for sl in &se.slices {
            if seen.insert(sl.path.clone()) {
                let p = sl.path.to_string_lossy().to_string();
                out.push(RoutedFile { id: p.clone(), path: Some(p), study: study.clone(), is_image: true, generated: false, imported });
            }
        }
    }
    out
}

/// The library's files under any of `under` (what just arrived).
pub fn arrived_files(index: &Index, under: &[PathBuf]) -> Vec<RoutedFile> {
    index
        .studies
        .iter()
        .flat_map(|st| study_files(st, true))
        .filter(|f| f.path.as_deref().is_some_and(|p| under.iter().any(|u| Path::new(p).starts_with(u))))
        .collect()
}

/// `YYYYMMDD` of `days` ago, local time.
fn days_ago(days: u32) -> String {
    let today = chrono::Local::now().date_naive();
    (today - chrono::Duration::days(i64::from(days))).format("%Y%m%d").to_string()
}

/// The library, for the routing's questions.
pub struct LibraryCatalog {
    pub index: Index,
    /// Studies with a comment (for rules that ask for one).
    pub commented: HashSet<String>,
    pub me: Listener,
}

impl LibraryCatalog {
    fn study(&self, uid: &str) -> Option<&Study> {
        self.index.studies.iter().find(|s| s.uid == uid)
    }
}

impl Catalog for LibraryCatalog {
    fn files_matching(&mut self, files: Vec<RoutedFile>, filter: &SmartRule) -> Result<Vec<RoutedFile>, String> {
        if *filter == SmartRule::default() {
            return Ok(files);
        }
        let cutoff = filter.within_days.map(days_ago);
        Ok(files
            .into_iter()
            .filter(|f| self.study(&f.study.id).is_some_and(|st| filter.matches(st, self.commented.contains(&st.uid), cutoff.as_deref())))
            .collect())
    }

    fn studies_of_patient(&mut self, patient: &str) -> Result<Vec<RoutedStudy>, String> {
        Ok(self.index.studies.iter().filter(|s| patient_uid(s) == patient).map(routed_study).collect())
    }

    fn files_of(&mut self, study: &RoutedStudy) -> Result<Vec<RoutedFile>, String> {
        Ok(self.study(&study.id).map(|s| study_files(s, false)).unwrap_or_default())
    }

    fn file_count(&mut self, study: &RoutedStudy) -> Result<i64, String> {
        Ok(self.study(&study.id).map(|s| study_files(s, false).len() as i64).unwrap_or(0))
    }

    fn remote_image_counts(&mut self, study_uid: &str, node: &PacsNode) -> Result<Vec<i64>, String> {
        super::pacs_ops::study_image_counts(node, study_uid, &self.me)
    }
}

/// Sending for the routing, with what to tell the user.
pub struct AppDelivery {
    pub nodes: Vec<PacsNode>,
    pub me: Listener,
    pub report: Box<dyn FnMut(String) + Send>,
}

impl Delivery for AppDelivery {
    fn nodes(&mut self) -> Vec<PacsNode> {
        self.nodes.clone()
    }

    fn current_files(&mut self, order: &Order) -> Vec<RoutedFile> {
        order.files.iter().filter(|f| f.path.as_deref().is_some_and(|p| Path::new(p).exists())).cloned().collect()
    }

    fn file_exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn send(&mut self, node: &PacsNode, _patient: &str, files: &[String]) -> SendResult {
        let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        match super::pacs_ops::send(node, &paths, &self.me) {
            Ok(s) if s.failed == 0 => SendResult::Sent,
            Ok(s) => SendResult::Failed(s.first_problem.unwrap_or_default()),
            Err(e) => SendResult::Failed(e),
        }
    }

    fn report_unresolved(&mut self, problem: &str) {
        (self.report)(problem.to_string());
    }

    fn report_failed(&mut self, reason: &str, node: &PacsNode) {
        (self.report)(crate::i18n::lf(
            "Routing to {node} failed: {reason}",
            "Falló el enrutamiento a {node}: {reason}",
            &[("node", &node.name), ("reason", &reason)],
        ));
    }
}

/// Apply the rules to what arrived: immediate rules now, each scheduled rule
/// by itself when its time comes; then send. Runs on background threads.
pub fn route(
    rules: Vec<RoutingRule>,
    files: Vec<RoutedFile>,
    catalog: LibraryCatalog,
    delivery: AppDelivery,
    queue: Arc<Mutex<Queue>>,
    history: PathBuf,
) {
    let catalog = Arc::new(Mutex::new(catalog));
    let delivery = Arc::new(Mutex::new(delivery));
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let run = {
        let (catalog, delivery, queue, history) = (catalog.clone(), delivery.clone(), queue.clone(), history.clone());
        move |rules: Vec<RoutingRule>, files: Vec<RoutedFile>| {
            let nodes = delivery.lock().map(|d| d.nodes.clone()).unwrap_or_default();
            let picks = match catalog.lock() {
                Ok(mut c) => routing::apply(&rules, &files, &nodes, &history, &mut *c, now()),
                Err(_) => return,
            };
            if let (Ok(mut q), Ok(mut d)) = (queue.lock(), delivery.lock()) {
                q.add_picks(picks);
                q.drain(&mut *d);
            }
        }
    };
    let seconds_of_day = {
        use chrono::Timelike;
        let t = chrono::Local::now().time();
        i64::from(t.num_seconds_from_midnight())
    };
    for rule in routing::scheduled_rules(&rules) {
        let (wait, _unreadable) = routing::delay(&rule, seconds_of_day);
        let (run, files) = (run.clone(), files.clone());
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(wait.max(0) as u64));
            run(vec![rule], files);
        });
    }
    let immediate = routing::immediate_rules(&rules);
    std::thread::spawn(move || run(immediate, files));
}

/// Try again what failed earlier, when nothing else is sending.
pub fn drain_later(queue: Arc<Mutex<Queue>>, mut delivery: AppDelivery) {
    std::thread::spawn(move || {
        if let Ok(mut q) = queue.try_lock()
            && !q.orders.is_empty()
        {
            q.drain(&mut delivery);
        }
    });
}

//! Autorouting: rules that forward incoming images to other DICOM nodes.
//!
//! Ported from IsiX `Modules/IsiXDICOMNetwork/Sources/RoutingRule.swift`,
//! `RoutingSchedule.swift`, `RoutingDestination.swift` (with
//! `RoutingProblemGate`), `RoutingSelection.swift`, `PreviousRoutingStudies.swift`
//! and `RoutingQueue.swift`, with the behaviour tests of `Tests/RoutingTests.swift`
//! (Horos's autorouting).
//!
//! Differences (see `DEVIATIONS.md`): IsiX keeps each rule as Horos's
//! `AUTOROUTINGDICTIONARY` property-list entry and reads its legacy value
//! kinds; SekhmetX stores typed rules as JSON, so the tests of those quirks
//! (text "0", rules before version 1, unreadable schedule types) are not
//! ported. The filter is a SekhmetX smart-album rule instead of a Core Data
//! predicate. The queue is drained on a background thread instead of a Swift
//! actor, one batch (one patient) at a time.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::PacsNode;
use crate::i18n::lf;

/// Which incoming files a rule looks at (IsiX `filterType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FilterType {
    /// Every image.
    #[default]
    All,
    /// Files SekhmetX made itself (reports, key-image notes, photos).
    Generated,
    /// Files received or imported.
    Imported,
}

/// When a rule sends (IsiX `scheduleType`, `delayTime`, `fromTime`, `toTime`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Schedule {
    #[default]
    Now,
    /// So many hours after the images arrive.
    AfterHours(u32),
    /// Every day between two times, `HH:MM` (a window may cross midnight).
    Window { from: String, to: String },
}

/// An autorouting rule (IsiX `RoutingRule`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutingRule {
    pub name: String,
    pub description: String,
    pub activated: bool,
    /// What the images must match (empty: everything).
    pub filter: crate::smart_album::SmartRule,
    /// The name of the node the images go to.
    pub destination: String,
    pub filter_type: FilterType,
    pub images_only: bool,
    /// How many earlier studies of the patient go with each study.
    pub previous_studies: usize,
    pub previous_modality: bool,
    pub previous_description: bool,
    /// How many times a send that failed is tried again.
    pub failure_retry: u32,
    /// Ask the node first whether it has the study already.
    pub cfind_test: bool,
    pub schedule: Schedule,
}

impl Default for RoutingRule {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            activated: true,
            filter: Default::default(),
            destination: String::new(),
            filter_type: FilterType::All,
            images_only: false,
            previous_studies: 0,
            previous_modality: false,
            previous_description: false,
            failure_retry: 2,
            cfind_test: false,
            schedule: Schedule::Now,
        }
    }
}

// ---------------------------------------------------------------- schedule

/// The rules to apply straight away, in their order (IsiX `RoutingSchedule`).
pub fn immediate_rules(rules: &[RoutingRule]) -> Vec<RoutingRule> {
    rules.iter().filter(|r| r.activated && !is_scheduled(r)).cloned().collect()
}

/// The rules that wait, in their order; each is applied by itself.
pub fn scheduled_rules(rules: &[RoutingRule]) -> Vec<RoutingRule> {
    rules.iter().filter(|r| r.activated && is_scheduled(r)).cloned().collect()
}

/// A window without both times runs now.
pub fn is_scheduled(rule: &RoutingRule) -> bool {
    match &rule.schedule {
        Schedule::Now => false,
        Schedule::AfterHours(_) => true,
        Schedule::Window { from, to } => !from.trim().is_empty() && !to.trim().is_empty(),
    }
}

const SECONDS_PER_DAY: i64 = 24 * 60 * 60;

/// `HH:MM` or `HH:MM:SS` as seconds after midnight.
pub fn seconds_of_day(text: &str) -> Option<i64> {
    let mut parts = text.trim().split(':');
    let h: i64 = parts.next()?.trim().parse().ok()?;
    let m: i64 = parts.next()?.trim().parse().ok()?;
    let s: i64 = parts.next().map(|s| s.trim().parse().ok()).unwrap_or(Some(0))?;
    ((0..24).contains(&h) && (0..60).contains(&m) && (0..60).contains(&s) && parts.next().is_none()).then_some(h * 3600 + m * 60 + s)
}

/// Seconds from `now` until the daily window is open: 0 inside it, bounds included.
pub fn delay_until_window(from: i64, to: i64, now: i64) -> i64 {
    let day = SECONDS_PER_DAY;
    let (from, to, now) = (from.rem_euclid(day), to.rem_euclid(day), now.rem_euclid(day));
    let inside = if from <= to { now >= from && now <= to } else { now >= from || now <= to };
    if inside {
        0
    } else if now < from {
        from - now
    } else {
        from - now + day
    }
}

/// The delay of a scheduled rule for images arriving at `now` (seconds after
/// midnight): seconds, and whether a window's times could not be read (then 0).
pub fn delay(rule: &RoutingRule, now_seconds_of_day: i64) -> (i64, bool) {
    match &rule.schedule {
        Schedule::AfterHours(h) => (3600 * i64::from(*h), false),
        Schedule::Window { from, to } => match (seconds_of_day(from), seconds_of_day(to)) {
            (Some(f), Some(t)) => (delay_until_window(f, t, now_seconds_of_day), false),
            _ => (0, true),
        },
        Schedule::Now => (0, false),
    }
}

// ------------------------------------------------------------- destination

/// Which node a rule's images go to, or why none (IsiX `RoutingDestination`).
#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    pub node: Option<PacsNode>,
    pub problem: Option<String>,
}

fn describe_rule(rule: &str) -> String {
    if rule.is_empty() {
        crate::i18n::l("A routing rule", "Una regla de enrutamiento").to_string()
    } else {
        lf("The routing rule \"{rule}\"", "La regla de enrutamiento \"{rule}\"", &[("rule", &rule)])
    }
}

fn address(n: &PacsNode) -> String {
    format!("{}@{}:{}", n.ae_title, n.host, n.port)
}

/// The one activated node called `name`, or why there is none.
pub fn resolve(name: &str, nodes: &[PacsNode], rule: &str) -> Destination {
    let r = describe_rule(rule);
    if name.trim().is_empty() {
        return Destination { node: None, problem: Some(lf("{rule} names no destination.", "{rule} no indica destino.", &[("rule", &r)])) };
    }
    let matching: Vec<&PacsNode> = nodes.iter().filter(|n| n.name == name).collect();
    let activated: Vec<&PacsNode> = matching.iter().copied().filter(|n| n.activated).collect();
    if activated.len() == 1 {
        return Destination { node: Some(activated[0].clone()), problem: None };
    }
    let problem = if activated.len() > 1 {
        let addresses = activated.iter().map(|n| address(n)).collect::<Vec<_>>().join(", ");
        lf(
            "{rule} is addressed to \"{name}\", and {n} DICOM nodes are called that: {addresses}. Nothing was sent, because which one is meant cannot be told from the name. Give them different names.",
            "{rule} va dirigida a \"{name}\", y {n} nodos DICOM se llaman así: {addresses}. No se envió nada, porque no se sabe cuál es por el nombre. Póngales nombres distintos.",
            &[("rule", &r), ("name", &name), ("n", &activated.len()), ("addresses", &addresses)],
        )
    } else if !matching.is_empty() {
        lf(
            "{rule} is addressed to \"{name}\", which exists but is not activated. Nothing was sent.",
            "{rule} va dirigida a \"{name}\", que existe pero no está activado. No se envió nada.",
            &[("rule", &r), ("name", &name)],
        )
    } else {
        lf(
            "{rule} is addressed to \"{name}\", and there is no DICOM node of that name. Nothing was sent: a node that was renamed or removed leaves the rules that named it pointing at nothing.",
            "{rule} va dirigida a \"{name}\", y no hay ningún nodo DICOM con ese nombre. No se envió nada: un nodo renombrado o eliminado deja sin destino a las reglas que lo nombraban.",
            &[("rule", &r), ("name", &name)],
        )
    };
    Destination { node: None, problem: Some(problem) }
}

/// The node asked whether it has a study: the first activated one of the name.
pub fn first_activated_node<'a>(name: &str, nodes: &'a [PacsNode]) -> Option<&'a PacsNode> {
    nodes.iter().find(|n| n.activated && n.name == name)
}

/// Says a problem once until it is fixed (IsiX `RoutingProblemGate`).
#[derive(Debug, Clone, Default)]
pub struct ProblemGate {
    problems: HashMap<String, String>,
}

impl ProblemGate {
    /// Whether this problem is news for the rule.
    pub fn suspend(&mut self, rule: &str, problem: &str) -> bool {
        self.problems.insert(rule.to_string(), problem.to_string()).as_deref() != Some(problem)
    }
    #[allow(dead_code)]
    pub fn problem(&self, rule: &str) -> Option<&str> {
        self.problems.get(rule).map(String::as_str)
    }
    pub fn resume(&mut self, rule: &str) {
        self.problems.remove(rule);
    }
    #[allow(dead_code)]
    pub fn resume_all(&mut self) {
        self.problems.clear();
    }
    pub fn should_report(&mut self, problem: &str, destination: &str) -> bool {
        self.suspend(&format!("destination:{destination}"), problem)
    }
    pub fn clear_problems(&mut self, destination: &str) {
        self.resume(&format!("destination:{destination}"));
    }
}

// --------------------------------------------------------------- selection

/// A study, as the routing sees it (IsiX `RoutedStudy`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct RoutedStudy {
    pub id: String,
    pub study_uid: Option<String>,
    pub patient_id: Option<String>,
    pub patient_uid: Option<String>,
    pub patient_name: String,
    pub study_name: String,
    pub modality: String,
    /// Seconds (any epoch), for ordering.
    pub date: Option<i64>,
}

/// A file, as the routing sees it (IsiX `RoutedFile`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RoutedFile {
    pub id: String,
    pub path: Option<String>,
    pub study: RoutedStudy,
    pub is_image: bool,
    pub generated: bool,
    pub imported: bool,
}

/// What the selection asks of the library and of the destination (IsiX
/// `RoutingCatalog`). An error sends nothing for the rule.
pub trait Catalog {
    fn files_matching(&mut self, files: Vec<RoutedFile>, filter: &crate::smart_album::SmartRule) -> Result<Vec<RoutedFile>, String>;
    fn studies_of_patient(&mut self, patient_uid: &str) -> Result<Vec<RoutedStudy>, String>;
    fn files_of(&mut self, study: &RoutedStudy) -> Result<Vec<RoutedFile>, String>;
    fn file_count(&mut self, study: &RoutedStudy) -> Result<i64, String>;
    /// The image counts the node reports for each study it answers with.
    fn remote_image_counts(&mut self, study_uid: &str, node: &PacsNode) -> Result<Vec<i64>, String>;
}

/// Whether `candidate` is an earlier study of `current` as the rule asks
/// (IsiX `PreviousRoutingStudies.matches`).
pub fn matches_previous(candidate: &RoutedStudy, current: &RoutedStudy, modality: bool, description: bool) -> bool {
    let (Some(date), Some(current_date)) = (candidate.date, current.date) else { return false };
    if date >= current_date {
        return false;
    }
    if modality {
        let set = |m: &str| m.trim().to_uppercase().split('\\').filter(|s| !s.is_empty()).map(str::to_string).collect::<HashSet<_>>();
        let (old, new) = (set(&candidate.modality), set(&current.modality));
        if old.is_empty() || old.is_disjoint(&new) {
            return false;
        }
    }
    if description {
        let fold = |s: &str| crate::smart_album::fold(s.trim());
        let (old, new) = (fold(&candidate.study_name), fold(&current.study_name));
        if old.is_empty() || new.is_empty() || !new.contains(&old) {
            return false;
        }
    }
    true
}

/// A prior study queued for a node is not queued for it again within this time.
pub const PREVIOUS_INTERVAL_SECONDS: i64 = 3 * 60 * 60;

/// Record that `study` is queued for `node` in the history file; false when it
/// already was within three hours, or cannot be recorded (then not queued).
pub fn reserve(study: &str, node: &PacsNode, history: &Path, now: i64) -> bool {
    if study.is_empty() || node.host.trim().is_empty() || node.ae_title.trim().is_empty() || node.port == 0 {
        return false;
    }
    let Some(parent) = history.parent() else { return false };
    if !parent.is_dir() {
        return false;
    }
    let key = match serde_json::to_string(&[study, &node.host.to_lowercase(), &node.port.to_string(), &node.ae_title]) {
        Ok(k) => k,
        Err(_) => return false,
    };
    let mut map: HashMap<String, i64> = std::fs::read_to_string(history).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    map.retain(|_, t| now - *t < PREVIOUS_INTERVAL_SECONDS);
    if map.contains_key(&key) {
        return false;
    }
    map.insert(key, now);
    serde_json::to_string(&map).ok().is_some_and(|t| std::fs::write(history, t).is_ok())
}

/// The files of one rule, for the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub rule: RoutingRule,
    pub files: Vec<RoutedFile>,
}

/// Apply each activated rule, in order; the rules that matched files.
pub fn apply(rules: &[RoutingRule], files: &[RoutedFile], nodes: &[PacsNode], history: &Path, catalog: &mut dyn Catalog, now: i64) -> Vec<Pick> {
    let mut picks = Vec::new();
    for rule in rules.iter().filter(|r| r.activated) {
        let chosen = files_for(rule, files, nodes, history, catalog, now).unwrap_or_default();
        if !chosen.is_empty() {
            picks.push(Pick { rule: rule.clone(), files: chosen });
        }
    }
    picks
}

/// The files `rule` sends of `imported` (IsiX `RoutingSelection.files`).
pub fn files_for(
    rule: &RoutingRule,
    imported: &[RoutedFile],
    nodes: &[PacsNode],
    history: &Path,
    catalog: &mut dyn Catalog,
    now: i64,
) -> Result<Vec<RoutedFile>, String> {
    let mut files: Vec<RoutedFile> = match rule.filter_type {
        FilterType::All => imported.to_vec(),
        FilterType::Generated => imported.iter().filter(|f| f.generated).cloned().collect(),
        FilterType::Imported => imported.iter().filter(|f| f.imported).cloned().collect(),
    };
    files = catalog.files_matching(files, &rule.filter)?;
    if rule.images_only {
        files.retain(|f| f.is_image);
    }
    if files.is_empty() {
        return Ok(files);
    }
    if rule.previous_studies > 0 {
        let more = previous_study_files(rule, &files, nodes, history, catalog, now)?;
        files.extend(more);
    }
    if rule.cfind_test {
        files = without_studies_already_there(files, rule, nodes, catalog)?;
    }
    Ok(files)
}

/// The most recent first, then by Study Instance UID; undated last.
fn listed_before(a: &RoutedStudy, b: &RoutedStudy) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    match (a.date, b.date) {
        (Some(l), Some(r)) if l != r => return r.cmp(&l),
        (None, Some(_)) => return Greater,
        (Some(_), None) => return Less,
        _ => {}
    }
    match (&a.study_uid, &b.study_uid) {
        (Some(l), Some(r)) => l.cmp(r),
        (None, Some(_)) => Less,
        (Some(_), None) => Greater,
        _ => Equal,
    }
}

fn previous_study_files(
    rule: &RoutingRule,
    files: &[RoutedFile],
    nodes: &[PacsNode],
    history: &Path,
    catalog: &mut dyn Catalog,
    now: i64,
) -> Result<Vec<RoutedFile>, String> {
    let node = resolve(&rule.destination, nodes, &rule.name).node;
    let mut current: Vec<RoutedStudy> = Vec::new();
    let mut current_ids = HashSet::new();
    for f in files {
        if current_ids.insert(f.study.id.clone()) {
            current.push(f.study.clone());
        }
    }
    let mut added = Vec::new();
    let mut selected = HashSet::new();
    for study in &current {
        let (Some(node), Some(patient)) = (&node, study.patient_uid.as_deref().filter(|p| !p.is_empty())) else { continue };
        let mut candidates = catalog.studies_of_patient(patient)?;
        candidates.sort_by(listed_before);
        let mut remaining = rule.previous_studies as i64;
        for prior in candidates {
            if current_ids.contains(&prior.id) || !matches_previous(&prior, study, rule.previous_modality, rule.previous_description) {
                continue;
            }
            let exhausted = remaining <= 0;
            remaining -= 1;
            if exhausted {
                break;
            }
            if !selected.insert(prior.id.clone()) {
                continue;
            }
            let mut prior_files = catalog.files_of(&prior)?;
            if rule.images_only {
                prior_files.retain(|f| f.is_image);
            }
            if !prior_files.is_empty() && reserve(prior.study_uid.as_deref().unwrap_or(""), node, history, now) {
                added.extend(prior_files);
            }
        }
    }
    Ok(added)
}

fn without_studies_already_there(files: Vec<RoutedFile>, rule: &RoutingRule, nodes: &[PacsNode], catalog: &mut dyn Catalog) -> Result<Vec<RoutedFile>, String> {
    let mut studies: Vec<(String, RoutedFile)> = Vec::new();
    let mut seen = HashSet::new();
    for f in &files {
        let Some(uid) = f.study.study_uid.clone() else {
            return Err("an image has no Study Instance UID to ask the destination for".into());
        };
        if seen.insert(uid.clone()) {
            studies.push((uid, f.clone()));
        }
    }
    let mut kept = files;
    for (uid, file) in studies {
        let Some(node) = first_activated_node(&rule.destination, nodes) else { continue };
        let counts = catalog.remote_image_counts(&uid, node)?;
        let Some(reported) = counts.last() else { continue };
        if *reported >= catalog.file_count(&file.study)? {
            kept.retain(|f| f.study.study_uid.as_deref() != Some(uid.as_str()));
        }
    }
    Ok(kept)
}

// ------------------------------------------------------------------- queue

/// One rule's files waiting to be sent (IsiX `RoutingOrder`).
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub files: Vec<RoutedFile>,
    pub destination: Option<String>,
    pub rule: Option<RoutingRule>,
    pub failure_retry: u32,
}

/// How a send ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendResult {
    Sent,
    Failed(String),
    #[allow(dead_code)]
    Cancelled,
}

/// What the queue asks of the app (IsiX `RoutingDelivery`).
pub trait Delivery {
    fn nodes(&mut self) -> Vec<PacsNode>;
    /// The order's files still in the library.
    fn current_files(&mut self, order: &Order) -> Vec<RoutedFile>;
    fn file_exists(&self, path: &str) -> bool;
    fn send(&mut self, node: &PacsNode, patient_name: &str, files: &[String]) -> SendResult;
    fn report_unresolved(&mut self, problem: &str);
    fn report_failed(&mut self, reason: &str, node: &PacsNode);
}

/// The routing queue (IsiX `RoutingQueue`).
#[derive(Debug, Default)]
pub struct Queue {
    pub orders: Vec<Order>,
    pub gate: ProblemGate,
    pub retry_pause: Duration,
}

impl Queue {
    pub fn add_picks(&mut self, picks: Vec<Pick>) {
        for p in picks {
            self.add(p.files, &p.rule);
        }
    }

    /// Queue files for a rule; files already queued for it are not added again.
    pub fn add(&mut self, files: Vec<RoutedFile>, rule: &RoutingRule) {
        if let Some(o) = self.orders.iter_mut().find(|o| o.rule.as_ref() == Some(rule)) {
            let queued: HashSet<String> = o.files.iter().filter_map(|f| f.path.clone()).collect();
            o.files.extend(files.into_iter().filter(|f| f.path.as_ref().is_none_or(|p| !queued.contains(p))));
            return;
        }
        if !files.is_empty() {
            let named = !rule.destination.trim().is_empty();
            self.orders.push(Order {
                files,
                destination: named.then(|| rule.destination.clone()),
                rule: named.then(|| rule.clone()),
                failure_retry: if named { rule.failure_retry } else { 0 },
            });
        }
    }

    /// Files sorted by patient ID (no ID first), one batch per patient;
    /// files no longer on disk are left out and counted.
    pub fn batches(files: &[RoutedFile], exists: &dyn Fn(&str) -> bool) -> (Vec<Vec<RoutedFile>>, usize) {
        let mut sorted: Vec<&RoutedFile> = files.iter().collect();
        sorted.sort_by(|a, b| a.study.patient_id.cmp(&b.study.patient_id));
        let mut batches: Vec<Vec<RoutedFile>> = Vec::new();
        let mut current: Vec<RoutedFile> = Vec::new();
        let mut previous: Option<Option<String>> = None;
        let mut missing = 0;
        for f in sorted {
            if !f.path.as_deref().is_some_and(exists) {
                missing += 1;
                continue;
            }
            let same = matches!((&previous, &f.study.patient_id), (Some(Some(p)), Some(id)) if p == id);
            if same {
                current.push(f.clone());
            } else {
                if !current.is_empty() {
                    batches.push(std::mem::take(&mut current));
                }
                current.push(f.clone());
                previous = Some(f.study.patient_id.clone());
            }
        }
        if !current.is_empty() {
            batches.push(current);
        }
        (batches, missing)
    }

    /// Send everything queued; failed batches come back while their rule allows.
    pub fn drain(&mut self, delivery: &mut dyn Delivery) {
        let taken = std::mem::take(&mut self.orders);
        if taken.is_empty() {
            return;
        }
        let nodes = delivery.nodes();
        'orders: for order in taken {
            let files = delivery.current_files(&order);
            let rule_name = order.rule.as_ref().map(|r| r.name.clone()).unwrap_or_default();
            let resolved = resolve(order.destination.as_deref().unwrap_or(""), &nodes, &rule_name);
            let Some(node) = resolved.node else {
                let problem = resolved.problem.unwrap_or_default();
                if self.gate.suspend(&rule_name, &problem) {
                    delivery.report_unresolved(&problem);
                }
                continue;
            };
            self.gate.resume(&rule_name);
            let (batches, _missing) = Self::batches(&files, &|p| delivery.file_exists(p));
            for batch in batches {
                let paths: Vec<String> = batch.iter().filter_map(|f| f.path.clone()).collect();
                let destination = address(&node);
                match delivery.send(&node, &batch[0].study.patient_name, &paths) {
                    SendResult::Sent => self.gate.clear_problems(&destination),
                    SendResult::Cancelled => break 'orders,
                    SendResult::Failed(reason) => {
                        if self.gate.should_report(&reason, &destination) {
                            delivery.report_failed(&reason, &node);
                        }
                        if !self.retry_pause.is_zero() {
                            std::thread::sleep(self.retry_pause);
                        }
                        if order.failure_retry > 0 {
                            self.orders.push(Order {
                                files: batch,
                                destination: Some(node.name.clone()),
                                rule: order.rule.clone(),
                                failure_retry: if order.rule.is_none() { 0 } else { order.failure_retry - 1 },
                            });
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
    use crate::smart_album::SmartRule;

    fn node(name: &str, port: u16, activated: bool) -> PacsNode {
        PacsNode {
            name: name.into(),
            ae_title: format!("AE{port}"),
            host: "127.0.0.1".into(),
            port,
            local_ae_title: "HERE".into(),
            use_tls: false,
            retrieve_method: Default::default(),
            activated,
            tls_settings: Default::default(),
        }
    }

    fn rule(name: &str) -> RoutingRule {
        RoutingRule { name: name.into(), destination: "PACS".into(), ..Default::default() }
    }

    #[test]
    fn each_activated_rule_is_in_exactly_one_list() {
        let w = |f: &str, t: &str| Schedule::Window { from: f.into(), to: t.into() };
        let rules = vec![
            rule("plain"),
            RoutingRule { activated: false, ..rule("off") },
            RoutingRule { schedule: Schedule::AfterHours(2), ..rule("delayed") },
            RoutingRule { schedule: w("08:00", "18:00"), ..rule("window") },
            RoutingRule { schedule: w("", ""), ..rule("windowless") },
        ];
        let names = |v: Vec<RoutingRule>| v.into_iter().map(|r| r.name).collect::<Vec<_>>();
        assert_eq!(names(immediate_rules(&rules)), ["plain", "windowless"]);
        assert_eq!(names(scheduled_rules(&rules)), ["delayed", "window"]);
    }

    #[test]
    fn the_delays_of_the_schedules() {
        let at = |h: i64| h * 3600;
        let window = |f: &str, t: &str, now| delay(&RoutingRule { schedule: Schedule::Window { from: f.into(), to: t.into() }, ..rule("w") }, now);
        assert_eq!(delay(&RoutingRule { schedule: Schedule::AfterHours(2), ..rule("d") }, at(12)), (7200, false));
        assert_eq!(window("08:00", "10:00", at(7)).0, 3600);
        assert_eq!(window("08:00", "10:00", at(9)).0, 0);
        assert_eq!(window("08:00", "10:00", at(12)).0, 72000);
        assert_eq!(window("21:00", "06:00", at(23)).0, 0);
        assert_eq!(window("21:00", "06:00", at(1)).0, 0);
        assert_eq!(window("21:00", "06:00", at(12)).0, 32400);
        assert_eq!(window("soon", "later", at(12)), (0, true));
    }

    #[test]
    fn a_rule_resolves_to_exactly_one_activated_node_or_says_why() {
        let good = resolve("PACS", &[node("PACS", 104, true), node("ARCHIVE", 105, true)], "nightly");
        assert_eq!(good.node.map(|n| n.ae_title), Some("AE104".to_string()));
        let two = resolve("PACS", &[node("PACS", 104, true), node("PACS", 11112, true)], "nightly");
        assert!(two.node.is_none());
        assert!(two.problem.unwrap().contains("2 DICOM nodes are called that: AE104@127.0.0.1:104, AE11112@127.0.0.1:11112"));
        let missing = resolve("PACS", &[node("ARCHIVE", 105, true)], "nightly").problem.unwrap();
        assert!(missing.contains("there is no DICOM node of that name") && missing.contains("\"nightly\""));
        assert!(resolve("PACS", &[node("PACS", 104, false)], "").problem.unwrap().contains("exists but is not activated"));
        assert_eq!(resolve("", &[], "").problem.as_deref(), Some("A routing rule names no destination."));
    }

    #[test]
    fn the_cfind_node_is_the_first_activated_one_of_that_name() {
        let nodes = [node("PACS", 2, false), node("PACS", 3, true), node("PACS", 4, true)];
        assert_eq!(first_activated_node("PACS", &nodes).map(|n| n.port), Some(3));
        assert!(first_activated_node("NONE", &nodes).is_none());
    }

    #[test]
    fn a_problem_is_reported_once_until_it_is_fixed() {
        let mut gate = ProblemGate::default();
        let answers = [gate.suspend("nightly", "gone"), gate.suspend("nightly", "gone"), gate.suspend("nightly", "ambiguous")];
        assert_eq!(answers, [true, false, true]);
        assert_eq!(gate.problem("nightly"), Some("ambiguous"));
        gate.resume("nightly");
        assert_eq!(gate.problem("nightly"), None);
        let down = "PACSB@127.0.0.1:11182";
        let mut answers = vec![
            gate.should_report("refused", down),
            gate.should_report("refused", down),
            gate.should_report("timed out", down),
            gate.should_report("refused", "PACSA@127.0.0.1:11181"),
        ];
        gate.clear_problems(down);
        answers.push(gate.should_report("refused", down));
        assert_eq!(answers, [true, false, true, true, true]);
        // A rule's name cannot silence a destination that shares it.
        gate.resume_all();
        gate.suspend(down, "refused");
        assert!(gate.should_report("refused", down));
    }

    fn st(id: &str, modality: &str, name: &str, date: i64) -> RoutedStudy {
        RoutedStudy { id: id.into(), modality: modality.into(), study_name: name.into(), date: Some(date), ..Default::default() }
    }

    #[test]
    fn an_earlier_study_matches_as_the_rule_asks() {
        let now = 200_000;
        let current = st("c", "CT\\MR", "CURRENT", now);
        let check = |p: &RoutedStudy, m, d| matches_previous(p, &current, m, d);
        assert!(check(&st("s", "CT", "CURRENT", now - 1), true, true));
        assert!(check(&st("s", "US", "OTHER", now - 1), false, false));
        assert!(!check(&st("s", "US", "CURRENT", now - 1), true, false));
        assert!(!check(&st("s", "CT", "OTHER", now - 1), false, true));
        assert!(!check(&st("s", "CT", "CURRENT", now), false, false));
        assert!(!check(&RoutedStudy { id: "x".into(), ..Default::default() }, false, false));
        assert!(!check(&st("s", "", "", now - 1), true, true));
    }

    #[test]
    fn a_study_is_queued_for_a_node_once_in_three_hours() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path().join("previous_routing.json");
        let now = 200_000;
        let one = PacsNode { host: "localhost".into(), ae_title: "ONE".into(), ..node("x", 11330, true) };
        assert!(reserve("study", &one, &h, now));
        assert!(!reserve("study", &one, &h, now));
        assert!(!reserve("study", &one, &h, now + 10_799));
        assert!(reserve("study", &one, &h, now + 10_800));
        let other = PacsNode { port: 11331, ..one.clone() };
        assert!(reserve("study", &other, &h, now));
        assert!(!reserve("study", &PacsNode { host: "LOCALHOST".into(), ..other.clone() }, &h, now));
        assert!(!reserve("x", &PacsNode { port: 0, ..one.clone() }, &h, now));
        assert!(!reserve("x", &one, &dir.path().join("absent/h.json"), now));
    }

    /// A stand-in library: the filter's modality is "ALL", "NONE", "BAD"
    /// (cannot be read) or a modality the file's study must have.
    #[derive(Default)]
    struct StandIn {
        studies: Vec<RoutedStudy>,
        files_of_study: HashMap<String, Vec<RoutedFile>>,
        counts: HashMap<String, i64>,
        remote: HashMap<String, Vec<i64>>,
        asked: Vec<String>,
    }

    impl Catalog for StandIn {
        fn files_matching(&mut self, files: Vec<RoutedFile>, filter: &SmartRule) -> Result<Vec<RoutedFile>, String> {
            match filter.modality.as_str() {
                "" | "ALL" => Ok(files),
                "NONE" => Ok(vec![]),
                "BAD" => Err("syntax".into()),
                m => Ok(files.into_iter().filter(|f| f.study.modality == m).collect()),
            }
        }
        fn studies_of_patient(&mut self, p: &str) -> Result<Vec<RoutedStudy>, String> {
            Ok(self.studies.iter().filter(|s| s.patient_uid.as_deref() == Some(p)).cloned().collect())
        }
        fn files_of(&mut self, s: &RoutedStudy) -> Result<Vec<RoutedFile>, String> {
            Ok(self.files_of_study.get(&s.id).cloned().unwrap_or_default())
        }
        fn file_count(&mut self, s: &RoutedStudy) -> Result<i64, String> {
            Ok(*self.counts.get(&s.id).unwrap_or(&0))
        }
        fn remote_image_counts(&mut self, uid: &str, n: &PacsNode) -> Result<Vec<i64>, String> {
            self.asked.push(format!("{uid}@{}", n.ae_title));
            Ok(self.remote.get(uid).cloned().unwrap_or_default())
        }
    }

    fn file(id: &str, study: &RoutedStudy, image: bool, generated: bool, imported: bool) -> RoutedFile {
        RoutedFile { id: id.into(), path: Some(format!("/db/{id}.dcm")), study: study.clone(), is_image: image, generated, imported }
    }

    fn ct() -> RoutedStudy {
        RoutedStudy {
            id: "ct".into(),
            study_uid: Some("1.1".into()),
            patient_id: Some("P1".into()),
            patient_uid: Some("U1".into()),
            patient_name: "Alpha".into(),
            study_name: "CHEST".into(),
            modality: "CT".into(),
            date: Some(1_000_000),
        }
    }

    fn mr() -> RoutedStudy {
        RoutedStudy {
            id: "mr".into(),
            study_uid: Some("1.2".into()),
            patient_id: Some("P2".into()),
            patient_uid: Some("U2".into()),
            patient_name: "Beta".into(),
            study_name: "HEAD".into(),
            modality: "MR".into(),
            date: Some(1_000_000),
        }
    }

    fn nodes() -> Vec<PacsNode> {
        vec![node("PACS", 11112, true), node("ARCHIVE", 104, true)]
    }

    fn with_filter(m: &str) -> RoutingRule {
        RoutingRule { filter: SmartRule { modality: m.into(), ..Default::default() }, ..rule("r") }
    }

    #[test]
    fn filters_filter_types_and_images_only() {
        let (ct, mr) = (ct(), mr());
        let files = [file("a", &ct, true, false, false), file("b", &ct, false, true, false), file("c", &mr, true, false, true), file("d", &mr, true, true, true)];
        let ids = |r: RoutingRule| match files_for(&r, &files, &nodes(), Path::new(""), &mut StandIn::default(), 0) {
            Ok(v) => v.into_iter().map(|f| f.id).collect::<Vec<_>>(),
            Err(_) => vec!["failed".into()],
        };
        assert_eq!(ids(with_filter("ALL")), ["a", "b", "c", "d"]);
        assert_eq!(ids(with_filter("CT")), ["a", "b"]);
        assert_eq!(ids(RoutingRule { images_only: true, ..with_filter("ALL") }), ["a", "c", "d"]);
        assert_eq!(ids(RoutingRule { filter_type: FilterType::Generated, ..with_filter("ALL") }), ["b", "d"]);
        assert_eq!(ids(RoutingRule { filter_type: FilterType::Imported, ..with_filter("MR") }), ["c", "d"]);
        assert_eq!(ids(with_filter("BAD")), ["failed"]);
        assert!(ids(RoutingRule { previous_studies: 2, cfind_test: true, ..with_filter("NONE") }).is_empty());
    }

    #[test]
    fn each_rule_applied_once_and_only_what_matched_is_picked() {
        let (ct, mr) = (ct(), mr());
        let files = [file("a", &ct, true, false, false), file("c", &mr, true, false, false)];
        let named = |n: &str, f: &str| RoutingRule { name: n.into(), ..with_filter(f) };
        let rules = [
            named("ct", "CT"),
            RoutingRule { activated: false, ..named("off", "ALL") },
            named("none", "NONE"),
            named("bad", "BAD"),
            RoutingRule { destination: "ARCHIVE".into(), ..named("all", "ALL") },
        ];
        let picks = apply(&rules, &files, &nodes(), Path::new(""), &mut StandIn::default(), 0);
        assert_eq!(picks.iter().map(|p| p.rule.name.as_str()).collect::<Vec<_>>(), ["ct", "all"]);
        let ids: Vec<Vec<&str>> = picks.iter().map(|p| p.files.iter().map(|f| f.id.as_str()).collect()).collect();
        assert_eq!(ids, [vec!["a"], vec!["a", "c"]]);
    }

    #[test]
    fn earlier_studies_of_the_patient_go_with_their_own_budget() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path().join("previous_routing.json");
        let ct = ct();
        let prior = |id: &str, days: i64, m: &str| RoutedStudy {
            id: id.into(),
            study_uid: Some(format!("9.{id}")),
            patient_id: Some("P1".into()),
            patient_uid: Some("U1".into()),
            study_name: "CHEST".into(),
            modality: m.into(),
            date: Some(ct.date.unwrap() - days * 86_400),
            ..Default::default()
        };
        let mut cat = StandIn::default();
        let same = RoutedStudy { id: "same".into(), study_uid: Some("9.same".into()), patient_uid: Some("U1".into()), modality: "CT".into(), date: ct.date, ..Default::default() };
        cat.studies = vec![prior("older", 30, "CT"), ct.clone(), prior("recent", 2, "CT"), prior("mri", 1, "MR"), same];
        for s in cat.studies.clone() {
            cat.files_of_study.insert(s.id.clone(), vec![file(&format!("{}-1", s.id), &s, true, false, false), file(&format!("{}-2", s.id), &s, false, false, false)]);
        }
        let current = [file("a", &ct, true, false, false)];
        let mut ids = |r: RoutingRule| files_for(&r, &current, &nodes(), &h, &mut cat, 0).unwrap().into_iter().map(|f| f.id).collect::<Vec<_>>();
        let one_ct = RoutingRule { previous_studies: 1, previous_modality: true, ..with_filter("ALL") };
        // The most recent earlier CT, with all its files; then not again within three hours.
        assert_eq!(ids(one_ct.clone()), ["a", "recent-1", "recent-2"]);
        assert_eq!(ids(one_ct), ["a"]);
        // Images only; three of any modality, the reserved one counting against the budget.
        assert_eq!(ids(RoutingRule { previous_studies: 3, images_only: true, ..with_filter("ALL") }), ["a", "mri-1", "older-1"]);
        // An unresolved destination takes no earlier study.
        assert_eq!(ids(RoutingRule { previous_studies: 3, destination: "NOWHERE".into(), ..with_filter("ALL") }), ["a"]);
    }

    #[test]
    fn a_study_the_destination_has_is_not_sent_again() {
        let (ct, mr) = (ct(), mr());
        let mut cat = StandIn {
            counts: HashMap::from([("ct".into(), 2), ("mr".into(), 3)]),
            remote: HashMap::from([("1.1".into(), vec![5, 2]), ("1.2".into(), vec![2])]),
            ..Default::default()
        };
        let files = [file("a", &ct, true, false, false), file("b", &ct, true, false, false), file("c", &mr, true, false, false)];
        let r = RoutingRule { cfind_test: true, destination: "ARCHIVE".into(), ..with_filter("ALL") };
        let picked = files_for(&r, &files, &nodes(), Path::new(""), &mut cat, 0).unwrap();
        assert_eq!(picked.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["c"]);
        assert_eq!(cat.asked.iter().cloned().collect::<HashSet<_>>(), HashSet::from(["1.1@AE104".to_string(), "1.2@AE104".to_string()]));
        // A file without a Study Instance UID fails the rule.
        let anonymous = file("x", &RoutedStudy { id: "x".into(), ..Default::default() }, true, false, false);
        assert!(files_for(&RoutingRule { cfind_test: true, ..with_filter("ALL") }, &[anonymous], &nodes(), Path::new(""), &mut cat, 0).is_err());
    }

    /// A stand-in of the app for the queue.
    #[derive(Default)]
    struct App {
        nodes: Vec<PacsNode>,
        gone: HashSet<String>,
        missing: HashSet<String>,
        failing: HashSet<String>,
        cancelling: HashSet<String>,
        sent: Vec<(String, String, Vec<String>)>,
        unresolved: Vec<String>,
        failures: Vec<String>,
    }

    impl Delivery for App {
        fn nodes(&mut self) -> Vec<PacsNode> {
            self.nodes.clone()
        }
        fn current_files(&mut self, o: &Order) -> Vec<RoutedFile> {
            o.files.iter().filter(|f| !self.gone.contains(&f.id)).cloned().collect()
        }
        fn file_exists(&self, p: &str) -> bool {
            !self.missing.contains(p)
        }
        fn send(&mut self, n: &PacsNode, patient: &str, files: &[String]) -> SendResult {
            self.sent.push((n.ae_title.clone(), patient.into(), files.to_vec()));
            if files.iter().any(|f| self.cancelling.contains(f)) {
                SendResult::Cancelled
            } else if files.iter().any(|f| self.failing.contains(f)) {
                SendResult::Failed("refused".into())
            } else {
                SendResult::Sent
            }
        }
        fn report_unresolved(&mut self, p: &str) {
            self.unresolved.push(p.into());
        }
        fn report_failed(&mut self, r: &str, n: &PacsNode) {
            self.failures.push(format!("{r} {}", n.ae_title));
        }
    }

    fn qstudy(patient: Option<&str>, name: &str) -> RoutedStudy {
        RoutedStudy { id: name.into(), study_uid: Some(format!("1.{name}")), patient_id: patient.map(str::to_string), patient_name: name.into(), study_name: name.into(), ..Default::default() }
    }

    fn qrule(name: &str, server: &str, retry: u32) -> RoutingRule {
        RoutingRule { name: name.into(), destination: server.into(), failure_retry: retry, ..Default::default() }
    }

    fn f(id: &str, s: &RoutedStudy) -> RoutedFile {
        file(id, s, true, false, false)
    }

    #[test]
    fn files_already_queued_for_the_rule_are_not_queued_again() {
        let mut q = Queue::default();
        let s = qstudy(Some("P1"), "a");
        q.add(vec![f("1", &s), f("2", &s)], &qrule("r", "PACS", 2));
        q.add(vec![f("2", &s), f("3", &s), f("3", &s)], &qrule("r", "PACS", 2));
        q.add(vec![f("1", &s)], &qrule("other", "PACS", 2));
        q.add(vec![f("4", &s)], &qrule("nameless", "", 2));
        let ids: Vec<Vec<&str>> = q.orders.iter().map(|o| o.files.iter().map(|f| f.id.as_str()).collect()).collect();
        assert_eq!(ids, [vec!["1", "2", "3", "3"], vec!["1"], vec!["4"]]);
        assert_eq!(q.orders.iter().map(|o| o.failure_retry).collect::<Vec<_>>(), [2, 2, 0]);
        assert!(q.orders[2].rule.is_none() && q.orders[2].destination.is_none());
    }

    #[test]
    fn a_drain_sends_each_patient_in_turn_and_says_what_it_left() {
        let mut app = App { nodes: vec![PacsNode { ae_title: "STORE".into(), ..node("PACS", 4242, true) }], ..Default::default() };
        app.missing.insert("/db/m.dcm".into());
        app.gone.insert("g".into());
        let mut q = Queue::default();
        let (p2, p1, anon) = (qstudy(Some("P2"), "b"), qstudy(Some("P1"), "a"), qstudy(None, "n"));
        q.add(
            vec![f("b1", &p2), f("a1", &p1), f("n1", &anon), f("m", &p1), f("n2", &anon), f("b2", &p2), f("a2", &p1), f("g", &p1)],
            &qrule("r", "PACS", 2),
        );
        q.drain(&mut app);
        let files: Vec<Vec<String>> = app.sent.iter().map(|s| s.2.clone()).collect();
        assert_eq!(files, [vec!["/db/n1.dcm"], vec!["/db/n2.dcm"], vec!["/db/a1.dcm", "/db/a2.dcm"], vec!["/db/b1.dcm", "/db/b2.dcm"]]);
        assert_eq!(app.sent.iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["n", "n", "a", "b"]);
        assert!(app.sent.iter().all(|s| s.0 == "STORE"));
        assert!(q.orders.is_empty());
    }

    #[test]
    fn a_failed_batch_is_tried_again_while_its_rule_allows() {
        let mut app = App { nodes: vec![node("PACS", 4242, true)], ..Default::default() };
        let mut q = Queue::default();
        let (p1, p2) = (qstudy(Some("P1"), "a"), qstudy(Some("P2"), "b"));
        q.add(vec![f("a1", &p1), f("b1", &p2)], &qrule("r", "PACS", 1));
        app.failing = HashSet::from(["/db/a1.dcm".to_string(), "/db/b1.dcm".to_string()]);
        q.drain(&mut app);
        // Reported once for the destination, both batches back with no try left.
        assert_eq!(app.failures, ["refused AE4242"]);
        assert_eq!(q.orders.iter().map(|o| o.files[0].id.as_str()).collect::<Vec<_>>(), ["a1", "b1"]);
        assert!(q.orders.iter().all(|o| o.failure_retry == 0 && o.destination.as_deref() == Some("PACS")));
        q.drain(&mut app);
        assert_eq!(app.failures, ["refused AE4242"]);
        assert!(q.orders.is_empty());
        // Answered: the next failure is news again.
        app.failing.clear();
        q.add(vec![f("a1", &p1)], &qrule("r", "PACS", 2));
        q.drain(&mut app);
        app.failing.insert("/db/a1.dcm".into());
        q.add(vec![f("a1", &p1)], &qrule("r", "PACS", 0));
        q.drain(&mut app);
        assert_eq!(app.failures, ["refused AE4242", "refused AE4242"]);
        assert!(q.orders.is_empty());
    }

    #[test]
    fn an_unresolved_destination_is_said_once_and_sends_nothing() {
        let mut app = App { nodes: vec![node("PACS", 1, true), node("PACS", 2, true)], ..Default::default() };
        let mut q = Queue::default();
        for _ in 0..2 {
            q.add(vec![f("a", &qstudy(Some("P1"), "a"))], &qrule("r", "PACS", 2));
            q.drain(&mut app);
        }
        assert!(app.sent.is_empty());
        assert_eq!(app.unresolved.len(), 1);
        assert!(q.gate.problem("r").unwrap().contains("2 DICOM nodes"));
    }

    #[test]
    fn cancelling_stops_the_drain() {
        let mut app = App { nodes: vec![node("PACS", 1, true)], ..Default::default() };
        let mut q = Queue::default();
        q.add(vec![f("a", &qstudy(Some("P1"), "a")), f("b", &qstudy(Some("P2"), "b"))], &qrule("r", "PACS", 2));
        q.add(vec![f("c", &qstudy(Some("P3"), "c"))], &qrule("s", "PACS", 2));
        app.cancelling.insert("/db/a.dcm".into());
        q.drain(&mut app);
        assert_eq!(app.sent.len(), 1);
        assert!(q.orders.is_empty());
    }
}

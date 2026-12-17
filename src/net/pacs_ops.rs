//! SekhmetX's PACS actions on the client ported from Ruthos (`super::rnet`)
//! and IsiX (`send_queue`, `retrieve`, `tls`): a configured node in, results
//! or a plain-language problem out — over both plain DICOM and DICOM TLS.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use super::retrieve::{RetrieveInventoryRecord, RetrieveInventoryStore, RetrieveOperationsUnderWay};
use super::rnet::{self, error::Me, scu::RetrieveMethod as Method};
use super::send_queue::{
    SendBatch, SendOptions, SendOutcome, SendQueue, SendRequest, SendRetryPolicy, SendRoute, SendTransport, SendTry,
    StorePart,
};
use super::{PacsNode, QueryFilter, RetrieveMethod, StudyQueryResult};
use crate::i18n::{l, lf};

pub use super::rnet::{CommitOutcome, SeriesResult, WorkItem, WorklistQuery};

static SEND_QUEUE: LazyLock<SendQueue> = LazyLock::new(SendQueue::new);
static ACTIVE_RETRIEVES: LazyLock<RetrieveOperationsUnderWay> = LazyLock::new(RetrieveOperationsUnderWay::new);

fn node_of(n: &PacsNode) -> rnet::Node {
    rnet::Node {
        host: n.host.trim().to_string(),
        port: n.port,
        ae_title: n.ae_title.trim().to_string(),
        tls: n.effective_tls(),
    }
}

fn node_key(n: &PacsNode) -> String {
    format!("{}:{}:{}", n.host.trim().to_ascii_lowercase(), n.port, n.ae_title.trim())
}

/// This computer as the PACS must know it: our AE title, address and the
/// listener's port.
fn me_of(n: &PacsNode, listener_port: u16, listener_on: bool) -> Me {
    Me {
        ae_title: n.local_ae_title.trim().to_string(),
        port: listener_port,
        address: rnet::error::local_address()
            .unwrap_or_else(|| l("this computer's address", "la dirección de este equipo").to_string()),
        listener_on,
    }
}

fn words(e: &rnet::error::NetError, n: &PacsNode, me: &Me) -> String {
    let p = rnet::explain(e, &node_of(n), me);
    if p.fix.is_empty() { p.summary } else { format!("{} {}", p.summary, p.fix) }
}

/// Where this computer can be reached, for the PACS administrator.
#[derive(Debug, Clone, Copy)]
pub struct Listener {
    pub port: u16,
    pub on: bool,
}

/// The echo test (plain or TLS); returns the round trip in milliseconds.
pub fn echo(n: &PacsNode, me: &Listener) -> Result<u128, String> {
    let me = me_of(n, me.port, me.on);
    rnet::echo(&node_of(n), &me.ae_title)
        .map(|d| d.as_millis())
        .map_err(|e| words(&e, n, &me))
}

/// Studies matching the filter (plain or TLS).
pub fn find_studies(n: &PacsNode, filter: &QueryFilter, me: &Listener) -> Result<Vec<StudyQueryResult>, String> {
    let me = me_of(n, me.port, me.on);
    let patient = if filter.patient_name.trim().is_empty() {
        filter.patient_id.clone()
    } else {
        filter.patient_name.clone()
    };
    let q = rnet::StudyQuery {
        patient: patient.trim().trim_matches('*').to_string(),
        accession: filter.accession_number.trim().to_string(),
        study_date: filter.study_date.trim().to_string(),
        modality: filter.modality.trim().to_ascii_uppercase(),
        ..Default::default()
    };
    let found = rnet::find_studies(&node_of(n), &me.ae_title, &q, &AtomicBool::new(false))
        .map_err(|e| words(&e, n, &me))?;
    Ok(found
        .into_iter()
        .map(|s| StudyQueryResult {
            study_uid: s.study_uid,
            patient_name: s.patient_name.replace('^', " ").trim().to_string(),
            patient_id: s.patient_id,
            study_date: s.study_date,
            modalities: s.modalities,
            description: s.description,
            accession_number: s.accession,
            num_series: s.series.unwrap_or(0),
            num_instances: s.instances.unwrap_or(0),
        })
        .collect())
}

/// The series of one study (plain or TLS).
pub fn find_series(n: &PacsNode, study_uid: &str, me: &Listener) -> Result<Vec<SeriesResult>, String> {
    let me = me_of(n, me.port, me.on);
    rnet::find_series(&node_of(n), &me.ae_title, study_uid, &AtomicBool::new(false))
        .map_err(|e| words(&e, n, &me))
}

/// What a retrieval did.
pub struct Retrieved {
    /// "C-GET" or "C-MOVE".
    pub method: &'static str,
    /// Files C-GET wrote (C-MOVE's arrive through the listener).
    pub files: Vec<PathBuf>,
    pub completed: u32,
    pub failed: u32,
}

/// Bring a study, or one of its series, here: by C-GET into `out_dir`, or by
/// C-MOVE to our listener, as the node is set (automatic: C-GET when the
/// PACS offers it, else C-MOVE), guarded against duplicate concurrent retrieves
/// on the same node and recorded in the retrieve inventory store.
pub fn retrieve(
    n: &PacsNode,
    study_uid: &str,
    series_uid: Option<&str>,
    out_dir: &Path,
    me: &Listener,
) -> Result<Retrieved, String> {
    let key = node_key(n);
    let result = ACTIVE_RETRIEVES.run(&key, || {
        let me = me_of(n, me.port, me.on);
        let method = match n.retrieve_method {
            RetrieveMethod::Auto => Method::Auto,
            RetrieveMethod::CGet => Method::Get,
            RetrieveMethod::CMove => Method::Move,
        };
        let never = AtomicBool::new(false);
        let (node, ae) = (node_of(n), me.ae_title.clone());
        let out = match series_uid {
            Some(se) => rnet::retrieve_series(&node, &ae, study_uid, se, method, out_dir, &|_| {}, &never),
            None => rnet::retrieve_study(&node, &ae, study_uid, method, out_dir, &|_| {}, &never),
        }
        .map_err(|e| words(&e, n, &me))?;

        // Persist a lightweight retrieve inventory manifest alongside app data.
        let store = RetrieveInventoryStore::new(crate::crash_log::app_data_dir().join("retrieve_manifests"));
        let mut inv = store
            .load(study_uid, series_uid)
            .ok()
            .flatten()
            .unwrap_or_else(|| RetrieveInventoryRecord::new(study_uid, series_uid));
        inv.reported = inv.reported.max((out.progress.completed + out.progress.failed) as usize);
        for file in &out.files {
            if let Some(stem) = file.file_stem().and_then(|s| s.to_str()) {
                inv.record_received(stem);
            }
        }
        let _ = store.save(&inv);

        Ok(Retrieved {
            method: if out.method == Method::Move { "C-MOVE" } else { "C-GET" },
            completed: out.progress.completed,
            failed: out.progress.failed,
            files: out.files,
        })
    });
    match result {
        Some(res) => res,
        None => Err(l(
            "A retrieve from this PACS node is already running.",
            "Ya hay una recuperación en curso desde este nodo PACS.",
        )
        .to_string()),
    }
}

/// What a send did, and what the PACS took (for storage commitment).
pub struct Sent {
    pub sent: usize,
    pub failed: usize,
    pub warned: usize,
    pub first_problem: Option<String>,
    pub stored: Vec<(String, String)>,
}

/// Send files once; compressed images the PACS does not accept are converted.
pub fn send(n: &PacsNode, files: &[PathBuf], me: &Listener) -> Result<Sent, String> {
    send_with_retry(n, files, me, SendRetryPolicy::Never, &AtomicBool::new(false))
}

struct RnetSendTransport {
    me: Me,
}

impl SendTransport for RnetSendTransport {
    fn try_store(&self, part: &StorePart, cancel: &AtomicBool) -> SendTry {
        let ae = part
            .calling_ae_title
            .as_deref()
            .unwrap_or(self.me.ae_title.as_str());
        match rnet::send_files(&node_of(&part.destination), ae, &part.files, &|_, _| {}, cancel) {
            Ok(out) => {
                if out.failed.is_empty() {
                    SendTry::sent(out.stored)
                } else {
                    let unsent: Vec<PathBuf> = out.failed.iter().map(|(p, _)| p.clone()).collect();
                    let first = out
                        .failed
                        .first()
                        .map(|(p, why)| format!("{}: {why}", p.file_name().unwrap_or_default().to_string_lossy()));
                    SendTry { outcome: SendOutcome::Failed, unsent, stored: out.stored, report: first }
                }
            }
            Err(rnet::error::NetError::Cancelled) => SendTry::cancelled(),
            Err(e) => SendTry::failed(part.files.clone(), Some(words(&e, &part.destination, &self.me))),
        }
    }
}

/// Sends files through the retryable send queue (`DICOMSendQueue`), retrying
/// only files that did not arrive according to `retry`.
pub fn send_with_retry(
    n: &PacsNode,
    files: &[PathBuf],
    me: &Listener,
    retry: SendRetryPolicy,
    cancel: &AtomicBool,
) -> Result<Sent, String> {
    let me_info = me_of(n, me.port, me.on);
    let req = SendRequest {
        destination: n.clone(),
        batches: vec![SendBatch { patient_name: None, files: files.to_vec() }],
        route: SendRoute::CStore,
        options: SendOptions {
            calling_ae_title: Some(me_info.ae_title.clone()),
            associations_per_batch: 1,
            most_concurrent_sends: 4,
            retry,
        },
    };
    let transport = RnetSendTransport { me: me_info };
    let report = SEND_QUEUE.send(req, &transport, cancel);
    if report.outcome == SendOutcome::Failed && report.sent_files == 0 {
        return Err(report
            .errors
            .into_iter()
            .next()
            .unwrap_or_else(|| l("Send failed.", "Error al enviar.").to_string()));
    }
    Ok(Sent {
        sent: report.sent_files,
        failed: report.unsent_files.len(),
        warned: 0,
        first_problem: report.errors.into_iter().next(),
        stored: report.stored,
    })
}

/// Number of DICOM sends currently queued or running in this process.
#[allow(dead_code)]
pub fn pending_sends() -> usize {
    SEND_QUEUE.pending_sends()
}

/// Ask the PACS to confirm it holds what was sent (plain or TLS); the answer in words.
pub fn commit(n: &PacsNode, stored: &[(String, String)], me: &Listener) -> Result<String, String> {
    let me = me_of(n, me.port, me.on);
    let uid = crate::sr_write::new_uid();
    match rnet::request_commitment(&node_of(n), &me.ae_title, &uid, stored, Duration::from_secs(10))
        .map_err(|e| words(&e, n, &me))?
    {
        CommitOutcome::Answered(c) if c.failed.is_empty() => Ok(lf(
            "The PACS confirms it holds all {n} images sent.",
            "El PACS confirma que guarda las {n} imágenes enviadas.",
            &[("n", &c.committed.len())],
        )),
        CommitOutcome::Answered(c) => Ok(lf(
            "The PACS holds {n} of the images sent and not {f}: send those again.",
            "El PACS guarda {n} de las imágenes enviadas y no {f}: vuelva a enviarlas.",
            &[("n", &c.committed.len()), ("f", &c.failed.len())],
        )),
        CommitOutcome::Later(_) => Ok(l(
            "The PACS took the request and will confirm later, to this computer's receiver.",
            "El PACS aceptó la solicitud y confirmará más tarde, al receptor de este equipo.",
        )
        .to_string()),
    }
}

/// The number of images the node reports for each study it answers with
/// when asked for `study_uid` (for routing's "ask first"), over plain or TLS.
pub fn study_image_counts(n: &PacsNode, study_uid: &str, me: &Listener) -> Result<Vec<i64>, String> {
    let me = me_of(n, me.port, me.on);
    let q = rnet::StudyQuery { study_uid: study_uid.to_string(), ..Default::default() };
    let found = rnet::find_studies(&node_of(n), &me.ae_title, &q, &AtomicBool::new(false))
        .map_err(|e| words(&e, n, &me))?;
    Ok(found
        .iter()
        .filter(|s| s.study_uid == study_uid)
        .map(|s| i64::from(s.instances.unwrap_or(0)))
        .collect())
}

/// The modality worklist: scheduled procedures (plain or TLS).
pub fn worklist(n: &PacsNode, q: &WorklistQuery, me: &Listener) -> Result<Vec<WorkItem>, String> {
    let me = me_of(n, me.port, me.on);
    rnet::find_worklist(&node_of(n), &me.ae_title, q, &AtomicBool::new(false)).map_err(|e| words(&e, n, &me))
}

/// Builds an SCP `rustls::ServerConfig` from `TlsListenerSettings` when enabled.
pub fn build_scp_tls(settings: &super::tls::TlsListenerSettings) -> Result<Option<Arc<rustls::ServerConfig>>, String> {
    if !settings.enabled {
        return Ok(None);
    }
    super::tls::build_server_config(settings)
        .map(Some)
        .map_err(|e| format!("{e:#}"))
}

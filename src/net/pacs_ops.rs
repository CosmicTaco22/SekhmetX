//! SekhmetX's PACS actions on the client ported from Ruthos (`super::rnet`):
//! a configured node in, results or a plain-language problem out.
//!
//! Nodes set to TLS keep SekhmetX's own client (`super::dimse`), which has
//! TLS; the Ruthos client speaks plain DICOM, so C-GET, series lists,
//! worklist and storage commitment are offered on plain nodes only.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::rnet::{self, error::Me, scu::RetrieveMethod as Method};
use super::{PacsNode, QueryFilter, RetrieveMethod, StudyQueryResult};
use crate::i18n::{l, lf};

pub use super::rnet::{CommitOutcome, SeriesResult, WorkItem, WorklistQuery};

fn node_of(n: &PacsNode) -> rnet::Node {
    rnet::Node { host: n.host.trim().to_string(), port: n.port, ae_title: n.ae_title.trim().to_string() }
}

/// This computer as the PACS must know it: our AE title, address and the
/// listener's port.
fn me_of(n: &PacsNode, listener_port: u16, listener_on: bool) -> Me {
    Me {
        ae_title: n.local_ae_title.trim().to_string(),
        port: listener_port,
        address: rnet::error::local_address().unwrap_or_else(|| l("this computer's address", "la dirección de este equipo").to_string()),
        listener_on,
    }
}

fn words(e: &rnet::error::NetError, n: &PacsNode, me: &Me) -> String {
    let p = rnet::explain(e, &node_of(n), me);
    if p.fix.is_empty() { p.summary } else { format!("{} {}", p.summary, p.fix) }
}

fn tls_only(n: &PacsNode) -> Result<(), String> {
    if n.use_tls {
        Err(l(
            "This is not available yet for nodes that use TLS.",
            "Esto aún no está disponible para nodos que usan TLS.",
        )
        .to_string())
    } else {
        Ok(())
    }
}

/// Where this computer can be reached, for the PACS administrator.
#[derive(Debug, Clone, Copy)]
pub struct Listener {
    pub port: u16,
    pub on: bool,
}

/// The echo test; the round trip in milliseconds.
pub fn echo(n: &PacsNode, me: &Listener) -> Result<u128, String> {
    if n.use_tls {
        return super::dimse::c_echo(n).map_err(|e| format!("{e:#}"));
    }
    let me = me_of(n, me.port, me.on);
    rnet::echo(&node_of(n), &me.ae_title).map(|d| d.as_millis()).map_err(|e| words(&e, n, &me))
}

/// Studies matching the filter.
pub fn find_studies(n: &PacsNode, filter: &QueryFilter, me: &Listener) -> Result<Vec<StudyQueryResult>, String> {
    if n.use_tls {
        return super::dimse::c_find_studies(n, filter).map_err(|e| format!("{e:#}"));
    }
    let me = me_of(n, me.port, me.on);
    let patient = if filter.patient_name.trim().is_empty() { filter.patient_id.clone() } else { filter.patient_name.clone() };
    let q = rnet::StudyQuery {
        patient: patient.trim().trim_matches('*').to_string(),
        accession: filter.accession_number.trim().to_string(),
        study_date: filter.study_date.trim().to_string(),
        modality: filter.modality.trim().to_ascii_uppercase(),
        ..Default::default()
    };
    let found = rnet::find_studies(&node_of(n), &me.ae_title, &q, &AtomicBool::new(false)).map_err(|e| words(&e, n, &me))?;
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

/// The series of one study.
pub fn find_series(n: &PacsNode, study_uid: &str, me: &Listener) -> Result<Vec<SeriesResult>, String> {
    tls_only(n)?;
    let me = me_of(n, me.port, me.on);
    rnet::find_series(&node_of(n), &me.ae_title, study_uid, &AtomicBool::new(false)).map_err(|e| words(&e, n, &me))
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
/// PACS offers it, else C-MOVE).
pub fn retrieve(n: &PacsNode, study_uid: &str, series_uid: Option<&str>, out_dir: &Path, me: &Listener) -> Result<Retrieved, String> {
    if n.use_tls {
        let status = super::dimse::c_move_study(n, study_uid, n.local_ae_title.trim()).map_err(|e| format!("{e:#}"))?;
        return Ok(Retrieved { method: "C-MOVE", files: Vec::new(), completed: u32::from(status == 0), failed: 0 });
    }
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
    Ok(Retrieved {
        method: if out.method == Method::Move { "C-MOVE" } else { "C-GET" },
        completed: out.progress.completed,
        failed: out.progress.failed,
        files: out.files,
    })
}

/// What a send did, and what the PACS took (for storage commitment).
pub struct Sent {
    pub sent: usize,
    pub failed: usize,
    pub warned: usize,
    pub first_problem: Option<String>,
    pub stored: Vec<(String, String)>,
}

/// Send files; compressed images the PACS does not accept are converted.
pub fn send(n: &PacsNode, files: &[PathBuf], me: &Listener) -> Result<Sent, String> {
    if n.use_tls {
        let sent = super::dimse::c_store_files(n, files).map_err(|e| format!("{e:#}"))?;
        return Ok(Sent { sent, failed: 0, warned: 0, first_problem: None, stored: Vec::new() });
    }
    let me = me_of(n, me.port, me.on);
    let out = rnet::send_files(&node_of(n), &me.ae_title, files, &|_, _| {}, &AtomicBool::new(false)).map_err(|e| words(&e, n, &me))?;
    Ok(Sent {
        sent: out.sent,
        failed: out.failed.len(),
        warned: out.warned.len(),
        first_problem: out.failed.first().map(|(p, why)| format!("{}: {why}", p.file_name().unwrap_or_default().to_string_lossy())),
        stored: out.stored,
    })
}

/// Ask the PACS to confirm it holds what was sent; the answer in words.
pub fn commit(n: &PacsNode, stored: &[(String, String)], me: &Listener) -> Result<String, String> {
    tls_only(n)?;
    let me = me_of(n, me.port, me.on);
    let uid = crate::sr_write::new_uid();
    match rnet::request_commitment(&node_of(n), &me.ae_title, &uid, stored, Duration::from_secs(10)).map_err(|e| words(&e, n, &me))? {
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
/// when asked for `study_uid` (for routing's "ask first"); none over TLS.
pub fn study_image_counts(n: &PacsNode, study_uid: &str, me: &Listener) -> Result<Vec<i64>, String> {
    if n.use_tls {
        return Ok(Vec::new());
    }
    let me = me_of(n, me.port, me.on);
    let q = rnet::StudyQuery { study_uid: study_uid.to_string(), ..Default::default() };
    let found = rnet::find_studies(&node_of(n), &me.ae_title, &q, &AtomicBool::new(false)).map_err(|e| words(&e, n, &me))?;
    Ok(found.iter().filter(|s| s.study_uid == study_uid).map(|s| i64::from(s.instances.unwrap_or(0))).collect())
}

/// The modality worklist: scheduled procedures.
pub fn worklist(n: &PacsNode, q: &WorklistQuery, me: &Listener) -> Result<Vec<WorkItem>, String> {
    tls_only(n)?;
    let me = me_of(n, me.port, me.on);
    rnet::find_worklist(&node_of(n), &me.ae_title, q, &AtomicBool::new(false)).map_err(|e| words(&e, n, &me))
}

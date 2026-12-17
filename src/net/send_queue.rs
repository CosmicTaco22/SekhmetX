// SPDX-License-Identifier: LGPL-3.0-or-later
//! Retryable DICOM send queue, request batching, and retry policy.
//!
//! Ported from IsiX `DICOMSendRetry.swift`, `DICOMSendRequest.swift`,
//! `DICOMSendSelection.swift`, and `DICOMSendQueue.swift`:
//! - Per-patient batches sent sequentially; each batch may split across
//!   `associations_per_batch` parallel associations.
//! - Failed sends retry only the files that did not arrive, releasing their
//!   concurrency slot while waiting (`RETRY_INTERVAL_SECS = 30.0`), and report
//!   errors once on the final attempt.

#![allow(dead_code)]
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use serde::{Deserialize, Serialize};

use super::PacsNode;

/// Seconds between a failed send attempt and the next retry (IsiX `DICOMSendRetry.interval`).
pub const RETRY_INTERVAL_SECS: f64 = 30.0;

/// What a send does with files that did not arrive (IsiX `DICOMSendRetry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SendRetryPolicy {
    Never = 0,
    #[default]
    FiveTimes = 1,
    ForOneHour = 2,
    ForTwelveHours = 3,
}

impl SendRetryPolicy {
    /// Parses a stored preference code; unknown values default to `FiveTimes`.
    pub fn from_preference(raw: i32) -> Self {
        match raw {
            0 => Self::Never,
            1 => Self::FiveTimes,
            2 => Self::ForOneHour,
            3 => Self::ForTwelveHours,
            _ => Self::FiveTimes,
        }
    }

    pub fn most_retries(self) -> Option<usize> {
        (self == Self::FiveTimes).then_some(5)
    }

    pub fn period_secs(self) -> Option<f64> {
        match self {
            Self::ForOneHour => Some(3600.0),
            Self::ForTwelveHours => Some(12.0 * 3600.0),
            Self::Never | Self::FiveTimes => None,
        }
    }

    /// Whether another try is permitted after `tries` attempts, given `first_failure`
    /// and `now` (in seconds), when the next attempt starts `RETRY_INTERVAL_SECS` after `now`.
    pub fn allows_another_try(self, tries: usize, first_failure: f64, now: f64) -> bool {
        match self {
            Self::Never => false,
            Self::FiveTimes => tries.saturating_sub(1) < self.most_retries().unwrap_or(0),
            Self::ForOneHour | Self::ForTwelveHours => {
                now + RETRY_INTERVAL_SECS - first_failure <= self.period_secs().unwrap_or(0.0)
            }
        }
    }
}

/// Deduplicates paths while preserving first-seen order (IsiX `DICOMSendSelection.unique`).
pub fn unique_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::with_capacity(paths.len());
    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        if seen.insert(p.clone()) {
            out.push(p.clone());
        }
    }
    out
}

/// Files of one patient, sent sequentially before the next batch (IsiX `DICOMSendRequest.Batch`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendBatch {
    pub patient_name: Option<String>,
    pub files: Vec<PathBuf>,
}

/// How a send reaches its destination (IsiX `DICOMSendRoute`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SendRoute {
    #[default]
    CStore,
    DicomWeb,
}

/// Send execution options (IsiX `DICOMSendOptions`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendOptions {
    pub calling_ae_title: Option<String>,
    pub associations_per_batch: u32,
    pub most_concurrent_sends: usize,
    pub retry: SendRetryPolicy,
}

impl Default for SendOptions {
    fn default() -> Self {
        Self {
            calling_ae_title: None,
            associations_per_batch: 1,
            most_concurrent_sends: 4,
            retry: SendRetryPolicy::Never,
        }
    }
}

impl SendOptions {
    /// Clamps requested associations per batch to `[1, maximum]` (IsiX `associationsPerBatch`).
    pub fn associations_per_batch(requested: i32, maximum: i32) -> u32 {
        let mut associations = requested as u32;
        if (associations as i64) > i64::from(maximum) {
            associations = maximum as u32;
        }
        if associations == 0 { 1 } else { associations }
    }
}

/// One association's slice of a batch (IsiX `DICOMStorePart`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorePart {
    pub destination: PacsNode,
    pub files: Vec<PathBuf>,
    pub calling_ae_title: Option<String>,
    pub patient_name: Option<String>,
}

/// One queued DICOM send (IsiX `DICOMSendRequest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendRequest {
    pub destination: PacsNode,
    pub batches: Vec<SendBatch>,
    pub route: SendRoute,
    pub options: SendOptions,
}

impl SendRequest {
    pub fn file_count(&self) -> usize {
        self.batches.iter().map(|b| b.files.len()).sum()
    }

    pub fn all_files(&self) -> Vec<PathBuf> {
        let flat: Vec<PathBuf> = self.batches.iter().flat_map(|b| b.files.iter().cloned()).collect();
        unique_paths(&flat)
    }

    /// Returns a copy keeping only `files`, preserving batch order and dropping empty batches.
    pub fn keeping(&self, files: &[PathBuf]) -> Self {
        let kept: HashSet<&PathBuf> = files.iter().collect();
        let mut copy = self.clone();
        copy.batches = self
            .batches
            .iter()
            .filter_map(|batch| {
                let remaining: Vec<PathBuf> = batch.files.iter().filter(|f| kept.contains(f)).cloned().collect();
                if remaining.is_empty() {
                    None
                } else {
                    Some(SendBatch { patient_name: batch.patient_name.clone(), files: remaining })
                }
            })
            .collect();
        copy
    }

    /// Splits a batch across `options.associations_per_batch` parts in order (IsiX `parts(of:)`).
    pub fn parts(&self, batch: &SendBatch) -> Vec<StorePart> {
        let count = batch.files.len();
        if count == 0 {
            return Vec::new();
        }
        let associations = self.options.associations_per_batch.max(1) as usize;
        let length = count.div_ceil(associations);
        let mut parts = Vec::new();
        let mut location = 0usize;
        while location < count {
            let mut part_len = length;
            if parts.len() + 1 == associations || location + part_len > count {
                part_len = count - location;
            }
            if part_len > 0 {
                parts.push(StorePart {
                    destination: self.destination.clone(),
                    files: batch.files[location..location + part_len].to_vec(),
                    calling_ae_title: self.options.calling_ae_title.clone(),
                    patient_name: batch.patient_name.clone(),
                });
                location += part_len;
            }
        }
        parts
    }
}

/// How a send or association attempt ended (IsiX `DICOMSendOutcome`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Sent,
    Failed,
    Cancelled,
}

/// Result of one attempt of a part or DICOMweb send (IsiX `DICOMSendTry`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendTry {
    pub outcome: SendOutcome,
    /// Files that did not arrive and should be retried, in original order.
    pub unsent: Vec<PathBuf>,
    /// Files accepted by the PACS `(sop_class_uid, sop_instance_uid)`.
    pub stored: Vec<(String, String)>,
    /// Error message withheld until no further retries will occur.
    pub report: Option<String>,
}

impl SendTry {
    pub fn sent(stored: Vec<(String, String)>) -> Self {
        Self { outcome: SendOutcome::Sent, unsent: Vec::new(), stored, report: None }
    }

    pub fn failed(unsent: Vec<PathBuf>, report: Option<String>) -> Self {
        Self { outcome: SendOutcome::Failed, unsent, stored: Vec::new(), report }
    }

    pub fn cancelled() -> Self {
        Self { outcome: SendOutcome::Cancelled, unsent: Vec::new(), stored: Vec::new(), report: None }
    }
}

/// Summary returned once the retryable send queue finishes a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendReport {
    pub outcome: SendOutcome,
    pub attempts: usize,
    pub sent_files: usize,
    pub unsent_files: Vec<PathBuf>,
    pub stored: Vec<(String, String)>,
    pub errors: Vec<String>,
}

/// Transport abstraction so the send queue can run over `rnet`, DICOMweb, or test fakes.
pub trait SendTransport: Send + Sync {
    fn try_store(&self, part: &StorePart, cancel: &AtomicBool) -> SendTry;
    fn try_send_dicomweb(&self, request: &SendRequest, cancel: &AtomicBool) -> SendTry {
        if cancel.load(Ordering::Relaxed) {
            return SendTry::cancelled();
        }
        SendTry::failed(request.all_files(), Some("DICOMweb transport not implemented".into()))
    }
    /// Waits before retry `attempt` (2, 3, …); returns `false` if cancelled while waiting.
    fn wait_before_try(&self, _attempt: usize, _request: &SendRequest, seconds: f64, cancel: &AtomicBool) -> bool {
        let steps = ((seconds * 10.0).ceil() as usize).max(1);
        for _ in 0..steps {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        !cancel.load(Ordering::Relaxed)
    }
}

/// Concurrency-limited, retryable DICOM send queue (IsiX `DICOMSendQueue`).
pub struct SendQueue {
    state: Mutex<usize>,
    cond: Condvar,
    pending: AtomicUsize,
    now_fn: Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl Default for SendQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl SendQueue {
    pub fn new() -> Self {
        Self::with_clock(Arc::new(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0)
        }))
    }

    pub fn with_clock(now_fn: Arc<dyn Fn() -> f64 + Send + Sync>) -> Self {
        Self { state: Mutex::new(0), cond: Condvar::new(), pending: AtomicUsize::new(0), now_fn }
    }

    pub fn pending_sends(&self) -> usize {
        self.pending.load(Ordering::Relaxed)
    }

    fn take_slot(&self, max_concurrent: usize) {
        let limit = max_concurrent.max(1);
        let mut running = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while *running > 0 && *running >= limit {
            running = self.cond.wait(running).unwrap_or_else(|e| e.into_inner());
        }
        *running += 1;
    }

    fn give_back_slot(&self) {
        let mut running = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *running = running.saturating_sub(1);
        self.cond.notify_all();
    }

    /// Runs `request` through `transport`, retrying only unsent files per `request.options.retry`.
    pub fn send(&self, request: SendRequest, transport: &dyn SendTransport, cancel: &AtomicBool) -> SendReport {
        self.pending.fetch_add(1, Ordering::Relaxed);
        let total_requested = request.all_files().len();
        let mut current = request.clone();
        let mut tries = 1usize;
        let mut first_failure: Option<f64> = None;
        let mut all_stored: Vec<(String, String)> = Vec::new();

        let report = loop {
            let attempt = self.perform_try(&current, transport, cancel);
            all_stored.extend(attempt.stored);

            if attempt.outcome == SendOutcome::Failed && !attempt.unsent.is_empty() && !cancel.load(Ordering::Relaxed) {
                let failed_at = (self.now_fn)();
                let first = *first_failure.get_or_insert(failed_at);
                if request.options.retry.allows_another_try(tries, first, failed_at) {
                    tries += 1;
                    // Slot is already released while waiting (IsiX DICOMSendQueue).
                    if !transport.wait_before_try(tries, &current, RETRY_INTERVAL_SECS, cancel)
                        || cancel.load(Ordering::Relaxed)
                    {
                        break SendReport {
                            outcome: SendOutcome::Cancelled,
                            attempts: tries,
                            sent_files: total_requested.saturating_sub(attempt.unsent.len()),
                            unsent_files: attempt.unsent,
                            stored: all_stored,
                            errors: Vec::new(),
                        };
                    }
                    current = current.keeping(&attempt.unsent);
                    continue;
                }
            }

            let unsent = attempt.unsent;
            break SendReport {
                outcome: attempt.outcome,
                attempts: tries,
                sent_files: total_requested.saturating_sub(unsent.len()),
                unsent_files: unsent,
                stored: all_stored,
                errors: attempt.reports,
            };
        };

        self.pending.fetch_sub(1, Ordering::Relaxed);
        report
    }

    fn perform_try(&self, request: &SendRequest, transport: &dyn SendTransport, cancel: &AtomicBool) -> AttemptResult {
        self.take_slot(request.options.most_concurrent_sends);
        let result = match request.route {
            SendRoute::DicomWeb => {
                let t = transport.try_send_dicomweb(request, cancel);
                AttemptResult::from_single(t)
            }
            SendRoute::CStore => {
                let mut combined = AttemptResult {
                    outcome: SendOutcome::Sent,
                    unsent: Vec::new(),
                    stored: Vec::new(),
                    reports: Vec::new(),
                };
                for batch in &request.batches {
                    if cancel.load(Ordering::Relaxed) {
                        combined.outcome = SendOutcome::Cancelled;
                        break;
                    }
                    let parts = request.parts(batch);
                    let batch_res = run_batch_parts(&parts, transport, cancel);
                    combined.stored.extend(batch_res.stored);
                    combined.reports.extend(batch_res.reports);
                    match batch_res.outcome {
                        SendOutcome::Cancelled => {
                            combined.outcome = SendOutcome::Cancelled;
                            break;
                        }
                        SendOutcome::Failed => {
                            combined.outcome = SendOutcome::Failed;
                            combined.unsent.extend(batch_res.unsent);
                        }
                        SendOutcome::Sent => {}
                    }
                }
                combined
            }
        };
        self.give_back_slot();
        result
    }
}

struct AttemptResult {
    outcome: SendOutcome,
    unsent: Vec<PathBuf>,
    stored: Vec<(String, String)>,
    reports: Vec<String>,
}

impl AttemptResult {
    fn from_single(t: SendTry) -> Self {
        Self {
            outcome: t.outcome,
            unsent: t.unsent,
            stored: t.stored,
            reports: t.report.into_iter().collect(),
        }
    }
}

fn run_batch_parts(parts: &[StorePart], transport: &dyn SendTransport, cancel: &AtomicBool) -> AttemptResult {
    if parts.len() <= 1 {
        return match parts.first() {
            Some(p) => AttemptResult::from_single(transport.try_store(p, cancel)),
            None => AttemptResult {
                outcome: SendOutcome::Sent,
                unsent: Vec::new(),
                stored: Vec::new(),
                reports: Vec::new(),
            },
        };
    }

    let local_cancel = AtomicBool::new(cancel.load(Ordering::Relaxed));
    let mut indexed: Vec<(usize, SendTry)> = std::thread::scope(|s| {
        let handles: Vec<_> = parts
            .iter()
            .enumerate()
            .map(|(idx, part)| {
                let local_cancel = &local_cancel;
                s.spawn(move || {
                    if cancel.load(Ordering::Relaxed) {
                        local_cancel.store(true, Ordering::Relaxed);
                    }
                    let res = transport.try_store(part, local_cancel);
                    if res.outcome == SendOutcome::Cancelled {
                        local_cancel.store(true, Ordering::Relaxed);
                    }
                    (idx, res)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("send part thread")).collect()
    });
    indexed.sort_by_key(|(idx, _)| *idx);

    let mut combined = AttemptResult {
        outcome: SendOutcome::Sent,
        unsent: Vec::new(),
        stored: Vec::new(),
        reports: Vec::new(),
    };
    for (_, single) in indexed {
        combined.stored.extend(single.stored);
        if let Some(r) = single.report {
            combined.reports.push(r);
        }
        match single.outcome {
            SendOutcome::Cancelled => combined.outcome = SendOutcome::Cancelled,
            SendOutcome::Failed => {
                if combined.outcome == SendOutcome::Sent {
                    combined.outcome = SendOutcome::Failed;
                }
                combined.unsent.extend(single.unsent);
            }
            SendOutcome::Sent => {}
        }
    }
    combined
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::RetrieveMethod;

    fn test_node() -> PacsNode {
        PacsNode {
            name: "PACS".into(),
            ae_title: "PACS".into(),
            host: "127.0.0.1".into(),
            port: 4242,
            local_ae_title: "SEKHMETX".into(),
            use_tls: false,
            retrieve_method: RetrieveMethod::Auto,
            activated: true,
            tls_settings: Default::default(),
        }
    }

    #[test]
    fn retry_policy_matches_isix_rules() {
        // IsiX DICOMSendRetryTests
        assert_eq!(SendRetryPolicy::from_preference(0), SendRetryPolicy::Never);
        assert_eq!(SendRetryPolicy::from_preference(1), SendRetryPolicy::FiveTimes);
        assert_eq!(SendRetryPolicy::from_preference(2), SendRetryPolicy::ForOneHour);
        assert_eq!(SendRetryPolicy::from_preference(3), SendRetryPolicy::ForTwelveHours);
        assert_eq!(SendRetryPolicy::from_preference(99), SendRetryPolicy::FiveTimes);

        assert!(!SendRetryPolicy::Never.allows_another_try(1, 0.0, 0.0));
        // FiveTimes allows 5 retries after try 1 (so tries 1..=5 allow another try, try 6 stops).
        for t in 1..=5 {
            assert!(SendRetryPolicy::FiveTimes.allows_another_try(t, 0.0, 0.0));
        }
        assert!(!SendRetryPolicy::FiveTimes.allows_another_try(6, 0.0, 0.0));

        // ForOneHour checks now + 30 <= first + 3600.
        assert!(SendRetryPolicy::ForOneHour.allows_another_try(1, 100.0, 3670.0));
        assert!(!SendRetryPolicy::ForOneHour.allows_another_try(1, 100.0, 3671.0));
        assert!(SendRetryPolicy::ForTwelveHours.allows_another_try(1, 0.0, 12.0 * 3600.0 - 30.0));
        assert!(!SendRetryPolicy::ForTwelveHours.allows_another_try(1, 0.0, 12.0 * 3600.0 - 29.0));
    }

    #[test]
    fn request_parts_and_keeping_preserve_order() {
        let req = SendRequest {
            destination: test_node(),
            batches: vec![
                SendBatch {
                    patient_name: Some("A".into()),
                    files: vec![PathBuf::from("1.dcm"), PathBuf::from("2.dcm"), PathBuf::from("3.dcm"), PathBuf::from("4.dcm"), PathBuf::from("5.dcm")],
                },
                SendBatch {
                    patient_name: Some("B".into()),
                    files: vec![PathBuf::from("6.dcm")],
                },
            ],
            route: SendRoute::CStore,
            options: SendOptions { associations_per_batch: 2, ..Default::default() },
        };
        let parts = req.parts(&req.batches[0]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].files, vec![PathBuf::from("1.dcm"), PathBuf::from("2.dcm"), PathBuf::from("3.dcm")]);
        assert_eq!(parts[1].files, vec![PathBuf::from("4.dcm"), PathBuf::from("5.dcm")]);

        let trimmed = req.keeping(&[PathBuf::from("3.dcm"), PathBuf::from("5.dcm")]);
        assert_eq!(trimmed.batches.len(), 1);
        assert_eq!(trimmed.batches[0].files, vec![PathBuf::from("3.dcm"), PathBuf::from("5.dcm")]);
    }

    struct FlakyTransport {
        calls: Mutex<Vec<Vec<PathBuf>>>,
        fail_until_call: usize,
    }

    impl SendTransport for FlakyTransport {
        fn try_store(&self, part: &StorePart, _cancel: &AtomicBool) -> SendTry {
            let mut calls = self.calls.lock().unwrap();
            calls.push(part.files.clone());
            let n = calls.len();
            if n <= self.fail_until_call {
                // First file arrived, remaining files failed.
                let unsent = part.files[1..].to_vec();
                SendTry {
                    outcome: SendOutcome::Failed,
                    unsent,
                    stored: vec![("1.2.3".into(), format!("ok-{n}"))],
                    report: Some(format!("attempt {n} failed")),
                }
            } else {
                SendTry::sent(part.files.iter().map(|p| ("1.2.3".into(), p.display().to_string())).collect())
            }
        }

        fn wait_before_try(&self, _attempt: usize, _request: &SendRequest, _seconds: f64, cancel: &AtomicBool) -> bool {
            !cancel.load(Ordering::Relaxed)
        }
    }

    #[test]
    fn send_queue_retries_only_unsent_files_and_suppresses_intermediate_errors() {
        let queue = SendQueue::with_clock(Arc::new(|| 1000.0));
        let transport = FlakyTransport { calls: Mutex::new(Vec::new()), fail_until_call: 1 };
        let req = SendRequest {
            destination: test_node(),
            batches: vec![SendBatch {
                patient_name: Some("DOE^JANE".into()),
                files: vec![PathBuf::from("a.dcm"), PathBuf::from("b.dcm"), PathBuf::from("c.dcm")],
            }],
            route: SendRoute::CStore,
            options: SendOptions { retry: SendRetryPolicy::FiveTimes, ..Default::default() },
        };

        let report = queue.send(req, &transport, &AtomicBool::new(false));
        assert_eq!(report.outcome, SendOutcome::Sent);
        assert_eq!(report.attempts, 2);
        assert_eq!(report.sent_files, 3);
        assert!(report.unsent_files.is_empty());
        assert!(report.errors.is_empty(), "intermediate failure error should not surface once retry succeeds");

        let calls = transport.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0], vec![PathBuf::from("a.dcm"), PathBuf::from("b.dcm"), PathBuf::from("c.dcm")]);
        assert_eq!(calls[1], vec![PathBuf::from("b.dcm"), PathBuf::from("c.dcm")]);
    }
}

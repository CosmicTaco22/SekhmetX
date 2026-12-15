// SPDX-License-Identifier: LGPL-3.0-only
//! DICOM networking on the dicom-rs upper layer (dicom-ul), ported from
//! Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only), `crates/ruthos-net`
//! (`dimse`, `error`, `scu`, `workflow`, and the test PACS in `tests/`).
//! This module stays under Ruthos's licence.
//!
//! SekhmetX as a client of a PACS: echo, study and series queries (C-FIND),
//! retrieval by C-GET or C-MOVE, sending (C-STORE, converting compressed
//! images the PACS does not accept), modality worklist and storage
//! commitment. Failures are classified in `error` so the interface can say
//! what went wrong in plain words. Not ported: Ruthos's listener (SekhmetX
//! keeps its own, `crate::net::dimse`) and its DICOMweb client.

// Parts of the port not used yet (DICOMweb errors, progress totals) are kept as ported.
#![allow(dead_code)]
pub mod dimse;
pub mod error;
pub mod scp;
pub mod scu;
pub mod storage;
pub mod workflow;

#[cfg(test)]
mod test_pacs;
#[cfg(test)]
mod test_workflow;

pub use error::{explain, Node};
pub use scu::{
    echo, find_series, find_studies, retrieve_series, retrieve_study, send_files, SeriesResult, StudyQuery,
};
pub use workflow::{find_worklist, request_commitment, CommitOutcome, WorkItem, WorklistQuery};

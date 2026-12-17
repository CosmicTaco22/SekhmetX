// SPDX-License-Identifier: LGPL-3.0-only
// After Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
// `crates/ruthos-net/src/scp.rs` (`ListenerConfig`, `AllowEntry`,
// `address_matches` and its test, the allow list as access control, C-ECHO,
// C-STORE, storage-commitment reports). This file stays under Ruthos's
// licence.
//! The DICOM receiver: modalities and PACS send images here (C-STORE), a
//! PACS confirms what it holds (storage commitment), and other machines
//! search this library (C-FIND) and ask for studies to be sent to them
//! (C-MOVE), answered by `crate::net::qr_scp` (from IsiX).
//!
//! Differences from Ruthos (see `DEVIATIONS.md`): written on the message
//! helpers (`super::dimse`) rather than raw PDUs; an empty allow list accepts
//! every device unless "only these devices" is on (Ruthos accepts none);
//! images of one association are written to one folder, reported when it ends.

use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dicom_core::{dicom_value, DataElement, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_transfer_syntax_registry::TransferSyntaxRegistry;
use dicom_ul::association::server::ServerAssociationOptions;

use super::dimse::{self, Link, Received};
use crate::net::{qr_scp, PacsNode};

/// A device allowed to send: its calling AE title and, optionally, the
/// address or subnet it must connect from (Ruthos `AllowEntry`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub struct AllowEntry {
    pub name: String,
    pub ae_title: String,
    /// `192.168.1.20`, `192.168.1.0/24`, `fe80::1` or empty for any.
    pub address: String,
}

/// Whether `ip` matches `a.b.c.d`, `a.b.c.d/n` or the IPv6 equivalents; an
/// empty spec matches anything, one that does not parse matches nothing.
pub fn address_matches(spec: &str, ip: Option<std::net::IpAddr>) -> bool {
    use std::net::IpAddr;
    let spec = spec.trim();
    if spec.is_empty() {
        return true;
    }
    let Some(ip) = ip else { return false };
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    };
    let (addr, bits) = match spec.split_once('/') {
        Some((a, n)) => match n.trim().parse::<u32>() {
            Ok(n) => (a.trim(), Some(n)),
            Err(_) => return false,
        },
        None => (spec, None),
    };
    let Ok(net) = addr.parse::<IpAddr>() else { return false };
    match (net, ip) {
        (IpAddr::V4(n), IpAddr::V4(i)) => {
            let bits = bits.unwrap_or(32).min(32);
            let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
            (u32::from(n) & mask) == (u32::from(i) & mask)
        }
        (IpAddr::V6(n), IpAddr::V6(i)) => {
            let bits = bits.unwrap_or(128).min(128);
            let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
            (u128::from(n) & mask) == (u128::from(i) & mask)
        }
        _ => false,
    }
}

/// How the receiver runs.
#[derive(Clone)]
pub struct ScpConfig {
    pub ae_title: String,
    /// Where each association's images go (a folder per association).
    pub out_dir: PathBuf,
    /// The library database, for searches and retrieves (none: not answered).
    pub library: Option<PathBuf>,
    /// The nodes C-MOVE may send to (by AE title).
    pub nodes: Vec<PacsNode>,
    pub only_listed: bool,
    pub allow: Vec<AllowEntry>,
    /// Optional TLS server configuration for encrypted DICOM associations.
    pub tls: Option<Arc<rustls::ServerConfig>>,
}

/// What happened, for the app.
#[derive(Debug, Clone)]
pub enum Event {
    Received { dir: PathBuf, count: usize, peer_ae: String },
    Refused { peer_ae: String, peer_addr: String },
    Committed { peer_ae: String, commitment: super::workflow::Commitment },
    Answered { peer_ae: String, matches: usize },
    Moved { peer_ae: String, destination: String, sent: usize, failed: usize },
    Error(String),
}

struct Access {
    only_listed: bool,
    entries: Vec<AllowEntry>,
    peer: Option<std::net::IpAddr>,
    refused: Arc<std::sync::Mutex<Option<String>>>,
}

impl dicom_ul::association::server::AccessControl for Access {
    fn check_access(
        &self,
        _this: &str,
        calling: &str,
        _called: &str,
        _user: Option<&dicom_ul::pdu::UserIdentity>,
    ) -> Result<(), dicom_ul::pdu::AssociationRJServiceUserReason> {
        let calling = calling.trim();
        if !self.only_listed
            || self.entries.iter().any(|e| e.ae_title.trim().eq_ignore_ascii_case(calling) && address_matches(&e.address, self.peer))
        {
            return Ok(());
        }
        if let Ok(mut r) = self.refused.lock() {
            *r = Some(calling.to_string());
        }
        Err(dicom_ul::pdu::AssociationRJServiceUserReason::CallingAETitleNotRecognized)
    }
}

/// Accept connections until `stop`, each on its own thread.
pub fn serve(listener: TcpListener, stop: Arc<AtomicBool>, config: ScpConfig, events: Arc<dyn Fn(Event) + Send + Sync>) {
    let _ = listener.set_nonblocking(true);
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, addr)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
                let (cfg, ev) = (config.clone(), events.clone());
                std::thread::spawn(move || {
                    if let Err(e) = handle(stream, &cfg, &*ev) {
                        ev(Event::Error(format!("{addr}: {e}")));
                    }
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                events(Event::Error(format!("accept failed: {e}")));
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn respond(link: &mut dyn Link, pc: u8, field: u16, id: u16, class: &str, status: u16, extra: Vec<dicom_object::mem::InMemElement>, data: Option<&[u8]>) -> Result<(), super::error::NetError> {
    let mut els = vec![dimse::status_element(status)];
    els.extend(extra);
    let cmd = dimse::command(field, id, class, data.is_some(), els);
    dimse::send_message(link, pc, &cmd, data)
}

fn handle(stream: TcpStream, cfg: &ScpConfig, ev: &dyn Fn(Event)) -> anyhow::Result<()> {
    let peer = stream.peer_addr().ok();
    let peer_addr = peer.map(|a| a.ip().to_string()).unwrap_or_default();
    let refused = Arc::new(std::sync::Mutex::new(None));
    let access = Access { only_listed: cfg.only_listed, entries: cfg.allow.clone(), peer: peer.map(|a| a.ip()), refused: refused.clone() };
    let mut options = ServerAssociationOptions::new().ae_access_control(access).ae_title(cfg.ae_title.clone()).max_pdu_length(16384 * 8);
    for ts in TransferSyntaxRegistry.iter() {
        if !ts.is_unsupported() {
            options = options.with_transfer_syntax(ts.uid());
        }
    }
    for uid in super::storage::STORAGE_ABSTRACT_SYNTAXES {
        options = options.with_abstract_syntax(*uid);
    }
    options = options.with_abstract_syntax(super::workflow::STORAGE_COMMITMENT);
    if cfg.library.is_some() {
        options = options
            .with_abstract_syntax(uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_FIND)
            .with_abstract_syntax(uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_MOVE);
    }
    let establish_res = if let Some(tls_cfg) = cfg.tls.as_ref() {
        options
            .tls_config(tls_cfg.clone())
            .establish_tls(stream)
            .map(|a| dimse::ServerAssoc::Tls(Box::new(a)))
    } else {
        options
            .establish(stream)
            .map(|a| dimse::ServerAssoc::Plain(Box::new(a)))
    };
    let mut assoc = match establish_res {
        Ok(a) => a,
        Err(e) => {
            if let Some(peer_ae) = refused.lock().ok().and_then(|r| r.clone()) {
                ev(Event::Refused { peer_ae, peer_addr });
                return Ok(());
            }
            return Err(e.into());
        }
    };
    let peer_ae = assoc.peer_ae_title().trim().to_string();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = cfg.out_dir.join(format!("recv_{nanos}"));
    let mut stored = 0usize;
    loop {
        let msg = match dimse::receive_message(&mut assoc) {
            Ok(Received::Message(m)) => m,
            Ok(Received::Release) | Err(_) => break,
        };
        let id = dimse::u16_of(&msg.command, tags::MESSAGE_ID);
        let class = dimse::str_of(&msg.command, tags::AFFECTED_SOP_CLASS_UID);
        let ts = dimse::transfer_syntax_of(&assoc, msg.pc_id).unwrap_or_else(|| dimse::IMPLICIT_VR_LE.to_string());
        match msg.field() {
            dimse::C_ECHO_RQ => respond(&mut assoc, msg.pc_id, dimse::C_ECHO_RSP, id, &class, 0, vec![], None)?,
            dimse::C_STORE_RQ => {
                let sop = dimse::str_of(&msg.command, tags::AFFECTED_SOP_INSTANCE_UID);
                let status = match msg.data.as_deref().map(|d| super::storage::write_instance(d, &ts, &sop, &dir)) {
                    Some(Ok(_)) => {
                        stored += 1;
                        0x0000
                    }
                    Some(Err(e)) => {
                        ev(Event::Error(format!("store failed: {e}")));
                        0xA700
                    }
                    None => 0xA900,
                };
                let extra = vec![DataElement::new(tags::AFFECTED_SOP_INSTANCE_UID, VR::UI, dicom_value!(Str, sop.as_str()))];
                respond(&mut assoc, msg.pc_id, dimse::C_STORE_RSP, id, &class, status, extra, None)?;
            }
            super::workflow::N_EVENT_REPORT_RQ => {
                let event = dimse::u16_of(&msg.command, tags::EVENT_TYPE_ID).max(1);
                if let Some(obj) = msg.data.as_deref().and_then(|d| dimse::decode(d, &ts).ok()) {
                    ev(Event::Committed { peer_ae: peer_ae.clone(), commitment: super::workflow::commitment_from(&obj) });
                }
                let rsp = super::workflow::event_report_response(id, event);
                dimse::send_message(&mut assoc, msg.pc_id, &rsp, None)?;
            }
            dimse::C_FIND_RQ => {
                let q = msg.data.as_deref().and_then(|d| dimse::decode(d, &ts).ok()).unwrap_or_else(dicom_object::InMemDicomObject::new_empty);
                let level = dimse::str_of(&q, tags::QUERY_RETRIEVE_LEVEL);
                let (outcome, lvl) = qr_scp::check(qr_scp::Service::Find, &class, Some(&level).filter(|l| !l.is_empty()).map(|s| s.as_str()));
                let index = cfg.library.as_ref().and_then(|p| crate::db::Database::open_at(p).ok()).and_then(|db| db.load_index().ok());
                match (outcome, lvl, index) {
                    (qr_scp::Outcome::Accepted, Some(lvl), Some(index)) => {
                        let found = qr_scp::answers(&index, lvl, &q);
                        for a in &found {
                            let bytes = dimse::encode(&a.identifier, &ts)?;
                            respond(&mut assoc, msg.pc_id, dimse::C_FIND_RSP, id, &class, 0xFF00, vec![], Some(&bytes))?;
                        }
                        respond(&mut assoc, msg.pc_id, dimse::C_FIND_RSP, id, &class, 0x0000, vec![], None)?;
                        ev(Event::Answered { peer_ae: peer_ae.clone(), matches: found.len() });
                    }
                    (qr_scp::Outcome::SopClassNotSupported, ..) => respond(&mut assoc, msg.pc_id, dimse::C_FIND_RSP, id, &class, 0x0122, vec![], None)?,
                    _ => respond(&mut assoc, msg.pc_id, dimse::C_FIND_RSP, id, &class, 0xA900, vec![], None)?,
                }
            }
            dimse::C_MOVE_RQ => {
                let q = msg.data.as_deref().and_then(|d| dimse::decode(d, &ts).ok()).unwrap_or_else(dicom_object::InMemDicomObject::new_empty);
                let level = dimse::str_of(&q, tags::QUERY_RETRIEVE_LEVEL);
                let destination = dimse::str_of(&msg.command, tags::MOVE_DESTINATION);
                let node = cfg.nodes.iter().find(|n| n.ae_title.trim().eq_ignore_ascii_case(destination.trim())).cloned();
                let (_, lvl) = qr_scp::check(qr_scp::Service::Retrieve, &class, Some(&level).filter(|l| !l.is_empty()).map(|s| s.as_str()));
                let index = cfg.library.as_ref().and_then(|p| crate::db::Database::open_at(p).ok()).and_then(|db| db.load_index().ok());
                let counts = |done: usize, failed: usize| {
                    vec![
                        DataElement::new(tags::NUMBER_OF_REMAINING_SUBOPERATIONS, VR::US, dicom_value!(U16, [0])),
                        DataElement::new(tags::NUMBER_OF_COMPLETED_SUBOPERATIONS, VR::US, dicom_value!(U16, [done.min(65535) as u16])),
                        DataElement::new(tags::NUMBER_OF_FAILED_SUBOPERATIONS, VR::US, dicom_value!(U16, [failed.min(65535) as u16])),
                        DataElement::new(tags::NUMBER_OF_WARNING_SUBOPERATIONS, VR::US, dicom_value!(U16, [0])),
                    ]
                };
                match (node, lvl, index) {
                    (None, ..) => respond(&mut assoc, msg.pc_id, dimse::C_MOVE_RSP, id, &class, 0xA801, vec![], None)?,
                    (Some(node), Some(lvl), Some(index)) => {
                        let mut files: Vec<PathBuf> = qr_scp::answers(&index, lvl, &q).into_iter().flat_map(|a| a.files).collect();
                        files.dedup();
                        let out = super::scu::send_files(
                            &super::Node {
                                host: node.host.clone(),
                                port: node.port,
                                ae_title: node.ae_title.clone(),
                                tls: node.effective_tls(),
                            },
                            &cfg.ae_title,
                            &files,
                            &|_, _| {},
                            &AtomicBool::new(false),
                        );
                        let (sent, failed) = match &out {
                            Ok(o) => (o.sent, o.failed.len()),
                            Err(_) => (0, files.len()),
                        };
                        let status = if failed == 0 { 0x0000 } else if sent > 0 { 0xB000 } else { 0xA702 };
                        respond(&mut assoc, msg.pc_id, dimse::C_MOVE_RSP, id, &class, status, counts(sent, failed), None)?;
                        ev(Event::Moved { peer_ae: peer_ae.clone(), destination: node.name.clone(), sent, failed });
                    }
                    _ => respond(&mut assoc, msg.pc_id, dimse::C_MOVE_RSP, id, &class, 0xA900, vec![], None)?,
                }
            }
            _ => {}
        }
    }
    if stored > 0 {
        ev(Event::Received { dir, count: stored, peer_ae });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Mutex;

    fn start(cfg: ScpConfig) -> (u16, Arc<Mutex<Vec<Event>>>, Arc<AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (events, stop) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (e2, s2) = (events.clone(), stop.clone());
        std::thread::spawn(move || serve(listener, s2, cfg, Arc::new(move |e| e2.lock().unwrap().push(e))));
        (port, events, stop)
    }

    fn wait(events: &Arc<Mutex<Vec<Event>>>, test: impl Fn(&Event) -> bool) -> bool {
        for _ in 0..100 {
            if events.lock().unwrap().iter().any(&test) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// The receiver end to end: echo, a search of the library (from IsiX),
    /// a C-MOVE of the study to a second receiver, and an unlisted device
    /// refused when only listed devices may connect.
    #[test]
    fn searches_moves_stores_and_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        let study = crate::dicomdir_write::tests::two_image_study(&src);
        let db_path = dir.path().join("lib.db");
        crate::db::Database::open_at(&db_path).unwrap().save_index(&crate::dicom_index::Index { studies: vec![study], ..Default::default() }).unwrap();
        let (port_b, events_b, stop_b) = start(ScpConfig {
            ae_title: "B".into(),
            out_dir: dir.path().join("b"),
            library: None,
            nodes: vec![],
            only_listed: false,
            allow: vec![],
            tls: None,
        });
        let node_b = PacsNode {
            name: "B".into(),
            ae_title: "B".into(),
            host: "127.0.0.1".into(),
            port: port_b,
            local_ae_title: "A".into(),
            use_tls: false,
            retrieve_method: Default::default(),
            activated: true,
            tls_settings: Default::default(),
        };
        let (port_a, events_a, stop_a) = start(ScpConfig {
            ae_title: "A".into(),
            out_dir: dir.path().join("a"),
            library: Some(db_path),
            nodes: vec![node_b],
            only_listed: false,
            allow: vec![],
            tls: None,
        });
        let a = super::super::Node { host: "127.0.0.1".into(), port: port_a, ae_title: "A".into(), tls: None };
        assert!(super::super::echo(&a, "ME").is_ok());
        let never = AtomicBool::new(false);
        let found = super::super::find_studies(&a, "ME", &super::super::StudyQuery { patient: "phantom".into(), ..Default::default() }, &never).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].study_uid, "2.25.20");
        assert!(wait(&events_a, |e| matches!(e, Event::Answered { matches: 1, .. })));
        // C-MOVE to "B": receiver A sends the study to receiver B.
        let out = super::super::retrieve_study(&a, "B", "2.25.20", super::super::scu::RetrieveMethod::Move, &dir.path().join("unused"), &|_| {}, &never).unwrap();
        assert_eq!(out.progress.completed, 2);
        assert!(wait(&events_b, |e| matches!(e, Event::Received { count: 2, .. })));
        assert!(wait(&events_a, |e| matches!(e, Event::Moved { sent: 2, failed: 0, .. })));
        // Only listed devices: "ME" is refused, a listed one is not.
        let (port_c, events_c, stop_c) = start(ScpConfig {
            ae_title: "C".into(),
            out_dir: dir.path().join("c"),
            library: None,
            nodes: vec![],
            only_listed: true,
            allow: vec![AllowEntry { name: "Ward".into(), ae_title: "WARD".into(), address: "127.0.0.1".into() }],
            tls: None,
        });
        let c = super::super::Node { host: "127.0.0.1".into(), port: port_c, ae_title: "C".into(), tls: None };
        assert!(super::super::echo(&c, "ME").is_err());
        assert!(wait(&events_c, |e| matches!(e, Event::Refused { peer_ae, .. } if peer_ae == "ME")));
        assert!(super::super::echo(&c, "WARD").is_ok());
        for s in [stop_a, stop_b, stop_c] {
            s.store(true, Ordering::Relaxed);
        }
    }

    /// Real end-to-end DICOM TLS loopback: SCP serves over TLS, SCU verifies CA
    /// certificate (rejects untrusted without CA, succeeds with CA) and executes
    /// C-ECHO and C-STORE over the encrypted association.
    #[test]
    fn tls_echo_and_store_round_trip() {
        use crate::net::tls::{self, TlsNodeSettings, TlsVerification};
        let dir = tempfile::tempdir().unwrap();
        let ca_path = dir.path().join("ca.pem");
        std::fs::write(&ca_path, tls::test_certs::CA_CERT_PEM).unwrap();

        let server_cfg = tls::build_server_config_from_pem(
            tls::test_certs::LOCALHOST_CERT_PEM,
            tls::test_certs::LOCALHOST_KEY_PEM,
            None,
            TlsVerification::Require,
        )
        .unwrap();
        let (port, events, stop) = start(ScpConfig {
            ae_title: "TLS_SCP".into(),
            out_dir: dir.path().join("tls_in"),
            library: None,
            nodes: vec![],
            only_listed: false,
            allow: vec![],
            tls: Some(server_cfg),
        });

        // 1. Without trusting our test CA under Require, TLS must fail closed with Certificate error.
        let untrusted = super::super::Node {
            host: "127.0.0.1".into(),
            port,
            ae_title: "TLS_SCP".into(),
            tls: Some(TlsNodeSettings { enabled: true, verification: TlsVerification::Require, ..Default::default() }),
        };
        let err = super::super::echo(&untrusted, "TLS_SCU").unwrap_err();
        assert!(matches!(err, super::super::error::NetError::Certificate(_)), "got {err:?}");

        // 2. Trusting the CA PEM succeeds for both C-ECHO and C-STORE.
        let trusted = super::super::Node {
            host: "127.0.0.1".into(),
            port,
            ae_title: "TLS_SCP".into(),
            tls: Some(TlsNodeSettings {
                enabled: true,
                verification: TlsVerification::Require,
                ca_cert_path: ca_path.display().to_string(),
                ..Default::default()
            }),
        };
        super::super::echo(&trusted, "TLS_SCU").expect("TLS C-ECHO with trusted CA");

        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        let study = crate::dicomdir_write::tests::two_image_study(&src);
        let files: Vec<PathBuf> = study.series.iter().flat_map(|s| s.slices.iter().map(|i| i.path.clone())).collect();
        let sent = super::super::send_files(&trusted, "TLS_SCU", &files, &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(sent.sent, 2);
        assert!(sent.failed.is_empty());
        assert!(wait(&events, |e| matches!(e, Event::Received { count: 2, .. })));

        stop.store(true, Ordering::Relaxed);
    }

    /// Ruthos `address_matches` cases.
    #[test]
    fn addresses_and_subnets() {
        let ip = |s: &str| Some(s.parse().unwrap());
        assert!(address_matches("", None));
        assert!(address_matches("192.168.1.20", ip("192.168.1.20")));
        assert!(!address_matches("192.168.1.20", ip("192.168.1.21")));
        assert!(address_matches("192.168.1.0/24", ip("192.168.1.99")));
        assert!(!address_matches("192.168.1.0/24", ip("192.168.2.1")));
        assert!(address_matches("192.168.1.0/24", ip("::ffff:192.168.1.7")));
        assert!(!address_matches("nonsense", ip("192.168.1.7")));
        assert!(!address_matches("192.168.1.0/x", ip("192.168.1.7")));
        assert!(address_matches("fe80::/16", ip("fe80::1")));
    }
}

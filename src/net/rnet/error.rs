// SPDX-License-Identifier: LGPL-3.0-only
// Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
// `crates/ruthos-net/src/error.rs`. This file stays under Ruthos's licence.
//! Network failures, classified so they can be explained in plain words.
//!
//! Most PACS problems are one of a handful: the address is wrong, nothing
//! listens on the port, a firewall drops the connection, an AE title does
//! not match, or the PACS has not been told about Ruthos. `NetError` names
//! each, and `explain` turns it into what happened and what to do.

use std::io::ErrorKind;

use dicom_ul::pdu::{AssociationRJServiceUserReason, AssociationRJSource};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum NetError {
    #[error("cannot find the computer {0}")]
    Resolve(String),
    #[error("connection refused")]
    Refused,
    #[error("no answer (timed out)")]
    Timeout,
    #[error("network unreachable")]
    Unreachable,
    #[error("the PACS does not recognise its AE title")]
    CalledAeRejected,
    #[error("the PACS does not recognise Ruthos's AE title")]
    CallingAeRejected,
    #[error("association rejected: {0}")]
    Rejected(String),
    #[error("the PACS does not offer {0}")]
    NotSupported(&'static str),
    #[error("the PACS ended the association")]
    Aborted,
    #[error("the PACS does not know where to send the images")]
    MoveDestinationUnknown,
    #[error("the PACS reported status {0:04X}H")]
    Status(u16),
    #[error("cancelled")]
    Cancelled,
    #[error("sign-in is needed")]
    SignInNeeded,
    #[error("signed in, but not permitted to see this")]
    NotPermitted,
    #[error("the certificate could not be trusted: {0}")]
    Certificate(String),
    #[error("this is not a DICOMweb server: {0}")]
    NotDicomWeb(String),
    #[error("a redirect to {0} was refused")]
    RedirectRefused(String),
    #[error("stopped: {0}")]
    TooLarge(String),
    #[error("{0}")]
    Insecure(String),
    #[error("{0}")]
    Other(String),
}

impl NetError {
    fn from_io(e: &std::io::Error) -> NetError {
        match e.kind() {
            ErrorKind::ConnectionRefused => NetError::Refused,
            ErrorKind::TimedOut | ErrorKind::WouldBlock => NetError::Timeout,
            ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::AddrNotAvailable => {
                NetError::Unreachable
            }
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::UnexpectedEof => NetError::Aborted,
            _ => {
                let text = e.to_string();
                // Windows reports a connect timeout as os error 10060.
                if text.contains("10060") || text.to_lowercase().contains("timed out") {
                    NetError::Timeout
                } else {
                    NetError::Other(text)
                }
            }
        }
    }

    /// Classify an upper-layer error.
    pub fn from_ul(e: dicom_ul::association::Error) -> NetError {
        use dicom_ul::association::Error as E;
        match &e {
            E::ToAddress { source, .. } => NetError::Resolve(source.to_string()),
            E::Connect { source, .. } => {
                if source.kind() == ErrorKind::NotFound || source.to_string().contains("lookup") {
                    NetError::Resolve(source.to_string())
                } else {
                    NetError::from_io(source)
                }
            }
            E::Rejected { association_rj, .. } => match &association_rj.source {
                AssociationRJSource::ServiceUser(AssociationRJServiceUserReason::CalledAETitleNotRecognized) => {
                    NetError::CalledAeRejected
                }
                AssociationRJSource::ServiceUser(AssociationRJServiceUserReason::CallingAETitleNotRecognized) => {
                    NetError::CallingAeRejected
                }
                other => NetError::Rejected(other.to_string()),
            },
            E::NoAcceptedPresentationContexts { .. } => NetError::NotSupported("this service"),
            E::Aborted { .. } => NetError::Aborted,
            E::WireSend { source, .. } => NetError::from_io(source),
            E::TlsConnection { source, .. } => NetError::Certificate(source.to_string()),
            E::InvalidServerName { source, .. } => NetError::Certificate(source.to_string()),
            E::TlsNotSupported => NetError::Certificate("the remote PACS does not speak TLS on this port".into()),
            _ => {
                // Receive failures carry the I/O error deep inside; the
                // text is enough to tell a timeout from a reset.
                let text = format!("{e}: {}", source_chain(&e));
                let lower = text.to_lowercase();
                if lower.contains("certificate") || lower.contains("tls") || lower.contains("handshake") {
                    NetError::Certificate(text)
                } else if lower.contains("timed out") || lower.contains("10060") || lower.contains("would block") {
                    NetError::Timeout
                } else if lower.contains("reset") || lower.contains("aborted") || lower.contains("eof") {
                    NetError::Aborted
                } else {
                    NetError::Other(text)
                }
            }
        }
    }
}

fn source_chain(e: &dyn std::error::Error) -> String {
    let mut parts = Vec::new();
    let mut cur = e.source();
    while let Some(s) = cur {
        parts.push(s.to_string());
        cur = s.source();
    }
    parts.join(": ")
}

/// The PACS as configured in Ruthos (with optional DICOM TLS settings).
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub host: String,
    pub port: u16,
    pub ae_title: String,
    pub tls: Option<crate::net::tls::TlsNodeSettings>,
}

/// This computer, as a PACS must be told about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Me {
    pub ae_title: String,
    pub port: u16,
    pub address: String,
    pub listener_on: bool,
}

/// What went wrong and what to do about it, for people who are not
/// network engineers.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub summary: String,
    pub fix: String,
    pub technical: String,
}

pub fn explain(e: &NetError, node: &Node, me: &Me) -> Problem {
    use crate::i18n::{l, lf};
    let host: &dyn std::fmt::Display = &node.host;
    let port: &dyn std::fmt::Display = &node.port;
    let tell_admin = lf(
        "Ask whoever runs the PACS to add SekhmetX as a DICOM node: AE title {ae}, address {address}, port {port}.",
        "Pida a quien administra el PACS que agregue SekhmetX como nodo DICOM: AE title {ae}, dirección {address}, puerto {port}.",
        &[("ae", &me.ae_title), ("address", &me.address), ("port", &me.port)],
    );
    let (summary, fix) = match e {
        NetError::Resolve(_) => (
            lf("SekhmetX can't find a computer called \"{host}\".", "SekhmetX no encuentra un equipo llamado \"{host}\".", &[("host", host)]),
            l("Check the spelling, or use the PACS's IP address instead (four numbers, like 192.168.1.20).", "Revise cómo está escrito, o use la dirección IP del PACS (cuatro números, como 192.168.1.20).").to_string(),
        ),
        NetError::Refused => (
            lf("{host} answered, but nothing is listening on port {port}.", "{host} respondió, pero nada escucha en el puerto {port}.", &[("host", host), ("port", port)]),
            l("Check the port number (many PACS use 104, 11112 or 4242) and that the PACS software is running.", "Revise el número de puerto (muchos PACS usan 104, 11112 o 4242) y que el programa del PACS esté en marcha.").to_string(),
        ),
        NetError::Timeout => (
            lf("No answer from {host} on port {port}.", "Sin respuesta de {host} en el puerto {port}.", &[("host", host), ("port", port)]),
            lf(
                "Check the address, that this computer is on the same network as the PACS (or that the VPN is connected), and that no firewall blocks port {port}.",
                "Revise la dirección, que este equipo esté en la misma red que el PACS (o que la VPN esté conectada) y que ningún cortafuegos bloquee el puerto {port}.",
                &[("port", port)],
            ),
        ),
        NetError::Unreachable => (
            lf("This computer has no route to {host}.", "Este equipo no tiene ruta hacia {host}.", &[("host", host)]),
            l("Connect to the network the PACS is on (or the VPN), then try again.", "Conéctese a la red del PACS (o a la VPN) y vuelva a intentarlo.").to_string(),
        ),
        NetError::CalledAeRejected => (
            lf("The PACS doesn't answer to the AE title \"{ae}\".", "El PACS no responde al AE title \"{ae}\".", &[("ae", &node.ae_title)]),
            l(
                "AE titles must match exactly, capitals included, and are at most 16 characters. Check the PACS's own AE title in its settings.",
                "Los AE title deben coincidir exactamente, mayúsculas incluidas, y tienen como máximo 16 caracteres. Revise el AE title propio del PACS en su configuración.",
            )
            .to_string(),
        ),
        NetError::CallingAeRejected => (l("The PACS doesn't know SekhmetX yet.", "El PACS todavía no conoce a SekhmetX.").to_string(), tell_admin),
        NetError::Rejected(reason) => (
            lf("The PACS refused the connection ({reason}).", "El PACS rechazó la conexión ({reason}).", &[("reason", reason)]),
            lf(
                "It may be busy, or only accept computers it has been told about. {tell}",
                "Puede estar ocupado, o aceptar solo equipos que conoce. {tell}",
                &[("tell", &tell_admin)],
            ),
        ),
        NetError::NotSupported(what) => (
            lf("The PACS connected but doesn't offer {what} to SekhmetX.", "El PACS se conectó pero no ofrece {what} a SekhmetX.", &[("what", what)]),
            lf("It may not allow this from unknown computers. {tell}", "Puede que no lo permita a equipos desconocidos. {tell}", &[("tell", &tell_admin)]),
        ),
        NetError::Aborted => (
            l("The PACS ended the conversation without saying why.", "El PACS cortó la comunicación sin decir por qué.").to_string(),
            lf("This is usually a permissions problem. {tell}", "Suele ser un problema de permisos. {tell}", &[("tell", &tell_admin)]),
        ),
        NetError::MoveDestinationUnknown => (
            l("The PACS doesn't know where to send the images.", "El PACS no sabe a dónde enviar las imágenes.").to_string(),
            lf(
                "Either set \"Retrieve with\" to C-GET for this node, or add SekhmetX to the PACS: AE title {ae}, address {address}, port {port}.",
                "Elija C-GET en \"Traer con\" para este nodo, o agregue SekhmetX al PACS: AE title {ae}, dirección {address}, puerto {port}.",
                &[("ae", &me.ae_title), ("address", &me.address), ("port", &me.port)],
            ),
        ),
        NetError::Status(code) => (
            lf("The PACS reported a problem ({words}).", "El PACS informó un problema ({words}).", &[("words", &status_words(*code))]),
            l("Try again; if it keeps happening, the PACS's own log will say more.", "Vuelva a intentarlo; si sigue pasando, el registro del propio PACS dirá más.").to_string(),
        ),
        NetError::Cancelled => (l("Cancelled.", "Cancelado.").to_string(), String::new()),
        // DICOMweb-only problems (Ruthos's web client is not ported).
        other => (
            lf("Something went wrong: {text}.", "Algo salió mal: {text}.", &[("text", other)]),
            l("Try again; if it keeps happening, the crash log (Settings) has details.", "Vuelva a intentarlo; si sigue pasando, el registro de errores (Configuración) tiene detalles.").to_string(),
        ),
    };
    Problem { summary, fix, technical: e.to_string() }
}

/// A DIMSE status in words.
pub fn status_words(code: u16) -> String {
    let words = match code {
        0xA700..=0xA7FF => "out of resources",
        0xA801 => "move destination unknown",
        0xA900..=0xA9FF => "the request did not match what it supports",
        0xC000..=0xCFFF => "unable to process",
        0x0122 => "this kind of image is not supported",
        0x0124 => "not authorised",
        0xFE00 => "cancelled",
        _ => "unexpected status",
    };
    format!("{words}, status {code:04X}H")
}

/// This computer's address on the local network: the one used to reach
/// the outside world. No packet is sent.
pub fn local_address() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?; // TEST-NET-1, never routed anywhere real
    s.local_addr()
        .ok()
        .map(|a| a.ip().to_string())
        .filter(|ip| ip != "0.0.0.0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> Node {
        Node {
            host: "pacs.local".into(),
            port: 104,
            ae_title: "PACS1".into(),
            tls: None,
        }
    }

    fn me() -> Me {
        Me {
            ae_title: "SEKHMETX".into(),
            port: 11112,
            address: "192.168.1.5".into(),
            listener_on: true,
        }
    }

    #[test]
    fn every_problem_names_a_fix() {
        for e in [
            NetError::Resolve("x".into()),
            NetError::Refused,
            NetError::Timeout,
            NetError::Unreachable,
            NetError::CalledAeRejected,
            NetError::CallingAeRejected,
            NetError::Rejected("no reason given".into()),
            NetError::NotSupported("queries"),
            NetError::Aborted,
            NetError::MoveDestinationUnknown,
            NetError::Status(0xA700),
        ] {
            let p = explain(&e, &node(), &me());
            assert!(!p.summary.is_empty() && !p.fix.is_empty(), "{e:?}");
        }
        let p = explain(&NetError::CallingAeRejected, &node(), &me());
        assert!(p.fix.contains("SEKHMETX") && p.fix.contains("192.168.1.5") && p.fix.contains("11112"));
        assert!(explain(&NetError::Refused, &node(), &me()).summary.contains("port 104"));
    }

    #[test]
    fn io_errors_classify() {
        let refused = std::io::Error::from(ErrorKind::ConnectionRefused);
        assert_eq!(NetError::from_io(&refused), NetError::Refused);
        let timeout = std::io::Error::other("A connection attempt failed (os error 10060)");
        assert_eq!(NetError::from_io(&timeout), NetError::Timeout);
    }

    #[test]
    fn connecting_to_a_closed_port_is_refused() {
        // Bind and drop a socket to find a port nothing listens on.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let r = dicom_ul::association::client::ClientAssociationOptions::new()
            .with_abstract_syntax("1.2.840.10008.1.1")
            .calling_ae_title("RUTHOS")
            .called_ae_title("NOBODY")
            // Windows retries a refused connection for about two seconds
            // before reporting it, so the timeout must be longer than that.
            .connection_timeout(std::time::Duration::from_secs(15))
            .establish_with(&format!("127.0.0.1:{port}"));
        assert_eq!(r.err().map(NetError::from_ul), Some(NetError::Refused));
    }
}

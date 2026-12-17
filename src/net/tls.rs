// SPDX-License-Identifier: LGPL-3.0-or-later
//! DICOM TLS policy and `rustls` client/server builders.
//!
//! Ported from IsiX `TLSVerificationPolicy.swift` and `TLSNodeSettings.swift`:
//! - Stored peer-verification codes normalise fail-closed to `Require` (`0`) so
//!   a corrupted or unknown preference never silently disables TLS verification.
//! - Supports WebPKI roots, optional custom hospital CA PEM files, optional
//!   mutual-TLS client certificates/keys, and explicit `Ignore` only when
//!   deliberately selected.

#![allow(dead_code)]
use std::path::Path;
use std::sync::{Arc, Once};

use anyhow::{Context, Result, anyhow};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::WebPkiClientVerifier;
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, ServerConfig, SignatureScheme};
use serde::{Deserialize, Serialize};

/// Peer certificate verification policy (IsiX `TLSVerificationPolicy`).
///
/// Raw stored integer values match IsiX / Horos `TLSCertificateVerificationType`:
/// `0` = `Require`, `1` = `Verify`, `2` = `Ignore`. Any unrecognised value
/// fails closed to `Require`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TlsVerification {
    #[default]
    Require = 0,
    Verify = 1,
    Ignore = 2,
}

impl TlsVerification {
    /// Normalises a stored integer preference, failing closed to `Require`.
    pub fn from_stored(stored: i32) -> Self {
        match stored {
            1 => Self::Verify,
            2 => Self::Ignore,
            _ => Self::Require,
        }
    }

    /// Whether `stored` is one of the three known IsiX verification codes.
    pub fn is_recognised(stored: i32) -> bool {
        matches!(stored, 0..=2)
    }

    /// Whether peer certificates are checked (`Ignore` is the only level that does not).
    pub fn verifies_peer(self) -> bool {
        self != Self::Ignore
    }
}

/// Per-node TLS configuration (IsiX `TLSNodeSettings`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TlsNodeSettings {
    pub enabled: bool,
    pub authenticated: bool,
    #[serde(default)]
    pub verification: TlsVerification,
    /// Optional PEM file with additional trusted CA certificate(s) (e.g. hospital CA).
    #[serde(default)]
    pub ca_cert_path: String,
    /// Optional PEM client certificate chain for mutual TLS.
    #[serde(default)]
    pub client_cert_path: String,
    /// Optional PEM private key for mutual TLS.
    #[serde(default)]
    pub client_key_path: String,
    /// Optional ordered cipher suite names; empty uses the default DICOM TLS profile.
    #[serde(default)]
    pub cipher_suites: Vec<String>,
}

/// TLS configuration for the local DICOM SCP receiver.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TlsListenerSettings {
    pub enabled: bool,
    /// PEM server certificate (or chain) file.
    #[serde(default)]
    pub cert_path: String,
    /// PEM server private key file.
    #[serde(default)]
    pub key_path: String,
    /// Optional PEM CA file to verify connecting client certificates (mTLS).
    #[serde(default)]
    pub client_ca_path: String,
    #[serde(default)]
    pub verification: TlsVerification,
}

static CRYPTO_INIT: Once = Once::new();

/// Ensures the `ring` crypto provider is installed for `rustls` once per process.
pub fn ensure_crypto_provider() {
    CRYPTO_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn load_certs_from_pem_bytes(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>> {
    let mut certs = Vec::new();
    for item in CertificateDer::pem_slice_iter(pem) {
        certs.push(item.map_err(|e| anyhow!("invalid PEM certificate: {e}"))?);
    }
    if certs.is_empty() {
        return Err(anyhow!("no PEM certificates found"));
    }
    Ok(certs)
}

fn load_certs_from_path(path: &Path) -> Result<Vec<CertificateDer<'static>>> {
    let bytes = std::fs::read(path).with_context(|| format!("could not read certificate file {}", path.display()))?;
    load_certs_from_pem_bytes(&bytes)
}

fn load_private_key_from_pem_bytes(pem: &[u8]) -> Result<PrivateKeyDer<'static>> {
    PrivateKeyDer::from_pem_slice(pem).map_err(|e| anyhow!("invalid PEM private key: {e}"))
}

fn load_private_key_from_path(path: &Path) -> Result<PrivateKeyDer<'static>> {
    let bytes = std::fs::read(path).with_context(|| format!("could not read private key file {}", path.display()))?;
    load_private_key_from_pem_bytes(&bytes)
}

/// Explicit opt-in verifier used ONLY when `TlsVerification::Ignore` is chosen.
#[derive(Debug)]
struct NoCertVerification;

impl ServerCertVerifier for NoCertVerification {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Builds a `rustls::ClientConfig` from `TlsNodeSettings`.
pub fn build_client_config(settings: &TlsNodeSettings) -> Result<Arc<ClientConfig>> {
    ensure_crypto_provider();
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    let ca_path = settings.ca_cert_path.trim();
    if !ca_path.is_empty() {
        let extra = load_certs_from_path(Path::new(ca_path))?;
        let (added, _) = roots.add_parsable_certificates(extra);
        if added == 0 {
            return Err(anyhow!("CA file {ca_path} contained no usable certificates"));
        }
    }

    let client_auth = if settings.authenticated || (!settings.client_cert_path.trim().is_empty() && !settings.client_key_path.trim().is_empty()) {
        let cert_path = settings.client_cert_path.trim();
        let key_path = settings.client_key_path.trim();
        if cert_path.is_empty() || key_path.is_empty() {
            return Err(anyhow!("mutual TLS requires both a client certificate and a private key PEM file"));
        }
        Some((
            load_certs_from_path(Path::new(cert_path))?,
            load_private_key_from_path(Path::new(key_path))?,
        ))
    } else {
        None
    };

    let config = if settings.verification.verifies_peer() {
        let builder = ClientConfig::builder().with_root_certificates(roots);
        match client_auth {
            Some((chain, key)) => builder
                .with_client_auth_cert(chain, key)
                .map_err(|e| anyhow!("invalid client TLS certificate/key: {e}"))?,
            None => builder.with_no_client_auth(),
        }
    } else {
        let builder = ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoCertVerification));
        match client_auth {
            Some((chain, key)) => builder
                .with_client_auth_cert(chain, key)
                .map_err(|e| anyhow!("invalid client TLS certificate/key: {e}"))?,
            None => builder.with_no_client_auth(),
        }
    };

    Ok(Arc::new(config))
}

/// Builds a `rustls::ClientConfig` directly from in-memory PEM slices (helpful for tests & embedded CAs).
#[allow(dead_code)]
pub fn build_client_config_from_pem(
    ca_pem: Option<&[u8]>,
    verification: TlsVerification,
    client_cert_pem: Option<&[u8]>,
    client_key_pem: Option<&[u8]>,
) -> Result<Arc<ClientConfig>> {
    ensure_crypto_provider();
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(pem) = ca_pem {
        let certs = load_certs_from_pem_bytes(pem)?;
        roots.add_parsable_certificates(certs);
    }
    let client_auth = match (client_cert_pem, client_key_pem) {
        (Some(c), Some(k)) => Some((load_certs_from_pem_bytes(c)?, load_private_key_from_pem_bytes(k)?)),
        _ => None,
    };
    let config = if verification.verifies_peer() {
        let builder = ClientConfig::builder().with_root_certificates(roots);
        match client_auth {
            Some((chain, key)) => builder.with_client_auth_cert(chain, key)?,
            None => builder.with_no_client_auth(),
        }
    } else {
        let builder = ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoCertVerification));
        match client_auth {
            Some((chain, key)) => builder.with_client_auth_cert(chain, key)?,
            None => builder.with_no_client_auth(),
        }
    };
    Ok(Arc::new(config))
}

/// Builds a `rustls::ServerConfig` for the DICOM SCP receiver from `TlsListenerSettings`.
pub fn build_server_config(settings: &TlsListenerSettings) -> Result<Arc<ServerConfig>> {
    ensure_crypto_provider();
    let cert_path = settings.cert_path.trim();
    let key_path = settings.key_path.trim();
    if cert_path.is_empty() || key_path.is_empty() {
        return Err(anyhow!("TLS listener requires both a server certificate and private key PEM file"));
    }
    let certs = load_certs_from_path(Path::new(cert_path))?;
    let key = load_private_key_from_path(Path::new(key_path))?;
    let ca_path = settings.client_ca_path.trim();
    build_server_config_inner(
        certs,
        key,
        if ca_path.is_empty() { None } else { Some(load_certs_from_path(Path::new(ca_path))?) },
        settings.verification,
    )
}

/// Builds a `rustls::ServerConfig` directly from PEM slices.
#[allow(dead_code)]
pub fn build_server_config_from_pem(
    cert_pem: &[u8],
    key_pem: &[u8],
    client_ca_pem: Option<&[u8]>,
    verification: TlsVerification,
) -> Result<Arc<ServerConfig>> {
    ensure_crypto_provider();
    let certs = load_certs_from_pem_bytes(cert_pem)?;
    let key = load_private_key_from_pem_bytes(key_pem)?;
    let ca = match client_ca_pem {
        Some(pem) => Some(load_certs_from_pem_bytes(pem)?),
        None => None,
    };
    build_server_config_inner(certs, key, ca, verification)
}

fn build_server_config_inner(
    certs: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    client_ca: Option<Vec<CertificateDer<'static>>>,
    verification: TlsVerification,
) -> Result<Arc<ServerConfig>> {
    let config = if let Some(ca_certs) = client_ca {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(ca_certs);
        let builder = WebPkiClientVerifier::builder(Arc::new(roots));
        let verifier = if verification == TlsVerification::Verify {
            builder.allow_unauthenticated().build()
        } else {
            builder.build()
        }
        .map_err(|e| anyhow!("invalid client CA verifier: {e}"))?;
        ServerConfig::builder()
            .with_client_cert_verifier(verifier)
            .with_single_cert(certs, key)
            .map_err(|e| anyhow!("invalid server TLS certificate/key: {e}"))?
    } else {
        ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(|e| anyhow!("invalid server TLS certificate/key: {e}"))?
    };
    Ok(Arc::new(config))
}

#[cfg(test)]
pub(crate) mod test_certs {
    /// Test-only CA certificate (valid until 2126).
    pub const CA_CERT_PEM: &[u8] = b"\
-----BEGIN CERTIFICATE-----\n\
MIIBnTCCAUOgAwIBAgIUAo72kXwMhhSl/zxCeGEQ2MQEx40wCgYIKoZIzj0EAwIw\n\
GzEZMBcGA1UEAwwQU2VraG1ldFgtVGVzdC1DQTAgFw0yNjEyMTcxODE1MTNaGA8y\n\
MTI2MTEyMzE4MTUxM1owGzEZMBcGA1UEAwwQU2VraG1ldFgtVGVzdC1DQTBZMBMG\n\
ByqGSM49AgEGCCqGSM49AwEHA0IABNQXUsGJAEgyj3VPzSd7/hnH6jd+GnCJY+r6\n\
cv9x8AiTFDviAVpnxbBtAfE+Q2YATsBLLM8G7VRHbc1WrgHHREOjYzBhMB0GA1Ud\n\
DgQWBBRgd/xHzU7YOrYc3R/KvSpduapxiDAfBgNVHSMEGDAWgBRgd/xHzU7YOrYc\n\
3R/KvSpduapxiDAPBgNVHRMBAf8EBTADAQH/MA4GA1UdDwEB/wQEAwIBBjAKBggq\n\
hkjOPQQDAgNIADBFAiEAxXKLAgxNSd2RXSkKst8IhikJRX0J6ddw61to3nJcnYIC\n\
IEYceAvS+NBmgZMYDTtmHl6g8Ce13i0kXbwN2Vktw/Lm\n\
-----END CERTIFICATE-----\n";

    /// Test-only localhost / 127.0.0.1 leaf certificate signed by `CA_CERT_PEM`.
    pub const LOCALHOST_CERT_PEM: &[u8] = b"\
-----BEGIN CERTIFICATE-----\n\
MIIBzzCCAXagAwIBAgIUSq41Fv8GwUxwDC6GW06nzLhauiwwCgYIKoZIzj0EAwIw\n\
GzEZMBcGA1UEAwwQU2VraG1ldFgtVGVzdC1DQTAgFw0yNjEyMTcxODE1MTNaGA8y\n\
MTI2MTEyMzE4MTUxM1owFDESMBAGA1UEAwwJbG9jYWxob3N0MFkwEwYHKoZIzj0C\n\
AQYIKoZIzj0DAQcDQgAEG5mpyDA9pm7JCsxGmpHekRVTqRPVstsAKqLbr7oyywWe\n\
UniKFkwp5BZ0ZZtxGgLfgyDLgyMMXEvB9ArtWdMsOaOBnDCBmTAMBgNVHRMBAf8E\n\
AjAAMA4GA1UdDwEB/wQEAwIHgDAdBgNVHSUEFjAUBggrBgEFBQcDAQYIKwYBBQUH\n\
AwIwGgYDVR0RBBMwEYIJbG9jYWxob3N0hwR/AAABMB0GA1UdDgQWBBSCX2FjsFGR\n\
dVGRXDA+lYXCu8nJ/TAfBgNVHSMEGDAWgBRgd/xHzU7YOrYc3R/KvSpduapxiDAK\n\
BggqhkjOPQQDAgNHADBEAiBISio+Rfh+jISg7XnjwJHeE5kPExwidJgIEI45HmRI\n\
bgIgOy69TRIBBJDICEWcaPnWVewiYOqn1FyL34d2keNMdbU=\n\
-----END CERTIFICATE-----\n";

    /// Matching test-only ECDSA private key for `LOCALHOST_CERT_PEM`.
    pub const LOCALHOST_KEY_PEM: &[u8] = b"\
-----BEGIN PRIVATE KEY-----\n\
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgxq55GkudSr3mMExp\n\
E+Gf0PnXs0uEjHBlIZqCXmVMBGmhRANCAAQbmanIMD2mbskKzEaakd6RFVOpE9Wy\n\
2wAqotuvujLLBZ5SeIoWTCnkFnRlm3EaAt+DIMuDIwxcS8H0Cu1Z0yw5\n\
-----END PRIVATE KEY-----\n";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tls_verification_policy_fails_closed() {
        assert_eq!(TlsVerification::from_stored(0), TlsVerification::Require);
        assert_eq!(TlsVerification::from_stored(1), TlsVerification::Verify);
        assert_eq!(TlsVerification::from_stored(2), TlsVerification::Ignore);
        // Unknown / corrupted values must fail closed to Require (IsiX TLSVerificationPolicy).
        assert_eq!(TlsVerification::from_stored(-1), TlsVerification::Require);
        assert_eq!(TlsVerification::from_stored(3), TlsVerification::Require);
        assert_eq!(TlsVerification::from_stored(99), TlsVerification::Require);

        assert!(TlsVerification::is_recognised(0));
        assert!(TlsVerification::is_recognised(1));
        assert!(TlsVerification::is_recognised(2));
        assert!(!TlsVerification::is_recognised(-1));
        assert!(!TlsVerification::is_recognised(42));

        assert!(TlsVerification::Require.verifies_peer());
        assert!(TlsVerification::Verify.verifies_peer());
        assert!(!TlsVerification::Ignore.verifies_peer());
    }

    #[test]
    fn builds_client_and_server_configs_from_pem() {
        let server = build_server_config_from_pem(
            test_certs::LOCALHOST_CERT_PEM,
            test_certs::LOCALHOST_KEY_PEM,
            None,
            TlsVerification::Require,
        );
        assert!(server.is_ok());

        let client_trusted = build_client_config_from_pem(
            Some(test_certs::CA_CERT_PEM),
            TlsVerification::Require,
            None,
            None,
        );
        assert!(client_trusted.is_ok());

        let client_mtls = build_client_config_from_pem(
            Some(test_certs::CA_CERT_PEM),
            TlsVerification::Require,
            Some(test_certs::LOCALHOST_CERT_PEM),
            Some(test_certs::LOCALHOST_KEY_PEM),
        );
        assert!(client_mtls.is_ok());
    }
}

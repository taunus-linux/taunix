//! TLS 1.3 with self-signed ed25519 certificates on both sides. No CA, no names, no resumption: a
//! peer is the SHA-256 of its certificate, and the handshake proves it holds the key.
use crate::pake::{EXPORTER_LABEL, EXPORTER_LEN};
use crate::Fingerprint;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{ring, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{CertificateError, DigitallySignedStruct, DistinguishedName, SignatureScheme};
use std::sync::Arc;

/// Offered and required by both sides.
pub const ALPN: &[u8] = b"taunus/1";
/// What the phone passes as the server name (never checked).
pub const SERVER_NAME: &str = "taunus";

/// A certificate and its key; the app and the device each keep their own for good.
#[derive(Clone)]
pub struct Identity {
    pub cert: Vec<u8>,
    /// PKCS#8
    pub key: Vec<u8>,
}

impl Identity {
    pub fn generate() -> Result<Identity, rcgen::Error> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519)?;
        let mut params = rcgen::CertificateParams::new(vec![SERVER_NAME.to_string()])?;
        // valid whatever the device's clock says
        params.not_before = rcgen::date_time_ymd(1975, 1, 1);
        params.not_after = rcgen::date_time_ymd(4000, 1, 1);
        let cert = params.self_signed(&key)?;
        Ok(Identity { cert: cert.der().to_vec(), key: key.serialize_der() })
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.cert)
    }

    fn chain(&self) -> (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>) {
        (
            vec![CertificateDer::from(self.cert.clone())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.clone())),
        )
    }
}

// ring, not aws-lc: it cross-compiles for the device and Android without cmake (newer rustls calls
// that deprecated)
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

#[derive(Debug)]
struct Pin(Option<Fingerprint>, Arc<CryptoProvider>);

impl Pin {
    fn check(
        &self,
        cert: &CertificateDer,
        message: &[u8],
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.1.signature_verification_algorithms)
    }
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer,
        _: &[CertificateDer],
        _: &ServerName,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.0 {
            Some(pin) if Fingerprint::of(cert) != pin => Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            )),
            _ => Ok(ServerCertVerified::assertion()),
        }
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".into()))
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.check(c, m, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

impl ClientCertVerifier for Pin {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    // any key may connect; what it may do is decided by its fingerprint
    fn verify_client_cert(
        &self,
        _: &CertificateDer,
        _: &[CertificateDer],
        _: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".into()))
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.check(c, m, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

/// The device's side: every client shows a certificate.
pub fn server_config(me: &Identity) -> Result<Arc<rustls::ServerConfig>, rustls::Error> {
    let (chain, key) = me.chain();
    let mut c = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(Pin(None, provider())))
        .with_single_cert(chain, key)?;
    c.alpn_protocols = vec![ALPN.to_vec()];
    c.send_tls13_tickets = 0;
    c.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    Ok(Arc::new(c))
}

/// The phone's side. `device`: the pinned certificate; None only for a device not yet known (take
/// [`peer`] after the handshake, and check it against the QR code if one was scanned).
pub fn client_config(
    me: &Identity,
    device: Option<Fingerprint>,
) -> Result<Arc<rustls::ClientConfig>, rustls::Error> {
    let (chain, key) = me.chain();
    let mut c = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pin(device, provider())))
        .with_client_auth_cert(chain, key)?;
    c.alpn_protocols = vec![ALPN.to_vec()];
    c.resumption = rustls::client::Resumption::disabled();
    Ok(Arc::new(c))
}

/// Who is on the other end (after the handshake).
pub fn peer<D>(c: &rustls::ConnectionCommon<D>) -> Option<Fingerprint> {
    c.peer_certificates()?.first().map(|c| Fingerprint::of(c))
}

/// The exporter [`crate::pake`] binds to.
pub fn exporter<D>(c: &rustls::ConnectionCommon<D>) -> Result<[u8; EXPORTER_LEN], rustls::Error> {
    c.export_keying_material([0; EXPORTER_LEN], EXPORTER_LABEL, None)
}

#[cfg(test)]
mod tests;

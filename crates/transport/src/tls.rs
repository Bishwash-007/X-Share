//! TLS 1.3 connections with key-pinned peer identity (ADR-006,
//! `docs/PROTOCOL.md` §10.8).
//!
//! Both sides present a self-signed certificate that only carries their
//! ECDSA P-256 device key (mutual TLS). Certificate authorities, names and
//! validity dates play no role: the TLS handshake proves the peer holds the
//! private key of the certificate it presented, and **the caller** decides
//! whether that key is trusted (pinned), unknown, or blocked. Nothing here
//! marks a peer as trusted.
//!
//! Hardening choices:
//! - TLS 1.3 only, `ring` provider, ECDSA P-256/SHA-256 handshake signatures only.
//! - Client certificates are mandatory.
//! - No session resumption, tickets, or 0-RTT data: every connection runs a
//!   full handshake, so the peer certificate and exporter are always fresh.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::NoServerSessionStorage;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    ClientConfig, DigitallySignedStruct, DistinguishedName, Error as TlsError, ServerConfig,
    SignatureScheme,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};
use zeroize::Zeroizing;

use crate::{FrameReader, FrameWriter, TransportError, framed};

/// TLS exporter label for the pairing secret (RFC 8446 §7.5).
pub const PAIRING_EXPORTER_LABEL: &[u8] = b"EXPORTER-xshare-pairing-v1";

/// Length of the exported pairing secret.
pub const PAIRING_SECRET_LEN: usize = 32;

/// Placeholder SNI. Peers do not check names; identity is the pinned key.
const SERVER_NAME: &str = "xshare.invalid";

/// Default time allowed for the TLS handshake after TCP connects.
pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// A framed TLS connection.
pub type TlsFramed = (
    FrameReader<tokio::io::ReadHalf<TlsStream<TcpStream>>>,
    FrameWriter<tokio::io::WriteHalf<TlsStream<TcpStream>>>,
);

/// An established, mutually authenticated TLS 1.3 connection.
///
/// "Authenticated" means the peer proved possession of the key in
/// [`Self::peer_certificate`]. Whether that key is *trusted* is decided by the
/// caller (`xshare-identity`).
pub struct SecureConnection {
    /// Frame reader.
    pub reader: FrameReader<tokio::io::ReadHalf<TlsStream<TcpStream>>>,
    /// Frame writer.
    pub writer: FrameWriter<tokio::io::WriteHalf<TlsStream<TcpStream>>>,
    /// The peer's DER certificate (carries its device public key).
    pub peer_certificate: Vec<u8>,
    /// Secret exported from this TLS session for pairing codes. Both ends of
    /// the same session derive the same value; a man-in-the-middle running
    /// two sessions cannot make them match.
    pub pairing_secret: Zeroizing<[u8; PAIRING_SECRET_LEN]>,
    /// Remote socket address (informational, never identity).
    pub peer_addr: SocketAddr,
}

impl std::fmt::Debug for SecureConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecureConnection")
            .field("peer_addr", &self.peer_addr)
            .finish_non_exhaustive()
    }
}

/// Client and server TLS configuration for one local identity.
#[derive(Clone)]
pub struct TlsContext {
    client: Arc<ClientConfig>,
    server: Arc<ServerConfig>,
}

impl std::fmt::Debug for TlsContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsContext").finish_non_exhaustive()
    }
}

/// The single place the crypto backend is chosen (ADR-006).
///
/// rustls ≥ 0.23.48 deprecates the `ring` provider because it lacks hybrid
/// post-quantum key exchange (X25519MLKEM768). ADR-006 accepts this for the
/// spike to keep mobile cross-compilation simple; switching to `aws-lc-rs`
/// changes only this function and the feature flags.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn tls_error(e: TlsError) -> TransportError {
    TransportError::Tls(e.to_string())
}

impl TlsContext {
    /// Builds configs from this device's DER certificate and PKCS#8 private key.
    pub fn new(cert_der: &[u8], key_pkcs8_der: &[u8]) -> Result<Self, TransportError> {
        let provider = provider();
        let verifier = Arc::new(PeerKeyVerifier {
            algorithms: provider.signature_verification_algorithms,
        });
        let cert = vec![CertificateDer::from(cert_der.to_vec())];
        let key = || PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_pkcs8_der.to_vec()));

        let mut client = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(tls_error)?
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_client_auth_cert(cert.clone(), key())
            .map_err(tls_error)?;
        client.resumption = rustls::client::Resumption::disabled();
        client.enable_early_data = false;

        let mut server = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(tls_error)?
            .with_client_cert_verifier(verifier)
            .with_single_cert(cert, key())
            .map_err(tls_error)?;
        server.session_storage = Arc::new(NoServerSessionStorage {});
        server.send_tls13_tickets = 0;
        server.max_early_data_size = 0;

        Ok(Self {
            client: Arc::new(client),
            server: Arc::new(server),
        })
    }
}

/// Connects to `addr` and completes a mutually authenticated TLS 1.3 handshake.
pub async fn connect(
    ctx: &TlsContext,
    addr: SocketAddr,
    connect_timeout: Duration,
) -> Result<SecureConnection, TransportError> {
    let tcp = timeout(connect_timeout, TcpStream::connect(addr))
        .await
        .map_err(|_| TransportError::Timeout(connect_timeout))??;
    tcp.set_nodelay(true)?;
    let name = ServerName::try_from(SERVER_NAME).map_err(|e| TransportError::Tls(e.to_string()))?;
    let stream = timeout(
        DEFAULT_HANDSHAKE_TIMEOUT,
        TlsConnector::from(ctx.client.clone()).connect(name, tcp),
    )
    .await
    .map_err(|_| TransportError::Timeout(DEFAULT_HANDSHAKE_TIMEOUT))?
    .map_err(handshake_error)?;
    finish(TlsStream::Client(stream), addr)
}

/// Tries `addrs` in order (e.g. a discovered device's candidates) and
/// returns the first successful connection, or the last error.
pub async fn connect_any(
    ctx: &TlsContext,
    addrs: &[SocketAddr],
    per_address_timeout: Duration,
) -> Result<SecureConnection, TransportError> {
    let mut last = TransportError::Tls("no addresses to try".into());
    for addr in addrs {
        match connect(ctx, *addr, per_address_timeout).await {
            Ok(conn) => return Ok(conn),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// A TLS listener.
pub struct TlsListener {
    inner: TcpListener,
    acceptor: TlsAcceptor,
}

impl std::fmt::Debug for TlsListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsListener")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl TlsListener {
    /// Binds to `addr`.
    pub async fn bind(addr: SocketAddr, ctx: &TlsContext) -> Result<Self, TransportError> {
        Ok(Self {
            inner: TcpListener::bind(addr).await?,
            acceptor: TlsAcceptor::from(ctx.server.clone()),
        })
    }

    /// The bound local address.
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.inner.local_addr()?)
    }

    /// Accepts one TCP connection and runs the TLS handshake. A failed
    /// handshake returns an error; the listener stays usable, so callers
    /// should log and keep accepting.
    pub async fn accept(&self) -> Result<SecureConnection, TransportError> {
        let (tcp, peer) = self.inner.accept().await?;
        tcp.set_nodelay(true)?;
        let stream = timeout(DEFAULT_HANDSHAKE_TIMEOUT, self.acceptor.accept(tcp))
            .await
            .map_err(|_| TransportError::Timeout(DEFAULT_HANDSHAKE_TIMEOUT))?
            .map_err(handshake_error)?;
        finish(TlsStream::Server(stream), peer)
    }
}

fn handshake_error(e: std::io::Error) -> TransportError {
    TransportError::Tls(format!("handshake failed: {e}"))
}

fn finish(
    stream: TlsStream<TcpStream>,
    peer_addr: SocketAddr,
) -> Result<SecureConnection, TransportError> {
    let mut secret = Zeroizing::new([0u8; PAIRING_SECRET_LEN]);
    match &stream {
        TlsStream::Client(s) => {
            s.get_ref()
                .1
                .export_keying_material(&mut secret[..], PAIRING_EXPORTER_LABEL, None)
        }
        TlsStream::Server(s) => {
            s.get_ref()
                .1
                .export_keying_material(&mut secret[..], PAIRING_EXPORTER_LABEL, None)
        }
    }
    .map_err(tls_error)?;
    let peer_certificate = {
        let (_, conn) = stream.get_ref();
        let certs = conn
            .peer_certificates()
            .ok_or_else(|| TransportError::Tls("peer presented no certificate".into()))?;
        let [only] = certs else {
            return Err(TransportError::Tls(
                "peer must present exactly one certificate".into(),
            ));
        };
        only.to_vec()
    };
    let (reader, writer) = framed(stream);
    Ok(SecureConnection {
        reader,
        writer,
        peer_certificate,
        pairing_secret: secret,
        peer_addr,
    })
}

/// Accepts any single self-signed certificate whose key proves possession in
/// the handshake. Trust is decided later by pinning (ADR-006).
#[derive(Debug)]
struct PeerKeyVerifier {
    algorithms: WebPkiSupportedAlgorithms,
}

impl PeerKeyVerifier {
    fn check_chain(intermediates: &[CertificateDer<'_>]) -> Result<(), TlsError> {
        if intermediates.is_empty() {
            Ok(())
        } else {
            Err(TlsError::General(
                "certificate chains are not accepted".into(),
            ))
        }
    }
}

const SCHEMES: [SignatureScheme; 1] = [SignatureScheme::ECDSA_NISTP256_SHA256];

impl ServerCertVerifier for PeerKeyVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Self::check_chain(intermediates)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::General("TLS 1.2 is not supported".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        SCHEMES.to_vec()
    }
}

impl ClientCertVerifier for PeerKeyVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, TlsError> {
        Self::check_chain(intermediates)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::General("TLS 1.2 is not supported".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        SCHEMES.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, KeyPair};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use xshare_protocol::MessageType;

    fn identity(alg: &'static rcgen::SignatureAlgorithm) -> (Vec<u8>, Vec<u8>) {
        let key = KeyPair::generate_for(alg).unwrap();
        let cert = CertificateParams::new(vec![SERVER_NAME.into()])
            .unwrap()
            .self_signed(&key)
            .unwrap();
        (cert.der().to_vec(), key.serialize_der())
    }

    fn ctx() -> (TlsContext, Vec<u8>) {
        let (cert, key) = identity(&rcgen::PKCS_ECDSA_P256_SHA256);
        (TlsContext::new(&cert, &key).unwrap(), cert)
    }

    async fn pair(a: &TlsContext, b: &TlsContext) -> (SecureConnection, SecureConnection) {
        let listener = TlsListener::bind("127.0.0.1:0".parse().unwrap(), b)
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let (client, server) =
            tokio::join!(connect(a, addr, Duration::from_secs(5)), listener.accept());
        (client.unwrap(), server.unwrap())
    }

    #[tokio::test]
    async fn mutual_auth_exposes_peer_keys_and_matching_secret() {
        let (a, a_cert) = ctx();
        let (b, b_cert) = ctx();
        let (mut client, mut server) = pair(&a, &b).await;
        assert_eq!(client.peer_certificate, b_cert);
        assert_eq!(server.peer_certificate, a_cert);
        assert_eq!(*client.pairing_secret, *server.pairing_secret);
        assert_ne!(*client.pairing_secret, [0; PAIRING_SECRET_LEN]);

        // Frames flow over the encrypted stream.
        let env = xshare_protocol::Envelope {
            message_id: xshare_protocol::ids::MessageId::parse(
                "6f9619ff-8b86-4d11-b42d-00c04fc964ff",
            )
            .unwrap(),
            session_id: xshare_protocol::ids::SessionId::parse(
                "7f9619ff-8b86-4d11-b42d-00c04fc964ff",
            )
            .unwrap(),
            body: xshare_protocol::MessageBody::TransferStart(
                xshare_protocol::message::TransferRef {
                    transfer_id: xshare_protocol::ids::TransferId::parse(
                        "8f9619ff-8b86-4d11-b42d-00c04fc964ff",
                    )
                    .unwrap(),
                },
            ),
        };
        client.writer.send_message(&env).await.unwrap();
        client.writer.flush().await.unwrap();
        match server.reader.next().await.unwrap() {
            crate::Incoming::Message(got) => {
                assert_eq!(got.body.message_type(), MessageType::TransferStart)
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Records every byte between the peers and checks that a marker sent
    /// inside a data frame never appears on the wire in plaintext.
    #[tokio::test]
    async fn payload_is_encrypted_on_the_wire() {
        use std::sync::{Arc as StdArc, Mutex};
        let (a, _) = ctx();
        let (b, _) = ctx();
        let listener = TlsListener::bind("127.0.0.1:0".parse().unwrap(), &b)
            .await
            .unwrap();
        let target = listener.local_addr().unwrap();
        let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay_addr = relay.local_addr().unwrap();
        let wire = StdArc::new(Mutex::new(Vec::<u8>::new()));
        let rec = wire.clone();
        tokio::spawn(async move {
            let (mut inbound, _) = relay.accept().await.unwrap();
            let mut outbound = TcpStream::connect(target).await.unwrap();
            let mut x = [0u8; 4096];
            let mut y = [0u8; 4096];
            loop {
                tokio::select! {
                    n = inbound.read(&mut x) => {
                        let n = n.unwrap_or(0);
                        if n == 0 { break; }
                        rec.lock().unwrap().extend_from_slice(&x[..n]);
                        if outbound.write_all(&x[..n]).await.is_err() { break; }
                    }
                    n = outbound.read(&mut y) => {
                        let n = n.unwrap_or(0);
                        if n == 0 { break; }
                        rec.lock().unwrap().extend_from_slice(&y[..n]);
                        if inbound.write_all(&y[..n]).await.is_err() { break; }
                    }
                }
            }
        });
        let (client, server) = tokio::join!(
            connect(&a, relay_addr, Duration::from_secs(5)),
            listener.accept()
        );
        let (mut client, mut server) = (client.unwrap(), server.unwrap());
        let marker = b"XSHARE-PLAINTEXT-MARKER-0123456789".repeat(8);
        client.writer.send_data(&marker).await.unwrap();
        client.writer.flush().await.unwrap();
        match server.reader.next().await.unwrap() {
            crate::Incoming::Data(d) => assert_eq!(d, marker),
            other => panic!("unexpected {other:?}"),
        }
        let captured = wire.lock().unwrap().clone();
        assert!(captured.len() > marker.len(), "relay saw the traffic");
        assert!(
            !captured.windows(24).any(|w| w == &marker[..24]),
            "plaintext marker visible on the wire"
        );
    }

    #[tokio::test]
    async fn every_session_has_a_fresh_secret() {
        let (a, _) = ctx();
        let (b, _) = ctx();
        let (c1, _) = pair(&a, &b).await;
        let (c2, _) = pair(&a, &b).await;
        assert_ne!(*c1.pairing_secret, *c2.pairing_secret);
    }

    /// A man-in-the-middle terminates TLS with each victim separately. Both
    /// victims see the MITM's key (not each other's), and their exported
    /// secrets differ, so their pairing codes will not match.
    #[tokio::test]
    async fn man_in_the_middle_cannot_align_secrets() {
        let (alice, _) = ctx();
        let (bob, bob_cert) = ctx();
        let (mallory, mallory_cert) = ctx();
        let (alice_side, mallory_as_server) = pair(&alice, &mallory).await;
        let (mallory_as_client, bob_side) = pair(&mallory, &bob).await;
        assert_eq!(alice_side.peer_certificate, mallory_cert);
        assert_ne!(alice_side.peer_certificate, bob_cert);
        assert_eq!(bob_side.peer_certificate, mallory_cert);
        assert_ne!(*alice_side.pairing_secret, *bob_side.pairing_secret);
        drop((mallory_as_server, mallory_as_client));
    }

    #[tokio::test]
    async fn client_without_certificate_is_rejected() {
        let (b, _) = ctx();
        let listener = TlsListener::bind("127.0.0.1:0".parse().unwrap(), &b)
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let anon = ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PeerKeyVerifier {
                algorithms: provider().signature_verification_algorithms,
            }))
            .with_no_client_auth();
        let client = async {
            let tcp = TcpStream::connect(addr).await.unwrap();
            let mut s = TlsConnector::from(Arc::new(anon))
                .connect(ServerName::try_from(SERVER_NAME).unwrap(), tcp)
                .await?;
            // TLS 1.3 client auth failures surface on first read.
            s.write_all(b"x").await?;
            let mut buf = [0u8; 1];
            s.read(&mut buf).await
        };
        let (client_res, server_res) = tokio::join!(client, listener.accept());
        assert!(server_res.is_err(), "server must reject anonymous clients");
        assert!(client_res.is_err() || client_res.unwrap() == 0);
    }

    #[tokio::test]
    async fn non_p256_keys_are_rejected() {
        let (ed_cert, ed_key) = identity(&rcgen::PKCS_ED25519);
        // Either config building fails, or the handshake does: never success.
        let Ok(ed) = TlsContext::new(&ed_cert, &ed_key) else {
            return;
        };
        let (b, _) = ctx();
        let listener = TlsListener::bind("127.0.0.1:0".parse().unwrap(), &b)
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let (c, s) = tokio::join!(
            connect(&ed, addr, Duration::from_secs(5)),
            listener.accept()
        );
        assert!(c.is_err() || s.is_err());
    }
}

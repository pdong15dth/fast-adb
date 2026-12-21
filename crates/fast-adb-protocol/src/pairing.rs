/**
 * [INPUT]: depends on rustls, tokio_rustls, spake2, hkdf, sha2, aes_gcm, crate::auth::AdbKeyPair, crate::error::ProtocolError
 * [OUTPUT]: provides PairingResult, NoVerifyServerCert, build_tls_client_config, encode_peer_info, decode_peer_info, derive_pairing_aes_key, pair_wireless_device
 * [POS]: Android 11+ Wireless Debugging pairing protocol within fast-adb-protocol; also supplies TLS 1.3 client config for A_STLS
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::sync::Arc;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use hkdf::Hkdf;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
#[allow(deprecated)]
use rustls::crypto::ring::default_provider;
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::auth::AdbKeyPair;
use crate::error::{ProtocolError, Result};

pub const PAIRING_VERSION: u8 = 1;
pub const PAIRING_TYPE_SPAKE2_MSG: u8 = 0;
pub const PAIRING_TYPE_PEER_INFO: u8 = 1;
pub const PEER_INFO_SIZE: usize = 8192;
pub const PEER_INFO_TYPE_RSA_PUB_KEY: u8 = 0;
pub const PEER_INFO_TYPE_DEVICE_GUID: u8 = 1;

const TLS_EXPORT_LABEL: &[u8] = b"adb-label\0";
const HKDF_INFO: &[u8] = b"adb pairing_auth aes-128-gcm key";
const SPAKE2_CLIENT_ID: &[u8] = b"adb pair client";
const SPAKE2_SERVER_ID: &[u8] = b"adb pair server";

#[derive(Debug, Clone)]
pub struct PairingResult {
    pub peer_info_type: u8,
    pub peer_guid: String,
    pub addr: String,
}

#[derive(Debug)]
pub struct NoVerifyServerCert;

impl ServerCertVerifier for NoVerifyServerCert {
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
        #[allow(deprecated)]
        {
            default_provider()
                .signature_verification_algorithms
                .supported_schemes()
        }
    }
}

pub fn build_tls_client_config(keypair: &AdbKeyPair) -> Result<Arc<ClientConfig>> {
    let (cert, key) = keypair.self_signed_tls_identity()?;
    #[allow(deprecated)]
    let provider = Arc::new(default_provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| ProtocolError::Pairing(format!("TLS protocol config error: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(NoVerifyServerCert))
        .with_client_auth_cert(vec![cert], key)
        .map_err(|e| ProtocolError::Pairing(format!("TLS client auth error: {e}")))?;
    Ok(Arc::new(cfg))
}

pub fn derive_pairing_aes_key(spake_shared_key: &[u8]) -> Result<[u8; 16]> {
    let hk = Hkdf::<Sha256>::new(None, spake_shared_key);
    let mut okm = [0u8; 16];
    hk.expand(HKDF_INFO, &mut okm)
        .map_err(|e| ProtocolError::Pairing(format!("HKDF expand failed: {e}")))?;
    Ok(okm)
}

pub fn encode_peer_info(info_type: u8, payload: &[u8]) -> [u8; PEER_INFO_SIZE] {
    let mut buf = [0u8; PEER_INFO_SIZE];
    buf[0] = info_type;
    let n = payload.len().min(PEER_INFO_SIZE - 1);
    buf[1..1 + n].copy_from_slice(&payload[..n]);
    buf
}

pub fn decode_peer_info(raw: &[u8]) -> Result<(u8, String)> {
    if raw.is_empty() {
        return Err(ProtocolError::Pairing("Empty PeerInfo payload".to_string()));
    }
    let info_type = raw[0];
    let slice = &raw[1..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    Ok((info_type, String::from_utf8_lossy(&slice[..end]).into_owned()))
}

pub fn build_nonce(seq: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[0..8].copy_from_slice(&seq.to_le_bytes());
    nonce
}

pub fn encrypt_peer_info(key: &[u8; 16], seq: u64, plaintext: &[u8]) -> Result<Vec<u8>> {
    let cipher = Aes128Gcm::new_from_slice(key)
        .map_err(|e| ProtocolError::Pairing(format!("AES key error: {e}")))?;
    let nonce = build_nonce(seq);
    cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext)
        .map_err(|e| ProtocolError::Pairing(format!("AES-GCM encrypt failed: {e}")))
}

pub fn decrypt_peer_info(key: &[u8; 16], seq: u64, ciphertext: &[u8]) -> Result<Vec<u8>> {
    let cipher = Aes128Gcm::new_from_slice(key)
        .map_err(|e| ProtocolError::Pairing(format!("AES key error: {e}")))?;
    let nonce = build_nonce(seq);
    cipher
        .decrypt(Nonce::from_slice(&nonce), ciphertext)
        .map_err(|e| ProtocolError::Pairing(format!("AES-GCM decrypt failed: {e}")))
}

pub async fn write_pairing_packet<W: AsyncWrite + Unpin + ?Sized>(
    writer: &mut W,
    packet_type: u8,
    payload: &[u8],
) -> Result<()> {
    let mut hdr = [0u8; 6];
    hdr[0] = PAIRING_VERSION;
    hdr[1] = packet_type;
    hdr[2..6].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    writer.write_all(&hdr).await?;
    writer.write_all(payload).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_pairing_packet<R: AsyncRead + Unpin + ?Sized>(
    reader: &mut R,
) -> Result<(u8, Vec<u8>)> {
    let mut hdr = [0u8; 6];
    reader.read_exact(&mut hdr).await?;
    let version = hdr[0];
    if version != PAIRING_VERSION {
        return Err(ProtocolError::Pairing(format!(
            "Unsupported pairing packet version: {version}"
        )));
    }
    let packet_type = hdr[1];
    let len = u32::from_be_bytes(hdr[2..6].try_into().unwrap()) as usize;
    if len > 16 * 1024 {
        return Err(ProtocolError::Pairing(format!(
            "Pairing payload too large: {len}"
        )));
    }
    let mut payload = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut payload).await?;
    }
    Ok((packet_type, payload))
}

// Thuc hien TLS 1.3 + SPAKE2 + HKDF-SHA256 + AES-128-GCM PeerInfo exchange
pub async fn pair_wireless_device(
    addr: &str,
    code: &str,
    keypair: &AdbKeyPair,
) -> Result<PairingResult> {
    let tcp = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
        .await
        .map_err(|_| ProtocolError::Pairing(format!("Pairing TCP connect timeout: {addr}")))?
        .map_err(ProtocolError::Io)?;
    let _ = tcp.set_nodelay(true);

    let tls_cfg = build_tls_client_config(keypair)?;
    let connector = TlsConnector::from(tls_cfg);
    let server_name = ServerName::try_from("adb.local".to_string())
        .map_err(|e| ProtocolError::Pairing(format!("Invalid TLS server name: {e}")))?;
    let mut tls = tokio::time::timeout(
        Duration::from_secs(5),
        connector.connect(server_name, tcp),
    )
    .await
    .map_err(|_| ProtocolError::Pairing("TLS 1.3 pairing handshake timeout".to_string()))?
    .map_err(|e| ProtocolError::Pairing(format!("TLS 1.3 handshake failed: {e}")))?;

    // Export 64 bytes tu phien TLS 1.3 lam vat lieu mat khau SPAKE2
    let mut exported = [0u8; 64];
    tls.get_ref()
        .1
        .export_keying_material(&mut exported, TLS_EXPORT_LABEL, None)
        .map_err(|e| ProtocolError::Pairing(format!("TLS exporter failed: {e}")))?;

    let mut password = Vec::with_capacity(code.len() + exported.len());
    password.extend_from_slice(code.trim().as_bytes());
    password.extend_from_slice(&exported);

    let (state, client_msg) = Spake2::<Ed25519Group>::start_a(
        &Password::new(&password),
        &Identity::new(SPAKE2_CLIENT_ID),
        &Identity::new(SPAKE2_SERVER_ID),
    );
    write_pairing_packet(&mut tls, PAIRING_TYPE_SPAKE2_MSG, &client_msg).await?;

    let (resp_type, server_msg) = read_pairing_packet(&mut tls).await?;
    if resp_type != PAIRING_TYPE_SPAKE2_MSG {
        return Err(ProtocolError::Pairing(format!(
            "Expected SPAKE2 packet, got type {resp_type}"
        )));
    }
    let shared_secret = state
        .finish(&server_msg)
        .map_err(|e| ProtocolError::Pairing(format!("SPAKE2 finish failed: {e:?}")))?;
    let aes_key = derive_pairing_aes_key(&shared_secret)?;

    let pub_bytes = keypair.android_public_key_bytes();
    let local_info = encode_peer_info(PEER_INFO_TYPE_RSA_PUB_KEY, &pub_bytes);
    let encrypted = encrypt_peer_info(&aes_key, 0, &local_info)?;
    write_pairing_packet(&mut tls, PAIRING_TYPE_PEER_INFO, &encrypted).await?;

    let (peer_type, peer_ct) = read_pairing_packet(&mut tls).await?;
    if peer_type != PAIRING_TYPE_PEER_INFO {
        return Err(ProtocolError::Pairing(format!(
            "Expected PeerInfo packet, got type {peer_type}"
        )));
    }
    let peer_plain = decrypt_peer_info(&aes_key, 0, &peer_ct)?;
    let (info_type, peer_guid) = decode_peer_info(&peer_plain)?;

    Ok(PairingResult {
        peer_info_type: info_type,
        peer_guid,
        addr: addr.to_string(),
    })
}

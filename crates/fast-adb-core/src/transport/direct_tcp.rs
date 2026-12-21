/**
 * [INPUT]: depends on tokio::net::TcpStream, tokio_rustls, fast_adb_protocol::{AdbKeyPair, AdbMessage, build_tls_client_config}, crate::transport::mux
 * [OUTPUT]: provides DirectTcpTransport implementing multiplexed adbd TCP transport with RSA auth and A_STLS TLS 1.3 upgrade
 * [POS]: standalone direct TCP transport within fast-adb-core; used for emulators/TCP devices and Android 11+ wireless debugging
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::sync::Arc;
use std::time::Duration;

use fast_adb_protocol::{
    A_AUTH, A_CNXN, A_STLS, ADB_AUTH_TOKEN, AdbKeyPair, AdbMessage, MAX_PAYLOAD_V2,
    build_tls_client_config,
};
use rustls_pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;

use crate::error::{CoreError, Result};
use crate::transport::mux::{AdbPacketMux, ReverseTargetRegistry};
use crate::transport::{AdbStream, BoxFuture, DeviceTransport};
use crate::types::TransportKind;

pub struct DirectTcpTransport {
    endpoint: String,
    banner: String,
    mux: Arc<AdbPacketMux>,
}

impl DirectTcpTransport {
    pub async fn connect(endpoint: impl Into<String>, keypair: Arc<AdbKeyPair>) -> Result<Arc<Self>> {
        let endpoint = endpoint.into();
        let mut tcp = tokio::time::timeout(
            Duration::from_secs(3),
            TcpStream::connect(&endpoint),
        )
        .await
        .map_err(|_| CoreError::Timeout(format!("Direct TCP connect timeout: {endpoint}")))?
        .map_err(CoreError::Io)?;
        let _ = tcp.set_nodelay(true);

        let cnxn = AdbMessage::cnxn(MAX_PAYLOAD_V2 as u32);
        tcp.write_all(&cnxn.encode()).await?;
        tcp.flush().await?;

        let mut sent_pubkey = false;
        let mut upgraded_tls = false;
        let mut maybe_tls_stream = None;
        let mut plain_stream = Some(tcp);

        let (max_payload, banner) = loop {
            let msg = if let Some(ref mut tls) = maybe_tls_stream {
                tokio::time::timeout(
                    Duration::from_secs(5),
                    AdbMessage::read_from(tls, MAX_PAYLOAD_V2),
                )
                .await
                .map_err(|_| CoreError::Timeout(format!("ADB TLS handshake timeout: {endpoint}")))??
            } else {
                let s = plain_stream.as_mut().unwrap();
                tokio::time::timeout(
                    Duration::from_secs(5),
                    AdbMessage::read_from(s, MAX_PAYLOAD_V2),
                )
                .await
                .map_err(|_| CoreError::Timeout(format!("ADB handshake timeout: {endpoint}")))??
            };

            match msg.command {
                A_STLS if !upgraded_tls => {
                    let s = plain_stream.as_mut().unwrap();
                    s.write_all(&AdbMessage::stls().encode()).await?;
                    s.flush().await?;
                    let raw = plain_stream.take().unwrap();
                    let cfg = build_tls_client_config(&keypair)?;
                    let connector = TlsConnector::from(cfg);
                    let server_name = ServerName::try_from("adb.local".to_string())
                        .map_err(|e| CoreError::AgentError(format!("Invalid TLS name: {e}")))?;
                    let tls = tokio::time::timeout(
                        Duration::from_secs(5),
                        connector.connect(server_name, raw),
                    )
                    .await
                    .map_err(|_| CoreError::Timeout("A_STLS TLS handshake timeout".to_string()))?
                    .map_err(|e| CoreError::AgentError(format!("A_STLS TLS error: {e}")))?;
                    maybe_tls_stream = Some(tls);
                    upgraded_tls = true;
                }
                A_AUTH if msg.arg0 == ADB_AUTH_TOKEN => {
                    let resp = if !sent_pubkey {
                        sent_pubkey = true;
                        AdbMessage::auth_signature(keypair.sign_token(&msg.data)?)
                    } else {
                        AdbMessage::auth_pubkey(keypair.android_public_key_bytes())
                    };
                    if let Some(ref mut tls) = maybe_tls_stream {
                        tls.write_all(&resp.encode()).await?;
                        tls.flush().await?;
                    } else {
                        let s = plain_stream.as_mut().unwrap();
                        s.write_all(&resp.encode()).await?;
                        s.flush().await?;
                    }
                }
                A_CNXN => {
                    let negotiated = (msg.arg1 as usize).clamp(4096, MAX_PAYLOAD_V2);
                    let banner = String::from_utf8_lossy(&msg.data)
                        .trim_end_matches('\0')
                        .to_string();
                    break (negotiated, banner);
                }
                other => {
                    return Err(CoreError::AgentError(format!(
                        "Unexpected command during ADB handshake: {other:#010x}"
                    )));
                }
            }
        };

        let reverse = ReverseTargetRegistry::new();
        let (write_tx, write_rx) = mpsc::unbounded_channel::<AdbMessage>();
        let mux = AdbPacketMux::new(write_tx, max_payload, reverse);

        if let Some(tls) = maybe_tls_stream {
            spawn_mux_io(tls, write_rx, Arc::clone(&mux), max_payload);
        } else {
            spawn_mux_io(plain_stream.unwrap(), write_rx, Arc::clone(&mux), max_payload);
        }

        Ok(Arc::new(Self {
            endpoint,
            banner,
            mux,
        }))
    }

    pub fn banner(&self) -> &str {
        &self.banner
    }
}

fn spawn_mux_io<S>(
    stream: S,
    mut write_rx: mpsc::UnboundedReceiver<AdbMessage>,
    mux: Arc<AdbPacketMux>,
    max_payload: usize,
) where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let (mut reader, mut writer) = tokio::io::split(stream);
    let w_mux = Arc::clone(&mux);
    tokio::spawn(async move {
        while let Some(msg) = write_rx.recv().await {
            if writer.write_all(&msg.encode()).await.is_err() {
                break;
            }
            if write_rx.is_empty() && writer.flush().await.is_err() {
                break;
            }
        }
        w_mux.mark_dead();
    });

    tokio::spawn(async move {
        while let Ok(msg) = AdbMessage::read_from(&mut reader, max_payload).await {
            mux.handle_incoming(msg).await;
        }
        mux.fail_all_slots("Direct TCP transport closed").await;
    });
}

impl DeviceTransport for DirectTcpTransport {
    fn open_stream<'a>(&'a self, service: &'a str) -> BoxFuture<'a, Result<Box<dyn AdbStream>>> {
        Box::pin(async move {
            let s = self.mux.open_stream(service).await?;
            Ok(Box::new(s) as Box<dyn AdbStream>)
        })
    }

    fn serial(&self) -> &str {
        &self.endpoint
    }

    fn kind(&self) -> TransportKind {
        TransportKind::DirectTcp
    }

    fn endpoint(&self) -> Option<&str> {
        Some(&self.endpoint)
    }

    fn is_alive(&self) -> bool {
        self.mux.is_alive()
    }

    fn reverse_registry(&self) -> Option<Arc<ReverseTargetRegistry>> {
        Some(self.mux.reverse_registry())
    }

    fn features(&self) -> BoxFuture<'_, Result<Vec<String>>> {
        let features = crate::transport::parse_banner_features(&self.banner);
        Box::pin(async move { Ok(features) })
    }
}

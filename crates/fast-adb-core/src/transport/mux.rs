/**
 * [INPUT]: depends on bytes, tokio::sync::{mpsc, oneshot, Mutex, RwLock}, tokio::net::TcpStream, fast_adb_protocol::AdbMessage
 * [OUTPUT]: provides AdbPacketMux, MuxAdbStream, and ReverseTargetRegistry shared by DirectTcpTransport and DirectUsbTransport
 * [POS]: core multiplexed adbd packet state machine within fast-adb-core/transport; handles A_OPEN/A_OKAY/A_WRTE/A_CLSE and device-initiated reverse A_OPEN
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::{Buf, Bytes};
use fast_adb_protocol::{A_CLSE, A_OKAY, A_OPEN, A_WRTE, AdbMessage};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, RwLock, mpsc, oneshot};

use crate::error::{CoreError, Result};

#[derive(Default)]
pub struct ReverseTargetRegistry {
    // key = remote spec (e.g. "tcp:8080"), value = local spec (e.g. "tcp:9000")
    rules: RwLock<HashMap<String, String>>,
}

impl ReverseTargetRegistry {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub async fn insert(&self, remote: String, local: String) {
        self.rules.write().await.insert(remote, local);
    }

    pub async fn remove(&self, remote: &str) {
        self.rules.write().await.remove(remote);
    }

    pub async fn clear(&self) {
        self.rules.write().await.clear();
    }

    pub async fn get(&self, remote: &str) -> Option<String> {
        self.rules.read().await.get(remote).cloned()
    }
}

struct StreamSlot {
    remote_id: Option<u32>,
    open_tx: Option<oneshot::Sender<Result<u32>>>,
    write_ack_tx: Option<oneshot::Sender<()>>,
    rx_tx: mpsc::Sender<Bytes>,
}

pub struct AdbPacketMux {
    slots: Mutex<HashMap<u32, StreamSlot>>,
    write_tx: mpsc::UnboundedSender<AdbMessage>,
    alive: AtomicBool,
    next_local_id: AtomicU32,
    max_payload: usize,
    reverse: Arc<ReverseTargetRegistry>,
}

impl AdbPacketMux {
    pub fn new(
        write_tx: mpsc::UnboundedSender<AdbMessage>,
        max_payload: usize,
        reverse: Arc<ReverseTargetRegistry>,
    ) -> Arc<Self> {
        Arc::new(Self {
            slots: Mutex::new(HashMap::new()),
            write_tx,
            alive: AtomicBool::new(true),
            next_local_id: AtomicU32::new(1),
            max_payload: max_payload.max(4096),
            reverse,
        })
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub fn mark_dead(&self) {
        self.alive.store(false, Ordering::Release);
    }

    pub fn reverse_registry(&self) -> Arc<ReverseTargetRegistry> {
        Arc::clone(&self.reverse)
    }

    pub async fn fail_all_slots(&self, reason: &str) {
        self.mark_dead();
        let mut slots = self.slots.lock().await;
        for (_, slot) in slots.drain() {
            if let Some(tx) = slot.open_tx {
                let _ = tx.send(Err(CoreError::Io(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    reason.to_string(),
                ))));
            }
            drop(slot.write_ack_tx);
            drop(slot.rx_tx);
        }
    }

    pub async fn handle_incoming(self: &Arc<Self>, msg: AdbMessage) {
        match msg.command {
            A_OKAY => {
                let remote_id = msg.arg0;
                let local_id = msg.arg1;
                let mut slots = self.slots.lock().await;
                if let Some(slot) = slots.get_mut(&local_id) {
                    slot.remote_id = Some(remote_id);
                    if let Some(tx) = slot.open_tx.take() {
                        let _ = tx.send(Ok(remote_id));
                    } else if let Some(tx) = slot.write_ack_tx.take() {
                        let _ = tx.send(());
                    }
                }
            }
            A_WRTE => {
                let remote_id = msg.arg0;
                let local_id = msg.arg1;
                let rx_tx = {
                    let mut slots = self.slots.lock().await;
                    slots.get_mut(&local_id).map(|s| {
                        s.remote_id = Some(remote_id);
                        s.rx_tx.clone()
                    })
                };
                if let Some(tx) = rx_tx {
                    let _ = tx.send(msg.data).await;
                    let _ = self.write_tx.send(AdbMessage::okay(local_id, remote_id));
                } else {
                    let _ = self.write_tx.send(AdbMessage::close(local_id, remote_id));
                }
            }
            A_CLSE => {
                let local_id = msg.arg1;
                let mut slots = self.slots.lock().await;
                if let Some(slot) = slots.remove(&local_id) {
                    if let Some(tx) = slot.open_tx {
                        let _ = tx.send(Err(CoreError::Io(io::Error::new(
                            io::ErrorKind::ConnectionReset,
                            "Remote closed stream before open",
                        ))));
                    }
                    drop(slot.write_ack_tx);
                    drop(slot.rx_tx);
                }
            }
            A_OPEN => {
                // Reverse port forwarding: thiet bi mo ket noi nguoc ve host
                let remote_id = msg.arg0;
                let service = String::from_utf8_lossy(&msg.data)
                    .trim_end_matches('\0')
                    .to_string();
                let mux = Arc::clone(self);
                tokio::spawn(async move {
                    mux.accept_reverse_open(remote_id, service).await;
                });
            }
            _ => {}
        }
    }

    async fn accept_reverse_open(self: &Arc<Self>, remote_id: u32, service: String) {
        let target_spec = self.reverse.get(&service).await.unwrap_or(service.clone());
        let Some(port_str) = target_spec.strip_prefix("tcp:") else {
            let _ = self.write_tx.send(AdbMessage::close(0, remote_id));
            return;
        };
        let Ok(port) = port_str.parse::<u16>() else {
            let _ = self.write_tx.send(AdbMessage::close(0, remote_id));
            return;
        };
        let Ok(mut local_sock) = TcpStream::connect(("127.0.0.1", port)).await else {
            let _ = self.write_tx.send(AdbMessage::close(0, remote_id));
            return;
        };
        let _ = local_sock.set_nodelay(true);

        let local_id = self.next_local_id.fetch_add(1, Ordering::Relaxed);
        let (rx_tx, rx_rx) = mpsc::channel(128);
        self.slots.lock().await.insert(
            local_id,
            StreamSlot {
                remote_id: Some(remote_id),
                open_tx: None,
                write_ack_tx: None,
                rx_tx,
            },
        );
        let _ = self.write_tx.send(AdbMessage::okay(local_id, remote_id));

        let mut mux_stream = MuxAdbStream {
            mux: Arc::clone(self),
            local_id,
            remote_id,
            read_buf: Bytes::new(),
            rx_rx,
            pending_write_ack: None,
            closed: false,
        };
        let _ = tokio::io::copy_bidirectional(&mut mux_stream, &mut local_sock).await;
        let _ = mux_stream.shutdown().await;
    }

    pub async fn open_stream(self: &Arc<Self>, service: &str) -> Result<MuxAdbStream> {
        if !self.is_alive() {
            return Err(CoreError::Io(io::Error::new(
                io::ErrorKind::NotConnected,
                "ADB multiplex transport is closed",
            )));
        }
        let local_id = self.next_local_id.fetch_add(1, Ordering::Relaxed);
        let (open_tx, open_rx) = oneshot::channel();
        let (rx_tx, rx_rx) = mpsc::channel(128);

        self.slots.lock().await.insert(
            local_id,
            StreamSlot {
                remote_id: None,
                open_tx: Some(open_tx),
                write_ack_tx: None,
                rx_tx,
            },
        );

        self.write_tx
            .send(AdbMessage::open(local_id, service))
            .map_err(|_| {
                CoreError::Io(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "ADB transport writer task stopped",
                ))
            })?;

        let remote_id = tokio::time::timeout(Duration::from_secs(5), open_rx)
            .await
            .map_err(|_| CoreError::Timeout(format!("Timeout opening ADB service: {service}")))?
            .map_err(|_| {
                CoreError::Io(io::Error::new(
                    io::ErrorKind::ConnectionReset,
                    "Stream slot dropped during open",
                ))
            })??;

        Ok(MuxAdbStream {
            mux: Arc::clone(self),
            local_id,
            remote_id,
            read_buf: Bytes::new(),
            rx_rx,
            pending_write_ack: None,
            closed: false,
        })
    }
}

pub struct MuxAdbStream {
    mux: Arc<AdbPacketMux>,
    local_id: u32,
    remote_id: u32,
    read_buf: Bytes,
    rx_rx: mpsc::Receiver<Bytes>,
    pending_write_ack: Option<(oneshot::Receiver<()>, usize)>,
    closed: bool,
}

impl AsyncRead for MuxAdbStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.read_buf.has_remaining() {
            let n = self.read_buf.remaining().min(buf.remaining());
            buf.put_slice(&self.read_buf[..n]);
            self.read_buf.advance(n);
            return Poll::Ready(Ok(()));
        }
        match Pin::new(&mut self.rx_rx).poll_recv(cx) {
            Poll::Ready(Some(chunk)) => {
                let n = chunk.len().min(buf.remaining());
                buf.put_slice(&chunk[..n]);
                if n < chunk.len() {
                    self.read_buf = chunk.slice(n..);
                }
                Poll::Ready(Ok(()))
            }
            Poll::Ready(None) => Poll::Ready(Ok(())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl AsyncWrite for MuxAdbStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.closed || !self.mux.is_alive() {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "MuxAdbStream is closed",
            )));
        }
        if let Some((ref mut ack_rx, written_len)) = self.pending_write_ack {
            match Pin::new(ack_rx).poll(cx) {
                Poll::Ready(Ok(())) => {
                    self.pending_write_ack = None;
                    return Poll::Ready(Ok(written_len));
                }
                Poll::Ready(Err(_)) => {
                    self.pending_write_ack = None;
                    self.closed = true;
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "Write ack channel closed",
                    )));
                }
                Poll::Pending => return Poll::Pending,
            }
        }
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }

        let chunk_len = buf.len().min(self.mux.max_payload);
        let data = Bytes::copy_from_slice(&buf[..chunk_len]);
        let (ack_tx, ack_rx) = oneshot::channel();

        let mut slots = match self.mux.slots.try_lock() {
            Ok(g) => g,
            Err(_) => {
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
        };
        if let Some(slot) = slots.get_mut(&self.local_id) {
            slot.write_ack_tx = Some(ack_tx);
        } else {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "Stream closed by peer",
            )));
        }
        drop(slots);

        if self
            .mux
            .write_tx
            .send(AdbMessage::write(self.local_id, self.remote_id, data))
            .is_err()
        {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "Transport writer stopped",
            )));
        }
        self.pending_write_ack = Some((ack_rx, chunk_len));
        cx.waker().wake_by_ref();
        Poll::Pending
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some((ref mut ack_rx, _)) = self.pending_write_ack {
            match Pin::new(ack_rx).poll(cx) {
                Poll::Ready(Ok(())) => {
                    self.pending_write_ack = None;
                    Poll::Ready(Ok(()))
                }
                Poll::Ready(Err(_)) => {
                    self.pending_write_ack = None;
                    Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "Write ack failed on flush",
                    )))
                }
                Poll::Pending => Poll::Pending,
            }
        } else {
            Poll::Ready(Ok(()))
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if !self.closed {
            self.closed = true;
            let _ = self
                .mux
                .write_tx
                .send(AdbMessage::close(self.local_id, self.remote_id));
            if let Ok(mut slots) = self.mux.slots.try_lock() {
                slots.remove(&self.local_id);
            }
        }
        Poll::Ready(Ok(()))
    }
}

impl Drop for MuxAdbStream {
    fn drop(&mut self) {
        if !self.closed {
            self.closed = true;
            let _ = self
                .mux
                .write_tx
                .send(AdbMessage::close(self.local_id, self.remote_id));
            let mux = Arc::clone(&self.mux);
            let local_id = self.local_id;
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    mux.slots.lock().await.remove(&local_id);
                });
            }
        }
    }
}

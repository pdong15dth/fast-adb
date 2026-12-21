/**
 * [INPUT]: depends on serde::{Deserialize, Serialize}, serde_json::Value, tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}
 * [OUTPUT]: provides DEFAULT_DAEMON_PORT, IpcRequest, IpcResponse, write_ipc_frame, read_ipc_frame
 * [POS]: local IPC framing codec within fast-adb-daemon; shared with fast-adb-cli/src/daemon_client.rs
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const DEFAULT_DAEMON_PORT: u16 = 15037;
const MAX_HEADER_LEN: usize = 8 * 1024 * 1024;
const MAX_PAYLOAD_LEN: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcRequest {
    pub id: u64,
    #[serde(default)]
    pub serial: Option<String>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub id: u64,
    pub ok: bool,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub error: Option<String>,
}

impl IpcResponse {
    pub fn ok(id: u64, data: Value) -> Self {
        Self {
            id,
            ok: true,
            data,
            error: None,
        }
    }

    pub fn err(id: u64, error: impl Into<String>) -> Self {
        Self {
            id,
            ok: false,
            data: Value::Null,
            error: Some(error.into()),
        }
    }
}

pub async fn write_ipc_frame<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    header: &T,
    payload: &[u8],
) -> anyhow::Result<()> {
    let header_bytes = serde_json::to_vec(header)?;
    if header_bytes.len() > MAX_HEADER_LEN {
        anyhow::bail!("IPC header too large: {}", header_bytes.len());
    }
    if payload.len() > MAX_PAYLOAD_LEN {
        anyhow::bail!("IPC payload too large: {}", payload.len());
    }
    let mut buf = Vec::with_capacity(8 + header_bytes.len() + payload.len());
    buf.extend_from_slice(&(header_bytes.len() as u32).to_be_bytes());
    buf.extend_from_slice(&header_bytes);
    buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    buf.extend_from_slice(payload);
    writer.write_all(&buf).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_ipc_frame<R: AsyncRead + Unpin, T: for<'de> Deserialize<'de>>(
    reader: &mut R,
) -> anyhow::Result<(T, Vec<u8>)> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let header_len = u32::from_be_bytes(len_buf) as usize;
    if header_len == 0 || header_len > MAX_HEADER_LEN {
        anyhow::bail!("Invalid IPC header length: {header_len}");
    }
    let mut header_bytes = vec![0u8; header_len];
    reader.read_exact(&mut header_bytes).await?;
    let header: T = serde_json::from_slice(&header_bytes)?;

    reader.read_exact(&mut len_buf).await?;
    let payload_len = u32::from_be_bytes(len_buf) as usize;
    if payload_len > MAX_PAYLOAD_LEN {
        anyhow::bail!("Invalid IPC payload length: {payload_len}");
    }
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut payload).await?;
    }
    Ok((header, payload))
}

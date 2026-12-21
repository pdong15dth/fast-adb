/**
 * [INPUT]: depends on tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, serde_json::Value, crate::error::CoreError
 * [OUTPUT]: provides AgentResponse, send_request, read_response matching device-agent/Protocol.java byte-for-byte
 * [POS]: host-side warm agent RPC codec within fast-adb-core; used by WarmAgentClient
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::{CoreError, Result};

pub const MAX_HEADER_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct AgentResponse {
    pub data: Value,
    pub payload: Vec<u8>,
}

pub async fn send_request<W: AsyncWrite + Unpin + ?Sized>(
    writer: &mut W,
    header: &Value,
    payload: &[u8],
) -> Result<()> {
    let header_bytes = serde_json::to_vec(header)?;
    if header_bytes.is_empty() || header_bytes.len() > MAX_HEADER_BYTES {
        return Err(CoreError::InvalidArgument(format!(
            "Invalid agent request header length: {}",
            header_bytes.len()
        )));
    }
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(CoreError::InvalidArgument(format!(
            "Invalid agent request payload length: {}",
            payload.len()
        )));
    }
    let mut frame = Vec::with_capacity(8 + header_bytes.len() + payload.len());
    frame.extend_from_slice(&(header_bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(&header_bytes);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(payload);
    writer.write_all(&frame).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_response<R: AsyncRead + Unpin + ?Sized>(reader: &mut R) -> Result<AgentResponse> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let header_len = u32::from_be_bytes(len_buf) as usize;
    if header_len == 0 || header_len > MAX_HEADER_BYTES {
        return Err(CoreError::AgentError(format!(
            "Invalid agent response header length: {header_len}"
        )));
    }

    let mut header_bytes = vec![0u8; header_len];
    reader.read_exact(&mut header_bytes).await?;
    let header: Value = serde_json::from_slice(&header_bytes)?;

    reader.read_exact(&mut len_buf).await?;
    let payload_len = u32::from_be_bytes(len_buf) as usize;
    if payload_len > MAX_PAYLOAD_BYTES {
        return Err(CoreError::AgentError(format!(
            "Invalid agent response payload length: {payload_len}"
        )));
    }
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut payload).await?;
    }

    let ok = header.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    if !ok {
        let msg = header
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown agent error");
        return Err(CoreError::AgentError(msg.to_string()));
    }
    let data = header.get("data").cloned().unwrap_or(Value::Null);
    Ok(AgentResponse { data, payload })
}

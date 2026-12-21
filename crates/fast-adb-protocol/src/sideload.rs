/**
 * [INPUT]: depends on tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, crate::error::ProtocolError
 * [OUTPUT]: provides SIDELOAD_BLOCK_SIZE, SideloadStats, and run_sideload_stream
 * [POS]: OTA sideload streaming codec within fast-adb-protocol; used by fast-adb-core/src/system.rs
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::{ProtocolError, Result};

pub const SIDELOAD_BLOCK_SIZE: usize = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SideloadStats {
    pub blocks_sent: u64,
    pub bytes_sent: u64,
}

// Giao thuc sideload-host: thiet bi gui 8-byte ASCII so block, hoac DONEDONE / FAILFAIL
pub async fn run_sideload_stream<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    ota_bytes: &[u8],
    block_size: usize,
) -> Result<SideloadStats> {
    let mut cmd = [0u8; 8];
    let mut blocks_sent = 0u64;
    let mut bytes_sent = 0u64;

    loop {
        stream.read_exact(&mut cmd).await?;
        let text = std::str::from_utf8(&cmd)
            .map_err(|_| ProtocolError::Sideload(format!("Non-UTF8 sideload command: {cmd:?}")))?;
        if text == "DONEDONE" {
            return Ok(SideloadStats {
                blocks_sent,
                bytes_sent,
            });
        }
        if text == "FAILFAIL" {
            return Err(ProtocolError::Sideload(
                "Device aborted sideload with FAILFAIL".to_string(),
            ));
        }
        let block_idx: usize = text
            .trim()
            .parse()
            .map_err(|_| ProtocolError::Sideload(format!("Invalid block request: '{text}'")))?;
        let offset = block_idx.saturating_mul(block_size);
        if offset >= ota_bytes.len() {
            return Err(ProtocolError::Sideload(format!(
                "Requested block {block_idx} out of range (size={})",
                ota_bytes.len()
            )));
        }
        let end = (offset + block_size).min(ota_bytes.len());
        let slice = &ota_bytes[offset..end];
        stream.write_all(slice).await?;
        stream.flush().await?;
        blocks_sent += 1;
        bytes_sent += slice.len() as u64;
    }
}

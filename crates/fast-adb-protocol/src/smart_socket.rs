/**
 * [INPUT]: depends on tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt} and crate::error::ProtocolError
 * [OUTPUT]: provides smart-socket helpers (encode_smart_command, write_smart_command, read_status, read_length_prefixed, read_length_prefixed_string, write_okay, write_fail)
 * [POS]: host-server framing codec within fast-adb-protocol; used by both AdbServerTransport and AdbCompatServer
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::{ProtocolError, Result};

// --- Ma hoa lenh smart-socket theo dinh dang 4 ky tu hex + noi dung ---
pub fn encode_smart_command(cmd: &str) -> Vec<u8> {
    let mut buf = Vec::with_capacity(4 + cmd.len());
    let len_hex = format!("{:04x}", cmd.len());
    buf.extend_from_slice(len_hex.as_bytes());
    buf.extend_from_slice(cmd.as_bytes());
    buf
}

pub async fn write_smart_command<W: AsyncWrite + Unpin>(writer: &mut W, cmd: &str) -> Result<()> {
    if cmd.len() > 0xffff {
        return Err(ProtocolError::PayloadTooLarge {
            len: cmd.len(),
            max: 0xffff,
        });
    }
    let bytes = encode_smart_command(cmd);
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_status<R: AsyncRead + Unpin>(reader: &mut R) -> Result<()> {
    let mut status = [0u8; 4];
    reader.read_exact(&mut status).await?;
    match &status {
        b"OKAY" => Ok(()),
        b"FAIL" => {
            let msg = read_length_prefixed_string(reader).await.unwrap_or_default();
            Err(ProtocolError::ServerFail(msg))
        }
        other => Err(ProtocolError::InvalidStatus(*other)),
    }
}

pub async fn read_length_prefixed<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len_str = std::str::from_utf8(&len_buf)
        .map_err(|_| ProtocolError::InvalidHexLength(format!("{len_buf:?}")))?;
    let len = usize::from_str_radix(len_str, 16)
        .map_err(|_| ProtocolError::InvalidHexLength(len_str.to_string()))?;
    let mut data = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut data).await?;
    }
    Ok(data)
}

pub async fn read_length_prefixed_string<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String> {
    let bytes = read_length_prefixed(reader).await?;
    Ok(String::from_utf8(bytes)?)
}

pub async fn read_smart_command<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String> {
    read_length_prefixed_string(reader).await
}

pub async fn write_okay<W: AsyncWrite + Unpin>(writer: &mut W) -> Result<()> {
    writer.write_all(b"OKAY").await?;
    writer.flush().await?;
    Ok(())
}

pub async fn write_okay_with_payload<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &str,
) -> Result<()> {
    let mut buf = Vec::with_capacity(8 + payload.len());
    buf.extend_from_slice(b"OKAY");
    buf.extend_from_slice(format!("{:04x}", payload.len()).as_bytes());
    buf.extend_from_slice(payload.as_bytes());
    writer.write_all(&buf).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn write_fail<W: AsyncWrite + Unpin>(writer: &mut W, message: &str) -> Result<()> {
    let truncated = if message.len() > 0xffff {
        &message[..0xffff]
    } else {
        message
    };
    let mut buf = Vec::with_capacity(8 + truncated.len());
    buf.extend_from_slice(b"FAIL");
    buf.extend_from_slice(format!("{:04x}", truncated.len()).as_bytes());
    buf.extend_from_slice(truncated.as_bytes());
    writer.write_all(&buf).await?;
    writer.flush().await?;
    Ok(())
}

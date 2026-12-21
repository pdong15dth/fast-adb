/**
 * [INPUT]: depends on tokio::io::{AsyncRead, AsyncReadExt}, crate::error::Result
 * [OUTPUT]: provides shell_v2 packet ID constants, ShellOutput, encode_shell_v2_packet, encode_window_size, read_shell_v2_packet, read_shell_v2_output
 * [POS]: ADB `shell,v2` framing & demultiplexer within fast-adb-protocol; supports non-interactive and interactive PTY shells
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::error::Result;

pub const ID_STDIN: u8 = 0;
pub const ID_STDOUT: u8 = 1;
pub const ID_STDERR: u8 = 2;
pub const ID_EXIT: u8 = 3;
pub const ID_CLOSE_STDIN: u8 = 4;
pub const ID_WINDOW_SIZE_CHANGE: u8 = 5;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_code: i32,
}

pub fn encode_shell_v2_packet(id: u8, payload: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(5 + payload.len());
    buf.push(id);
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload);
    buf
}

pub fn encode_window_size(rows: u16, cols: u16) -> Vec<u8> {
    let text = format!("{rows}x{cols},0x0\0");
    encode_shell_v2_packet(ID_WINDOW_SIZE_CHANGE, text.as_bytes())
}

pub async fn read_shell_v2_packet<R: AsyncRead + Unpin + ?Sized>(
    reader: &mut R,
) -> Result<Option<(u8, Vec<u8>)>> {
    let mut hdr = [0u8; 5];
    match reader.read_exact(&mut hdr).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let id = hdr[0];
    let len = u32::from_le_bytes(hdr[1..5].try_into().unwrap()) as usize;
    let mut buf = vec![0u8; len];
    if len > 0 {
        reader.read_exact(&mut buf).await?;
    }
    Ok(Some((id, buf)))
}

pub async fn read_shell_v2_output<R: AsyncRead + Unpin + ?Sized>(
    reader: &mut R,
) -> Result<ShellOutput> {
    let mut out = ShellOutput::default();
    while let Some((id, buf)) = read_shell_v2_packet(reader).await? {
        match id {
            ID_STDOUT => out.stdout.extend_from_slice(&buf),
            ID_STDERR => out.stderr.extend_from_slice(&buf),
            ID_EXIT => {
                out.exit_code = buf.first().copied().unwrap_or(0) as i32;
                break;
            }
            _ => {}
        }
    }
    Ok(out)
}

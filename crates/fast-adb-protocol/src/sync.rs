/**
 * [INPUT]: depends on tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt}, brotli, lz4_flex, zstd, std::time, crate::error::ProtocolError
 * [OUTPUT]: provides SyncCompression, SyncStat, SyncStatV2, SyncDirEntry, SYNC_DATA_MAX, sync_stat, sync_stat_v2, sync_list, sync_send, sync_send_v2, sync_recv, sync_recv_v2, sync_quit
 * [POS]: ADB `sync:` subprotocol v1/v2 codec within fast-adb-protocol; backs single/recursive file push, pull, stat, list, and compressed transfers
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::io::{Cursor, Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::{ProtocolError, Result};

pub const SYNC_DATA_MAX: usize = 65_536;

// --- Co flags cua sendrecv_v2 (theo chuan AOSP adb file_sync_protocol.h) ---
pub const SYNC_FLAG_NONE: u32 = 0;
pub const SYNC_FLAG_BROTLI: u32 = 1;
pub const SYNC_FLAG_LZ4: u32 = 2;
pub const SYNC_FLAG_ZSTD: u32 = 4;
pub const SYNC_FLAG_DRY_RUN: u32 = 0x8000_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncCompression {
    #[default]
    None,
    Brotli,
    Lz4,
    Zstd,
}

impl SyncCompression {
    pub fn flag(self) -> u32 {
        match self {
            Self::None => SYNC_FLAG_NONE,
            Self::Brotli => SYNC_FLAG_BROTLI,
            Self::Lz4 => SYNC_FLAG_LZ4,
            Self::Zstd => SYNC_FLAG_ZSTD,
        }
    }

    pub fn parse(name: &str) -> Self {
        match name.to_lowercase().as_str() {
            "brotli" => Self::Brotli,
            "lz4" => Self::Lz4,
            "zstd" => Self::Zstd,
            "any" => Self::Lz4,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncStat {
    pub mode: u32,
    pub size: u32,
    pub mtime: u32,
}

impl SyncStat {
    pub fn exists(&self) -> bool {
        self.mode != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncStatV2 {
    pub mode: u32,
    pub size: u64,
    pub mtime: i64,
}

impl SyncStatV2 {
    pub fn exists(&self) -> bool {
        self.mode != 0
    }

    pub fn is_dir(&self) -> bool {
        (self.mode & 0o170000) == 0o040000
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncDirEntry {
    pub name: String,
    pub mode: u32,
    pub size: u32,
    pub mtime: u32,
}

impl SyncDirEntry {
    pub fn is_dir(&self) -> bool {
        (self.mode & 0o170000) == 0o040000
    }
}

pub async fn sync_stat<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    remote_path: &str,
) -> Result<SyncStat> {
    let path_bytes = remote_path.as_bytes();
    let mut req = Vec::with_capacity(8 + path_bytes.len());
    req.extend_from_slice(b"STAT");
    req.extend_from_slice(&(path_bytes.len() as u32).to_le_bytes());
    req.extend_from_slice(path_bytes);
    stream.write_all(&req).await?;
    stream.flush().await?;

    let mut hdr = [0u8; 16];
    stream.read_exact(&mut hdr).await?;
    if &hdr[0..4] != b"STAT" {
        return Err(ProtocolError::Sync(format!(
            "Expected STAT response, got {:?}",
            &hdr[0..4]
        )));
    }
    Ok(SyncStat {
        mode: u32::from_le_bytes(hdr[4..8].try_into().unwrap()),
        size: u32::from_le_bytes(hdr[8..12].try_into().unwrap()),
        mtime: u32::from_le_bytes(hdr[12..16].try_into().unwrap()),
    })
}

pub async fn sync_stat_v2<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    remote_path: &str,
) -> Result<SyncStatV2> {
    let path_bytes = remote_path.as_bytes();
    let mut req = Vec::with_capacity(8 + path_bytes.len());
    req.extend_from_slice(b"STA2");
    req.extend_from_slice(&(path_bytes.len() as u32).to_le_bytes());
    req.extend_from_slice(path_bytes);
    stream.write_all(&req).await?;
    stream.flush().await?;

    let mut tag = [0u8; 4];
    stream.read_exact(&mut tag).await?;
    if &tag == b"STA2" {
        let mut body = [0u8; 68];
        stream.read_exact(&mut body).await?;
        let error = u32::from_le_bytes(body[0..4].try_into().unwrap());
        if error != 0 {
            return Ok(SyncStatV2 {
                mode: 0,
                size: 0,
                mtime: 0,
            });
        }
        let mode = u32::from_le_bytes(body[20..24].try_into().unwrap());
        let size = u64::from_le_bytes(body[36..44].try_into().unwrap());
        let mtime = i64::from_le_bytes(body[52..60].try_into().unwrap());
        Ok(SyncStatV2 { mode, size, mtime })
    } else if &tag == b"FAIL" {
        let st = sync_stat(stream, remote_path).await?;
        Ok(SyncStatV2 {
            mode: st.mode,
            size: st.size as u64,
            mtime: st.mtime as i64,
        })
    } else {
        Err(ProtocolError::Sync(format!(
            "Unexpected STA2 response tag: {tag:?}"
        )))
    }
}

pub async fn sync_list<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    remote_dir: &str,
) -> Result<Vec<SyncDirEntry>> {
    let path_bytes = remote_dir.as_bytes();
    let mut req = Vec::with_capacity(8 + path_bytes.len());
    req.extend_from_slice(b"LIST");
    req.extend_from_slice(&(path_bytes.len() as u32).to_le_bytes());
    req.extend_from_slice(path_bytes);
    stream.write_all(&req).await?;
    stream.flush().await?;

    let mut entries = Vec::new();
    let mut hdr = [0u8; 20];
    loop {
        stream.read_exact(&mut hdr[0..4]).await?;
        match &hdr[0..4] {
            b"DENT" => {
                stream.read_exact(&mut hdr[4..20]).await?;
                let mode = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
                let size = u32::from_le_bytes(hdr[8..12].try_into().unwrap());
                let mtime = u32::from_le_bytes(hdr[12..16].try_into().unwrap());
                let name_len = u32::from_le_bytes(hdr[16..20].try_into().unwrap()) as usize;
                let mut name_buf = vec![0u8; name_len];
                if name_len > 0 {
                    stream.read_exact(&mut name_buf).await?;
                }
                entries.push(SyncDirEntry {
                    name: String::from_utf8_lossy(&name_buf).into_owned(),
                    mode,
                    size,
                    mtime,
                });
            }
            b"DONE" => {
                let mut rest = [0u8; 16];
                stream.read_exact(&mut rest).await?;
                break;
            }
            b"FAIL" => {
                let mut len_buf = [0u8; 4];
                stream.read_exact(&mut len_buf).await?;
                let len = u32::from_le_bytes(len_buf) as usize;
                let mut msg = vec![0u8; len];
                if len > 0 {
                    stream.read_exact(&mut msg).await?;
                }
                return Err(ProtocolError::Sync(
                    String::from_utf8_lossy(&msg).into_owned(),
                ));
            }
            other => {
                return Err(ProtocolError::Sync(format!(
                    "Unexpected LIST packet: {other:?}"
                )));
            }
        }
    }
    Ok(entries)
}

pub async fn sync_send<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    remote_path: &str,
    mode: u32,
    data: &[u8],
) -> Result<()> {
    let spec = format!("{remote_path},{mode}");
    let spec_bytes = spec.as_bytes();
    let mut req = Vec::with_capacity(8 + spec_bytes.len());
    req.extend_from_slice(b"SEND");
    req.extend_from_slice(&(spec_bytes.len() as u32).to_le_bytes());
    req.extend_from_slice(spec_bytes);
    stream.write_all(&req).await?;

    send_data_chunks_and_done(stream, data).await
}

// Send v2 (SND2) voi nen LZ4/Brotli va co dry-run (-n)
pub async fn sync_send_v2<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    remote_path: &str,
    mode: u32,
    data: &[u8],
    compression: SyncCompression,
    dry_run: bool,
) -> Result<()> {
    if compression == SyncCompression::None && !dry_run {
        return sync_send(stream, remote_path, mode, data).await;
    }

    let path_bytes = remote_path.as_bytes();
    let mut hdr = Vec::with_capacity(16 + path_bytes.len());
    hdr.extend_from_slice(b"SND2");
    hdr.extend_from_slice(&(path_bytes.len() as u32).to_le_bytes());
    hdr.extend_from_slice(path_bytes);
    hdr.extend_from_slice(b"SND2");
    hdr.extend_from_slice(&mode.to_le_bytes());
    let mut flags = compression.flag();
    if dry_run {
        flags |= SYNC_FLAG_DRY_RUN;
    }
    hdr.extend_from_slice(&flags.to_le_bytes());
    stream.write_all(&hdr).await?;

    let payload = compress_payload(data, compression)?;
    send_data_chunks_and_done(stream, &payload).await
}

async fn send_data_chunks_and_done<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    data: &[u8],
) -> Result<()> {
    let mut chunk_hdr = [0u8; 8];
    chunk_hdr[0..4].copy_from_slice(b"DATA");
    for chunk in data.chunks(SYNC_DATA_MAX) {
        chunk_hdr[4..8].copy_from_slice(&(chunk.len() as u32).to_le_bytes());
        stream.write_all(&chunk_hdr).await?;
        stream.write_all(chunk).await?;
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as u32;
    let mut done = [0u8; 8];
    done[0..4].copy_from_slice(b"DONE");
    done[4..8].copy_from_slice(&now.to_le_bytes());
    stream.write_all(&done).await?;
    stream.flush().await?;

    let mut resp_hdr = [0u8; 8];
    stream.read_exact(&mut resp_hdr).await?;
    let tag = &resp_hdr[0..4];
    let msg_len = u32::from_le_bytes(resp_hdr[4..8].try_into().unwrap()) as usize;
    match tag {
        b"OKAY" => {
            if msg_len > 0 {
                let mut skip = vec![0u8; msg_len];
                stream.read_exact(&mut skip).await?;
            }
            Ok(())
        }
        b"FAIL" => {
            let mut msg_bytes = vec![0u8; msg_len];
            if msg_len > 0 {
                stream.read_exact(&mut msg_bytes).await?;
            }
            let msg = String::from_utf8_lossy(&msg_bytes).into_owned();
            Err(ProtocolError::Sync(msg))
        }
        other => Err(ProtocolError::Sync(format!(
            "Unexpected SEND status: {other:?}"
        ))),
    }
}

pub async fn sync_recv<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    remote_path: &str,
) -> Result<Vec<u8>> {
    let path_bytes = remote_path.as_bytes();
    let mut req = Vec::with_capacity(8 + path_bytes.len());
    req.extend_from_slice(b"RECV");
    req.extend_from_slice(&(path_bytes.len() as u32).to_le_bytes());
    req.extend_from_slice(path_bytes);
    stream.write_all(&req).await?;
    stream.flush().await?;
    read_data_chunks_until_done(stream).await
}

pub async fn sync_recv_v2<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
    remote_path: &str,
    compression: SyncCompression,
) -> Result<Vec<u8>> {
    if compression == SyncCompression::None {
        return sync_recv(stream, remote_path).await;
    }
    let path_bytes = remote_path.as_bytes();
    let mut hdr = Vec::with_capacity(12 + path_bytes.len());
    hdr.extend_from_slice(b"RCV2");
    hdr.extend_from_slice(&(path_bytes.len() as u32).to_le_bytes());
    hdr.extend_from_slice(path_bytes);
    hdr.extend_from_slice(b"RCV2");
    hdr.extend_from_slice(&compression.flag().to_le_bytes());
    stream.write_all(&hdr).await?;
    stream.flush().await?;

    let raw = read_data_chunks_until_done(stream).await?;
    decompress_payload(&raw, compression)
}

async fn read_data_chunks_until_done<S: AsyncRead + AsyncWrite + Unpin + ?Sized>(
    stream: &mut S,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut hdr = [0u8; 8];
    loop {
        stream.read_exact(&mut hdr).await?;
        let tag = &hdr[0..4];
        let len = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
        match tag {
            b"DATA" => {
                let start = out.len();
                out.resize(start + len, 0);
                stream.read_exact(&mut out[start..]).await?;
            }
            b"DONE" => return Ok(out),
            b"FAIL" => {
                let mut msg = vec![0u8; len];
                if len > 0 {
                    stream.read_exact(&mut msg).await?;
                }
                return Err(ProtocolError::Sync(
                    String::from_utf8_lossy(&msg).into_owned(),
                ));
            }
            other => {
                return Err(ProtocolError::Sync(format!(
                    "Unexpected RECV packet: {other:?}"
                )));
            }
        }
    }
}

pub async fn sync_quit<S: AsyncWrite + Unpin + ?Sized>(stream: &mut S) -> Result<()> {
    let mut quit = [0u8; 8];
    quit[0..4].copy_from_slice(b"QUIT");
    stream.write_all(&quit).await?;
    stream.flush().await?;
    Ok(())
}

pub fn compress_payload(data: &[u8], compression: SyncCompression) -> Result<Vec<u8>> {
    match compression {
        SyncCompression::None => Ok(data.to_vec()),
        SyncCompression::Lz4 => {
            let mut enc = lz4_flex::frame::FrameEncoder::new(Vec::new());
            enc.write_all(data)
                .map_err(|e| ProtocolError::Sync(format!("LZ4 encode failed: {e}")))?;
            enc.finish()
                .map_err(|e| ProtocolError::Sync(format!("LZ4 finish failed: {e}")))
        }
        SyncCompression::Brotli => {
            let mut out = Vec::new();
            {
                let mut enc = brotli::CompressorWriter::new(&mut out, 4096, 4, 22);
                enc.write_all(data)
                    .map_err(|e| ProtocolError::Sync(format!("Brotli encode failed: {e}")))?;
                enc.flush()
                    .map_err(|e| ProtocolError::Sync(format!("Brotli flush failed: {e}")))?;
            }
            Ok(out)
        }
        SyncCompression::Zstd => zstd::stream::encode_all(data, 3)
            .map_err(|e| ProtocolError::Sync(format!("Zstd encode failed: {e}"))),
    }
}

pub fn decompress_payload(data: &[u8], compression: SyncCompression) -> Result<Vec<u8>> {
    match compression {
        SyncCompression::None => Ok(data.to_vec()),
        SyncCompression::Lz4 => {
            let mut dec = lz4_flex::frame::FrameDecoder::new(Cursor::new(data));
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| ProtocolError::Sync(format!("LZ4 decode failed: {e}")))?;
            Ok(out)
        }
        SyncCompression::Brotli => {
            let mut dec = brotli::Decompressor::new(Cursor::new(data), 4096);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| ProtocolError::Sync(format!("Brotli decode failed: {e}")))?;
            Ok(out)
        }
        SyncCompression::Zstd => zstd::stream::decode_all(Cursor::new(data))
            .map_err(|e| ProtocolError::Sync(format!("Zstd decode failed: {e}"))),
    }
}

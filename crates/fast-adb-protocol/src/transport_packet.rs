/**
 * [INPUT]: depends on bytes::{BufMut, Bytes, BytesMut}, tokio::io::{AsyncRead, AsyncReadExt}, crate::error::ProtocolError
 * [OUTPUT]: provides ADB transport packet constants, AdbMessage struct, wrapping-sum checksum, encode, read_from, and host_banner
 * [POS]: adbd binary wire packet codec within fast-adb-protocol; consumed by fast-adb-core DirectTcpTransport
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use bytes::{BufMut, Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::error::{ProtocolError, Result};

// --- Ma lenh giao thuc adbd (little-endian 4 ASCII bytes) ---
pub const A_SYNC: u32 = 0x434e_5953; // "SYNC"
pub const A_CNXN: u32 = 0x4e58_4e43; // "CNXN"
pub const A_OPEN: u32 = 0x4e45_504f; // "OPEN"
pub const A_OKAY: u32 = 0x5941_4b4f; // "OKAY"
pub const A_CLSE: u32 = 0x4553_4c43; // "CLSE"
pub const A_WRTE: u32 = 0x4554_5257; // "WRTE"
pub const A_AUTH: u32 = 0x4854_5541; // "AUTH"
pub const A_STLS: u32 = 0x534c_5453; // "STLS"

// --- Loai thong diep xac thuc RSA & STLS ---
pub const ADB_AUTH_TOKEN: u32 = 1;
pub const ADB_AUTH_SIGNATURE: u32 = 2;
pub const ADB_AUTH_RSAPUBLICKEY: u32 = 3;
pub const A_STLS_VERSION: u32 = 0x0100_0000;

pub const A_VERSION: u32 = 0x0100_0001;
pub const MAX_PAYLOAD_V1: usize = 4096;
pub const MAX_PAYLOAD_V2: usize = 1024 * 1024;
pub const HEADER_SIZE: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbMessage {
    pub command: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub data: Bytes,
}

impl AdbMessage {
    pub fn new(command: u32, arg0: u32, arg1: u32, data: impl Into<Bytes>) -> Self {
        Self {
            command,
            arg0,
            arg1,
            data: data.into(),
        }
    }

    pub fn cnxn(max_payload: u32) -> Self {
        Self::new(A_CNXN, A_VERSION, max_payload, host_banner())
    }

    pub fn auth_signature(sig: Vec<u8>) -> Self {
        Self::new(A_AUTH, ADB_AUTH_SIGNATURE, 0, sig)
    }

    pub fn auth_pubkey(pubkey: Vec<u8>) -> Self {
        Self::new(A_AUTH, ADB_AUTH_RSAPUBLICKEY, 0, pubkey)
    }

    pub fn open(local_id: u32, service: &str) -> Self {
        let mut payload = Vec::with_capacity(service.len() + 1);
        payload.extend_from_slice(service.as_bytes());
        payload.push(0);
        Self::new(A_OPEN, local_id, 0, payload)
    }

    pub fn okay(local_id: u32, remote_id: u32) -> Self {
        Self::new(A_OKAY, local_id, remote_id, Bytes::new())
    }

    pub fn write(local_id: u32, remote_id: u32, data: Bytes) -> Self {
        Self::new(A_WRTE, local_id, remote_id, data)
    }

    pub fn close(local_id: u32, remote_id: u32) -> Self {
        Self::new(A_CLSE, local_id, remote_id, Bytes::new())
    }

    pub fn stls() -> Self {
        Self::new(A_STLS, A_STLS_VERSION, 0, Bytes::new())
    }

    // Checksum ADB la tong wrapping u32 tung byte, KHONG phai CRC32
    pub fn checksum(data: &[u8]) -> u32 {
        data.iter().fold(0u32, |acc, &b| acc.wrapping_add(b as u32))
    }

    pub fn encode(&self) -> BytesMut {
        let mut buf = BytesMut::with_capacity(HEADER_SIZE + self.data.len());
        buf.put_u32_le(self.command);
        buf.put_u32_le(self.arg0);
        buf.put_u32_le(self.arg1);
        buf.put_u32_le(self.data.len() as u32);
        buf.put_u32_le(Self::checksum(&self.data));
        buf.put_u32_le(self.command ^ 0xffff_ffff);
        buf.put_slice(&self.data);
        buf
    }

    pub async fn read_from<R: AsyncRead + Unpin>(
        reader: &mut R,
        max_payload: usize,
    ) -> Result<Self> {
        let mut hdr = [0u8; HEADER_SIZE];
        reader.read_exact(&mut hdr).await?;
        let command = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
        let arg0 = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
        let arg1 = u32::from_le_bytes(hdr[8..12].try_into().unwrap());
        let data_len = u32::from_le_bytes(hdr[12..16].try_into().unwrap()) as usize;
        let _data_check = u32::from_le_bytes(hdr[16..20].try_into().unwrap());
        let magic = u32::from_le_bytes(hdr[20..24].try_into().unwrap());

        if magic != (command ^ 0xffff_ffff) {
            return Err(ProtocolError::InvalidMagic { command, magic });
        }
        if data_len > max_payload {
            return Err(ProtocolError::PayloadTooLarge {
                len: data_len,
                max: max_payload,
            });
        }
        let mut payload = vec![0u8; data_len];
        if data_len > 0 {
            reader.read_exact(&mut payload).await?;
        }
        Ok(Self {
            command,
            arg0,
            arg1,
            data: Bytes::from(payload),
        })
    }
}

pub fn host_banner() -> Vec<u8> {
    b"host::features=shell_v2,cmd,stat_v2,ls_v2,fixed_push_mkdir,apex,abb,abb_exec,sendrecv_v2,sendrecv_v2_brotli,sendrecv_v2_lz4,sendrecv_v2_dry_run_send,remount_shell,track_app\0".to_vec()
}

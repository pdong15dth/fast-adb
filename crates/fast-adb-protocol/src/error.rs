/**
 * [INPUT]: depends on thiserror::Error, std::io::Error, std::string::FromUtf8Error
 * [OUTPUT]: provides ProtocolError and crate Result<T> alias
 * [POS]: error definition within fast-adb-protocol; returned by all protocol codecs and auth helpers
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use thiserror::Error;

pub type Result<T> = std::result::Result<T, ProtocolError>;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("UTF-8 decode error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),

    #[error("ADB server failed: {0}")]
    ServerFail(String),

    #[error("Invalid smart-socket status: {0:?}")]
    InvalidStatus([u8; 4]),

    #[error("Invalid hex length prefix: {0:?}")]
    InvalidHexLength(String),

    #[error("Invalid packet magic: command={command:#010x}, magic={magic:#010x}")]
    InvalidMagic { command: u32, magic: u32 },

    #[error("Payload length {len} exceeds maximum {max}")]
    PayloadTooLarge { len: usize, max: usize },

    #[error("RSA authentication error: {0}")]
    Auth(String),

    #[error("ADB sync error: {0}")]
    Sync(String),

    #[error("ADB wireless pairing error: {0}")]
    Pairing(String),

    #[error("ADB sideload error: {0}")]
    Sideload(String),

    #[error("Unexpected EOF while reading {0}")]
    UnexpectedEof(&'static str),
}

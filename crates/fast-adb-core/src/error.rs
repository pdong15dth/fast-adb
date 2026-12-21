/**
 * [INPUT]: depends on thiserror::Error, fast_adb_protocol::ProtocolError, std::io::Error, serde_json::Error
 * [OUTPUT]: provides CoreError and crate Result<T> alias
 * [POS]: error layer within fast-adb-core; mapped to RPC/HTTP/MCP error strings by fast-adb-daemon
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("Protocol error: {0}")]
    Protocol(#[from] fast_adb_protocol::ProtocolError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Device not found: {0}")]
    DeviceNotFound(String),

    #[error("No Android device connected")]
    NoDeviceConnected,

    #[error("Warm agent unavailable: {0}")]
    AgentUnavailable(String),

    #[error("Warm agent error: {0}")]
    AgentError(String),

    #[error("Operation timed out: {0}")]
    Timeout(String),

    #[error("Invalid argument: {0}")]
    InvalidArgument(String),

    #[error("Image encoding error: {0}")]
    Image(String),
}

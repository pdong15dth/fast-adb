/**
 * [INPUT]: depends on tokio::io::{AsyncRead, AsyncWrite}, crate::error::Result, crate::types::TransportKind, crate::transport::mux::ReverseTargetRegistry
 * [OUTPUT]: provides AdbStream supertrait, BoxFuture alias, and DeviceTransport trait; re-exports adb_server, direct_tcp, mux, usb
 * [POS]: transport abstraction layer within fast-adb-core; decouples Device/WarmAgentClient/ForwardManager from underlying ADB transport
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
pub mod adb_server;
pub mod direct_tcp;
pub mod mux;
pub mod usb;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::error::Result;
use crate::transport::mux::ReverseTargetRegistry;
use crate::types::TransportKind;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait AdbStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AdbStream for T {}

pub trait DeviceTransport: Send + Sync {
    fn open_stream<'a>(&'a self, service: &'a str) -> BoxFuture<'a, Result<Box<dyn AdbStream>>>;
    fn serial(&self) -> &str;
    fn kind(&self) -> TransportKind;
    fn endpoint(&self) -> Option<&str>;
    fn is_alive(&self) -> bool;
    fn reverse_registry(&self) -> Option<Arc<ReverseTargetRegistry>> {
        None
    }
    fn features(&self) -> BoxFuture<'_, Result<Vec<String>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub fn parse_banner_features(banner: &str) -> Vec<String> {
    banner
        .split(';')
        .find_map(|part| part.trim().strip_prefix("features="))
        .map(|list| {
            list.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

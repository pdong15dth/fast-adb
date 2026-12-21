/**
 * [INPUT]: depends on tokio::net::TcpListener, tokio::io::copy_bidirectional, fast_adb_protocol::smart_socket, crate::{device::Device, transport::adb_server::AdbServerClient}
 * [OUTPUT]: provides ForwardRule, ForwardManager, reverse_add, reverse_list, reverse_remove, reverse_remove_all
 * [POS]: port forwarding & reverse tunnel manager within fast-adb-core; works identically across :5037, DirectTcp, and DirectUsb transports
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::collections::HashMap;
use std::sync::Arc;

use fast_adb_protocol::{read_length_prefixed_string, read_status, write_smart_command};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use crate::device::Device;
use crate::error::{CoreError, Result};
use crate::transport::adb_server::AdbServerClient;
use crate::types::TransportKind;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForwardRule {
    pub serial: String,
    pub local: String,
    pub remote: String,
}

struct ActiveForward {
    rule: ForwardRule,
    handle: JoinHandle<()>,
}

#[derive(Default)]
pub struct ForwardManager {
    // key = (serial, local_spec)
    active: Mutex<HashMap<(String, String), ActiveForward>>,
}

impl ForwardManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub async fn add(
        &self,
        adb_server: &AdbServerClient,
        device: &Device,
        local: &str,
        remote: &str,
        no_rebind: bool,
    ) -> Result<ForwardRule> {
        let serial = device.serial().to_string();
        if device.transport().kind() == TransportKind::AdbServer {
            let assigned = adb_server.forward(&serial, local, remote, no_rebind).await?;
            let final_local = match assigned {
                Some(port) if !port.is_empty() => format!("tcp:{port}"),
                _ => local.to_string(),
            };
            return Ok(ForwardRule {
                serial,
                local: final_local,
                remote: remote.to_string(),
            });
        }

        // Direct transport (TCP/USB): tu bind TcpListener cuc bo va copy_bidirectional
        let port_str = local
            .strip_prefix("tcp:")
            .ok_or_else(|| CoreError::InvalidArgument(format!("Direct forward requires tcp:<port>, got {local}")))?;
        let req_port: u16 = port_str
            .parse()
            .map_err(|_| CoreError::InvalidArgument(format!("Invalid local port: {port_str}")))?;

        if no_rebind && req_port > 0 {
            let guard = self.active.lock().await;
            if guard.contains_key(&(serial.clone(), local.to_string())) {
                return Err(CoreError::InvalidArgument(format!(
                    "Forward already exists for {serial} {local}"
                )));
            }
        }

        let listener = TcpListener::bind(("127.0.0.1", req_port)).await?;
        let bound_port = listener.local_addr()?.port();
        let final_local = format!("tcp:{bound_port}");
        let rule = ForwardRule {
            serial: serial.clone(),
            local: final_local.clone(),
            remote: remote.to_string(),
        };

        let key = (serial, final_local);
        let transport = Arc::clone(device.transport());
        let remote_owned = remote.to_string();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut client_sock, _)) = listener.accept().await else {
                    break;
                };
                let _ = client_sock.set_nodelay(true);
                let tr = Arc::clone(&transport);
                let rem = remote_owned.clone();
                tokio::spawn(async move {
                    if let Ok(mut dev_stream) = tr.open_stream(&rem).await {
                        let _ = tokio::io::copy_bidirectional(&mut client_sock, dev_stream.as_mut()).await;
                    }
                });
            }
        });

        let mut guard = self.active.lock().await;
        if let Some(prev) = guard.remove(&key) {
            prev.handle.abort();
        }
        guard.insert(
            key,
            ActiveForward {
                rule: rule.clone(),
                handle,
            },
        );
        Ok(rule)
    }

    pub async fn list(&self, adb_server: &AdbServerClient) -> Result<Vec<ForwardRule>> {
        let mut out = Vec::new();
        if adb_server.is_running().await
            && let Ok(raw) = adb_server.list_forwards().await
        {
            out.extend(parse_forward_list(&raw));
        }
        let guard = self.active.lock().await;
        for entry in guard.values() {
            out.push(entry.rule.clone());
        }
        Ok(out)
    }

    pub async fn remove(
        &self,
        adb_server: &AdbServerClient,
        device: &Device,
        local: &str,
    ) -> Result<()> {
        let serial = device.serial().to_string();
        if let Some(prev) = self.active.lock().await.remove(&(serial.clone(), local.to_string())) {
            prev.handle.abort();
            return Ok(());
        }
        if device.transport().kind() == TransportKind::AdbServer {
            adb_server.kill_forward(&serial, local).await?;
        }
        Ok(())
    }

    pub async fn remove_all(
        &self,
        adb_server: &AdbServerClient,
        serial: Option<&str>,
    ) -> Result<()> {
        let mut guard = self.active.lock().await;
        let to_remove: Vec<(String, String)> = guard
            .keys()
            .filter(|(s, _)| serial.is_none_or(|target| s == target))
            .cloned()
            .collect();
        for key in to_remove {
            if let Some(entry) = guard.remove(&key) {
                entry.handle.abort();
            }
        }
        drop(guard);
        if adb_server.is_running().await {
            let _ = adb_server.kill_forward_all(serial).await;
        }
        Ok(())
    }
}

pub fn parse_forward_list(raw: &str) -> Vec<ForwardRule> {
    let mut rules = Vec::new();
    for line in raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 3 {
            rules.push(ForwardRule {
                serial: parts[0].to_string(),
                local: parts[1].to_string(),
                remote: parts[2].to_string(),
            });
        }
    }
    rules
}

// --- Reverse port forwarding (device -> host) ---
pub async fn reverse_add(
    device: &Device,
    remote: &str,
    local: &str,
    no_rebind: bool,
) -> Result<Option<String>> {
    let flag = if no_rebind { "norebind:" } else { "" };
    let service = format!("reverse:forward:{flag}{remote};{local}");
    let mut stream = device.transport().open_stream(&service).await?;
    // Thiet bi co the tra them status/port voi tcp:0
    let result = match tokio::time::timeout(
        std::time::Duration::from_millis(500),
        read_status(&mut stream),
    )
    .await
    {
        Ok(Ok(())) => {
            if remote == "tcp:0" {
                read_length_prefixed_string(&mut stream).await.ok()
            } else {
                None
            }
        }
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => None,
    };

    if let Some(reg) = device.transport().reverse_registry() {
        let key = match result {
            Some(ref p) if !p.is_empty() => format!("tcp:{p}"),
            _ => remote.to_string(),
        };
        reg.insert(key, local.to_string()).await;
    }
    Ok(result)
}

pub async fn reverse_list(device: &Device) -> Result<Vec<ForwardRule>> {
    let mut stream = device.transport().open_stream("reverse:list-forward").await?;
    let raw = read_length_prefixed_string(&mut stream).await.unwrap_or_default();
    let mut out = Vec::new();
    for line in raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 3 {
            out.push(ForwardRule {
                serial: device.serial().to_string(),
                local: parts[2].to_string(),
                remote: parts[1].to_string(),
            });
        }
    }
    Ok(out)
}

pub async fn reverse_remove(device: &Device, remote: &str) -> Result<()> {
    let mut stream = device
        .transport()
        .open_stream(&format!("reverse:killforward:{remote}"))
        .await?;
    let _ = write_smart_command(&mut stream, "").await; // noop ignore if closed
    if let Some(reg) = device.transport().reverse_registry() {
        reg.remove(remote).await;
    }
    Ok(())
}

pub async fn reverse_remove_all(device: &Device) -> Result<()> {
    let _ = device
        .transport()
        .open_stream("reverse:killforward-all")
        .await?;
    if let Some(reg) = device.transport().reverse_registry() {
        reg.clear().await;
    }
    Ok(())
}

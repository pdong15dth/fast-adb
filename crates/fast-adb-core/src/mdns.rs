/**
 * [INPUT]: depends on mdns_sd::{ServiceDaemon, ServiceEvent}, serde::{Deserialize, Serialize}
 * [OUTPUT]: provides MdnsServiceInfo, mdns_check, and discover_mdns_services
 * [POS]: pure-Rust mDNS discovery subsystem within fast-adb-core; scans _adb-tls-connect, _adb-tls-pairing, and _adb TCP services
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent};
use serde::{Deserialize, Serialize};

const SERVICE_TYPES: &[&str] = &[
    "_adb-tls-connect._tcp.local.",
    "_adb-tls-pairing._tcp.local.",
    "_adb._tcp.local.",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdnsServiceInfo {
    pub instance: String,
    pub service_type: String,
    pub host: String,
    pub port: u16,
    pub endpoint: String,
}

pub fn mdns_check() -> Result<String, String> {
    match ServiceDaemon::new() {
        Ok(daemon) => {
            let _ = daemon.shutdown();
            Ok("mdns daemon version [fast-adb pure-Rust mdns-sd]".to_string())
        }
        Err(e) => Err(format!("mDNS unavailable: {e}")),
    }
}

pub async fn discover_mdns_services(timeout_ms: u64) -> Vec<MdnsServiceInfo> {
    let wait = Duration::from_millis(timeout_ms.clamp(150, 5000));
    tokio::task::spawn_blocking(move || scan_blocking(wait))
        .await
        .unwrap_or_default()
}

fn scan_blocking(wait: Duration) -> Vec<MdnsServiceInfo> {
    let Ok(daemon) = ServiceDaemon::new() else {
        return Vec::new();
    };
    let mut receivers = Vec::new();
    for st in SERVICE_TYPES {
        if let Ok(rx) = daemon.browse(st) {
            receivers.push((*st, rx));
        }
    }
    let deadline = Instant::now() + wait;
    let mut found: BTreeMap<String, MdnsServiceInfo> = BTreeMap::new();

    while Instant::now() < deadline {
        let mut got_any = false;
        for (st, rx) in &receivers {
            while let Ok(event) = rx.try_recv() {
                got_any = true;
                if let ServiceEvent::ServiceResolved(info) = event {
                    let ip = info
                        .get_addresses_v4()
                        .into_iter()
                        .next()
                        .map(|a| a.to_string())
                        .or_else(|| info.get_addresses().iter().next().map(|a| a.to_string()))
                        .unwrap_or_else(|| info.get_hostname().trim_end_matches('.').to_string());
                    let port = info.get_port();
                    let endpoint = format!("{ip}:{port}");
                    let key = format!("{st}:{endpoint}");
                    found.insert(
                        key,
                        MdnsServiceInfo {
                            instance: info
                                .get_fullname()
                                .split('.')
                                .next()
                                .unwrap_or_default()
                                .to_string(),
                            service_type: st.trim_end_matches(".local.").to_string(),
                            host: info.get_hostname().trim_end_matches('.').to_string(),
                            port,
                            endpoint,
                        },
                    );
                }
            }
        }
        if !got_any {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    let _ = daemon.shutdown();
    found.into_values().collect()
}

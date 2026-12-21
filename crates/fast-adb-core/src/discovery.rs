/**
 * [INPUT]: depends on tokio::net::TcpStream, crate::transport::{adb_server::AdbServerClient, usb::discover_usb_devices}, crate::types::{DiscoveredDevice, EmulatorKind}
 * [OUTPUT]: provides discover_devices, parse_bluestacks_conf, classify_port
 * [POS]: parallel discovery within fast-adb-core; merges :5037 server, Windows emulators (AVD, BlueStacks 5, LDPlayer, MuMu 12/6, NoxPlayer, MEmu), and direct nusb USB devices
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::collections::{BTreeMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use tokio::net::TcpStream;

use crate::transport::adb_server::AdbServerClient;
use crate::transport::usb::discover_usb_devices;
use crate::types::{DiscoveredDevice, EmulatorKind};

const STANDARD_AVD_LD_PORTS: &[u16] = &[5555, 5557, 5559, 5561, 5563, 5565, 5575, 5585];
const MUMU_PORTS: &[u16] = &[16384, 16416, 16448, 16480, 7555];
const NOX_PORTS: &[u16] = &[62001, 62025, 62026, 62027];
const MEMU_PORTS: &[u16] = &[21503, 21513, 21523];

pub async fn discover_devices(adb_server_addr: SocketAddr) -> Vec<DiscoveredDevice> {
    let client = AdbServerClient::new(adb_server_addr);
    let server_entries = client.list_devices().await.unwrap_or_default();

    let mut candidates: BTreeMap<u16, EmulatorKind> = BTreeMap::new();
    for port in read_bluestacks_ports() {
        candidates.insert(port, EmulatorKind::BlueStacks);
    }
    for &p in STANDARD_AVD_LD_PORTS {
        candidates.entry(p).or_insert(EmulatorKind::Avd);
    }
    for &p in MUMU_PORTS {
        candidates.entry(p).or_insert(EmulatorKind::MuMu);
    }
    for &p in NOX_PORTS {
        candidates.entry(p).or_insert(EmulatorKind::Nox);
    }
    for &p in MEMU_PORTS {
        candidates.entry(p).or_insert(EmulatorKind::Memu);
    }

    // Quet song song cong TCP localhost + USB thuc
    let usb_task = tokio::task::spawn_blocking(discover_usb_devices);
    let mut tasks = Vec::with_capacity(candidates.len());
    for (port, kind) in candidates {
        tasks.push(tokio::spawn(async move {
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            let reachable = tokio::time::timeout(
                Duration::from_millis(45),
                TcpStream::connect(addr),
            )
            .await
            .map(|r| r.is_ok())
            .unwrap_or(false);
            if reachable { Some((port, kind)) } else { None }
        }));
    }

    let mut reachable_ports: BTreeMap<u16, EmulatorKind> = BTreeMap::new();
    for task in tasks {
        if let Ok(Some((port, kind))) = task.await {
            reachable_ports.insert(port, kind);
        }
    }
    let usb_devices = usb_task.await.unwrap_or_default();

    let mut result: Vec<DiscoveredDevice> = Vec::new();
    let mut seen_serials: HashSet<String> = HashSet::new();
    let mut covered_ports: HashSet<u16> = HashSet::new();

    for entry in server_entries {
        let mut emulator_kind = classify_serial(&entry.serial, entry.model.as_deref(), &reachable_ports);
        let mut endpoint = None;
        let mut direct_reachable = false;

        if let Some(port) = extract_localhost_port(&entry.serial) {
            endpoint = Some(entry.serial.clone());
            direct_reachable = reachable_ports.contains_key(&port);
            if let Some(&k) = reachable_ports.get(&port)
                && matches!(emulator_kind, EmulatorKind::Unknown | EmulatorKind::TcpDevice)
            {
                emulator_kind = k;
            }
            covered_ports.insert(port);
        } else if let Some(console_port) = entry
            .serial
            .strip_prefix("emulator-")
            .and_then(|s| s.parse::<u16>().ok())
        {
            let adb_port = console_port.saturating_add(1);
            if reachable_ports.contains_key(&adb_port) {
                endpoint = Some(format!("127.0.0.1:{adb_port}"));
                direct_reachable = true;
                covered_ports.insert(adb_port);
            }
            emulator_kind = EmulatorKind::Avd;
        }

        seen_serials.insert(entry.serial.clone());
        result.push(DiscoveredDevice {
            serial: entry.serial,
            state: entry.state,
            endpoint,
            emulator_kind,
            via_adb_server: true,
            direct_reachable,
            model: entry.model,
            product: entry.product,
            device: entry.device,
            transport_id: entry.transport_id,
            devpath: None,
        });
    }

    for (port, kind) in reachable_ports {
        if covered_ports.contains(&port) {
            continue;
        }
        let serial = format!("127.0.0.1:{port}");
        if seen_serials.contains(&serial) {
            continue;
        }
        seen_serials.insert(serial.clone());
        result.push(DiscoveredDevice {
            serial: serial.clone(),
            state: "discovered".to_string(),
            endpoint: Some(serial),
            emulator_kind: kind,
            via_adb_server: false,
            direct_reachable: true,
            model: None,
            product: None,
            device: None,
            transport_id: None,
            devpath: None,
        });
    }

    for usb in usb_devices {
        if let Some(existing) = result.iter_mut().find(|d| d.serial == usb.serial) {
            existing.devpath = Some(usb.devpath);
            continue;
        }
        seen_serials.insert(usb.serial.clone());
        result.push(DiscoveredDevice {
            serial: usb.serial,
            state: "usb_detected".to_string(),
            endpoint: None,
            emulator_kind: EmulatorKind::UsbDevice,
            via_adb_server: false,
            direct_reachable: true,
            model: usb.product,
            product: usb.manufacturer,
            device: None,
            transport_id: None,
            devpath: Some(usb.devpath),
        });
    }

    result
}

pub fn classify_port(port: u16) -> EmulatorKind {
    if MUMU_PORTS.contains(&port) {
        EmulatorKind::MuMu
    } else if NOX_PORTS.contains(&port) {
        EmulatorKind::Nox
    } else if MEMU_PORTS.contains(&port) {
        EmulatorKind::Memu
    } else if STANDARD_AVD_LD_PORTS.contains(&port) {
        EmulatorKind::Avd
    } else {
        EmulatorKind::TcpDevice
    }
}

fn classify_serial(
    serial: &str,
    model: Option<&str>,
    bluestacks_map: &BTreeMap<u16, EmulatorKind>,
) -> EmulatorKind {
    if let Some(m) = model {
        let lower = m.to_lowercase();
        if lower.contains("ldplayer") {
            return EmulatorKind::LdPlayer;
        }
        if lower.contains("bluestacks") {
            return EmulatorKind::BlueStacks;
        }
        if lower.contains("mumu") {
            return EmulatorKind::MuMu;
        }
    }
    if serial.starts_with("emulator-") {
        return EmulatorKind::Avd;
    }
    if let Some(port) = extract_localhost_port(serial) {
        if let Some(&k) = bluestacks_map.get(&port) {
            return k;
        }
        return classify_port(port);
    }
    if serial.contains(':') {
        EmulatorKind::TcpDevice
    } else {
        EmulatorKind::UsbDevice
    }
}

fn extract_localhost_port(serial: &str) -> Option<u16> {
    let port_str = serial
        .strip_prefix("127.0.0.1:")
        .or_else(|| serial.strip_prefix("localhost:"))?;
    port_str.parse::<u16>().ok()
}

fn read_bluestacks_ports() -> Vec<u16> {
    let mut ports = Vec::new();
    let Some(program_data) = std::env::var_os("PROGRAMDATA") else {
        return ports;
    };
    let base = PathBuf::from(program_data);
    let conf_paths = [
        base.join("BlueStacks_nxt").join("bluestacks.conf"),
        base.join("BlueStacks_bgp64").join("bluestacks.conf"),
        base.join("BlueStacks_arabica").join("bluestacks.conf"),
    ];
    for path in conf_paths {
        if let Ok(content) = std::fs::read_to_string(&path) {
            ports.extend(parse_bluestacks_conf(&content));
        }
    }
    ports
}

pub fn parse_bluestacks_conf(content: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("bst.instance.") || !trimmed.contains(".status.adb_port=") {
            continue;
        }
        if let Some((_, val)) = trimmed.split_once('=') {
            let cleaned = val.trim().trim_matches('"').trim_matches('\'');
            if let Ok(port) = cleaned.parse::<u16>()
                && port > 0
                && !ports.contains(&port)
            {
                ports.push(port);
            }
        }
    }
    ports
}

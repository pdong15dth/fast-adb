/**
 * [INPUT]: depends on fast_adb_protocol::{pair_wireless_device, smart_socket}, fast_adb_core::{DevicePool, DeviceSelector, discover_mdns_services, mdns_check}
 * [OUTPUT]: provides AdbCompatServer implementing full pure-Rust ADB smart-socket server (drop-in for :5037)
 * [POS]: ADB-protocol server facade within fast-adb-daemon; lets standard adb clients/IDEs share fast-adb's multiplexed transports
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use fast_adb_core::{DevicePool, DeviceSelector, discover_mdns_services, mdns_check};
use fast_adb_protocol::{
    pair_wireless_device, read_smart_command, write_fail, write_okay, write_okay_with_payload,
};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tracing::{debug, info};

const ADB_FEATURES: &str = "cmd,stat_v2,ls_v2,fixed_push_mkdir,apex,abb,abb_exec,fixed_push_symlink_timestamp,remount_shell,track_app";

pub struct AdbCompatServer {
    bind: SocketAddr,
    pool: Arc<DevicePool>,
    shutdown: Arc<Notify>,
    one_device: Option<String>,
}

impl AdbCompatServer {
    pub fn new(bind: SocketAddr, pool: Arc<DevicePool>) -> Self {
        Self {
            bind,
            pool,
            shutdown: Arc::new(Notify::new()),
            one_device: None,
        }
    }

    pub fn with_one_device(mut self, one_device: Option<String>) -> Self {
        self.one_device = one_device;
        self
    }

    fn one_device_allows(&self, serial: &str) -> bool {
        match self.one_device.as_deref() {
            None => true,
            Some(spec) if spec.eq_ignore_ascii_case("usb") => {
                !serial.contains(':') && !serial.starts_with("emulator-")
            }
            Some(spec) => serial == spec,
        }
    }

    pub async fn run(self) -> anyhow::Result<()> {
        let listener = TcpListener::bind(self.bind).await?;
        info!("fast-adb ADB-compatible server listening on {}", self.bind);
        let shared = Arc::new(self);
        loop {
            tokio::select! {
                _ = shared.shutdown.notified() => break,
                res = listener.accept() => {
                    let Ok((stream, peer)) = res else { continue };
                    let _ = stream.set_nodelay(true);
                    let srv = Arc::clone(&shared);
                    tokio::spawn(async move {
                        if let Err(e) = srv.handle_client(stream).await {
                            debug!("adb-compat client error ({peer}): {e}");
                        }
                    });
                }
            }
        }
        Ok(())
    }

    async fn format_devices(&self, long: bool) -> anyhow::Result<String> {
        let list = self.pool.list_devices(true).await?;
        let mut body = String::new();
        for d in list {
            if !self.one_device_allows(&d.serial) {
                continue;
            }
            if !long && d.state == "discovered" && !d.direct_reachable {
                continue;
            }
            let st = if d.state == "discovered" || d.state == "usb_detected" {
                "device"
            } else {
                d.state.as_str()
            };
            if long {
                body.push_str(&format!("{} {}", d.serial, st));
                if let Some(p) = d.product {
                    body.push_str(&format!(" product:{p}"));
                }
                if let Some(m) = d.model {
                    body.push_str(&format!(" model:{m}"));
                }
                if let Some(dev) = d.device {
                    body.push_str(&format!(" device:{dev}"));
                }
                if let Some(tid) = d.transport_id {
                    body.push_str(&format!(" transport_id:{tid}"));
                }
                body.push('\n');
            } else {
                body.push_str(&format!("{}\t{}\n", d.serial, st));
            }
        }
        Ok(body)
    }

    async fn handle_client(&self, mut stream: TcpStream) -> anyhow::Result<()> {
        let cmd = read_smart_command(&mut stream).await?;
        match cmd.as_str() {
            "host:version" => write_okay_with_payload(&mut stream, "0029").await?,
            "host:features" => write_okay_with_payload(&mut stream, ADB_FEATURES).await?,
            "host:kill" => {
                write_okay(&mut stream).await?;
                self.shutdown.notify_waiters();
            }
            "host:devices" => {
                write_okay_with_payload(&mut stream, &self.format_devices(false).await?).await?;
            }
            "host:devices-l" => {
                write_okay_with_payload(&mut stream, &self.format_devices(true).await?).await?;
            }
            "host:track-devices" => {
                write_okay(&mut stream).await?;
                let mut prev = String::new();
                loop {
                    let cur = self.format_devices(false).await?;
                    if cur != prev {
                        let pkt = format!("{:04x}{cur}", cur.len());
                        if stream.write_all(pkt.as_bytes()).await.is_err() {
                            break;
                        }
                        let _ = stream.flush().await;
                        prev = cur;
                    }
                    tokio::time::sleep(Duration::from_millis(750)).await;
                }
            }
            "host:list-forward" => {
                let rules = self.pool.forwards().list(self.pool.adb_server()).await?;
                let body: String = rules
                    .into_iter()
                    .map(|r| format!("{} {} {}\n", r.serial, r.local, r.remote))
                    .collect();
                write_okay_with_payload(&mut stream, &body).await?;
            }
            "host:killforward-all" => {
                self.pool.forwards().remove_all(self.pool.adb_server(), None).await?;
                write_okay(&mut stream).await?;
            }
            "host:mdns:check" => match mdns_check() {
                Ok(msg) => write_okay_with_payload(&mut stream, &msg).await?,
                Err(e) => write_fail(&mut stream, &e).await?,
            },
            "host:mdns:services" => {
                let list = discover_mdns_services(800).await;
                let body: String = list
                    .into_iter()
                    .map(|s| format!("{}\t{}\t{}\n", s.instance, s.service_type, s.endpoint))
                    .collect();
                write_okay_with_payload(&mut stream, &body).await?;
            }
            "host:reconnect" | "host:reconnect-offline" => {
                write_okay_with_payload(&mut stream, "reconnecting").await?;
            }
            c if c.starts_with("host:pair:") => {
                let rest = &c["host:pair:".len()..];
                if let Some((code, addr)) = rest.split_once(':') {
                    match pair_wireless_device(addr, code, self.pool.keypair()).await {
                        Ok(res) => {
                            write_okay_with_payload(
                                &mut stream,
                                &format!("Successfully paired to {} [guid={}]", res.addr, res.peer_guid),
                            )
                            .await?;
                        }
                        Err(e) => write_fail(&mut stream, &e.to_string()).await?,
                    }
                } else {
                    write_fail(&mut stream, "invalid host:pair format").await?;
                }
            }
            c if c.starts_with("host:connect:") => {
                let addr = &c["host:connect:".len()..];
                match self.pool.connect_endpoint(addr).await {
                    Ok(dev) => {
                        write_okay_with_payload(&mut stream, &format!("connected to {}", dev.serial()))
                            .await?;
                    }
                    Err(e) => {
                        write_okay_with_payload(&mut stream, &format!("cannot connect to {addr}: {e}"))
                            .await?;
                    }
                }
            }
            c if c.starts_with("host:disconnect:") => {
                let addr = &c["host:disconnect:".len()..];
                let opt = if addr.is_empty() { None } else { Some(addr) };
                match self.pool.disconnect_endpoint(opt).await {
                    Ok(msg) => write_okay_with_payload(&mut stream, &msg).await?,
                    Err(e) => write_fail(&mut stream, &e.to_string()).await?,
                }
            }
            c if c.starts_with("host:wait-for-") => {
                let (transport, state) = parse_wait_for(&c["host:wait-for-".len()..]);
                match self
                    .pool
                    .wait_for_device(None, transport, state, Duration::from_secs(3600))
                    .await
                {
                    Ok(_) => {
                        write_okay(&mut stream).await?;
                        write_okay(&mut stream).await?;
                    }
                    Err(e) => write_fail(&mut stream, &e.to_string()).await?,
                }
            }
            c if c.starts_with("host-serial:") => {
                self.handle_host_serial(&mut stream, &c["host-serial:".len()..])
                    .await?;
            }
            c if c.starts_with("host:transport:")
                || c == "host:transport-any"
                || c == "host:transport-usb"
                || c == "host:transport-local"
                || c.starts_with("host:transport-id:")
                || c.starts_with("host:tport:") =>
            {
                let is_tport = c.starts_with("host:tport:");
                let sel = if let Some(rest) = c.strip_prefix("host:tport:") {
                    if let Some(ser) = rest.strip_prefix("serial:") {
                        DeviceSelector::Serial(ser.to_string())
                    } else if rest == "usb" {
                        DeviceSelector::UsbOnly
                    } else if rest == "local" {
                        DeviceSelector::EmulatorOnly
                    } else {
                        DeviceSelector::Default
                    }
                } else if c == "host:transport-any" {
                    DeviceSelector::Default
                } else if c == "host:transport-usb" {
                    DeviceSelector::UsbOnly
                } else if c == "host:transport-local" {
                    DeviceSelector::EmulatorOnly
                } else if let Some(tid) = c.strip_prefix("host:transport-id:") {
                    DeviceSelector::TransportId(tid.parse().unwrap_or(0))
                } else {
                    DeviceSelector::Serial(c["host:transport:".len()..].to_string())
                };
                let resolved = if let DeviceSelector::TransportId(id) = sel {
                    let list = self.pool.list_devices(false).await.unwrap_or_default();
                    list.into_iter()
                        .find(|d| compat_transport_id(&d.serial, d.transport_id) == id as u64)
                        .map(|d| d.serial)
                } else {
                    self.pool.resolve_selector(&sel).await.ok()
                };
                let serial = match resolved {
                    Some(s) => s,
                    None => {
                        write_fail(&mut stream, "device not found").await?;
                        return Ok(());
                    }
                };
                if !self.one_device_allows(&serial) {
                    write_fail(&mut stream, "device not allowed by --one-device").await?;
                    return Ok(());
                }
                let dev = match self.pool.get_device(Some(&serial)).await {
                    Ok(d) => d,
                    Err(e) => {
                        write_fail(&mut stream, &e.to_string()).await?;
                        return Ok(());
                    }
                };
                write_okay(&mut stream).await?;
                if is_tport {
                    let tid = self
                        .pool
                        .list_devices(false)
                        .await
                        .ok()
                        .and_then(|list| list.into_iter().find(|d| d.serial == serial).and_then(|d| d.transport_id))
                        .map(|v| v as u64)
                        .unwrap_or_else(|| compat_transport_id(&serial, None));
                    stream.write_all(&tid.to_le_bytes()).await?;
                    let _ = stream.flush().await;
                }
                let service = read_smart_command(&mut stream).await?;
                match dev.transport().open_stream(&service).await {
                    Ok(mut upstream) => {
                        write_okay(&mut stream).await?;
                        let _ = tokio::io::copy_bidirectional(&mut stream, upstream.as_mut()).await;
                    }
                    Err(e) => write_fail(&mut stream, &e.to_string()).await?,
                }
            }
            other => write_fail(&mut stream, &format!("unsupported command: {other}")).await?,
        }
        Ok(())
    }

    async fn handle_host_serial(&self, stream: &mut TcpStream, rest: &str) -> anyhow::Result<()> {
        let Some((serial, sub)) = split_host_serial(rest) else {
            write_fail(stream, "invalid host-serial syntax").await?;
            return Ok(());
        };
        if !self.one_device_allows(serial) {
            write_fail(stream, "device not allowed by --one-device").await?;
            return Ok(());
        }
        match sub {
            "features" => write_okay_with_payload(stream, ADB_FEATURES).await?,
            "get-state" => {
                let state = self
                    .pool
                    .list_devices(false)
                    .await
                    .ok()
                    .and_then(|list| list.into_iter().find(|d| d.serial == serial).map(|d| d.state))
                    .unwrap_or_else(|| "device".to_string());
                write_okay_with_payload(stream, &state).await?;
            }
            "get-serialno" => write_okay_with_payload(stream, serial).await?,
            s if s.starts_with("wait-for-") => {
                let (transport, state) = parse_wait_for(&s["wait-for-".len()..]);
                match self
                    .pool
                    .wait_for_device(Some(serial), transport, state, Duration::from_secs(3600))
                    .await
                {
                    Ok(_) => {
                        write_okay(stream).await?;
                        write_okay(stream).await?;
                    }
                    Err(e) => write_fail(stream, &e.to_string()).await?,
                }
            }
            "get-devpath" => match self.pool.get_device(Some(serial)).await {
                Ok(dev) => {
                    let dp = dev.transport().endpoint().unwrap_or("unknown");
                    write_okay_with_payload(stream, dp).await?;
                }
                Err(e) => write_fail(stream, &e.to_string()).await?,
            },
            s if s.starts_with("forward:") => {
                let spec = &s["forward:".len()..];
                let (no_rebind, spec) = match spec.strip_prefix("norebind:") {
                    Some(rest) => (true, rest),
                    None => (false, spec),
                };
                if let Some((local, remote)) = spec.split_once(';') {
                    match self.pool.get_device(Some(serial)).await {
                        Ok(dev) => match self
                            .pool
                            .forwards()
                            .add(self.pool.adb_server(), &dev, local, remote, no_rebind)
                            .await
                        {
                            Ok(rule) => {
                                write_okay(stream).await?;
                                if local == "tcp:0"
                                    && let Some(port) = rule.local.strip_prefix("tcp:")
                                {
                                    write_okay_with_payload(stream, port).await?;
                                }
                            }
                            Err(e) => write_fail(stream, &e.to_string()).await?,
                        },
                        Err(e) => write_fail(stream, &e.to_string()).await?,
                    }
                } else {
                    write_fail(stream, "invalid forward spec").await?;
                }
            }
            s if s.starts_with("killforward:") => {
                let local = &s["killforward:".len()..];
                if let Ok(dev) = self.pool.get_device(Some(serial)).await {
                    let _ = self.pool.forwards().remove(self.pool.adb_server(), &dev, local).await;
                }
                write_okay(stream).await?;
            }
            "killforward-all" => {
                let _ = self.pool.forwards().remove_all(self.pool.adb_server(), Some(serial)).await;
                write_okay(stream).await?;
            }
            other => write_fail(stream, &format!("unsupported host-serial op: {other}")).await?,
        }
        Ok(())
    }
}

fn parse_wait_for(spec: &str) -> (&str, &str) {
    let (transport, state) = match spec.split_once('-') {
        Some((t, s)) if matches!(t, "usb" | "local" | "any") => (t, s),
        _ => ("any", spec),
    };
    (transport, state)
}

fn split_host_serial(rest: &str) -> Option<(&str, &str)> {
    const EXACT_OPS: &[&str] = &[
        ":features",
        ":get-state",
        ":get-serialno",
        ":get-devpath",
        ":killforward-all",
        ":reconnect",
        ":attach",
        ":detach",
    ];
    for marker in EXACT_OPS {
        if let Some(idx) = rest.rfind(marker)
            && idx > 0
        {
            return Some((&rest[..idx], &rest[idx + 1..]));
        }
    }
    for marker in [":forward:", ":killforward:", ":wait-for-"] {
        if let Some(idx) = rest.rfind(marker)
            && idx > 0
        {
            return Some((&rest[..idx], &rest[idx + 1..]));
        }
    }
    rest.split_once(':')
}

fn compat_transport_id(serial: &str, transport_id: Option<u32>) -> u64 {
    if let Some(tid) = transport_id {
        return tid as u64;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in serial.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash | 1
}

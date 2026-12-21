/**
 * [INPUT]: depends on fast_adb_protocol::AdbKeyPair, crate::{device::Device, discovery, forward::ForwardManager, transport::{adb_server::AdbServerClient, direct_tcp::DirectTcpTransport, usb::DirectUsbTransport, DeviceTransport}, types}
 * [OUTPUT]: provides DevicePool caching Arc<Device> instances, owning ForwardManager, resolving DeviceSelector (-s/-d/-e/-t), and wait_for_device
 * [POS]: central session registry within fast-adb-core; shared by DaemonServer, HttpApi, McpServer, and AdbCompatServer
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fast_adb_protocol::AdbKeyPair;
use tokio::sync::RwLock;

use crate::device::Device;
use crate::discovery;
use crate::error::{CoreError, Result};
use crate::forward::ForwardManager;
use crate::transport::adb_server::AdbServerClient;
use crate::transport::direct_tcp::DirectTcpTransport;
use crate::transport::usb::{DirectUsbTransport, clear_usb_detached, mark_usb_detached};
use crate::transport::DeviceTransport;
use crate::types::{DeviceSelector, DiscoveredDevice, EmulatorKind, TransportMode};

pub struct DevicePool {
    mode: TransportMode,
    use_agent: bool,
    adb_server: AdbServerClient,
    keypair: Arc<AdbKeyPair>,
    forwards: Arc<ForwardManager>,
    devices: RwLock<HashMap<String, Arc<Device>>>,
}

impl DevicePool {
    pub fn new(mode: TransportMode, use_agent: bool, adb_server_addr: Option<SocketAddr>) -> Result<Self> {
        let addr = adb_server_addr.unwrap_or_else(AdbServerClient::default_addr);
        let keypair = Arc::new(AdbKeyPair::load_default_or_generate()?);
        Ok(Self {
            mode,
            use_agent,
            adb_server: AdbServerClient::new(addr),
            keypair,
            forwards: ForwardManager::new(),
            devices: RwLock::new(HashMap::new()),
        })
    }

    pub fn mode(&self) -> TransportMode {
        self.mode
    }

    pub fn use_agent(&self) -> bool {
        self.use_agent
    }

    pub fn adb_server(&self) -> &AdbServerClient {
        &self.adb_server
    }

    pub fn adb_server_addr(&self) -> SocketAddr {
        self.adb_server.addr()
    }

    pub fn keypair(&self) -> &Arc<AdbKeyPair> {
        &self.keypair
    }

    pub fn forwards(&self) -> &Arc<ForwardManager> {
        &self.forwards
    }

    pub async fn list_devices(&self, discover: bool) -> Result<Vec<DiscoveredDevice>> {
        if discover {
            return Ok(discovery::discover_devices(self.adb_server.addr()).await);
        }
        let mut out = Vec::new();
        if self.adb_server.is_running().await {
            for e in self.adb_server.list_devices().await.unwrap_or_default() {
                let kind = if e.serial.starts_with("emulator-") {
                    EmulatorKind::Avd
                } else if e.serial.contains(':') {
                    EmulatorKind::TcpDevice
                } else {
                    EmulatorKind::UsbDevice
                };
                out.push(DiscoveredDevice {
                    endpoint: if e.serial.contains(':') {
                        Some(e.serial.clone())
                    } else {
                        None
                    },
                    serial: e.serial,
                    state: e.state,
                    emulator_kind: kind,
                    via_adb_server: true,
                    direct_reachable: false,
                    model: e.model,
                    product: e.product,
                    device: e.device,
                    transport_id: e.transport_id,
                    devpath: None,
                });
            }
        }
        let cached = self.devices.read().await;
        for (serial, dev) in cached.iter() {
            if !out.iter().any(|d| &d.serial == serial) && dev.transport().is_alive() {
                out.push(DiscoveredDevice {
                    serial: serial.clone(),
                    state: "device".to_string(),
                    endpoint: dev.transport().endpoint().map(ToString::to_string),
                    emulator_kind: EmulatorKind::TcpDevice,
                    via_adb_server: false,
                    direct_reachable: true,
                    model: None,
                    product: None,
                    device: None,
                    transport_id: None,
                    devpath: None,
                });
            }
        }
        Ok(out)
    }

    pub async fn connect_endpoint(&self, endpoint: &str) -> Result<Arc<Device>> {
        let endpoint = if endpoint.contains(':') {
            endpoint.to_string()
        } else {
            format!("127.0.0.1:{endpoint}")
        };

        let server_running = self.adb_server.is_running().await;
        match self.mode {
            TransportMode::AdbServer | TransportMode::Auto if server_running => {
                let _ = self.adb_server.connect_device(&endpoint).await?;
                self.get_device(Some(&endpoint)).await
            }
            _ => {
                let transport =
                    DirectTcpTransport::connect(endpoint.clone(), Arc::clone(&self.keypair)).await?;
                let dev = Arc::new(Device::new(
                    transport as Arc<dyn DeviceTransport>,
                    infer_emulator_kind(&endpoint),
                    self.use_agent,
                ));
                self.devices.write().await.insert(endpoint, Arc::clone(&dev));
                Ok(dev)
            }
        }
    }

    pub async fn disconnect_endpoint(&self, endpoint: Option<&str>) -> Result<String> {
        if let Some(ep) = endpoint {
            self.devices.write().await.remove(ep);
            if self.adb_server.is_running().await {
                return self.adb_server.disconnect_device(ep).await;
            }
            return Ok(format!("disconnected {ep}"));
        }
        self.devices.write().await.clear();
        if self.adb_server.is_running().await {
            return self.adb_server.disconnect_all().await;
        }
        Ok("disconnected everything".to_string())
    }

    pub async fn attach_usb(&self, serial: &str) -> Result<String> {
        clear_usb_detached(serial);
        if self.adb_server.is_running().await {
            return self.adb_server.attach(serial).await;
        }
        Ok(format!("{serial} attached"))
    }

    pub async fn detach_usb(&self, serial: &str) -> Result<String> {
        self.devices.write().await.remove(serial);
        mark_usb_detached(serial);
        if self.adb_server.is_running().await {
            return self.adb_server.detach(serial).await;
        }
        Ok(format!("{serial} detached"))
    }

    pub async fn cached_serials(&self) -> Vec<String> {
        self.devices.read().await.keys().cloned().collect()
    }

    pub async fn resolve_selector(&self, sel: &DeviceSelector) -> Result<String> {
        match sel {
            DeviceSelector::Serial(s) if !s.trim().is_empty() => Ok(s.trim().to_string()),
            DeviceSelector::Default | DeviceSelector::Serial(_) => self.default_serial().await,
            DeviceSelector::UsbOnly => {
                let list = self.list_devices(true).await?;
                let matches: Vec<_> = list
                    .into_iter()
                    .filter(|d| !d.serial.contains(':') && !d.serial.starts_with("emulator-"))
                    .collect();
                match matches.len() {
                    0 => Err(CoreError::DeviceNotFound("No USB device connected".to_string())),
                    1 => Ok(matches[0].serial.clone()),
                    _ => Err(CoreError::InvalidArgument(
                        "Multiple USB devices connected; specify -s <serial>".to_string(),
                    )),
                }
            }
            DeviceSelector::EmulatorOnly => {
                let list = self.list_devices(true).await?;
                let matches: Vec<_> = list
                    .into_iter()
                    .filter(|d| d.serial.contains(':') || d.serial.starts_with("emulator-"))
                    .collect();
                if let Some(d) = matches.iter().find(|d| d.state == "device") {
                    Ok(d.serial.clone())
                } else if let Some(d) = matches.first() {
                    Ok(d.serial.clone())
                } else {
                    Err(CoreError::DeviceNotFound("No TCP/emulator device connected".to_string()))
                }
            }
            DeviceSelector::TransportId(tid) => {
                let list = self.list_devices(false).await?;
                list.into_iter()
                    .find(|d| d.transport_id == Some(*tid))
                    .map(|d| d.serial)
                    .ok_or_else(|| CoreError::DeviceNotFound(format!("transport_id:{tid}")))
            }
        }
    }

    pub async fn get_device(&self, serial_opt: Option<&str>) -> Result<Arc<Device>> {
        let serial = match serial_opt {
            Some(s) if !s.trim().is_empty() => s.trim().to_string(),
            _ => self.default_serial().await?,
        };

        if let Some(dev) = self.devices.read().await.get(&serial)
            && dev.transport().is_alive()
        {
            return Ok(Arc::clone(dev));
        }

        let server_running = self.adb_server.is_running().await;
        let device = match self.mode {
            TransportMode::Direct => {
                if !serial.contains(':') && !serial.starts_with("emulator-") {
                    let transport = DirectUsbTransport::connect(&serial, Arc::clone(&self.keypair)).await?;
                    Arc::new(Device::new(
                        transport as Arc<dyn DeviceTransport>,
                        EmulatorKind::UsbDevice,
                        self.use_agent,
                    ))
                } else {
                    let endpoint = self.resolve_direct_endpoint(&serial).await?;
                    let transport =
                        DirectTcpTransport::connect(endpoint.clone(), Arc::clone(&self.keypair)).await?;
                    Arc::new(Device::new(
                        transport as Arc<dyn DeviceTransport>,
                        infer_emulator_kind(&endpoint),
                        self.use_agent,
                    ))
                }
            }
            TransportMode::AdbServer => {
                if !server_running {
                    return Err(CoreError::DeviceNotFound(format!(
                        "ADB server {} is not running",
                        self.adb_server.addr()
                    )));
                }
                let transport = Arc::new(self.adb_server.transport(&serial));
                Arc::new(Device::new(
                    transport as Arc<dyn DeviceTransport>,
                    infer_emulator_kind(&serial),
                    self.use_agent,
                ))
            }
            TransportMode::Auto => {
                if server_running {
                    let server_list = self.adb_server.list_devices().await.unwrap_or_default();
                    if server_list.iter().any(|d| d.serial == serial) {
                        let transport = Arc::new(self.adb_server.transport(&serial));
                        Arc::new(Device::new(
                            transport as Arc<dyn DeviceTransport>,
                            infer_emulator_kind(&serial),
                            self.use_agent,
                        ))
                    } else if serial.contains(':') {
                        let transport =
                            DirectTcpTransport::connect(serial.clone(), Arc::clone(&self.keypair))
                                .await?;
                        Arc::new(Device::new(
                            transport as Arc<dyn DeviceTransport>,
                            infer_emulator_kind(&serial),
                            self.use_agent,
                        ))
                    } else {
                        let transport =
                            DirectUsbTransport::connect(&serial, Arc::clone(&self.keypair)).await?;
                        Arc::new(Device::new(
                            transport as Arc<dyn DeviceTransport>,
                            EmulatorKind::UsbDevice,
                            self.use_agent,
                        ))
                    }
                } else if !serial.contains(':') && !serial.starts_with("emulator-") {
                    let transport =
                        DirectUsbTransport::connect(&serial, Arc::clone(&self.keypair)).await?;
                    Arc::new(Device::new(
                        transport as Arc<dyn DeviceTransport>,
                        EmulatorKind::UsbDevice,
                        self.use_agent,
                    ))
                } else {
                    let endpoint = self.resolve_direct_endpoint(&serial).await?;
                    let transport =
                        DirectTcpTransport::connect(endpoint.clone(), Arc::clone(&self.keypair))
                            .await?;
                    Arc::new(Device::new(
                        transport as Arc<dyn DeviceTransport>,
                        infer_emulator_kind(&endpoint),
                        self.use_agent,
                    ))
                }
            }
        };

        self.devices
            .write()
            .await
            .insert(serial, Arc::clone(&device));
        Ok(device)
    }

    pub async fn wait_for_device(
        &self,
        serial_opt: Option<&str>,
        transport_filter: &str,
        target_state: &str,
        timeout: Duration,
    ) -> Result<String> {
        if self.adb_server.is_running().await && self.mode != TransportMode::Direct {
            let serial_owned = serial_opt.map(ToString::to_string);
            self.adb_server
                .wait_for(serial_opt, transport_filter, target_state, timeout)
                .await?;
            return Ok(serial_owned.unwrap_or_else(|| "ready".to_string()));
        }

        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let list = self.list_devices(true).await.unwrap_or_default();
            let matching = list.into_iter().find(|d| {
                let serial_ok = serial_opt.is_none_or(|s| d.serial == s);
                let tr_ok = match transport_filter {
                    "usb" => !d.serial.contains(':') && !d.serial.starts_with("emulator-"),
                    "local" => d.serial.contains(':') || d.serial.starts_with("emulator-"),
                    _ => true,
                };
                serial_ok && tr_ok
            });
            match (target_state, matching) {
                ("disconnect", None) => return Ok("disconnected".to_string()),
                (want, Some(d)) if d.state == want || (want == "device" && d.direct_reachable) => {
                    return Ok(d.serial);
                }
                _ => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
        Err(CoreError::Timeout(format!(
            "Timed out waiting for {transport_filter}-{target_state}"
        )))
    }

    async fn default_serial(&self) -> Result<String> {
        let list = self.list_devices(true).await?;
        if let Some(d) = list
            .iter()
            .find(|d| d.state == "device" && d.serial == "emulator-5554")
        {
            return Ok(d.serial.clone());
        }
        if let Some(d) = list.iter().find(|d| d.state == "device") {
            return Ok(d.serial.clone());
        }
        if let Some(d) = list.iter().find(|d| d.direct_reachable) {
            return Ok(d.serial.clone());
        }
        Err(CoreError::NoDeviceConnected)
    }

    async fn resolve_direct_endpoint(&self, serial: &str) -> Result<String> {
        if serial.contains(':') {
            return Ok(serial.to_string());
        }
        if let Some(console_port) = serial
            .strip_prefix("emulator-")
            .and_then(|s| s.parse::<u16>().ok())
        {
            return Ok(format!("127.0.0.1:{}", console_port.saturating_add(1)));
        }
        Err(CoreError::DeviceNotFound(format!(
            "Cannot resolve direct TCP endpoint for {serial}"
        )))
    }
}

fn infer_emulator_kind(serial: &str) -> EmulatorKind {
    if serial.starts_with("emulator-") {
        return EmulatorKind::Avd;
    }
    if let Some(port) = serial
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok())
    {
        return discovery::classify_port(port);
    }
    EmulatorKind::UsbDevice
}

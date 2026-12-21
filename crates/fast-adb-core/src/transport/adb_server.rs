/**
 * [INPUT]: depends on tokio::net::TcpStream, fast_adb_protocol::smart_socket, crate::transport::DeviceTransport
 * [OUTPUT]: provides AdbServerClient (full smart-socket host API), AdbServerDeviceEntry, and AdbServerTransport
 * [POS]: host-server transport within fast-adb-core; coexists cleanly with Android Studio / adb.exe on port 5037
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::net::SocketAddr;
use std::time::Duration;

use fast_adb_protocol::{read_length_prefixed_string, read_status, write_smart_command};
use tokio::net::TcpStream;

use crate::error::{CoreError, Result};
use crate::transport::{AdbStream, BoxFuture, DeviceTransport};
use crate::types::TransportKind;

#[derive(Debug, Clone)]
pub struct AdbServerDeviceEntry {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
    pub product: Option<String>,
    pub device: Option<String>,
    pub transport_id: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct AdbServerClient {
    addr: SocketAddr,
}

impl AdbServerClient {
    pub fn new(addr: SocketAddr) -> Self {
        Self { addr }
    }

    pub fn default_addr() -> SocketAddr {
        let port: u16 = std::env::var("ANDROID_ADB_SERVER_PORT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(5037);
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    async fn connect_tcp(&self, timeout: Duration) -> Result<TcpStream> {
        let stream = tokio::time::timeout(timeout, TcpStream::connect(self.addr))
            .await
            .map_err(|_| CoreError::Timeout(format!("ADB server connect timeout: {}", self.addr)))?
            .map_err(CoreError::Io)?;
        let _ = stream.set_nodelay(true);
        Ok(stream)
    }

    async fn query_string(&self, cmd: &str, timeout: Duration) -> Result<String> {
        let mut s = self.connect_tcp(timeout).await?;
        write_smart_command(&mut s, cmd).await?;
        read_status(&mut s).await?;
        Ok(read_length_prefixed_string(&mut s).await?)
    }

    async fn query_okay(&self, cmd: &str, timeout: Duration) -> Result<()> {
        let mut s = self.connect_tcp(timeout).await?;
        write_smart_command(&mut s, cmd).await?;
        read_status(&mut s).await?;
        Ok(())
    }

    pub async fn is_running(&self) -> bool {
        self.version().await.is_ok()
    }

    pub async fn version(&self) -> Result<String> {
        self.query_string("host:version", Duration::from_millis(250))
            .await
    }

    pub async fn kill_server(&self) -> Result<()> {
        self.query_okay("host:kill", Duration::from_secs(2)).await
    }

    pub async fn list_devices(&self) -> Result<Vec<AdbServerDeviceEntry>> {
        let text = self
            .query_string("host:devices-l", Duration::from_millis(350))
            .await?;
        Ok(parse_devices_long(&text))
    }

    pub async fn connect_device(&self, endpoint: &str) -> Result<String> {
        self.query_string(&format!("host:connect:{endpoint}"), Duration::from_secs(3))
            .await
    }

    pub async fn disconnect_device(&self, endpoint: &str) -> Result<String> {
        self.query_string(&format!("host:disconnect:{endpoint}"), Duration::from_secs(2))
            .await
    }

    pub async fn disconnect_all(&self) -> Result<String> {
        self.query_string("host:disconnect:", Duration::from_secs(2))
            .await
    }

    pub async fn pair(&self, addr: &str, code: &str) -> Result<String> {
        self.query_string(&format!("host:pair:{code}:{addr}"), Duration::from_secs(10))
            .await
    }

    pub async fn mdns_check(&self) -> Result<String> {
        self.query_string("host:mdns:check", Duration::from_secs(2))
            .await
    }

    pub async fn mdns_services(&self) -> Result<String> {
        self.query_string("host:mdns:services", Duration::from_secs(2))
            .await
    }

    pub async fn reconnect(&self, scope: &str, serial: Option<&str>) -> Result<String> {
        let cmd = match (scope, serial) {
            ("offline", _) => "host:reconnect-offline".to_string(),
            ("device", Some(s)) => format!("host-serial:{s}:reconnect"),
            _ => "host:reconnect".to_string(),
        };
        self.query_string(&cmd, Duration::from_secs(3)).await
    }

    pub async fn get_state(&self, serial: &str) -> Result<String> {
        self.query_string(
            &format!("host-serial:{serial}:get-state"),
            Duration::from_secs(2),
        )
        .await
    }

    pub async fn get_serialno(&self, serial: &str) -> Result<String> {
        self.query_string(
            &format!("host-serial:{serial}:get-serialno"),
            Duration::from_secs(2),
        )
        .await
    }

    pub async fn get_devpath(&self, serial: &str) -> Result<String> {
        self.query_string(
            &format!("host-serial:{serial}:get-devpath"),
            Duration::from_secs(2),
        )
        .await
    }

    pub async fn features(&self, serial: &str) -> Result<Vec<String>> {
        let raw = self
            .query_string(&format!("host-serial:{serial}:features"), Duration::from_secs(2))
            .await?;
        Ok(raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect())
    }

    pub async fn forward(
        &self,
        serial: &str,
        local: &str,
        remote: &str,
        no_rebind: bool,
    ) -> Result<Option<String>> {
        let flag = if no_rebind { "norebind:" } else { "" };
        let cmd = format!("host-serial:{serial}:forward:{flag}{local};{remote}");
        let mut s = self.connect_tcp(Duration::from_secs(3)).await?;
        write_smart_command(&mut s, &cmd).await?;
        read_status(&mut s).await?;
        // Voi tcp:0 server tra them OKAY + port da cap phat
        if local == "tcp:0" {
            if let Ok(()) = read_status(&mut s).await {
                return Ok(read_length_prefixed_string(&mut s).await.ok());
            }
        }
        Ok(None)
    }

    pub async fn list_forwards(&self) -> Result<String> {
        self.query_string("host:list-forward", Duration::from_secs(2))
            .await
    }

    pub async fn kill_forward(&self, serial: &str, local: &str) -> Result<()> {
        self.query_okay(
            &format!("host-serial:{serial}:killforward:{local}"),
            Duration::from_secs(2),
        )
        .await
    }

    pub async fn kill_forward_all(&self, serial: Option<&str>) -> Result<()> {
        let cmd = match serial {
            Some(s) => format!("host-serial:{s}:killforward-all"),
            None => "host:killforward-all".to_string(),
        };
        self.query_okay(&cmd, Duration::from_secs(2)).await
    }

    pub async fn attach(&self, serial: &str) -> Result<String> {
        self.query_string(
            &format!("host-serial:{serial}:attach"),
            Duration::from_secs(3),
        )
        .await
    }

    pub async fn detach(&self, serial: &str) -> Result<String> {
        self.query_string(
            &format!("host-serial:{serial}:detach"),
            Duration::from_secs(3),
        )
        .await
    }

    pub async fn wait_for(
        &self,
        serial: Option<&str>,
        transport: &str,
        state: &str,
        timeout: Duration,
    ) -> Result<()> {
        let prefix = match serial {
            Some(s) => format!("host-serial:{s}:"),
            None => "host:".to_string(),
        };
        let cmd = format!("{prefix}wait-for-{transport}-{state}");
        let mut s = self.connect_tcp(Duration::from_secs(2)).await?;
        write_smart_command(&mut s, &cmd).await?;
        tokio::time::timeout(timeout, async {
            read_status(&mut s).await?;
            read_status(&mut s).await?;
            Ok::<(), CoreError>(())
        })
        .await
        .map_err(|_| CoreError::Timeout(format!("Timed out waiting for {transport}-{state}")))?
    }

    pub fn transport(&self, serial: impl Into<String>) -> AdbServerTransport {
        let serial = serial.into();
        let endpoint = if serial.contains(':') {
            Some(serial.clone())
        } else {
            None
        };
        AdbServerTransport {
            client: self.clone(),
            serial,
            endpoint,
        }
    }
}

pub fn parse_devices_long(output: &str) -> Vec<AdbServerDeviceEntry> {
    let mut entries = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        let mut model = None;
        let mut product = None;
        let mut device = None;
        let mut transport_id = None;
        for token in parts {
            if let Some(v) = token.strip_prefix("model:") {
                model = Some(v.to_string());
            } else if let Some(v) = token.strip_prefix("product:") {
                product = Some(v.to_string());
            } else if let Some(v) = token.strip_prefix("device:") {
                device = Some(v.to_string());
            } else if let Some(v) = token.strip_prefix("transport_id:") {
                transport_id = v.parse::<u32>().ok();
            }
        }
        entries.push(AdbServerDeviceEntry {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            product,
            device,
            transport_id,
        });
    }
    entries
}

pub struct AdbServerTransport {
    client: AdbServerClient,
    serial: String,
    endpoint: Option<String>,
}

impl DeviceTransport for AdbServerTransport {
    fn open_stream<'a>(&'a self, service: &'a str) -> BoxFuture<'a, Result<Box<dyn AdbStream>>> {
        Box::pin(async move {
            let mut stream = self.client.connect_tcp(Duration::from_secs(3)).await?;
            write_smart_command(&mut stream, &format!("host:transport:{}", self.serial)).await?;
            read_status(&mut stream).await?;
            write_smart_command(&mut stream, service).await?;
            read_status(&mut stream).await?;
            Ok(Box::new(stream) as Box<dyn AdbStream>)
        })
    }

    fn serial(&self) -> &str {
        &self.serial
    }

    fn kind(&self) -> TransportKind {
        TransportKind::AdbServer
    }

    fn endpoint(&self) -> Option<&str> {
        self.endpoint.as_deref()
    }

    fn is_alive(&self) -> bool {
        true
    }

    fn features(&self) -> BoxFuture<'_, Result<Vec<String>>> {
        Box::pin(async move { self.client.features(&self.serial).await })
    }
}

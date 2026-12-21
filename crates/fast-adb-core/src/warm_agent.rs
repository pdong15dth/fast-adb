/**
 * [INPUT]: depends on embedded assets/fast-adb-agent.dex, sha2, fast_adb_protocol::sync, crate::agent_protocol, crate::transport::DeviceTransport
 * [OUTPUT]: provides AGENT_DEX_BYTES, agent_version_hash, and WarmAgentClient (ensure_connected, call, ping_existing)
 * [POS]: persistent on-device agent lifecycle manager within fast-adb-core; keeps `localabstract:fast-adb-agent` hot for sub-10ms calls
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::sync::LazyLock;
use std::time::Duration;

use fast_adb_protocol::{sync_quit, sync_send, sync_stat};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Mutex;
use tracing::{debug, warn};

use crate::agent_protocol::{AgentResponse, read_response, send_request};
use crate::error::{CoreError, Result};
use crate::transport::{AdbStream, DeviceTransport};

pub const AGENT_DEX_BYTES: &[u8] = include_bytes!("../assets/fast-adb-agent.dex");
pub const REMOTE_DEX_PATH: &str = "/data/local/tmp/fast-adb-agent.dex";
pub const AGENT_SOCKET_NAME: &str = "fast-adb-agent";

static AGENT_VERSION: LazyLock<String> = LazyLock::new(|| {
    let mut hasher = Sha256::new();
    hasher.update(AGENT_DEX_BYTES);
    let digest = hasher.finalize();
    digest[..6].iter().map(|b| format!("{b:02x}")).collect()
});

pub fn agent_version_hash() -> &'static str {
    AGENT_VERSION.as_str()
}

pub struct WarmAgentClient {
    stream: Mutex<Option<Box<dyn AdbStream>>>,
    launcher: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Default for WarmAgentClient {
    fn default() -> Self {
        Self::new()
    }
}

impl WarmAgentClient {
    pub fn new() -> Self {
        Self {
            stream: Mutex::new(None),
            launcher: Mutex::new(None),
        }
    }

    pub async fn is_connected(&self) -> bool {
        self.stream.lock().await.is_some()
    }

    pub async fn ping_cached_or_existing(&self, transport: &dyn DeviceTransport) -> Option<Value> {
        let mut guard = self.stream.lock().await;
        if let Some(ref mut stream) = *guard {
            if let Ok(resp) = Self::round_trip(stream.as_mut(), &json!({"cmd": "ping"}), &[]).await {
                return Some(resp.data);
            }
            *guard = None;
        }
        drop(guard);

        let mut probe = tokio::time::timeout(
            Duration::from_millis(350),
            transport.open_stream(&format!("localabstract:{AGENT_SOCKET_NAME}")),
        )
        .await
        .ok()?
        .ok()?;
        let resp = tokio::time::timeout(
            Duration::from_millis(350),
            Self::round_trip(probe.as_mut(), &json!({"cmd": "ping"}), &[]),
        )
        .await
        .ok()?
        .ok()?;
        if resp.data.get("version").and_then(|v| v.as_str()) == Some(agent_version_hash()) {
            let mut guard = self.stream.lock().await;
            *guard = Some(probe);
        }
        Some(resp.data)
    }

    pub async fn call(
        &self,
        transport: &dyn DeviceTransport,
        request: &Value,
        payload: &[u8],
    ) -> Result<AgentResponse> {
        // Lan 1: dung ket noi nong co san hoac khoi tao moi
        let mut last_err = None;
        for attempt in 0..2 {
            let mut guard = self.stream.lock().await;
            if guard.is_none() {
                let new_stream = self.connect_or_launch(transport).await?;
                *guard = Some(new_stream);
            }
            let stream = guard.as_mut().unwrap();
            match tokio::time::timeout(
                Duration::from_secs(15),
                Self::round_trip(stream.as_mut(), request, payload),
            )
            .await
            {
                Ok(Ok(resp)) => return Ok(resp),
                Ok(Err(CoreError::AgentError(msg))) => {
                    // Loi nghiep vu phia agent khong lam chet socket -> tra thang ve caller
                    return Err(CoreError::AgentError(msg));
                }
                Ok(Err(err)) => {
                    warn!("Warm agent transport error on attempt {attempt}: {err}");
                    *guard = None;
                    last_err = Some(err);
                }
                Err(_) => {
                    *guard = None;
                    last_err = Some(CoreError::Timeout("Warm agent RPC timeout".to_string()));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| CoreError::AgentUnavailable("reconnect failed".to_string())))
    }

    async fn round_trip(
        stream: &mut dyn AdbStream,
        header: &Value,
        payload: &[u8],
    ) -> Result<AgentResponse> {
        send_request(stream, header, payload).await?;
        read_response(stream).await
    }

    async fn connect_or_launch(&self, transport: &dyn DeviceTransport) -> Result<Box<dyn AdbStream>> {
        let expected_ver = agent_version_hash();
        let socket_service = format!("localabstract:{AGENT_SOCKET_NAME}");

        // --- Buoc 1: Thu ket noi lai agent dang chay san tren thiet bi ---
        let mut need_push_force = false;
        if let Ok(Ok(mut existing)) = tokio::time::timeout(
            Duration::from_millis(500),
            transport.open_stream(&socket_service),
        )
        .await
        {
            if let Ok(Ok(resp)) = tokio::time::timeout(
                Duration::from_millis(500),
                Self::round_trip(existing.as_mut(), &json!({"cmd": "ping"}), &[]),
            )
            .await
            {
                let ver = resp.data.get("version").and_then(|v| v.as_str()).unwrap_or("");
                if ver == expected_ver {
                    debug!("Reusing existing warm agent v{ver} on {}", transport.serial());
                    return Ok(existing);
                }
                debug!("Shutting down stale warm agent v{ver} (expected v{expected_ver})");
                let _ = Self::round_trip(existing.as_mut(), &json!({"cmd": "shutdown"}), &[]).await;
                drop(existing);
                tokio::time::sleep(Duration::from_millis(180)).await;
                need_push_force = true;
            }
        }

        // --- Buoc 2: Day fast-adb-agent.dex neu chua co hoac lech kich thuoc/version ---
        self.ensure_dex_pushed(transport, need_push_force).await?;

        // --- Buoc 3: Khoi dong app_process va doi dong FAST_ADB_AGENT_READY ---
        let launch_cmd = format!(
            "shell:CLASSPATH={REMOTE_DEX_PATH} app_process / com.fastadb.agent.Main --socket {AGENT_SOCKET_NAME} --version {expected_ver}"
        );
        let shell_stream = transport.open_stream(&launch_cmd).await?;
        let mut reader = BufReader::new(shell_stream);
        let mut line = String::new();
        let mut stderr_log = String::new();

        let ready = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                line.clear();
                let n = reader.read_line(&mut line).await?;
                if n == 0 {
                    return Err(CoreError::AgentUnavailable(format!(
                        "Agent process exited before ready. Output: {}",
                        stderr_log.trim()
                    )));
                }
                let trimmed = line.trim();
                debug!("device-agent[{}]: {}", transport.serial(), trimmed);
                if trimmed.starts_with("FAST_ADB_AGENT_READY") {
                    return Ok(());
                }
                if stderr_log.len() < 2048 {
                    stderr_log.push_str(trimmed);
                    stderr_log.push('\n');
                }
            }
        })
        .await
        .map_err(|_| {
            CoreError::AgentUnavailable(format!(
                "Timed out waiting for agent ready. Output: {}",
                stderr_log.trim()
            ))
        })??;
        let _ = ready;

        // Giu stdout stream song trong background task de process khong nhan SIGHUP
        let drain_handle = tokio::spawn(async move {
            let mut dump = String::new();
            loop {
                dump.clear();
                match reader.read_line(&mut dump).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
        if let Some(prev) = self.launcher.lock().await.replace(drain_handle) {
            prev.abort();
        }

        // --- Buoc 4: Mo ket noi ben vung den Abstract LocalServerSocket ---
        let mut connect_err = None;
        for _ in 0..8 {
            match transport.open_stream(&socket_service).await {
                Ok(mut s) => {
                    if Self::round_trip(s.as_mut(), &json!({"cmd": "ping"}), &[])
                        .await
                        .is_ok()
                    {
                        return Ok(s);
                    }
                }
                Err(e) => {
                    connect_err = Some(e);
                }
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        Err(connect_err.unwrap_or_else(|| {
            CoreError::AgentUnavailable("Could not open localabstract:fast-adb-agent".to_string())
        }))
    }

    async fn ensure_dex_pushed(
        &self,
        transport: &dyn DeviceTransport,
        force: bool,
    ) -> Result<()> {
        let mut sync = transport.open_stream("sync:").await?;
        let need_push = if force {
            true
        } else {
            match sync_stat(&mut sync, REMOTE_DEX_PATH).await {
                Ok(st) => !st.exists() || st.size as usize != AGENT_DEX_BYTES.len(),
                Err(_) => true,
            }
        };
        if need_push {
            debug!(
                "Pushing fast-adb-agent.dex ({} bytes) to {}",
                AGENT_DEX_BYTES.len(),
                transport.serial()
            );
            sync_send(&mut sync, REMOTE_DEX_PATH, 0o100644, AGENT_DEX_BYTES).await?;
        }
        let _ = sync_quit(&mut sync).await;
        Ok(())
    }
}

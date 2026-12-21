/**
 * [INPUT]: depends on fast_adb_protocol::{read_shell_v2_output, sync_quit, sync_recv, sync_send, sync_stat}, crate::{fallback, transport::DeviceTransport, types, warm_agent::WarmAgentClient}
 * [OUTPUT]: provides Device facade exposing shell, push, pull, stat, install_apk, info, tap, swipe, text, key, screenshot, ui_tree, find, tap_element, act
 * [POS]: primary device abstraction within fast-adb-core; consumed by fast-adb-daemon IPC, HTTP/WS, and MCP servers
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::sync::Arc;
use std::time::Instant;

use fast_adb_protocol::{SyncStat, read_shell_v2_output, sync_quit, sync_recv, sync_send, sync_stat};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

use crate::error::{CoreError, Result};
use crate::fallback;
use crate::transport::DeviceTransport;
use crate::types::{
    ActResult, AgentAction, DeviceInfo, ElementQuery, EmulatorKind, ScreenshotOptions,
    ScreenshotResult, ShellResult, UiTreeOptions, UiTreeResult,
};
use crate::warm_agent::WarmAgentClient;

pub struct Device {
    transport: Arc<dyn DeviceTransport>,
    emulator_kind: EmulatorKind,
    agent: WarmAgentClient,
    use_agent: bool,
}

impl Device {
    pub fn new(
        transport: Arc<dyn DeviceTransport>,
        emulator_kind: EmulatorKind,
        use_agent: bool,
    ) -> Self {
        Self {
            transport,
            emulator_kind,
            agent: WarmAgentClient::new(),
            use_agent,
        }
    }

    pub fn serial(&self) -> &str {
        self.transport.serial()
    }

    pub fn transport(&self) -> &Arc<dyn DeviceTransport> {
        &self.transport
    }

    pub async fn features(&self) -> Result<Vec<String>> {
        self.transport.features().await
    }

    pub async fn shell(&self, command: &str) -> Result<ShellResult> {
        let t0 = Instant::now();
        // Uu tien shell,v2,raw de tach stdout/stderr/exit_code chinh xac
        let v2_service = format!("shell,v2,raw:{command}");
        match self.transport.open_stream(&v2_service).await {
            Ok(mut stream) => {
                let out = read_shell_v2_output(&mut stream).await?;
                Ok(ShellResult {
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                    exit_code: out.exit_code,
                    elapsed_ms: round2(t0.elapsed().as_secs_f64() * 1000.0),
                })
            }
            Err(_) => {
                let mut stream = self.transport.open_stream(&format!("shell:{command}")).await?;
                let mut stdout = String::new();
                stream.read_to_string(&mut stdout).await?;
                Ok(ShellResult {
                    stdout,
                    stderr: String::new(),
                    exit_code: 0,
                    elapsed_ms: round2(t0.elapsed().as_secs_f64() * 1000.0),
                })
            }
        }
    }

    pub async fn exec_out(&self, command: &str) -> Result<Vec<u8>> {
        let mut stream = self.transport.open_stream(&format!("exec:{command}")).await?;
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await?;
        Ok(bytes)
    }

    pub async fn stat(&self, remote_path: &str) -> Result<SyncStat> {
        let mut sync = self.transport.open_stream("sync:").await?;
        let st = sync_stat(&mut sync, remote_path).await?;
        let _ = sync_quit(&mut sync).await;
        Ok(st)
    }

    pub async fn push(&self, remote_path: &str, mode: u32, data: &[u8]) -> Result<()> {
        let mut sync = self.transport.open_stream("sync:").await?;
        sync_send(&mut sync, remote_path, mode, data).await?;
        let _ = sync_quit(&mut sync).await;
        Ok(())
    }

    pub async fn pull(&self, remote_path: &str) -> Result<Vec<u8>> {
        let mut sync = self.transport.open_stream("sync:").await?;
        let bytes = sync_recv(&mut sync, remote_path).await?;
        let _ = sync_quit(&mut sync).await;
        Ok(bytes)
    }

    pub async fn install_apk(&self, apk_bytes: &[u8], remote_name: &str) -> Result<ShellResult> {
        let remote = format!("/data/local/tmp/{remote_name}");
        self.push(&remote, 0o100644, apk_bytes).await?;
        let res = self.shell(&format!("pm install -r -t \"{remote}\" && rm -f \"{remote}\"")).await?;
        Ok(res)
    }

    pub async fn app_launch(&self, package: &str) -> Result<ShellResult> {
        self.shell(&format!(
            "monkey -p {package} -c android.intent.category.LAUNCHER 1"
        ))
        .await
    }

    pub async fn app_stop(&self, package: &str) -> Result<ShellResult> {
        self.shell(&format!("am force-stop {package}")).await
    }

    pub async fn get_prop(&self, name: &str) -> Result<String> {
        let res = self.shell(&format!("getprop {name}")).await?;
        Ok(res.stdout.trim().to_string())
    }

    pub async fn info(&self) -> Result<DeviceInfo> {
        if self.use_agent {
            if let Ok(resp) = self
                .agent
                .call(self.transport.as_ref(), &json!({"cmd": "info"}), &[])
                .await
            {
                let d = &resp.data;
                return Ok(DeviceInfo {
                    serial: self.transport.serial().to_string(),
                    state: "device".to_string(),
                    transport_kind: self.transport.kind(),
                    emulator_kind: self.emulator_kind,
                    endpoint: self.transport.endpoint().map(ToString::to_string),
                    model: str_opt(d, "model"),
                    product: str_opt(d, "product"),
                    device: str_opt(d, "device"),
                    android_version: str_opt(d, "release"),
                    sdk_int: d.get("sdk").and_then(|v| v.as_u64()).map(|v| v as u32),
                    screen_width: d.get("width").and_then(|v| v.as_u64()).map(|v| v as u32),
                    screen_height: d.get("height").and_then(|v| v.as_u64()).map(|v| v as u32),
                    rotation: d.get("rotation").and_then(|v| v.as_u64()).map(|v| v as u32),
                    agent_connected: true,
                    agent_version: str_opt(d, "version"),
                    agent_uia: d.get("uia").and_then(|v| v.as_bool()),
                });
            }
        }

        let props = self
            .shell("getprop ro.product.model; getprop ro.product.name; getprop ro.product.device; getprop ro.build.version.release; getprop ro.build.version.sdk; wm size")
            .await?;
        let lines: Vec<&str> = props.stdout.lines().map(str::trim).collect();
        let (w, h) = lines
            .get(5)
            .and_then(|l| parse_wm_size(l))
            .map(|(w, h)| (Some(w), Some(h)))
            .unwrap_or((None, None));
        let ping = self.agent.ping_cached_or_existing(self.transport.as_ref()).await;

        Ok(DeviceInfo {
            serial: self.transport.serial().to_string(),
            state: "device".to_string(),
            transport_kind: self.transport.kind(),
            emulator_kind: self.emulator_kind,
            endpoint: self.transport.endpoint().map(ToString::to_string),
            model: lines.first().filter(|s| !s.is_empty()).map(|s| s.to_string()),
            product: lines.get(1).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            device: lines.get(2).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            android_version: lines.get(3).filter(|s| !s.is_empty()).map(|s| s.to_string()),
            sdk_int: lines.get(4).and_then(|s| s.parse::<u32>().ok()),
            screen_width: w,
            screen_height: h,
            rotation: None,
            agent_connected: ping.is_some(),
            agent_version: ping.as_ref().and_then(|p| str_opt(p, "version")),
            agent_uia: ping.as_ref().and_then(|p| p.get("uia").and_then(|v| v.as_bool())),
        })
    }

    pub async fn tap(&self, x: f64, y: f64, duration_ms: u64) -> Result<Value> {
        let t0 = Instant::now();
        if self.use_agent {
            let resp = self
                .agent
                .call(
                    self.transport.as_ref(),
                    &json!({"cmd": "tap", "x": x, "y": y, "duration_ms": duration_ms}),
                    &[],
                )
                .await?;
            return Ok(json!({
                "ok": true,
                "via_agent": true,
                "injected": resp.data.get("injected").and_then(|v| v.as_bool()).unwrap_or(true),
                "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
            }));
        }
        fallback::fallback_tap(self.transport.as_ref(), x, y).await?;
        Ok(json!({
            "ok": true,
            "via_agent": false,
            "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
        }))
    }

    pub async fn double_tap(&self, x: f64, y: f64, interval_ms: u64) -> Result<Value> {
        let t0 = Instant::now();
        let resp = self
            .agent
            .call(
                self.transport.as_ref(),
                &json!({"cmd": "double_tap", "x": x, "y": y, "interval_ms": interval_ms}),
                &[],
            )
            .await?;
        Ok(json!({
            "ok": true,
            "via_agent": true,
            "injected": resp.data.get("injected").and_then(|v| v.as_bool()).unwrap_or(true),
            "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
        }))
    }

    pub async fn long_press(&self, x: f64, y: f64, duration_ms: u64) -> Result<Value> {
        let dur = if duration_ms == 0 { 600 } else { duration_ms };
        let t0 = Instant::now();
        if self.use_agent {
            let resp = self
                .agent
                .call(
                    self.transport.as_ref(),
                    &json!({"cmd": "long_press", "x": x, "y": y, "duration_ms": dur}),
                    &[],
                )
                .await?;
            return Ok(json!({
                "ok": true,
                "via_agent": true,
                "injected": resp.data.get("injected").and_then(|v| v.as_bool()).unwrap_or(true),
                "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
            }));
        }
        fallback::fallback_swipe(self.transport.as_ref(), x, y, x, y, dur).await?;
        Ok(json!({
            "ok": true,
            "via_agent": false,
            "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
        }))
    }

    pub async fn swipe(
        &self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        duration_ms: u64,
        steps: u32,
    ) -> Result<Value> {
        let dur = if duration_ms == 0 { 250 } else { duration_ms };
        let t0 = Instant::now();
        if self.use_agent {
            let resp = self
                .agent
                .call(
                    self.transport.as_ref(),
                    &json!({
                        "cmd": "swipe",
                        "x1": x1, "y1": y1, "x2": x2, "y2": y2,
                        "duration_ms": dur, "steps": steps,
                    }),
                    &[],
                )
                .await?;
            return Ok(json!({
                "ok": true,
                "via_agent": true,
                "injected": resp.data.get("injected").and_then(|v| v.as_bool()).unwrap_or(true),
                "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
            }));
        }
        fallback::fallback_swipe(self.transport.as_ref(), x1, y1, x2, y2, dur).await?;
        Ok(json!({
            "ok": true,
            "via_agent": false,
            "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
        }))
    }

    pub async fn press_key(&self, key: &str, meta_state: i32, long_press: bool) -> Result<Value> {
        let t0 = Instant::now();
        if self.use_agent {
            let resp = self
                .agent
                .call(
                    self.transport.as_ref(),
                    &json!({"cmd": "key", "key": key, "meta_state": meta_state, "long_press": long_press}),
                    &[],
                )
                .await?;
            return Ok(json!({
                "ok": true,
                "via_agent": true,
                "injected": resp.data.get("injected").and_then(|v| v.as_bool()).unwrap_or(true),
                "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
            }));
        }
        fallback::fallback_key(self.transport.as_ref(), key).await?;
        Ok(json!({
            "ok": true,
            "via_agent": false,
            "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
        }))
    }

    pub async fn type_text(&self, text: &str, clear: bool) -> Result<Value> {
        let t0 = Instant::now();
        if self.use_agent {
            let resp = self
                .agent
                .call(
                    self.transport.as_ref(),
                    &json!({"cmd": "text", "text": text, "clear": clear}),
                    &[],
                )
                .await?;
            return Ok(json!({
                "ok": true,
                "via_agent": true,
                "method": resp.data.get("method").cloned().unwrap_or(Value::Null),
                "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
            }));
        }
        fallback::fallback_text(self.transport.as_ref(), text).await?;
        Ok(json!({
            "ok": true,
            "via_agent": false,
            "method": "input_text",
            "elapsed_ms": round2(t0.elapsed().as_secs_f64() * 1000.0),
        }))
    }

    pub async fn screenshot(&self, opts: &ScreenshotOptions) -> Result<ScreenshotResult> {
        let t0 = Instant::now();
        if self.use_agent {
            let req = json!({
                "cmd": "screenshot",
                "format": opts.format,
                "quality": opts.quality,
                "max_width": opts.max_width,
            });
            match self.agent.call(self.transport.as_ref(), &req, &[]).await {
                Ok(resp) => {
                    let d = &resp.data;
                    return Ok(ScreenshotResult {
                        format: str_opt(d, "format").unwrap_or_else(|| opts.format.clone()),
                        width: d.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                        height: d.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                        orig_width: d.get("orig_width").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                        orig_height: d.get("orig_height").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                        capture_ms: d.get("capture_ms").and_then(|v| v.as_f64()).unwrap_or(0.0),
                        encode_ms: d.get("encode_ms").and_then(|v| v.as_f64()).unwrap_or(0.0),
                        total_ms: round2(t0.elapsed().as_secs_f64() * 1000.0),
                        via_agent: true,
                        bytes: resp.payload,
                    });
                }
                Err(CoreError::AgentUnavailable(_)) => {}
                Err(e) => return Err(e),
            }
        }
        fallback::fallback_screenshot(self.transport.as_ref(), opts).await
    }

    pub async fn ui_tree(&self, opts: &UiTreeOptions) -> Result<UiTreeResult> {
        let t0 = Instant::now();
        if self.use_agent {
            let req = json!({
                "cmd": "ui_tree",
                "format": opts.format,
                "compact": opts.compact,
                "interactive_only": opts.interactive_only,
            });
            match self.agent.call(self.transport.as_ref(), &req, &[]).await {
                Ok(resp) => {
                    let d = &resp.data;
                    let nodes = d
                        .get("nodes")
                        .and_then(|v| v.as_array())
                        .cloned();
                    return Ok(UiTreeResult {
                        format: str_opt(d, "format").unwrap_or_else(|| opts.format.clone()),
                        node_count: d.get("node_count").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                        dump_ms: d.get("dump_ms").and_then(|v| v.as_f64()).unwrap_or(0.0),
                        total_ms: round2(t0.elapsed().as_secs_f64() * 1000.0),
                        via_agent: true,
                        text: str_opt(d, "text"),
                        xml: str_opt(d, "xml"),
                        nodes,
                    });
                }
                Err(CoreError::AgentUnavailable(_)) => {}
                Err(e) => return Err(e),
            }
        }
        fallback::fallback_ui_tree(self.transport.as_ref(), opts).await
    }

    pub async fn find_elements(&self, query: &ElementQuery) -> Result<Value> {
        let mut req = serde_json::to_value(query)?;
        req.as_object_mut()
            .unwrap()
            .insert("cmd".to_string(), Value::String("find".to_string()));
        let resp = self.agent.call(self.transport.as_ref(), &req, &[]).await?;
        Ok(resp.data)
    }

    pub async fn tap_element(&self, query: &ElementQuery) -> Result<Value> {
        let t0 = Instant::now();
        let mut req = serde_json::to_value(query)?;
        req.as_object_mut()
            .unwrap()
            .insert("cmd".to_string(), Value::String("tap_element".to_string()));
        let resp = self.agent.call(self.transport.as_ref(), &req, &[]).await?;
        let mut out = resp.data;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("via_agent".to_string(), Value::Bool(true));
            obj.insert(
                "elapsed_ms".to_string(),
                json!(round2(t0.elapsed().as_secs_f64() * 1000.0)),
            );
        }
        Ok(out)
    }

    pub async fn act(&self, actions: &[AgentAction]) -> Result<ActResult> {
        let t0 = Instant::now();
        let req = json!({
            "cmd": "act",
            "actions": actions,
        });
        let resp = self.agent.call(self.transport.as_ref(), &req, &[]).await?;
        let steps = resp
            .data
            .get("steps")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let screenshot_bytes = if resp.payload.is_empty() {
            None
        } else {
            Some(resp.payload)
        };
        Ok(ActResult {
            steps,
            total_ms: round2(t0.elapsed().as_secs_f64() * 1000.0),
            via_agent: true,
            screenshot_bytes,
        })
    }
}

fn str_opt(val: &Value, key: &str) -> Option<String> {
    val.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn parse_wm_size(line: &str) -> Option<(u32, u32)> {
    let size_part = line.split(':').nth(1)?.trim();
    let (w, h) = size_part.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

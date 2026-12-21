/**
 * [INPUT]: depends on fast_adb_core::{DevicePool, app_mgmt, file_sync, forward, mdns, system, types}, fast_adb_protocol::pair_wireless_device, crate::ipc
 * [OUTPUT]: provides DaemonServer dispatching all AI Agent and full stock ADB IPC methods with graceful shutdown
 * [POS]: persistent background daemon within fast-adb-daemon; backs CLI subcommands with zero cold-start latency
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fast_adb_core::{
    AgentAction, DevicePool, ElementQuery, InstallOptions, PullOptions, PushOptions,
    ScreenshotOptions, UiTreeOptions, agent_version_hash, discover_mdns_services, emu_command,
    install_apk_streaming, install_multi_package, install_multiple, jdwp_list, mdns_check,
    pull_paths, push_paths, reboot, remount, reverse_add, reverse_list, reverse_remove,
    reverse_remove_all, root, set_verity, sync_product_out, tcpip, uninstall_package, unroot,
    usb_mode,
};
use fast_adb_protocol::pair_wireless_device;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tracing::{debug, error, info};

use crate::ipc::{IpcRequest, IpcResponse, read_ipc_frame, write_ipc_frame};

pub struct DaemonServer {
    bind: SocketAddr,
    pool: Arc<DevicePool>,
    started_at: Instant,
    shutdown: Arc<Notify>,
}

impl DaemonServer {
    pub fn new(bind: SocketAddr, pool: Arc<DevicePool>) -> Self {
        Self {
            bind,
            pool,
            started_at: Instant::now(),
            shutdown: Arc::new(Notify::new()),
        }
    }

    pub async fn run(self) -> anyhow::Result<()> {
        let listener = TcpListener::bind(self.bind).await?;
        info!(
            "fast-adb daemon listening on {} (mode={:?}, agent={})",
            self.bind,
            self.pool.mode(),
            self.pool.use_agent()
        );
        let shared = Arc::new(self);
        loop {
            tokio::select! {
                _ = shared.shutdown.notified() => {
                    info!("fast-adb daemon received shutdown signal");
                    break;
                }
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, peer)) => {
                            let _ = stream.set_nodelay(true);
                            debug!("IPC client connected: {peer}");
                            let srv = Arc::clone(&shared);
                            tokio::spawn(async move {
                                if let Err(e) = srv.handle_conn(stream).await {
                                    debug!("IPC connection closed ({peer}): {e}");
                                }
                            });
                        }
                        Err(e) => error!("IPC accept error: {e}"),
                    }
                }
            }
        }
        Ok(())
    }

    async fn handle_conn(&self, mut stream: TcpStream) -> anyhow::Result<()> {
        loop {
            let (req, payload): (IpcRequest, Vec<u8>) = match read_ipc_frame(&mut stream).await {
                Ok(pair) => pair,
                Err(_) => break,
            };
            let is_shutdown = req.method == "daemon.shutdown";
            let (resp, resp_payload) = self.dispatch(req, payload).await;
            write_ipc_frame(&mut stream, &resp, &resp_payload).await?;
            if is_shutdown {
                self.shutdown.notify_waiters();
                break;
            }
        }
        Ok(())
    }

    async fn dispatch(&self, req: IpcRequest, payload: Vec<u8>) -> (IpcResponse, Vec<u8>) {
        let id = req.id;
        match self.dispatch_inner(&req, payload).await {
            Ok((data, bin)) => (IpcResponse::ok(id, data), bin),
            Err(e) => (IpcResponse::err(id, e.to_string()), Vec::new()),
        }
    }

    async fn dispatch_inner(
        &self,
        req: &IpcRequest,
        payload: Vec<u8>,
    ) -> anyhow::Result<(Value, Vec<u8>)> {
        let p = &req.params;
        match req.method.as_str() {
            "daemon.ping" => Ok((
                json!({
                    "pong": true,
                    "pid": std::process::id(),
                    "version": env!("CARGO_PKG_VERSION"),
                    "agent_version": agent_version_hash(),
                }),
                Vec::new(),
            )),
            "daemon.status" => Ok((
                json!({
                    "running": true,
                    "pid": std::process::id(),
                    "uptime_s": (self.started_at.elapsed().as_secs_f64() * 10.0).round() / 10.0,
                    "bind": self.bind.to_string(),
                    "transport_mode": self.pool.mode(),
                    "use_agent": self.pool.use_agent(),
                    "adb_server_addr": self.pool.adb_server_addr().to_string(),
                    "agent_version": agent_version_hash(),
                    "cached_devices": self.pool.cached_serials().await,
                }),
                Vec::new(),
            )),
            "daemon.shutdown" => Ok((json!({"stopping": true}), Vec::new())),
            "devices.list" => {
                let discover = p.get("discover").and_then(|v| v.as_bool()).unwrap_or(false);
                Ok((serde_json::to_value(self.pool.list_devices(discover).await?)?, Vec::new()))
            }
            "devices.discover" => Ok((
                serde_json::to_value(self.pool.list_devices(true).await?)?,
                Vec::new(),
            )),
            "devices.connect" => {
                let addr = req_str(p, "addr")?;
                let dev = self.pool.connect_endpoint(addr).await?;
                Ok((json!({"connected": true, "serial": dev.serial()}), Vec::new()))
            }
            "devices.disconnect" => {
                let addr = p.get("addr").and_then(|v| v.as_str());
                let msg = self.pool.disconnect_endpoint(addr).await?;
                Ok((json!({"message": msg}), Vec::new()))
            }
            "devices.pair" => {
                let addr = req_str(p, "addr")?;
                let code = req_str(p, "code")?;
                if self.pool.adb_server().is_running().await {
                    let msg = self.pool.adb_server().pair(addr, code).await?;
                    Ok((json!({"paired": true, "message": msg}), Vec::new()))
                } else {
                    let res = pair_wireless_device(addr, code, self.pool.keypair()).await?;
                    Ok((
                        json!({
                            "paired": true,
                            "addr": res.addr,
                            "peer_guid": res.peer_guid,
                            "peer_info_type": res.peer_info_type,
                        }),
                        Vec::new(),
                    ))
                }
            }
            "devices.mdns_check" => {
                if self.pool.adb_server().is_running().await
                    && let Ok(msg) = self.pool.adb_server().mdns_check().await
                {
                    return Ok((json!({"available": true, "message": msg}), Vec::new()));
                }
                match mdns_check() {
                    Ok(msg) => Ok((json!({"available": true, "message": msg}), Vec::new())),
                    Err(e) => Ok((json!({"available": false, "message": e}), Vec::new())),
                }
            }
            "devices.mdns_services" => {
                let timeout_ms = p.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(800);
                let mut services = discover_mdns_services(timeout_ms).await;
                if services.is_empty()
                    && self.pool.adb_server().is_running().await
                    && let Ok(raw) = self.pool.adb_server().mdns_services().await
                {
                    return Ok((json!({"raw": raw, "services": services}), Vec::new()));
                }
                services.dedup_by(|a, b| a.endpoint == b.endpoint && a.service_type == b.service_type);
                Ok((json!({"services": services}), Vec::new()))
            }
            "devices.reconnect" => {
                let scope = p.get("scope").and_then(|v| v.as_str()).unwrap_or("host");
                let msg = if self.pool.adb_server().is_running().await {
                    self.pool.adb_server().reconnect(scope, req.serial.as_deref()).await?
                } else {
                    "reconnected".to_string()
                };
                Ok((json!({"message": msg}), Vec::new()))
            }
            "devices.wait_for" => {
                let transport = p.get("transport").and_then(|v| v.as_str()).unwrap_or("any");
                let state = p.get("state").and_then(|v| v.as_str()).unwrap_or("device");
                let timeout_ms = p.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(30_000);
                let found = self
                    .pool
                    .wait_for_device(
                        req.serial.as_deref(),
                        transport,
                        state,
                        Duration::from_millis(timeout_ms),
                    )
                    .await?;
                Ok((json!({"serial": found, "state": state}), Vec::new()))
            }
            "devices.attach" => {
                let serial = req.serial.as_deref().ok_or_else(|| anyhow::anyhow!("Missing serial"))?;
                Ok((json!({"message": self.pool.attach_usb(serial).await?}), Vec::new()))
            }
            "devices.detach" => {
                let serial = req.serial.as_deref().ok_or_else(|| anyhow::anyhow!("Missing serial"))?;
                Ok((json!({"message": self.pool.detach_usb(serial).await?}), Vec::new()))
            }
            "device.get_state" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let state = if self.pool.adb_server().is_running().await {
                    self.pool
                        .adb_server()
                        .get_state(dev.serial())
                        .await
                        .unwrap_or_else(|_| "device".to_string())
                } else {
                    "device".to_string()
                };
                Ok((json!({"state": state.trim()}), Vec::new()))
            }
            "device.get_serialno" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"serialno": dev.serial()}), Vec::new()))
            }
            "device.get_devpath" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let path = if self.pool.adb_server().is_running().await {
                    self.pool
                        .adb_server()
                        .get_devpath(dev.serial())
                        .await
                        .unwrap_or_else(|_| {
                            dev.transport().endpoint().unwrap_or("unknown").to_string()
                        })
                } else {
                    dev.transport().endpoint().unwrap_or("unknown").to_string()
                };
                Ok((json!({"devpath": path.trim()}), Vec::new()))
            }
            "device.forward" => {
                let local = req_str(p, "local")?;
                let remote = req_str(p, "remote")?;
                let no_rebind = p.get("no_rebind").and_then(|v| v.as_bool()).unwrap_or(false);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let rule = self
                    .pool
                    .forwards()
                    .add(self.pool.adb_server(), &dev, local, remote, no_rebind)
                    .await?;
                Ok((serde_json::to_value(rule)?, Vec::new()))
            }
            "device.forward_list" => {
                let rules = self.pool.forwards().list(self.pool.adb_server()).await?;
                Ok((serde_json::to_value(rules)?, Vec::new()))
            }
            "device.forward_remove" => {
                let local = req_str(p, "local")?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                self.pool
                    .forwards()
                    .remove(self.pool.adb_server(), &dev, local)
                    .await?;
                Ok((json!({"removed": true, "local": local}), Vec::new()))
            }
            "device.forward_remove_all" => {
                self.pool
                    .forwards()
                    .remove_all(self.pool.adb_server(), req.serial.as_deref())
                    .await?;
                Ok((json!({"removed_all": true}), Vec::new()))
            }
            "device.reverse" => {
                let remote = req_str(p, "remote")?;
                let local = req_str(p, "local")?;
                let no_rebind = p.get("no_rebind").and_then(|v| v.as_bool()).unwrap_or(false);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let assigned = reverse_add(&dev, remote, local, no_rebind).await?;
                Ok((
                    json!({"serial": dev.serial(), "remote": assigned.unwrap_or_else(|| remote.to_string()), "local": local}),
                    Vec::new(),
                ))
            }
            "device.reverse_list" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(reverse_list(&dev).await?)?, Vec::new()))
            }
            "device.reverse_remove" => {
                let remote = req_str(p, "remote")?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                reverse_remove(&dev, remote).await?;
                Ok((json!({"removed": true, "remote": remote}), Vec::new()))
            }
            "device.reverse_remove_all" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                reverse_remove_all(&dev).await?;
                Ok((json!({"removed_all": true}), Vec::new()))
            }
            "device.info" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(dev.info().await?)?, Vec::new()))
            }
            "device.shell" => {
                let cmd = req_str(p, "command")?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(dev.shell(cmd).await?)?, Vec::new()))
            }
            "device.exec_out" => {
                let cmd = req_str(p, "command")?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let bytes = dev.exec_out(cmd).await?;
                Ok((json!({"bytes": bytes.len()}), bytes))
            }
            "device.logcat_dump" => {
                let args = p.get("args").and_then(|v| v.as_str()).unwrap_or("-d -t 100");
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(dev.shell(&format!("logcat {args}")).await?)?, Vec::new()))
            }
            "device.push" => {
                let remote = req_str(p, "remote")?;
                let mode = p.get("mode").and_then(|v| v.as_u64()).unwrap_or(0o100644) as u32;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                dev.push(remote, mode, &payload).await?;
                Ok((json!({"pushed": true, "bytes": payload.len(), "remote": remote}), Vec::new()))
            }
            "device.push_path" => {
                let locals: Vec<PathBuf> = serde_json::from_value(
                    p.get("locals")
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("Missing locals"))?,
                )?;
                let remote = req_str(p, "remote")?;
                let opts: PushOptions = p
                    .get("options")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(push_paths(&dev, &locals, remote, &opts).await?)?, Vec::new()))
            }
            "device.pull" => {
                let remote = req_str(p, "remote")?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let bytes = dev.pull(remote).await?;
                Ok((json!({"pulled": true, "bytes": bytes.len(), "remote": remote}), bytes))
            }
            "device.pull_path" => {
                let remotes: Vec<String> = serde_json::from_value(
                    p.get("remotes")
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("Missing remotes"))?,
                )?;
                let local = PathBuf::from(req_str(p, "local")?);
                let opts: PullOptions = p
                    .get("options")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(pull_paths(&dev, &remotes, &local, &opts).await?)?, Vec::new()))
            }
            "device.sync_tree" => {
                let partition = p.get("partition").and_then(|v| v.as_str()).unwrap_or("all");
                let list_only = p.get("list_only").and_then(|v| v.as_bool()).unwrap_or(false);
                let dry_run = p.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false);
                let comp = p.get("compression").and_then(|v| v.as_str()).unwrap_or("");
                let product_out = p.get("product_out").and_then(|v| v.as_str());
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((
                    serde_json::to_value(sync_product_out(&dev, partition, list_only, dry_run, comp, product_out).await?)?,
                    Vec::new(),
                ))
            }
            "device.install" => {
                let filename = p.get("filename").and_then(|v| v.as_str()).unwrap_or("fast-adb-install.apk");
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(dev.install_apk(&payload, filename).await?)?, Vec::new()))
            }
            "device.install_apks" => {
                let mode = p.get("mode").and_then(|v| v.as_str()).unwrap_or("single");
                let paths: Vec<PathBuf> = serde_json::from_value(
                    p.get("paths")
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("Missing paths"))?,
                )?;
                let opts: InstallOptions = p
                    .get("options")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let res = match mode {
                    "multiple" => install_multiple(&dev, &paths, &opts).await?,
                    "multi-package" => install_multi_package(&dev, &paths, &opts).await?,
                    _ => install_apk_streaming(&dev, &paths[0], &opts).await?,
                };
                Ok((serde_json::to_value(res)?, Vec::new()))
            }
            "device.uninstall" => {
                let pkg = req_str(p, "package")?;
                let keep_data = p.get("keep_data").and_then(|v| v.as_bool()).unwrap_or(false);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(uninstall_package(&dev, pkg, keep_data).await?)?, Vec::new()))
            }
            "device.reboot" => {
                let target = p.get("target").and_then(|v| v.as_str()).unwrap_or("");
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"message": reboot(&dev, target).await?}), Vec::new()))
            }
            "device.root" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"message": root(&dev).await?}), Vec::new()))
            }
            "device.unroot" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"message": unroot(&dev).await?}), Vec::new()))
            }
            "device.tcpip" => {
                let port = p.get("port").and_then(|v| v.as_u64()).unwrap_or(5555) as u16;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"message": tcpip(&dev, port).await?}), Vec::new()))
            }
            "device.usb" => {
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"message": usb_mode(&dev).await?}), Vec::new()))
            }
            "device.remount" => {
                let auto_reboot = p.get("auto_reboot").and_then(|v| v.as_bool()).unwrap_or(false);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"message": remount(&dev, auto_reboot).await?}), Vec::new()))
            }
            "device.verity" => {
                let enable = p.get("enable").and_then(|v| v.as_bool()).unwrap_or(true);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"message": set_verity(&dev, enable).await?}), Vec::new()))
            }
            "device.jdwp" => {
                let timeout_ms = p.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(300);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"pids": jdwp_list(&dev, timeout_ms).await?}), Vec::new()))
            }
            "device.emu" => {
                let cmd = req_str(p, "command")?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((json!({"output": emu_command(dev.serial(), cmd).await?}), Vec::new()))
            }
            "device.app_launch" => {
                let pkg = req_str(p, "package")?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(dev.app_launch(pkg).await?)?, Vec::new()))
            }
            "device.app_stop" => {
                let pkg = req_str(p, "package")?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(dev.app_stop(pkg).await?)?, Vec::new()))
            }
            "device.tap" => {
                let x = p.get("x").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing x"))?;
                let y = p.get("y").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing y"))?;
                let dur = p.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((dev.tap(x, y, dur).await?, Vec::new()))
            }
            "device.double_tap" => {
                let x = p.get("x").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing x"))?;
                let y = p.get("y").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing y"))?;
                let interval = p.get("interval_ms").and_then(|v| v.as_u64()).unwrap_or(80);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((dev.double_tap(x, y, interval).await?, Vec::new()))
            }
            "device.long_press" => {
                let x = p.get("x").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing x"))?;
                let y = p.get("y").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing y"))?;
                let dur = p.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(600);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((dev.long_press(x, y, dur).await?, Vec::new()))
            }
            "device.swipe" => {
                let x1 = p.get("x1").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing x1"))?;
                let y1 = p.get("y1").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing y1"))?;
                let x2 = p.get("x2").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing x2"))?;
                let y2 = p.get("y2").and_then(|v| v.as_f64()).ok_or_else(|| anyhow::anyhow!("Missing y2"))?;
                let dur = p.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(250);
                let steps = p.get("steps").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((dev.swipe(x1, y1, x2, y2, dur, steps).await?, Vec::new()))
            }
            "device.text" => {
                let text = req_str(p, "text")?;
                let clear = p.get("clear").and_then(|v| v.as_bool()).unwrap_or(false);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((dev.type_text(text, clear).await?, Vec::new()))
            }
            "device.key" => {
                let key = req_str(p, "key")?;
                let meta = p.get("meta_state").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let lp = p.get("long_press").and_then(|v| v.as_bool()).unwrap_or(false);
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((dev.press_key(key, meta, lp).await?, Vec::new()))
            }
            "device.screenshot" => {
                let opts: ScreenshotOptions = serde_json::from_value(p.clone()).unwrap_or_default();
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let shot = dev.screenshot(&opts).await?;
                let bytes = shot.bytes.clone();
                Ok((serde_json::to_value(shot)?, bytes))
            }
            "device.ui_tree" => {
                let opts: UiTreeOptions = serde_json::from_value(p.clone()).unwrap_or_default();
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((serde_json::to_value(dev.ui_tree(&opts).await?)?, Vec::new()))
            }
            "device.find" => {
                let query: ElementQuery = serde_json::from_value(p.clone())?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((dev.find_elements(&query).await?, Vec::new()))
            }
            "device.tap_element" => {
                let query: ElementQuery = serde_json::from_value(p.clone())?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                Ok((dev.tap_element(&query).await?, Vec::new()))
            }
            "device.act" => {
                let actions: Vec<AgentAction> = serde_json::from_value(
                    p.get("actions")
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("Missing actions array"))?,
                )?;
                let dev = self.pool.get_device(req.serial.as_deref()).await?;
                let res = dev.act(&actions).await?;
                let bin = res.screenshot_bytes.clone().unwrap_or_default();
                Ok((serde_json::to_value(res)?, bin))
            }
            other => anyhow::bail!("Unknown daemon method: {other}"),
        }
    }
}

fn req_str<'a>(p: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    p.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("Missing '{key}'"))
}

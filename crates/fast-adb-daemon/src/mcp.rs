/**
 * [INPUT]: depends on fast_adb_core::DevicePool, serde_json, base64, tokio::io::{stdin, stdout}
 * [OUTPUT]: provides McpServer implementing MCP JSON-RPC 2.0 (protocolVersion 2024-11-05) over stdio and HTTP with 15 Android tools
 * [POS]: native AI agent MCP gateway within fast-adb-daemon; executes Android commands in-process against DevicePool
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::sync::Arc;

use base64::Engine;
use fast_adb_core::{
    AgentAction, DevicePool, ElementQuery, ScreenshotOptions, UiTreeOptions,
    discover_mdns_services, reboot, reverse_add, uninstall_package,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PROTOCOL_VERSION: &str = "2024-11-05";

pub struct McpServer {
    pool: Arc<DevicePool>,
}

impl McpServer {
    pub fn new(pool: Arc<DevicePool>) -> Self {
        Self { pool }
    }

    // Chay MCP server tren stdio (stdout chi chua JSON-RPC 1 dong/message)
    pub async fn run_stdio(self) -> anyhow::Result<()> {
        let stdin = tokio::io::stdin();
        let mut stdout = tokio::io::stdout();
        let mut lines = BufReader::new(stdin).lines();

        while let Some(line) = lines.next_line().await? {
            let trimmed = line.trim().trim_start_matches('\u{feff}');
            if trimmed.is_empty() {
                continue;
            }
            let req: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(e) => {
                    let err_resp = json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("Parse error: {e}") }
                    });
                    let mut out = serde_json::to_vec(&err_resp)?;
                    out.push(b'\n');
                    stdout.write_all(&out).await?;
                    stdout.flush().await?;
                    continue;
                }
            };
            if let Some(resp) = self.handle_json_value(req).await {
                let mut out = serde_json::to_vec(&resp)?;
                out.push(b'\n');
                stdout.write_all(&out).await?;
                stdout.flush().await?;
            }
        }
        Ok(())
    }

    pub async fn handle_json_value(&self, req: Value) -> Option<Value> {
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);

        // Notification khong co `id` thi khong tra phan hoi
        if id.is_none() || method.starts_with("notifications/") {
            return None;
        }
        let id = id.unwrap();

        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "fast-adb",
                    "version": env!("CARGO_PKG_VERSION")
                }
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => self.handle_tool_call(&params).await,
            other => Err((-32601, format!("Method not found: {other}"))),
        };

        Some(match result {
            Ok(val) => json!({ "jsonrpc": "2.0", "id": id, "result": val }),
            Err((code, message)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": code, "message": message }
            }),
        })
    }

    async fn handle_tool_call(&self, params: &Value) -> Result<Value, (i32, String)> {
        let name = params
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or((-32602, "Missing tool name".to_string()))?;
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        match self.execute_tool(name, &args).await {
            Ok(content) => Ok(json!({ "content": content, "isError": false })),
            Err(e) => Ok(json!({
                "content": [{ "type": "text", "text": e.to_string() }],
                "isError": true
            })),
        }
    }

    async fn execute_tool(&self, name: &str, args: &Value) -> anyhow::Result<Vec<Value>> {
        let serial = args.get("serial").and_then(|v| v.as_str());
        match name {
            "android_list_devices" => {
                let discover = args.get("discover").and_then(|v| v.as_bool()).unwrap_or(true);
                let list = self.pool.list_devices(discover).await?;
                Ok(vec![text_block(serde_json::to_string_pretty(&list)?)])
            }
            "android_connect" => {
                let addr = req_str(args, "addr")?;
                let dev = self.pool.connect_endpoint(addr).await?;
                Ok(vec![text_block(
                    json!({"connected": true, "serial": dev.serial()}).to_string(),
                )])
            }
            "android_info" => {
                let dev = self.pool.get_device(serial).await?;
                Ok(vec![text_block(serde_json::to_string_pretty(&dev.info().await?)?)])
            }
            "android_screenshot" => {
                let dev = self.pool.get_device(serial).await?;
                let opts = ScreenshotOptions {
                    format: args
                        .get("format")
                        .and_then(|v| v.as_str())
                        .unwrap_or("jpeg")
                        .to_string(),
                    quality: args.get("quality").and_then(|v| v.as_u64()).unwrap_or(75) as u8,
                    max_width: args.get("max_width").and_then(|v| v.as_u64()).unwrap_or(1024) as u32,
                };
                let shot = dev.screenshot(&opts).await?;
                let mime = match shot.format.as_str() {
                    "png" => "image/png",
                    "webp" => "image/webp",
                    _ => "image/jpeg",
                };
                let b64 = base64::engine::general_purpose::STANDARD.encode(&shot.bytes);
                Ok(vec![
                    json!({ "type": "image", "data": b64, "mimeType": mime }),
                    text_block(format!(
                        "{}x{} (orig {}x{}) {} bytes in {:.1}ms (capture {:.1}ms, encode {:.1}ms, via_agent={})",
                        shot.width, shot.height, shot.orig_width, shot.orig_height,
                        shot.bytes.len(), shot.total_ms, shot.capture_ms, shot.encode_ms, shot.via_agent
                    )),
                ])
            }
            "android_ui_tree" => {
                let dev = self.pool.get_device(serial).await?;
                let opts = UiTreeOptions {
                    format: args
                        .get("format")
                        .and_then(|v| v.as_str())
                        .unwrap_or("compact")
                        .to_string(),
                    compact: args.get("compact").and_then(|v| v.as_bool()).unwrap_or(true),
                    interactive_only: args
                        .get("interactive_only")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                };
                let tree = dev.ui_tree(&opts).await?;
                let body = if let Some(text) = tree.text {
                    format!(
                        "# {} nodes ({:.1}ms, via_agent={})\n{}",
                        tree.node_count, tree.total_ms, tree.via_agent, text
                    )
                } else if let Some(xml) = tree.xml {
                    xml
                } else {
                    serde_json::to_string_pretty(&tree.nodes.unwrap_or_default())?
                };
                Ok(vec![text_block(body)])
            }
            "android_find" => {
                let dev = self.pool.get_device(serial).await?;
                let query: ElementQuery = serde_json::from_value(args.clone())?;
                Ok(vec![text_block(serde_json::to_string_pretty(
                    &dev.find_elements(&query).await?,
                )?)])
            }
            "android_tap" => {
                let dev = self.pool.get_device(serial).await?;
                if let (Some(x), Some(y)) = (
                    args.get("x").and_then(|v| v.as_f64()),
                    args.get("y").and_then(|v| v.as_f64()),
                ) {
                    let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0);
                    return Ok(vec![text_block(dev.tap(x, y, dur).await?.to_string())]);
                }
                let query: ElementQuery = ElementQuery {
                    r#ref: args.get("ref_id").and_then(|v| v.as_u64()).map(|v| v as u32),
                    text: args.get("text").and_then(|v| v.as_str()).map(ToString::to_string),
                    text_contains: args
                        .get("text_contains")
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string),
                    desc: args.get("desc").and_then(|v| v.as_str()).map(ToString::to_string),
                    desc_contains: args
                        .get("desc_contains")
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string),
                    resource_id: args
                        .get("resource_id")
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string),
                    class_name: args
                        .get("class_name")
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string),
                    duration_ms: args.get("duration_ms").and_then(|v| v.as_u64()),
                };
                Ok(vec![text_block(dev.tap_element(&query).await?.to_string())])
            }
            "android_swipe" => {
                let dev = self.pool.get_device(serial).await?;
                let x1 = req_f64(args, "x1")?;
                let y1 = req_f64(args, "y1")?;
                let x2 = req_f64(args, "x2")?;
                let y2 = req_f64(args, "y2")?;
                let dur = args.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(250);
                let steps = args.get("steps").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                Ok(vec![text_block(
                    dev.swipe(x1, y1, x2, y2, dur, steps).await?.to_string(),
                )])
            }
            "android_type_text" => {
                let dev = self.pool.get_device(serial).await?;
                let text = req_str(args, "text")?;
                let clear = args.get("clear").and_then(|v| v.as_bool()).unwrap_or(false);
                Ok(vec![text_block(dev.type_text(text, clear).await?.to_string())])
            }
            "android_press_key" => {
                let dev = self.pool.get_device(serial).await?;
                let key = req_str(args, "key")?;
                let lp = args.get("long_press").and_then(|v| v.as_bool()).unwrap_or(false);
                Ok(vec![text_block(dev.press_key(key, 0, lp).await?.to_string())])
            }
            "android_act" => {
                let dev = self.pool.get_device(serial).await?;
                let actions: Vec<AgentAction> = serde_json::from_value(
                    args.get("actions")
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("Missing actions array"))?,
                )?;
                let res = dev.act(&actions).await?;
                let mut blocks = vec![text_block(serde_json::to_string_pretty(&res)?)];
                if let Some(bytes) = res.screenshot_bytes {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                    blocks.insert(0, json!({ "type": "image", "data": b64, "mimeType": "image/jpeg" }));
                }
                Ok(blocks)
            }
            "android_shell" => {
                let dev = self.pool.get_device(serial).await?;
                let cmd = req_str(args, "command")?;
                Ok(vec![text_block(serde_json::to_string_pretty(&dev.shell(cmd).await?)?)])
            }
            "android_push" => {
                let dev = self.pool.get_device(serial).await?;
                let local = req_str(args, "local_path")?;
                let remote = req_str(args, "remote_path")?;
                let data = tokio::fs::read(local).await?;
                dev.push(remote, 0o100644, &data).await?;
                Ok(vec![text_block(
                    json!({"pushed": true, "bytes": data.len(), "remote": remote}).to_string(),
                )])
            }
            "android_pull" => {
                let dev = self.pool.get_device(serial).await?;
                let remote = req_str(args, "remote_path")?;
                let local = req_str(args, "local_path")?;
                let data = dev.pull(remote).await?;
                tokio::fs::write(local, &data).await?;
                Ok(vec![text_block(
                    json!({"pulled": true, "bytes": data.len(), "local": local}).to_string(),
                )])
            }
            "android_app_launch" => {
                let dev = self.pool.get_device(serial).await?;
                let pkg = req_str(args, "package")?;
                Ok(vec![text_block(serde_json::to_string_pretty(
                    &dev.app_launch(pkg).await?,
                )?)])
            }
            "android_uninstall" => {
                let dev = self.pool.get_device(serial).await?;
                let pkg = req_str(args, "package")?;
                let keep_data = args.get("keep_data").and_then(|v| v.as_bool()).unwrap_or(false);
                Ok(vec![text_block(serde_json::to_string_pretty(
                    &uninstall_package(&dev, pkg, keep_data).await?,
                )?)])
            }
            "android_forward" => {
                let dev = self.pool.get_device(serial).await?;
                let local = req_str(args, "local")?;
                let remote = req_str(args, "remote")?;
                let no_rebind = args.get("no_rebind").and_then(|v| v.as_bool()).unwrap_or(false);
                let rule = self
                    .pool
                    .forwards()
                    .add(self.pool.adb_server(), &dev, local, remote, no_rebind)
                    .await?;
                Ok(vec![text_block(serde_json::to_string_pretty(&rule)?)])
            }
            "android_reverse" => {
                let dev = self.pool.get_device(serial).await?;
                let remote = req_str(args, "remote")?;
                let local = req_str(args, "local")?;
                let no_rebind = args.get("no_rebind").and_then(|v| v.as_bool()).unwrap_or(false);
                let assigned = reverse_add(&dev, remote, local, no_rebind).await?;
                Ok(vec![text_block(
                    json!({"remote": assigned.unwrap_or_else(|| remote.to_string()), "local": local}).to_string(),
                )])
            }
            "android_logcat" => {
                let dev = self.pool.get_device(serial).await?;
                let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(100).clamp(1, 5000);
                let res = dev.shell(&format!("logcat -d -t {lines}")).await?;
                Ok(vec![text_block(res.stdout)])
            }
            "android_reboot" => {
                let dev = self.pool.get_device(serial).await?;
                let target = args.get("target").and_then(|v| v.as_str()).unwrap_or("");
                Ok(vec![text_block(reboot(&dev, target).await?)])
            }
            "android_wait_for" => {
                let transport = args.get("transport").and_then(|v| v.as_str()).unwrap_or("any");
                let state = args.get("state").and_then(|v| v.as_str()).unwrap_or("device");
                let timeout_ms = args.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(30_000);
                let found = self
                    .pool
                    .wait_for_device(serial, transport, state, std::time::Duration::from_millis(timeout_ms))
                    .await?;
                Ok(vec![text_block(json!({"serial": found, "state": state}).to_string())])
            }
            "android_mdns_services" => {
                let list = discover_mdns_services(800).await;
                Ok(vec![text_block(serde_json::to_string_pretty(&list)?)])
            }
            other => anyhow::bail!("Unknown MCP tool: {other}"),
        }
    }
}

fn text_block(text: String) -> Value {
    json!({ "type": "text", "text": text })
}

fn req_str<'a>(args: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("Missing string argument '{key}'"))
}

fn req_f64(args: &Value, key: &str) -> anyhow::Result<f64> {
    args.get(key)
        .and_then(|v| v.as_f64())
        .ok_or_else(|| anyhow::anyhow!("Missing numeric argument '{key}'"))
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        tool("android_list_devices", "List connected Android devices and auto-discover local emulators (AVD, BlueStacks, LDPlayer, MuMu, Nox, MEmu).", json!({
            "type": "object",
            "properties": { "discover": { "type": "boolean", "default": true } }
        })),
        tool("android_connect", "Connect to an Android TCP/emulator endpoint (e.g. 127.0.0.1:5555).", json!({
            "type": "object",
            "required": ["addr"],
            "properties": { "addr": { "type": "string" } }
        })),
        tool("android_info", "Read Android model, SDK version, screen dimensions, rotation, and warm agent status.", json!({
            "type": "object",
            "properties": { "serial": { "type": "string" } }
        })),
        tool("android_screenshot", "Capture a fast screen snapshot via warm on-device agent (returns JPEG/PNG/WebP image block + timing).", json!({
            "type": "object",
            "properties": {
                "serial": { "type": "string" },
                "format": { "type": "string", "enum": ["jpeg", "png", "webp"], "default": "jpeg" },
                "quality": { "type": "integer", "default": 75 },
                "max_width": { "type": "integer", "default": 1024 }
            }
        })),
        tool("android_ui_tree", "Dump the interactive UI accessibility tree in compact low-token text, JSON, or XML.", json!({
            "type": "object",
            "properties": {
                "serial": { "type": "string" },
                "format": { "type": "string", "enum": ["compact", "json", "xml"], "default": "compact" },
                "compact": { "type": "boolean", "default": true },
                "interactive_only": { "type": "boolean", "default": false }
            }
        })),
        tool("android_find", "Find UI elements matching text, content description, resource_id, class_name, or ref.", json!({
            "type": "object",
            "properties": {
                "serial": { "type": "string" },
                "ref": { "type": "integer" },
                "text": { "type": "string" },
                "text_contains": { "type": "string" },
                "desc": { "type": "string" },
                "desc_contains": { "type": "string" },
                "resource_id": { "type": "string" },
                "class_name": { "type": "string" }
            }
        })),
        tool("android_tap", "Tap by coordinates (x, y) or semantically by ref_id/text/text_contains/desc/resource_id.", json!({
            "type": "object",
            "properties": {
                "serial": { "type": "string" },
                "x": { "type": "number" },
                "y": { "type": "number" },
                "ref_id": { "type": "integer" },
                "text": { "type": "string" },
                "text_contains": { "type": "string" },
                "desc": { "type": "string" },
                "resource_id": { "type": "string" },
                "duration_ms": { "type": "integer" }
            }
        })),
        tool("android_swipe", "Perform a smooth interpolated swipe gesture from (x1, y1) to (x2, y2).", json!({
            "type": "object",
            "required": ["x1", "y1", "x2", "y2"],
            "properties": {
                "serial": { "type": "string" },
                "x1": { "type": "number" },
                "y1": { "type": "number" },
                "x2": { "type": "number" },
                "y2": { "type": "number" },
                "duration_ms": { "type": "integer", "default": 250 },
                "steps": { "type": "integer", "default": 0 }
            }
        })),
        tool("android_type_text", "Type Unicode/Vietnamese/ASCII text rapidly via Accessibility SET_TEXT, KeyCharacterMap, or clipboard paste.", json!({
            "type": "object",
            "required": ["text"],
            "properties": {
                "serial": { "type": "string" },
                "text": { "type": "string" },
                "clear": { "type": "boolean", "default": false }
            }
        })),
        tool("android_press_key", "Send a named Android key (home, back, enter, recent, delete, ...) or numeric keycode.", json!({
            "type": "object",
            "required": ["key"],
            "properties": {
                "serial": { "type": "string" },
                "key": { "type": "string" },
                "long_press": { "type": "boolean", "default": false }
            }
        })),
        tool("android_act", "Execute a sequence of actions (tap, swipe, text, key, tap_element, sleep, ui_tree, screenshot) in ONE round-trip.", json!({
            "type": "object",
            "required": ["actions"],
            "properties": {
                "serial": { "type": "string" },
                "actions": { "type": "array", "items": { "type": "object" } }
            }
        })),
        tool("android_shell", "Run a shell command using shell_v2 and return stdout, stderr, exit_code, and elapsed_ms.", json!({
            "type": "object",
            "required": ["command"],
            "properties": {
                "serial": { "type": "string" },
                "command": { "type": "string" }
            }
        })),
        tool("android_push", "Push a local file to the Android device using ADB sync.", json!({
            "type": "object",
            "required": ["local_path", "remote_path"],
            "properties": {
                "serial": { "type": "string" },
                "local_path": { "type": "string" },
                "remote_path": { "type": "string" }
            }
        })),
        tool("android_pull", "Pull a remote file from the Android device using ADB sync.", json!({
            "type": "object",
            "required": ["remote_path", "local_path"],
            "properties": {
                "serial": { "type": "string" },
                "remote_path": { "type": "string" },
                "local_path": { "type": "string" }
            }
        })),
        tool("android_app_launch", "Launch an installed Android app by package name.", json!({
            "type": "object",
            "required": ["package"],
            "properties": {
                "serial": { "type": "string" },
                "package": { "type": "string" }
            }
        })),
        tool("android_uninstall", "Uninstall an Android package (optionally keeping app data).", json!({
            "type": "object",
            "required": ["package"],
            "properties": {
                "serial": { "type": "string" },
                "package": { "type": "string" },
                "keep_data": { "type": "boolean", "default": false }
            }
        })),
        tool("android_forward", "Create a host-to-device port forward rule (e.g. local='tcp:9000', remote='tcp:8080').", json!({
            "type": "object",
            "required": ["local", "remote"],
            "properties": {
                "serial": { "type": "string" },
                "local": { "type": "string" },
                "remote": { "type": "string" },
                "no_rebind": { "type": "boolean", "default": false }
            }
        })),
        tool("android_reverse", "Create a device-to-host reverse port forward rule.", json!({
            "type": "object",
            "required": ["remote", "local"],
            "properties": {
                "serial": { "type": "string" },
                "remote": { "type": "string" },
                "local": { "type": "string" },
                "no_rebind": { "type": "boolean", "default": false }
            }
        })),
        tool("android_logcat", "Dump recent logcat lines from the Android device.", json!({
            "type": "object",
            "properties": {
                "serial": { "type": "string" },
                "lines": { "type": "integer", "default": 100 }
            }
        })),
        tool("android_reboot", "Reboot device (default, bootloader, recovery, sideload, sideload-auto-reboot).", json!({
            "type": "object",
            "properties": {
                "serial": { "type": "string" },
                "target": { "type": "string", "default": "" }
            }
        })),
        tool("android_wait_for", "Wait until a device reaches a given state (device, recovery, disconnect, ...).", json!({
            "type": "object",
            "properties": {
                "serial": { "type": "string" },
                "transport": { "type": "string", "default": "any" },
                "state": { "type": "string", "default": "device" },
                "timeout_ms": { "type": "integer", "default": 30000 }
            }
        })),
        tool("android_mdns_services", "Discover wireless debugging ADB services over mDNS.", json!({
            "type": "object",
            "properties": {}
        })),
    ]
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
    })
}

/**
 * [INPUT]: depends on axum (Router, Json, WebSocket), tower_http::cors::CorsLayer, futures_util, base64, fast_adb_core::DevicePool, crate::mcp
 * [OUTPUT]: provides build_http_router and serve_http exposing REST API, WebSocket live screen/control stream, and POST /mcp
 * [POS]: network API layer within fast-adb-daemon; lets Python/Node/web AI agents control Android devices concurrently
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use fast_adb_core::{
    AgentAction, DevicePool, ElementQuery, ScreenshotOptions, UiTreeOptions, agent_version_hash,
    discover_mdns_services, reboot, reverse_add, uninstall_package,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::cors::CorsLayer;
use tracing::info;

use crate::mcp::McpServer;

#[derive(Clone)]
pub struct AppState {
    pub pool: Arc<DevicePool>,
    pub mcp: Arc<McpServer>,
}

pub fn build_http_router(pool: Arc<DevicePool>) -> Router {
    let mcp = Arc::new(McpServer::new(Arc::clone(&pool)));
    let state = AppState { pool, mcp };
    Router::new()
        .route("/health", get(health))
        .route("/mcp", post(mcp_http))
        .route("/v1/devices", get(list_devices))
        .route("/v1/devices/connect", post(connect_device))
        .route("/v1/devices/disconnect", post(disconnect_device))
        .route("/v1/mdns/services", get(mdns_services))
        .route("/v1/devices/{serial}/info", get(device_info))
        .route("/v1/devices/{serial}/screenshot", get(screenshot))
        .route("/v1/devices/{serial}/ui-tree", get(ui_tree))
        .route("/v1/devices/{serial}/find", post(find_elements))
        .route("/v1/devices/{serial}/tap", post(tap))
        .route("/v1/devices/{serial}/swipe", post(swipe))
        .route("/v1/devices/{serial}/text", post(type_text))
        .route("/v1/devices/{serial}/key", post(press_key))
        .route("/v1/devices/{serial}/act", post(act))
        .route("/v1/devices/{serial}/shell", post(shell))
        .route("/v1/devices/{serial}/logcat", get(logcat_dump))
        .route("/v1/devices/{serial}/forward", post(forward_add))
        .route("/v1/devices/{serial}/reverse", post(reverse_add_http))
        .route("/v1/devices/{serial}/reboot", post(reboot_http))
        .route("/v1/devices/{serial}/app/launch", post(app_launch))
        .route("/v1/devices/{serial}/app/uninstall", post(app_uninstall))
        .route("/v1/devices/{serial}/stream", get(ws_stream))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

pub async fn serve_http(bind: SocketAddr, pool: Arc<DevicePool>) -> anyhow::Result<()> {
    let app = build_http_router(pool);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    info!("fast-adb HTTP/WS/MCP server listening on http://{bind}");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health() -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "fast-adb",
        "version": env!("CARGO_PKG_VERSION"),
        "agent_version": agent_version_hash(),
    }))
}

async fn mcp_http(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    match state.mcp.handle_json_value(body).await {
        Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

#[derive(Deserialize, Default)]
struct DevicesQuery {
    #[serde(default)]
    discover: bool,
}

async fn list_devices(
    State(state): State<AppState>,
    Query(q): Query<DevicesQuery>,
) -> Result<Json<Value>, ApiError> {
    let list = state.pool.list_devices(q.discover).await?;
    Ok(Json(json!({ "devices": list })))
}

#[derive(Deserialize)]
struct AddrBody {
    addr: String,
}

async fn connect_device(
    State(state): State<AppState>,
    Json(body): Json<AddrBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.connect_endpoint(&body.addr).await?;
    Ok(Json(json!({ "connected": true, "serial": dev.serial() })))
}

async fn disconnect_device(
    State(state): State<AppState>,
    Json(body): Json<AddrBody>,
) -> Result<Json<Value>, ApiError> {
    let opt = if body.addr.is_empty() {
        None
    } else {
        Some(body.addr.as_str())
    };
    let msg = state.pool.disconnect_endpoint(opt).await?;
    Ok(Json(json!({ "message": msg })))
}

async fn mdns_services() -> Json<Value> {
    let services = discover_mdns_services(800).await;
    Json(json!({ "services": services }))
}

#[derive(Deserialize, Default)]
struct LogcatQuery {
    #[serde(default = "default_logcat_lines")]
    lines: usize,
}
fn default_logcat_lines() -> usize {
    100
}

async fn logcat_dump(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Query(q): Query<LogcatQuery>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    let res = dev.shell(&format!("logcat -d -t {}", q.lines.clamp(1, 5000))).await?;
    Ok(Json(serde_json::to_value(res)?))
}

#[derive(Deserialize)]
struct PortMapBody {
    local: String,
    remote: String,
    #[serde(default)]
    no_rebind: bool,
}

async fn forward_add(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<PortMapBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    let rule = state
        .pool
        .forwards()
        .add(state.pool.adb_server(), &dev, &b.local, &b.remote, b.no_rebind)
        .await?;
    Ok(Json(serde_json::to_value(rule)?))
}

async fn reverse_add_http(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<PortMapBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    let assigned = reverse_add(&dev, &b.remote, &b.local, b.no_rebind).await?;
    Ok(Json(json!({
        "serial": dev.serial(),
        "remote": assigned.unwrap_or(b.remote),
        "local": b.local,
    })))
}

#[derive(Deserialize, Default)]
struct RebootBody {
    #[serde(default)]
    target: String,
}

async fn reboot_http(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<RebootBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(json!({ "message": reboot(&dev, &b.target).await? })))
}

#[derive(Deserialize)]
struct UninstallBody {
    package: String,
    #[serde(default)]
    keep_data: bool,
}

async fn app_uninstall(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<UninstallBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(serde_json::to_value(
        uninstall_package(&dev, &b.package, b.keep_data).await?,
    )?))
}

async fn device_info(
    State(state): State<AppState>,
    Path(serial): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(serde_json::to_value(dev.info().await?)?))
}

#[derive(Deserialize)]
struct ScreenshotQuery {
    #[serde(default = "default_jpeg")]
    format: String,
    #[serde(default = "default_q")]
    quality: u8,
    #[serde(default)]
    max_width: u32,
    #[serde(default = "default_raw_enc")]
    encoding: String,
}
fn default_jpeg() -> String {
    "jpeg".to_string()
}
fn default_q() -> u8 {
    80
}
fn default_raw_enc() -> String {
    "raw".to_string()
}

async fn screenshot(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Query(q): Query<ScreenshotQuery>,
) -> Result<Response, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    let opts = ScreenshotOptions {
        format: q.format,
        quality: q.quality,
        max_width: q.max_width,
    };
    let shot = dev.screenshot(&opts).await?;
    if q.encoding == "base64" {
        let b64 = base64::engine::general_purpose::STANDARD.encode(&shot.bytes);
        return Ok(Json(json!({
            "format": shot.format,
            "width": shot.width,
            "height": shot.height,
            "orig_width": shot.orig_width,
            "orig_height": shot.orig_height,
            "capture_ms": shot.capture_ms,
            "encode_ms": shot.encode_ms,
            "total_ms": shot.total_ms,
            "via_agent": shot.via_agent,
            "data_base64": b64,
        }))
        .into_response());
    }
    let mime = match shot.format.as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        "raw" => "application/octet-stream",
        _ => "image/jpeg",
    };
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime.to_string()),
            ("x-fast-adb-total-ms".parse().unwrap(), shot.total_ms.to_string()),
            ("x-fast-adb-via-agent".parse().unwrap(), shot.via_agent.to_string()),
        ],
        shot.bytes,
    )
        .into_response())
}

#[derive(Deserialize)]
struct UiTreeQuery {
    #[serde(default = "default_compact")]
    format: String,
    #[serde(default = "default_true")]
    compact: bool,
    #[serde(default)]
    interactive_only: bool,
}
fn default_compact() -> String {
    "compact".to_string()
}
fn default_true() -> bool {
    true
}

async fn ui_tree(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Query(q): Query<UiTreeQuery>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    let opts = UiTreeOptions {
        format: q.format,
        compact: q.compact,
        interactive_only: q.interactive_only,
    };
    Ok(Json(serde_json::to_value(dev.ui_tree(&opts).await?)?))
}

async fn find_elements(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(query): Json<ElementQuery>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(dev.find_elements(&query).await?))
}

async fn tap(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    if let (Some(x), Some(y)) = (
        body.get("x").and_then(|v| v.as_f64()),
        body.get("y").and_then(|v| v.as_f64()),
    ) {
        let dur = body.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0);
        return Ok(Json(dev.tap(x, y, dur).await?));
    }
    let query: ElementQuery = serde_json::from_value(body)?;
    Ok(Json(dev.tap_element(&query).await?))
}

#[derive(Deserialize)]
struct SwipeBody {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    #[serde(default = "default_swipe_ms")]
    duration_ms: u64,
    #[serde(default)]
    steps: u32,
}
fn default_swipe_ms() -> u64 {
    250
}

async fn swipe(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<SwipeBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(
        dev.swipe(b.x1, b.y1, b.x2, b.y2, b.duration_ms, b.steps)
            .await?,
    ))
}

#[derive(Deserialize)]
struct TextBody {
    text: String,
    #[serde(default)]
    clear: bool,
}

async fn type_text(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<TextBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(dev.type_text(&b.text, b.clear).await?))
}

#[derive(Deserialize)]
struct KeyBody {
    key: String,
    #[serde(default)]
    meta_state: i32,
    #[serde(default)]
    long_press: bool,
}

async fn press_key(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<KeyBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(dev.press_key(&b.key, b.meta_state, b.long_press).await?))
}

#[derive(Deserialize)]
struct ActBody {
    actions: Vec<AgentAction>,
}

async fn act(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<ActBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    let res = dev.act(&b.actions).await?;
    let mut val = serde_json::to_value(&res)?;
    if let Some(bytes) = res.screenshot_bytes {
        val.as_object_mut().unwrap().insert(
            "screenshot_base64".to_string(),
            Value::String(base64::engine::general_purpose::STANDARD.encode(bytes)),
        );
    }
    Ok(Json(val))
}

#[derive(Deserialize)]
struct ShellBody {
    command: String,
}

async fn shell(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<ShellBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(serde_json::to_value(dev.shell(&b.command).await?)?))
}

#[derive(Deserialize)]
struct LaunchBody {
    package: String,
}

async fn app_launch(
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Json(b): Json<LaunchBody>,
) -> Result<Json<Value>, ApiError> {
    let dev = state.pool.get_device(Some(&serial)).await?;
    Ok(Json(serde_json::to_value(dev.app_launch(&b.package).await?)?))
}

#[derive(Deserialize)]
struct StreamQuery {
    #[serde(default = "default_fps")]
    fps: u64,
    #[serde(default = "default_stream_q")]
    quality: u8,
    #[serde(default = "default_stream_w")]
    max_width: u32,
}
fn default_fps() -> u64 {
    10
}
fn default_stream_q() -> u8 {
    70
}
fn default_stream_w() -> u32 {
    960
}

async fn ws_stream(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(serial): Path<String>,
    Query(q): Query<StreamQuery>,
) -> Response {
    ws.on_upgrade(move |socket| handle_ws(socket, state.pool, serial, q))
}

async fn handle_ws(socket: WebSocket, pool: Arc<DevicePool>, serial: String, q: StreamQuery) {
    let Ok(dev) = pool.get_device(Some(&serial)).await else {
        return;
    };
    let (mut sender, mut receiver) = socket.split();
    let fps = q.fps.clamp(1, 30);
    let mut ticker = tokio::time::interval(Duration::from_millis(1000 / fps));
    let shot_opts = ScreenshotOptions {
        format: "jpeg".to_string(),
        quality: q.quality.clamp(10, 100),
        max_width: q.max_width,
    };

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Ok(shot) = dev.screenshot(&shot_opts).await {
                    if sender.send(Message::Binary(shot.bytes.into())).await.is_err() {
                        break;
                    }
                }
            }
            msg = receiver.next() => {
                match msg {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(action) = serde_json::from_str::<AgentAction>(&txt) {
                            if let Ok(res) = dev.act(&[action]).await {
                                let _ = sender.send(Message::Text(
                                    serde_json::to_string(&res).unwrap_or_default().into()
                                )).await;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

struct ApiError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(err: E) -> Self {
        Self(err.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": self.0.to_string() })),
        )
            .into_response()
    }
}

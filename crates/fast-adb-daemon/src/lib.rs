/**
 * [INPUT]: aggregates adb_compat_server, daemon, http_api, ipc, and mcp submodules
 * [OUTPUT]: re-exports DaemonServer, AdbCompatServer, McpServer, HTTP router/server, and IPC framing helpers
 * [POS]: root of crate fast-adb-daemon; provides all host-side server frontends for CLI and external AI agents
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
pub mod adb_compat_server;
pub mod daemon;
pub mod http_api;
pub mod ipc;
pub mod mcp;

pub use adb_compat_server::AdbCompatServer;
pub use daemon::DaemonServer;
pub use http_api::{build_http_router, serve_http};
pub use ipc::{DEFAULT_DAEMON_PORT, IpcRequest, IpcResponse, read_ipc_frame, write_ipc_frame};
pub use mcp::{McpServer, tool_definitions};

#[cfg(test)]
mod tests {
    use super::*;
    use fast_adb_core::{DevicePool, TransportMode};
    use serde_json::json;
    use std::sync::Arc;

    #[tokio::test]
    async fn ipc_frame_roundtrip_with_binary_payload() {
        let (mut c, mut s) = tokio::io::duplex(4096);
        let req = IpcRequest {
            id: 42,
            serial: Some("emulator-5554".to_string()),
            method: "device.push".to_string(),
            params: json!({"remote": "/data/local/tmp/a"}),
        };
        let payload = vec![1u8, 2, 3, 4, 5];
        let req_clone = req.clone();
        let p_clone = payload.clone();
        let t = tokio::spawn(async move {
            write_ipc_frame(&mut s, &req_clone, &p_clone)
                .await
                .unwrap();
        });
        let (got, got_payload): (IpcRequest, Vec<u8>) = read_ipc_frame(&mut c).await.unwrap();
        assert_eq!(got.id, 42);
        assert_eq!(got.method, "device.push");
        assert_eq!(got_payload, payload);
        t.await.unwrap();
    }

    #[tokio::test]
    async fn mcp_initialize_and_tools_list() {
        let pool = Arc::new(DevicePool::new(TransportMode::Auto, true, None).unwrap());
        let mcp = McpServer::new(pool);

        let init = mcp
            .handle_json_value(json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {}
            }))
            .await
            .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "fast-adb");
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");

        let notif = mcp
            .handle_json_value(json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            }))
            .await;
        assert!(notif.is_none());

        let tools = mcp
            .handle_json_value(json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/list",
                "params": {}
            }))
            .await
            .unwrap();
        let arr = tools["result"]["tools"].as_array().unwrap();
        assert_eq!(arr.len(), 22);
    }
}

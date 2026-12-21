# crates/fast-adb-daemon/
> L2 | Parent: ../../GEMINI.md
Member list
Cargo.toml: Crate manifest depending on `fast-adb-protocol`, `fast-adb-core`, `axum` (with `ws`), `tower-http`, `futures-util`, and `base64`.
src/ipc.rs: Length-prefixed JSON+binary RPC framing (`IpcRequest`, `IpcResponse`, `DEFAULT_DAEMON_PORT = 15037`) used between CLI and daemon.
src/daemon.rs: `DaemonServer` listening on `127.0.0.1:<port>`, dispatching all AI Agent and full stock ADB IPC methods (`pair`, `mdns`, `forward`, `reverse`, `sync`, `install-multiple`, `uninstall`, `logcat`, `reboot`, `root`, `tcpip`, `usb`, `remount`, `verity`, `jdwp`, `emu`, `wait-for`, `attach`/`detach`, etc.).
src/adb_compat_server.rs: Pure-Rust ADB smart-socket server supporting `host:version`, `host:features`, `host:devices[-l]`, `host:track-devices`, `host:connect`/`disconnect`, `host:pair`, `host:mdns`, `host:list-forward`, `host:killforward-all`, `host:reconnect*`, `host:wait-for-*`, `host:transport*`, `host:tport:*`, `host-serial:<serial>:*` (features/get-state/wait-for/forward), and `--one-device` filtering.
src/http_api.rs: Axum HTTP + WebSocket API exposing device control, AI perception, forwarding, logcat, uninstall, mDNS, live JPEG WS stream, and `/mcp` Streamable HTTP route.
src/mcp.rs: Full MCP JSON-RPC 2.0 server (`protocolVersion: 2024-11-05`) running over stdio and HTTP with 22 Android tools (AI agent + core ADB operations).
src/lib.rs: Crate root re-exporting daemon, IPC, HTTP, MCP, and ADB-compat servers plus unit tests.
[PROTOCOL]: Update this header on change, then check GEMINI.md

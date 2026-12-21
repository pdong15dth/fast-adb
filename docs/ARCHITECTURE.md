# fast-adb Architecture

```mermaid
flowchart LR
    subgraph Host["Windows / Host"]
        CLI["fast-adb.exe CLI<br/>ADB 1.0.41 flags + agent cmds"]
        MCP["MCP server<br/>stdio / POST /mcp<br/>22 tools"]
        HTTP["HTTP + WebSocket API<br/>Axum /v1/devices/*"]
        COMPAT["ADB-compatible server<br/>:5037 / server nodaemon"]
        DAEMON["fast-adb daemon<br/>IPC :15037"]
        POOL["DevicePool<br/>selector + cache + forwards"]
        TRANS["Transports<br/>adb-server :5037 / direct TCP / direct USB nusb"]
    end

    subgraph Device["Android device / emulator"]
        ADBD["adbd<br/>ADB wire protocol"]
        AGENT["fast-adb-agent.dex<br/>app_process (no root)<br/>warm UiAutomation + InputManager"]
    end

    CLI -->|IPC JSON+binary| DAEMON
    MCP --> POOL
    HTTP --> POOL
    COMPAT --> POOL
    DAEMON --> POOL
    POOL --> TRANS
    TRANS -->|"adbd packets / TLS 1.3 A_STLS"| ADBD
    ADBD -->|localabstract:fast-adb-agent| AGENT
    CLI -.->|direct transport mode| POOL
```

## Components

| Crate / directory | Responsibility |
| :--- | :--- |
| `crates/fast-adb-protocol` | Pure-Rust ADB wire codec: smart-socket, 24-byte `adbd` packets, RSA-2048 auth, TLS 1.3 `A_STLS`, Android 11+ pairing (`SPAKE2 + HKDF + AES-128-GCM`), sync v1/v2 (`SEND`/`RECV`/`STA2`/`LIST`/`DENT`/`SND2`/`RCV2`) with LZ4/Brotli/Zstd, `shell_v2`, `sideload-host`. |
| `crates/fast-adb-core` | `DevicePool`, `Device` facade, transports (`adb_server`, direct TCP, direct USB via `nusb`), Windows emulator discovery, `forward`/`reverse`, recursive file sync, app management, system services, warm-agent client and fallbacks. |
| `device-agent` | Zero-root Java DEX launched once via `app_process`; holds warm `UiAutomation` + `InputManager` on `localabstract:fast-adb-agent` for fast UI tree, screenshots, input, and actions. |
| `crates/fast-adb-daemon` | Persistent IPC daemon (`:15037`), pure-Rust ADB-compatible smart-socket server (`host:*`, `host-serial:*`, `tport`, `wait-for`), Axum HTTP/WebSocket API, and MCP JSON-RPC 2.0 server (22 tools). |
| `crates/fast-adb-cli` | Drop-in `fast-adb.exe` CLI (all stock adb 1.0.41 flags/subcommands + agent commands), daemon auto-launcher, interactive shell/logcat/bugreport/sideload, and the fair 19-operation benchmark runner. |

## Request flows

1. **CLI → daemon (warm IPC):** `fast-adb -s SERIAL ui-tree` sends an IPC frame to `:15037`; the daemon resolves the device in `DevicePool` and calls the warm agent over the existing transport.
2. **ADB-compatible server:** `fast-adb -P 5037 server nodaemon` exposes the same `DevicePool` over the standard ADB smart-socket protocol so stock `adb.exe`, IDEs, and scripts can connect (`devices`, `wait-for-device`, `shell`, `push`/`pull`, `forward`).
3. **AI agent perception:** HTTP `/v1/devices/{serial}/ui-tree?format=compact` or MCP `android_ui_tree` returns low-token UI text from the warm agent in milliseconds; `/screenshot` returns JPEG/PNG/WebP via the agent.
4. **Transfers:** `push`/`pull` use ADB `sync:` v1/v2; compression is negotiated from device `features` (`sendrecv_v2_zstd`, `sendrecv_v2_lz4`, `sendrecv_v2_brotli`) and falls back to uncompressed v1 on older adbd.

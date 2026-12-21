<p align="center">
  <img src="docs/assets/banner.svg" alt="fast-adb banner" width="100%">
</p>

<p align="center">
  <a href="https://github.com/pdong15dth/fast-adb/actions/workflows/ci.yml"><img src="https://github.com/pdong15dth/fast-adb/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/pdong15dth/fast-adb/actions/workflows/release.yml"><img src="https://github.com/pdong15dth/fast-adb/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <a href="https://github.com/pdong15dth/fast-adb/releases/latest"><img src="https://img.shields.io/github/v/release/pdong15dth/fast-adb?label=latest%20release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/ADB-1.0.41%20compatible-blue" alt="ADB 1.0.41 compatible">
  <img src="https://img.shields.io/badge/MCP-22%20tools-7c3aed" alt="MCP 22 tools">
  <img src="https://img.shields.io/badge/rust-edition%202024-orange" alt="Rust 2024">
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Android-0078D6" alt="Windows 10/11 and Android">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT License"></a>
</p>

<p align="center">
  <b>100% ADB 1.0.41-compatible pure-Rust stack + zero-root Android warm agent for AI agents and everyday emulator / device workflows.</b><br>
  AVD · LDPlayer · BlueStacks · MuMu · Nox · MEmu · TCP/Wi-Fi · USB · MCP · HTTP/WS
</p>

---

## Demo

8-step Android Settings workflow on LDPlayer — stock `adb.exe` **7.49 s** vs `fast-adb` **2.02 s** (**3.71x** faster), recorded side-by-side in the fair benchmark:

![Old adb.exe vs fast-adb side-by-side](docs/assets/demo-old-vs-new.gif)

<p align="center">
  <img src="docs/assets/demo-fast-adb.gif" alt="fast-adb warm agent workflow" width="70%">
</p>

Raw recordings and all three devices: [`benchmarks/results/SUMMARY.md`](benchmarks/results/SUMMARY.md) · full video [`benchmarks/comparison_old_vs_new.mp4`](benchmarks/comparison_old_vs_new.mp4)

## Why fast-adb?

| | |
| :--- | :--- |
| **Drop-in ADB 1.0.41 CLI** | `devices`, `shell`, `exec-out`, `push`/`pull`/`sync`, `forward`/`reverse`, `install*`, `logcat`, `bugreport`, `reboot`, `root`/`unroot`, `tcpip`, `wait-for-*`, `server nodaemon`, `keygen`, `jdwp`, `mdns`, `emu` and more — one `fast-adb.exe`, no stock `adb.exe` required (and coexists with `:5037`). |
| **Zero-root warm agent** | Embedded 35.6 KB Java DEX launched once via `app_process`; holds warm `UiAutomation` + `InputManager` on `localabstract:fast-adb-agent`. No root needed. |
| **Built for AI agents** | Compact low-token UI trees in **6–13 ms** (89–356x faster than `adb shell uiautomator dump`), resized JPEG/PNG screenshots, semantic tap/find, batch `act` actions, Unicode/Vietnamese text input. |
| **MCP + HTTP/WS + ADB server** | MCP JSON-RPC 2.0 (22 tools, stdio & `POST /mcp`), Axum HTTP + WebSocket live stream API, and a pure-Rust ADB-compatible smart-socket server (`server nodaemon` / `adb-server`). |
| **Fast transfers** | Recursive push/pull, `--sync`, `STA2`/`LIST`/`DENT` v2, and **Zstd / LZ4 / Brotli** compression negotiated from device features with v1 fallback. |
| **Fair, reproducible benchmarks** | 30 iterations, old/new interleaved every round, same-output rows (PNG/PNG, JPEG/JPEG, XML/XML), screen reset, cold-start measured separately, 3 real targets. |

## Quick Start

### Download release

1. Grab the latest zip + SHA256 from [Releases](https://github.com/pdong15dth/fast-adb/releases/latest).
2. Extract `fast-adb.exe` anywhere and run:

```powershell
.\fast-adb.exe version
.\fast-adb.exe devices -l
.\fast-adb.exe -s emulator-5554 ui-tree --format compact
```

### Build from source

```powershell
# Optional: rebuild embedded agent DEX (requires JDK + Android SDK; prebuilt DEX is committed)
powershell -ExecutionPolicy Bypass -File .\device-agent\build.ps1

cargo test --workspace
cargo build --release
```

> **Requirements:** Windows 10/11. By default fast-adb talks to the running ADB server on `:5037`; emulators can also be reached via direct TCP. Direct USB uses `nusb` and requires a WinUSB-compatible driver on Windows (e.g. Zadig) — without it the device is still discovered through the ADB server transport.

## CLI Examples

```powershell
# Devices & shell
fast-adb devices -l
fast-adb -s emulator-5554 shell "getprop ro.product.model"
fast-adb -s emulator-5554 exec-out id

# Agent perception & input
fast-adb -s emulator-5554 info
fast-adb -s emulator-5554 ui-tree --format compact
fast-adb -s emulator-5554 screenshot -o screen.jpg --format jpeg --quality 80 --max-width 1024
fast-adb -s emulator-5554 tap-text "Settings"
fast-adb -s emulator-5554 swipe 540 1800 540 600 --duration-ms 220
fast-adb -s emulator-5554 key back

# Files & compression (zstd / lz4 / brotli)
fast-adb -s emulator-5554 push -z zstd .\local.bin /data/local/tmp/local.bin
fast-adb -s emulator-5554 pull -z zstd /data/local/tmp/local.bin .\local.bin
fast-adb -s emulator-5554 push --sync .\dir /data/local/tmp/dir

# Apps & maintenance
fast-adb -s emulator-5554 install -r -g app.apk
fast-adb -s emulator-5554 install-multiple -r base.apk split_config.arm64_v8a.apk
fast-adb -s emulator-5554 uninstall com.example.app
fast-adb -s emulator-5554 bugreport .\bugreport.zip
fast-adb -s emulator-5556 emu avd name
fast-adb -s emulator-5556 root

# Forward / reverse
fast-adb -s emulator-5554 forward tcp:19333 localabstract:fast-adb-agent
fast-adb -s emulator-5554 forward --list
fast-adb -s emulator-5554 reverse tcp:19334 tcp:19335

# ADB-compatible server (stock adb client can connect with -P)
fast-adb -P 5038 server nodaemon
adb -P 5038 devices -l
adb -P 5038 -s emulator-5554 shell echo hello
```

## AI Agent API

> **Quick setup for AI agents:** copy-paste prompts for MCP, HTTP API and CLI + bootstrap script → [`docs/AI-AGENT-SETUP.md`](docs/AI-AGENT-SETUP.md) · [`examples/agent-quickstart.ps1`](examples/agent-quickstart.ps1)

```powershell
# One-shot bootstrap: downloads latest release, verifies SHA256, smoke-tests device and prints MCP config
powershell -ExecutionPolicy Bypass -File .\examples\agent-quickstart.ps1
```

### MCP server (22 tools)

Copy [`examples/mcp-config.json`](examples/mcp-config.json) into your MCP client config:

```json
{
  "mcpServers": {
    "fast-adb": {
      "command": "fast-adb",
      "args": ["mcp"]
    }
  }
}
```

Tools include `android_list_devices`, `android_connect`, `android_info`, `android_screenshot`, `android_ui_tree`, `android_find`, `android_tap`, `android_swipe`, `android_type_text`, `android_press_key`, `android_act`, `android_shell`, `android_push`, `android_pull`, `android_app_launch`, `android_uninstall`, `android_forward`, `android_reverse`, `android_logcat`, `android_reboot`, `android_wait_for`, `android_mdns_services`.

### HTTP + WebSocket API

```powershell
fast-adb serve --bind 127.0.0.1:8080
```

```bash
BASE=http://127.0.0.1:8080
SERIAL=emulator-5554

curl -s "$BASE/health"
curl -s "$BASE/v1/devices/$SERIAL/info"
curl -s "$BASE/v1/devices/$SERIAL/ui-tree?format=compact"
curl -s -X POST "$BASE/v1/devices/$SERIAL/shell" \
  -H "Content-Type: application/json" -d '{"command":"echo hello from fast-adb"}'
curl -s "$BASE/v1/devices/$SERIAL/screenshot?format=jpeg&quality=80&max_width=1024" -o screen.jpg
```

Runnable samples: [`examples/http-api.sh`](examples/http-api.sh) · [`examples/agent-workflow.ps1`](examples/agent-workflow.ps1)

## Architecture

```mermaid
flowchart LR
    CLI["fast-adb.exe<br/>ADB 1.0.41 CLI + agent cmds"] -->|IPC JSON+binary| DAEMON["fast-adb daemon :15037"]
    MCP["MCP server<br/>stdio / POST /mcp"] --> POOL
    HTTP["HTTP + WebSocket API<br/>Axum"] --> POOL
    COMPAT["ADB-compatible server<br/>:5037 / server nodaemon"] --> POOL
    DAEMON --> POOL["DevicePool<br/>selectors · cache · forwards"]
    POOL --> TRANS["Transports<br/>adb-server · direct TCP · direct USB nusb"]
    TRANS -->|"adbd packets / TLS 1.3 A_STLS"| ADBD["adbd"]
    ADBD -->|localabstract:fast-adb-agent| AGENT["fast-adb-agent.dex<br/>warm UiAutomation + InputManager"]
```

- **`crates/fast-adb-protocol`** — pure-Rust ADB wire protocol: smart-socket, 24-byte packets, RSA-2048 auth, TLS 1.3 `A_STLS`, wireless pairing (`SPAKE2 + HKDF + AES-128-GCM`), sync v1/v2 with Zstd/LZ4/Brotli, `shell_v2`, `sideload-host`.
- **`crates/fast-adb-core`** — multi-transport engine, Windows emulator discovery, `DevicePool`, warm-agent client, file sync, app management, system services.
- **`device-agent/`** — zero-root Java DEX (`fast-adb-agent.dex`) holding warm `UiAutomation` + `InputManager`.
- **`crates/fast-adb-daemon`** — IPC daemon, pure-Rust ADB-compatible server, HTTP/WS API, MCP server.
- **`crates/fast-adb-cli`** — standalone CLI, daemon auto-launcher, interactive PTY shell/logcat/bugreport/sideload, fair benchmark runner.

More details: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)

## Benchmarks

Fair comparison methodology: **30 iterations**, old/new order alternated every iteration, same-output rows (`screenshot` PNG/PNG, JPEG/JPEG with adb PNG→local JPEG q80, `ui-tree` XML/XML), screen reset before UI measurements, resolution-normalized swipe, 200 ms settle after Tap/Back and 180 ms after Scroll. `ui-tree` rows are measured in separate phases because stock `uiautomator dump` cannot run while the warm agent holds UiAutomation. Cold-start is measured separately with daemon + agent stopped.

### 3-device summary (v0.1.0 measurements)

| Device | Android / SDK | Parity | Visual OLD | Visual NEW | Speedup |
| :--- | :--- | ---: | ---: | ---: | ---: |
| LDPlayer (`emulator-5554`) | 9 / 28 | 17/17 | 7.49 s | **2.02 s** | **3.71x** |
| Android Studio AVD Pixel 8 (`emulator-5556`) | 15 / 35 | 17/17 | 12.81 s | **2.78 s** | **4.60x** |
| vivo V2502DA (`10AFA20AJT0027X`, USB) | 17 / 37 | 16/17* | 16.21 s | **3.87 s** | **4.19x** |

\* vivo: `logcat -d -t 5` returned 0 bytes from both stock `adb.exe` and `fast-adb` (empty Android 17 log buffer); other 16 checks passed.

### Micro-benchmark highlights (Daemon/MCP vs stock `adb.exe`)

| Operation | LDPlayer | AVD Pixel 8 | vivo |
| :--- | ---: | ---: | ---: |
| `ui-tree (XML full)` — same output | 1,172.2 → **13.1 ms** (89.6x) | 2,063.2 → **12.7 ms** (163.0x) | 2,123.0 → **9.0 ms** (237.2x) |
| `ui-tree (compact)` — optimized output | 1,172.2 → **12.3 ms** (95.5x) | 2,063.2 → **5.8 ms** (356.3x) | 2,123.0 → **6.2 ms** (340.2x) |
| `screenshot (PNG full)` — same output | 150.5 → **69.5 ms** (2.2x) | 234.2 → **104.4 ms** (2.2x) | 278.4 → **152.1 ms** (1.8x) |
| `screenshot (JPEG 1024w)` — same output | 178.2 → **45.7 ms** (3.9x) | 334.9 → **60.9 ms** (5.5x) | 408.6 → **69.0 ms** (5.9x) |
| `input tap (0,0)` | 146.2 → **13.9 ms** (10.6x) | 43.6 → **3.9 ms** (11.1x) | 73.0 → **14.6 ms** (5.0x) |
| `push (5 MB binary)` | 220.4 → **121.2 ms** (1.8x) | 78.7 → **53.8 ms** (1.5x) | 209.3 → **182.0 ms** (1.2x) |
| `pull (5 MB binary)` | 74.7 → **55.1 ms** (1.4x) | 66.3 → **38.7 ms** (1.7x) | 154.4 → **130.8 ms** (1.2x) |
| `push --sync (50 skip)` | 35.5 → **55.0 ms** (0.7x) | 35.5 → **78.0 ms** (0.5x) | 35.6 → **49.8 ms** (0.7x) |

**Cold-start** (fast-adb daemon + agent stopped, 3 trials): `info` 294.5 ms (LDPlayer) / 368.6 ms (AVD) / 396.9 ms (vivo); `ui-tree` 301.7 / 403.5 / 461.8 ms.

Full tables, JSON, raw videos and reports: [`benchmarks/results/SUMMARY.md`](benchmarks/results/SUMMARY.md) · [`benchmarks/run_comparison.ps1`](benchmarks/run_comparison.ps1)

## Compatibility

Live-verified: discovery, shell/exec-out, push/pull/sync + Zstd/LZ4/Brotli, forward/reverse, logcat, UI tree/screenshot/input, install/install-multiple/install-multi-package/uninstall, bugreport, emu, root/unroot, tcpip, reboot, remount/verity wire responses, `server nodaemon` with stock `adb.exe` client (`devices`, `wait-for-device`, `shell`, `features`, `tport`, `--one-device`), `wait-for-*` variants, MCP/HTTP/WS.

Hardware/driver caveats: direct USB enumeration works, but claiming the interface on Windows requires a WinUSB-compatible driver (`nusb` returns `error 5` otherwise); wireless debugging `pair` and `A_STLS` are crypto/direct-TCP tested (live pairing needs the on-device code); `sideload` is unit-tested (needs recovery + signed OTA); interactive PTY shell is implemented.

See the full matrix and known differences: [`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md)

## Project Structure

```text
crates/
  fast-adb-protocol/   ADB wire protocol, auth, TLS/SPAKE2 pairing, sync v1/v2, shell_v2, sideload
  fast-adb-core/       transports, discovery, DevicePool, file sync, app mgmt, system, warm agent
  fast-adb-daemon/     IPC daemon, ADB-compatible server, HTTP/WS API, MCP server
  fast-adb-cli/        fast-adb.exe CLI, daemon client, interactive shell/logcat, fair benchmark
device-agent/          Zero-root Java DEX source (UiAutomation + InputManager warm agent)
benchmarks/            Fair 3-device comparison suite, reports, JSON, videos, raw recordings
docs/                  Architecture, compatibility matrix, banner and demo GIFs
examples/              MCP config, HTTP API bash and PowerShell workflow examples
.github/workflows/     CI (test + release build) and tagged GitHub Release pipeline
```

## Contributing & License

Issues and pull requests are welcome. Run `cargo test --workspace` before opening a PR. Licensed under the [MIT License](LICENSE).

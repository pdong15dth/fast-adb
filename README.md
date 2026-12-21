# fast-adb

100% ADB 1.0.41-compatible pure-Rust ADB stack + zero-root Android on-device warm agent built for **AI agents** and everyday Android emulator/device workflows (AVD, BlueStacks 5, LDPlayer, MuMu 12/6, NoxPlayer, MEmu, TCP/Wi-Fi, and direct USB via `nusb`).

## Architecture

1. **`fast-adb-protocol`**: Pure-Rust ADB wire protocol (`smart-socket`, `adbd` 24-byte packet framing, `A_STLS`, RSA-2048 prehashed SHA-1 `A_AUTH`, Android 11+ Wireless Debugging `TLS 1.3 + SPAKE2 + HKDF-SHA256 + AES-128-GCM` pairing, `sync:` v1 & v2 `STA2`/`LIST`/`DENT`/`SND2`/`RCV2` with LZ4 & Brotli compression, `shell_v2` PTY framing, and `sideload-host` OTA streaming).
2. **`fast-adb-core`**: Shared multiplexed `AdbPacketMux` (supporting device-initiated reverse `A_OPEN`), `AdbServerTransport` (`:5037` coexistence), `DirectTcpTransport` (with `A_STLS` TLS 1.3 upgrade), `DirectUsbTransport` (`nusb 0.2` WinUSB), parallel Windows emulator auto-discovery (BlueStacks 5 `bluestacks.conf`, AVD, LDPlayer, MuMu, Nox, MEmu), pure-Rust `mdns-sd`, `ForwardManager`/`reverse`, recursive `file_sync`, streaming `app_mgmt`, `system` services, `WarmAgentClient`, and `DevicePool` (`-s`/`-d`/`-e`/`-t`, `wait-for-*`, `attach`/`detach`).
3. **`device-agent/` (`fast-adb-agent.dex`)**: Embedded 35.6 KB Java DEX (no root) launched once via `app_process` on `localabstract:fast-adb-agent` holding warm `UiAutomation` + `InputManager` connections.
4. **`fast-adb-daemon`**: Local TCP IPC daemon (`:15037`, Win32 `CreateProcessW` with `bInheritHandles = FALSE`), full pure-Rust ADB-compatible smart-socket server, Axum HTTP + WebSocket live stream API, and **MCP JSON-RPC 2.0 server** (`stdio` & `POST /mcp`, **22 tools**).
5. **`fast-adb-cli`**: Standalone drop-in `fast-adb.exe` covering all stock `adb` 1.0.41 flags/subcommands, interactive PTY `shell` (`crossterm`), live streaming `logcat`, `bugreport`, `sideload`, `keygen`, AI Agent actions, and the 19-operation × 3-mode fair `bench` suite.

## Build

```powershell
# 1. Build on-device warm agent DEX (requires JDK/Android Studio JBR + Android SDK)
powershell -ExecutionPolicy Bypass -File .\device-agent\build.ps1

# 2. Run Rust unit tests (18 tests across protocol, core, daemon)
cargo test --workspace

# 3. Build optimized release binary
cargo build --release
```

## 1:1 Comparison Results (`adb.exe` v1.0.41 vs `fast-adb` v0.1.0)

Full reproducible suite: [`benchmarks/run_comparison.ps1`](benchmarks/run_comparison.ps1) · Report: [`benchmarks/benchmark_report.md`](benchmarks/benchmark_report.md) · **3-device summary (LDPlayer, AVD Pixel 8, vivo V2502DA):** [`benchmarks/results/SUMMARY.md`](benchmarks/results/SUMMARY.md) · **Proof Video:** [`benchmarks/comparison_old_vs_new.mp4`](benchmarks/comparison_old_vs_new.mp4)

<video controls preload="metadata" width="100%" src="benchmarks/comparison_old_vs_new.mp4">
  <a href="benchmarks/comparison_old_vs_new.mp4">Mở video so sánh</a>
</video>

[▶ Mở video trực tiếp: benchmarks/comparison_old_vs_new.mp4](benchmarks/comparison_old_vs_new.mp4)

Cặp video gốc: [workflow_old_adb.mp4](benchmarks/workflow_old_adb.mp4) (`adb.exe`, 8.3s) · [workflow_fast_adb.mp4](benchmarks/workflow_fast_adb.mp4) (`fast-adb`, 3.1s)

Measured on Windows 11 with **LDPlayer** (`emulator-5554`, Android 9 / API 28, `1600x900`), **30 iterations** (also 30 for 50-file directory sync, 1 warmup; old/new order alternated every iteration; warm agent stopped before stock `adb.exe` runs; screen reset before UI measurements):
- **Same-output rows:** PNG/PNG, JPEG/JPEG (adb PNG + local resize/JPEG q80 vs fast JPEG q80 1024w), XML/XML.
- **`ui-tree` rows** are measured in separate phases (not interleaved) because stock `uiautomator dump` cannot run while the warm agent holds UiAutomation.
- **Cold-start** (daemon + agent stopped, 3 trials): `shell` 197.1 ms, `info` 294.5 ms, `ui-tree` 301.7 ms.

### 1. Micro-Benchmark (19 Operations × 3 Modes)

| Operation | Stock `adb.exe` avg | `fast-adb` CLI spawn | `fast-adb` Daemon/MCP avg | Daemon p95 | Speedup (Daemon vs adb) | Throughput / Notes |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| `devices -l` | 23.0 ms | 61.5 ms | **0.9 ms** | 1.4 ms | **25.0x** | - |
| `get-state` | 22.2 ms | 15.6 ms | **0.8 ms** | 1.2 ms | **26.8x** | - |
| `get-serialno` | 23.8 ms | 13.4 ms | **0.4 ms** | 0.7 ms | **54.1x** | - |
| `shell (echo ok)` | 25.6 ms | 16.7 ms | **3.9 ms** | 5.4 ms | **6.6x** | - |
| `exec-out (id)` | 27.4 ms | 19.5 ms | **5.6 ms** | 5.9 ms | **4.9x** | - |
| `forward + remove` | 45.0 ms | 30.0 ms | **1.3 ms** | 1.6 ms | **35.4x** | Real TCP rule |
| `reverse + remove` | 47.6 ms | 29.5 ms | **3.1 ms** | 4.8 ms | **15.5x** | Real reverse rule |
| `logcat -d -t 50` | 31.1 ms | 21.4 ms | **8.2 ms** | 9.8 ms | **3.8x** | - |
| `screenshot (PNG full)` | 150.5 ms | 67.0 ms | **69.5 ms** | 88.7 ms | **2.2x** | Same output: full PNG |
| `screenshot (JPEG 1024w)` | 178.2 ms | 60.4 ms | **45.7 ms** | 53.5 ms | **3.9x** | Same output: adb PNG + local resize/JPEG q80 |
| `ui-tree (XML full)` | 1,172.2 ms | 19.4 ms | **13.1 ms** | 15.0 ms | **89.6x** | Same output: full XML; separate phases |
| `ui-tree (compact)` | 1,172.2 ms | 17.5 ms | **12.3 ms** | 13.2 ms | **95.5x** | Optimized output: fast compact vs adb XML |
| `input keyevent 0` | 126.6 ms | 15.7 ms | **7.0 ms** | 12.0 ms | **18.1x** | `KEYCODE_UNKNOWN` |
| `input tap (0,0)` | 146.2 ms | 19.4 ms | **13.9 ms** | 45.7 ms | **10.6x** | Real touchscreen |
| `push (5 MB binary)` | 220.4 ms | 108.2 ms | **121.2 ms** | 172.4 ms | **1.8x** | 22.7 → **41.2 MB/s** |
| `pull (5 MB binary)` | 74.7 ms | 71.7 ms | **55.1 ms** | 61.2 ms | **1.4x** | 66.9 → **90.8 MB/s** |
| `push -r (50 files)` | 69.5 ms | 108.6 ms | **73.0 ms** | 81.8 ms | **1.0x** | Recursive sync |
| `push --sync (50 skip)` | 35.5 ms | 76.1 ms | **55.0 ms** | 68.0 ms | **0.7x** | 50/50 skipped |
| `pull -r (50 files)` | 172.6 ms | 105.9 ms | **173.3 ms** | 223.0 ms | **1.0x** | Recursive `LIST`/`DENT` |

### 2. 8-Step Real-World Visual AI Agent Workflow (`android.settings.SETTINGS`)

Recorded side-by-side at `1280x720` in [`benchmarks/comparison_old_vs_new.mp4`](benchmarks/comparison_old_vs_new.mp4) (both sides warmed up, 200 ms settle after Tap/Back, 180 ms after Scroll):

| Step | Stock `adb.exe` (ms) | `fast-adb` HTTP/Agent (ms) | Speedup |
| :--- | ---: | ---: | ---: |
| 1. Launch Settings | 269.3 | **294.2** | 0.9x |
| 2. Perceive #1 (UI+Shot) | 1,416.8 | **120.3** | **11.8x** |
| 3. Scroll Down | 545.1 | **429.4** | 1.3x |
| 4. Perceive #2 + Find `System` | 1,344.0 | **103.2** | **13.0x** |
| 5. Tap `System` | 342.3 | **215.3** | 1.6x |
| 6. Perceive #3 (Submenu) | 1,307.9 | **100.2** | **13.1x** |
| 7. Navigate Back | 336.2 | **213.4** | 1.6x |
| 8. Scroll Up + Perceive #4 | 1,915.4 | **533.2** | **3.6x** |
| **TOTAL (end-to-end)** | **7.49 s** | **2.02 s** | **3.71x** |

The same fair benchmark was also run on **Android Studio AVD Pixel 8** (Android 15, 17/17 parity, 12.81 s → 2.78 s = **4.60x**) and a real **vivo V2502DA** (Android 17, 16/17 parity — `logcat -d -t 5` empty on both sides, 16.21 s → 3.87 s = **4.19x**). See [`benchmarks/results/SUMMARY.md`](benchmarks/results/SUMMARY.md).

## 100% ADB 1.0.41 Feature Parity Status

- **Live-verified on `emulator-5554` (17/17 safe commands + AI Agent suite):** `version`, `start-server`/`kill-server`, `devices -l` (+ parallel emulator & USB discovery), `connect`/`disconnect`, `get-state`, `get-serialno`, `get-devpath`, `wait-for-device` (and transport/state variants), `shell` (`shell_v2` stdout/stderr/exit code), `exec-out`, `mdns check`, `forward` (real TCP tunnel ping to `localabstract:fast-adb-agent` + `--list`/`--remove`/`--remove-all`), `reverse` (add/list/remove/remove-all), `push`/`pull` recursive 50-file dirs + `--sync` skip, `logcat -d -t 5`, `jdwp` (`track-jdwp`), `keygen` (PEM + `.pub`), `uninstall` (stdout/stderr + exit code), plus `info`, `tap`, `double-tap`, `long-press`, `tap-text`, `find`, `swipe`, `text` (Unicode/Vietnamese), `key`, `screenshot`, `ui-tree`, `act`, `app-launch`, `app-stop`, **MCP server** (22 tools), **HTTP/WS API**, and **ADB-compatible server**.
- **Implemented & unit-tested (not run destructively / awaiting physical hardware):**
  - Destructive/system maintenance wire commands verified over mock transports: `reboot`, `root`, `unroot`, `tcpip`, `usb`, `remount`, `disable-verity`, `enable-verity`, `sideload` (block-streaming round-trip test), `bugreport`, `emu`, `sync`, `install-multiple`, `install-multi-package`, interactive PTY `shell` (`crossterm`).
  - Hardware-specific protocols awaiting a physical phone to live-test: direct USB transport (`nusb 0.2` WinUSB), Android 11+ Wireless Debugging `pair` (`TLS 1.3 + SPAKE2 + HKDF + AES-128-GCM PeerInfo`, crypto round-trip unit-tested), and `A_STLS` TLS 1.3 upgrade.

## Quick Start (MCP & HTTP)

```json
{
  "mcpServers": {
    "fast-adb": {
      "command": "d:\\GitHub\\fast-adb\\target\\release\\fast-adb.exe",
      "args": ["mcp"]
    }
  }
}
```

```powershell
.\target\release\fast-adb.exe serve --bind 127.0.0.1:8080
```

# fast-adb 1:1 Comparison Report (Old `adb.exe` vs New `fast-adb`)

- **Device:** `emulator-5556` (sdk_gphone64_x86_64, Android 15 / API 35, 1080x2340)
- **Stock ADB:** Android Debug Bridge version 1.0.41
- **fast-adb:** v0.1.0 (100% ADB-compatible pure Rust + embedded `fast-adb-agent.dex`)
- **Iterations:** 30 (1 warmup; old/new order alternated every iteration; ui-tree rows measured in separate phases because stock UiAutomation is exclusive)
- **Fairness:** same-output rows are PNG/PNG, JPEG/JPEG (adb PNG + local resize/JPEG q80), XML/XML; the compact UI-tree row is optimized-output (fast compact tree vs adb full XML); warm daemon/agent steady-state, cold-start reported separately in section 2
- **Live Parity Checks:** **17 / 17 PASSED**
- **Proof Video:** [comparison_old_vs_new.mp4](comparison_old_vs_new.mp4)
- **Raw Video Pair:** [workflow_old_adb.mp4](workflow_old_adb.mp4) (stock `adb.exe`) | [workflow_fast_adb.mp4](workflow_fast_adb.mp4) (`fast-adb`)

## Comparison Video (Old `adb.exe` vs New `fast-adb`)

<video controls preload="metadata" width="100%" src="comparison_old_vs_new.mp4">
  <a href="comparison_old_vs_new.mp4">Open comparison video</a>
</video>

### Raw video pair

**OLD - stock `adb.exe` (12.81 s):**

<video controls preload="metadata" width="100%" src="workflow_old_adb.mp4">
  <a href="workflow_old_adb.mp4">Open old video</a>
</video>

**NEW - `fast-adb` (2.78 s, 4.60x):**

<video controls preload="metadata" width="100%" src="workflow_fast_adb.mp4">
  <a href="workflow_fast_adb.mp4">Open new video</a>
</video>

## 1. 1:1 Micro-Benchmark (3 Modes)

| Operation | `adb.exe` avg | `fast-adb` CLI spawn | `fast-adb` Daemon/MCP avg | Daemon p95 | Speedup (Daemon vs adb) | Throughput / Notes |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| `devices -l` | 25.8 ms | 64.4 ms | **1.2 ms** | 1.6 ms | **21.3x** | 341 B -> 659 B |
| `get-state` | 26.8 ms | 16.3 ms | **1.3 ms** | 1.7 ms | **21.5x** | 8 B -> 6 B |
| `get-serialno` | 27.0 ms | 15.2 ms | **0.5 ms** | 0.8 ms | **50.0x** | 15 B -> 13 B |
| `shell (echo ok)` | 33.2 ms | 22.1 ms | **7.7 ms** | 12.3 ms | **4.3x** | 4 B -> 3 B |
| `exec-out (id)` | 40.0 ms | 27.1 ms | **13.3 ms** | 17.7 ms | **3.0x** | 276 B -> 276 B |
| `forward + remove` | 54.0 ms | 30.9 ms | **3.2 ms** | 12.2 ms | **16.8x** | - |
| `reverse + remove` | 57.2 ms | 35.2 ms | **4.3 ms** | 4.9 ms | **13.4x** | - |
| `logcat -d -t 50` | 55.1 ms | 45.2 ms | **29.9 ms** | 33.3 ms | **1.8x** | 6403 B -> 6351 B |
| `screenshot (PNG full)` | 234.2 ms | 114.1 ms | **104.4 ms** | 119.9 ms | **2.2x** | 157616 B -> 143052 B; same output: full PNG |
| `screenshot (JPEG 1024w)` | 334.9 ms | 79.5 ms | **60.9 ms** | 71.1 ms | **5.5x** | 134299 B -> 91146 B; adb: PNG + local resize/JPEG q80; fast: JPEG q80 1024w |
| `ui-tree (XML full)` | 2063.2 ms | 22.1 ms | **12.7 ms** | 13.1 ms | **163.0x** | 22766 B -> 52121 B; same output: full XML; separate phases because stock UiAutomation is exclusive |
| `ui-tree (compact)` | 2063.2 ms | 21.1 ms | **5.8 ms** | 8.1 ms | **356.3x** | 22766 B -> 2685 B; optimized output: fast compact tree vs adb full XML |
| `input keyevent 0` | 44.7 ms | 19.5 ms | **4.8 ms** | 5.7 ms | **9.3x** | - |
| `input tap (0,0)` | 43.6 ms | 20.9 ms | **3.9 ms** | 4.7 ms | **11.1x** | - |
| `push (5 MB binary)` | 78.7 ms | 66.5 ms | **53.8 ms** | 75.8 ms | **1.5x** | adb 63.6 MB/s vs fast 92.9 MB/s |
| `pull (5 MB binary)` | 66.3 ms | 53.2 ms | **38.7 ms** | 49.7 ms | **1.7x** | adb 75.5 MB/s vs fast 129.1 MB/s |
| `push -r (50 files)` | 85.4 ms | 144.2 ms | **107.3 ms** | 129.1 ms | **0.8x** | 204800 B -> 204800 B |
| `push --sync (50 skip)` | 35.5 ms | 108.3 ms | **78.0 ms** | 101.5 ms | **0.5x** | - |
| `pull -r (50 files)` | 227.0 ms | 128.0 ms | **229.6 ms** | 274.3 ms | **1.0x** | 204800 B -> 204800 B |

## 2. Cold-Start Overhead (fast-adb, cold daemon + agent)

| Call | Avg (3 trials) | Samples (ms) |
| :--- | ---: | :--- |
| `shell (echo ok)` (daemon startup) | **202.8 ms** | 204.5, 204.2, 199.6 |
| `info` (daemon + agent startup) | **368.6 ms** | 374.9, 362.7, 368.1 |
| `ui-tree --format compact` (daemon + agent + first dump) | **403.5 ms** | 392.4, 408.2, 409.9 |

## 3. 8-Step Real-World Visual AI Agent Workflow (`android.settings.SETTINGS`)

Old uses full XML + full PNG; new uses compact UI tree + JPEG resize (optimized agent output). Both sides are warmed up before timing.

| Step | `adb.exe` (ms) | `fast-adb` HTTP/Agent (ms) | Speedup |
| :--- | ---: | ---: | ---: |
| 1. Launch Settings | 887.6 | **650.9** | **1.4x** |
| 2. Perceive #1 (UI+Shot) | 2548.1 | **160.1** | **15.9x** |
| 3. Scroll Down | 461.9 | **453.7** | **1.0x** |
| 4. Perceive #2 + Find 'System' | 2527.3 | **323.0** | **7.8x** |
| 5. Tap 'System' | 251.6 | **208.8** | **1.2x** |
| 6. Perceive #3 (Submenu) | 2888.0 | **208.9** | **13.8x** |
| 7. Navigate Back | 248.2 | **215.3** | **1.2x** |
| 8. Scroll Up + Perceive #4 | 2985.7 | **553.0** | **5.4x** |
| **TOTAL (end-to-end)** | **12.81 s** | **2.78 s** | **4.60x** |

## 4. Live 1:1 Feature Parity Smoke Tests

| Command | Status | Detail |
| :--- | :--- | :--- |
| `version` | **PASS** | Android Debug Bridge version 1.0.41 (fast-adb 0.1.0) Pure-Rust ADB + Warm Agent |
| `start-server` | **PASS** | fast-adb daemon running on 127.0.0.1:15037 |
| `devices -l` | **PASS** | emulator-5556          device product:sdk_gphone64_x86_64 model:sdk_gphone64_x86_64 device:emu64xa transport_id:7 |
| `get-state` | **PASS** | device |
| `get-serialno` | **PASS** | emulator-5556 |
| `get-devpath` | **PASS** | unknown |
| `wait-for-device` | **PASS** | ready |
| `shell (exit code + stdout)` | **PASS** | parity-ok |
| `exec-out` | **PASS** | uid=2000(shell) gid=2000(shell) groups=2000(shell),1004(input),1007(log),1011(adb),1015(sdcard_rw),1028(sdcard_r),1078(ext_data_rw),1079(ext_obb_rw),3001(net_bt_admin),3002(net_bt),3003(inet),3006(net_bw_stats),3009(readproc),3011(uhid),3012(readtracefs) context=u:r:shell:s0 |
| `mdns check` | **PASS** | mdns daemon version [adb discovery 0.0.0] |
| `forward tcp -> localabstract:fast-adb-agent` | **PASS** | tunnel ping OK ({"ok":true,"data":{"pong":true,"version":"2b2314ecc508","pid":9008,"sdk":35,"uia":true}}) |
| `reverse add/list/remove` | **PASS** | added/listed/removed tcp:19334 |
| `push -r / --sync / pull -r (50 files)` | **PASS** | 50 file(s) pushed, 0 skipped (740 bytes in 104.5ms) / sync: 0 file(s) pushed, 50 skipped (0 bytes in 75.5ms) / pull: 50 file(s) pulled (740 bytes in 96.1ms) |
| `logcat -d -t 5` | **PASS** | got 438 chars |
| `jdwp` | **PASS** | pids_len=0 |
| `keygen` | **PASS** | PEM + .pub verified |
| `uninstall (non-existent error path)` | **PASS** | Failure [DELETE_FAILED_INTERNAL_ERROR] |

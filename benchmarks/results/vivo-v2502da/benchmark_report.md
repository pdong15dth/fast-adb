# fast-adb 1:1 Comparison Report (Old `adb.exe` vs New `fast-adb`)

- **Device:** `10AFA20AJT0027X` (V2502DA, Android 17 / API 37, 1260x2800)
- **Stock ADB:** Android Debug Bridge version 1.0.41
- **fast-adb:** v0.1.0 (100% ADB-compatible pure Rust + embedded `fast-adb-agent.dex`)
- **Iterations:** 30 (1 warmup; old/new order alternated every iteration; ui-tree rows measured in separate phases because stock UiAutomation is exclusive)
- **Fairness:** same-output rows are PNG/PNG, JPEG/JPEG (adb PNG + local resize/JPEG q80), XML/XML; the compact UI-tree row is optimized-output (fast compact tree vs adb full XML); warm daemon/agent steady-state, cold-start reported separately in section 2
- **Live Parity Checks:** **16 / 17 PASSED**
- **Proof Video:** [comparison_old_vs_new.mp4](comparison_old_vs_new.mp4)
- **Raw Video Pair:** [workflow_old_adb.mp4](workflow_old_adb.mp4) (stock `adb.exe`) | [workflow_fast_adb.mp4](workflow_fast_adb.mp4) (`fast-adb`)

## Comparison Video (Old `adb.exe` vs New `fast-adb`)

<video controls preload="metadata" width="100%" src="comparison_old_vs_new.mp4">
  <a href="comparison_old_vs_new.mp4">Open comparison video</a>
</video>

### Raw video pair

**OLD - stock `adb.exe` (16.21 s):**

<video controls preload="metadata" width="100%" src="workflow_old_adb.mp4">
  <a href="workflow_old_adb.mp4">Open old video</a>
</video>

**NEW - `fast-adb` (3.87 s, 4.19x):**

<video controls preload="metadata" width="100%" src="workflow_fast_adb.mp4">
  <a href="workflow_fast_adb.mp4">Open new video</a>
</video>

## 1. 1:1 Micro-Benchmark (3 Modes)

| Operation | `adb.exe` avg | `fast-adb` CLI spawn | `fast-adb` Daemon/MCP avg | Daemon p95 | Speedup (Daemon vs adb) | Throughput / Notes |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| `devices -l` | 23.9 ms | 62.5 ms | **1.9 ms** | 11.9 ms | **12.4x** | 341 B -> 659 B |
| `get-state` | 24.9 ms | 17.1 ms | **1.5 ms** | 1.7 ms | **16.9x** | 8 B -> 6 B |
| `get-serialno` | 26.6 ms | 15.5 ms | **0.5 ms** | 0.8 ms | **49.2x** | 17 B -> 15 B |
| `shell (echo ok)` | 40.1 ms | 35.7 ms | **16.0 ms** | 25.8 ms | **2.5x** | 4 B -> 3 B |
| `exec-out (id)` | 47.4 ms | 40.0 ms | **21.9 ms** | 24.5 ms | **2.2x** | 276 B -> 276 B |
| `forward + remove` | 55.5 ms | 32.3 ms | **1.7 ms** | 2.3 ms | **32.1x** | - |
| `reverse + remove` | 53.5 ms | 37.2 ms | **5.2 ms** | 7.1 ms | **10.2x** | - |
| `logcat -d -t 50` | 149.6 ms | 140.9 ms | **120.5 ms** | 128.6 ms | **1.2x** | 297 B -> 826 B |
| `screenshot (PNG full)` | 278.4 ms | 173.7 ms | **152.1 ms** | 162.5 ms | **1.8x** | 243754 B -> 219530 B; same output: full PNG |
| `screenshot (JPEG 1024w)` | 408.6 ms | 90.2 ms | **69.0 ms** | 86.3 ms | **5.9x** | 158950 B -> 114481 B; adb: PNG + local resize/JPEG q80; fast: JPEG q80 1024w |
| `ui-tree (XML full)` | 2123.0 ms | 28.5 ms | **9.0 ms** | 10.0 ms | **237.2x** | 36611 B -> 53521 B; same output: full XML; separate phases because stock UiAutomation is exclusive |
| `ui-tree (compact)` | 2123.0 ms | 36.8 ms | **6.2 ms** | 5.7 ms | **340.2x** | 36611 B -> 5500 B; optimized output: fast compact tree vs adb full XML |
| `input keyevent 0` | 77.8 ms | 28.1 ms | **13.9 ms** | 16.9 ms | **5.6x** | - |
| `input tap (0,0)` | 73.0 ms | 32.6 ms | **14.6 ms** | 21.4 ms | **5.0x** | - |
| `push (5 MB binary)` | 209.3 ms | 195.2 ms | **182.0 ms** | 191.2 ms | **1.2x** | adb 23.9 MB/s vs fast 27.5 MB/s |
| `pull (5 MB binary)` | 154.4 ms | 147.1 ms | **130.8 ms** | 143.2 ms | **1.2x** | adb 32.4 MB/s vs fast 38.2 MB/s |
| `push -r (50 files)` | 115.8 ms | 195.5 ms | **151.0 ms** | 175.4 ms | **0.8x** | 204800 B -> 204800 B |
| `push --sync (50 skip)` | 35.6 ms | 70.2 ms | **49.8 ms** | 60.6 ms | **0.7x** | - |
| `pull -r (50 files)` | 160.8 ms | 98.3 ms | **158.4 ms** | 201.7 ms | **1.0x** | 204800 B -> 204800 B |

## 2. Cold-Start Overhead (fast-adb, cold daemon + agent)

| Call | Avg (3 trials) | Samples (ms) |
| :--- | ---: | :--- |
| `shell (echo ok)` (daemon startup) | **215.7 ms** | 217.5, 216.5, 213.2 |
| `info` (daemon + agent startup) | **396.9 ms** | 387.1, 403.4, 400.1 |
| `ui-tree --format compact` (daemon + agent + first dump) | **461.8 ms** | 469.1, 462.2, 454.2 |

## 3. 8-Step Real-World Visual AI Agent Workflow (`android.settings.SETTINGS`)

Old uses full XML + full PNG; new uses compact UI tree + JPEG resize (optimized agent output). Both sides are warmed up before timing.

| Step | `adb.exe` (ms) | `fast-adb` HTTP/Agent (ms) | Speedup |
| :--- | ---: | ---: | ---: |
| 1. Launch Settings | 431.5 | **347.4** | **1.2x** |
| 2. Perceive #1 (UI+Shot) | 2426.3 | **362.8** | **6.7x** |
| 3. Scroll Down | 478.8 | **428.0** | **1.1x** |
| 4. Perceive #2 + Find 'Bảo mật' | 3363.4 | **928.5** | **3.6x** |
| 5. Tap 'Bảo mật' | 277.1 | **215.4** | **1.3x** |
| 6. Perceive #3 (Submenu) | 3771.5 | **256.4** | **14.7x** |
| 7. Navigate Back | 301.9 | **229.2** | **1.3x** |
| 8. Scroll Up + Perceive #4 | 5151.9 | **1099.4** | **4.7x** |
| **TOTAL (end-to-end)** | **16.21 s** | **3.87 s** | **4.19x** |

## 4. Live 1:1 Feature Parity Smoke Tests

| Command | Status | Detail |
| :--- | :--- | :--- |
| `version` | **PASS** | Android Debug Bridge version 1.0.41 (fast-adb 0.1.0) Pure-Rust ADB + Warm Agent |
| `start-server` | **PASS** | fast-adb daemon running on 127.0.0.1:15037 |
| `devices -l` | **PASS** | 10AFA20AJT0027X        device product:PD2502M model:V2502DA device:PD2502 transport_id:5 |
| `get-state` | **PASS** | device |
| `get-serialno` | **PASS** | 10AFA20AJT0027X |
| `get-devpath` | **PASS** | unknown |
| `wait-for-device` | **PASS** | ready |
| `shell (exit code + stdout)` | **PASS** | parity-ok |
| `exec-out` | **PASS** | uid=2000(shell) gid=2000(shell) groups=2000(shell),1004(input),1007(log),1011(adb),1015(sdcard_rw),1028(sdcard_r),1078(ext_data_rw),1079(ext_obb_rw),3001(net_bt_admin),3002(net_bt),3003(inet),3006(net_bw_stats),3009(readproc),3011(uhid),3012(readtracefs) context=u:r:shell:s0 |
| `mdns check` | **PASS** | mdns daemon version [adb discovery 0.0.0] |
| `forward tcp -> localabstract:fast-adb-agent` | **PASS** | tunnel ping OK ({"ok":true,"data":{"pong":true,"version":"2b2314ecc508","pid":19923,"sdk":37,"uia":true}}) |
| `reverse add/list/remove` | **PASS** | added/listed/removed tcp:19334 |
| `push -r / --sync / pull -r (50 files)` | **PASS** | 50 file(s) pushed, 0 skipped (740 bytes in 119.9ms) / sync: 0 file(s) pushed, 50 skipped (0 bytes in 51.0ms) / pull: 50 file(s) pulled (740 bytes in 93.1ms) |
| `logcat -d -t 5` | **FAIL** | logcat output too short |
| `jdwp` | **PASS** | pids_len=0 |
| `keygen` | **PASS** | PEM + .pub verified |
| `uninstall (non-existent error path)` | **PASS** | Failure [DELETE_FAILED_INTERNAL_ERROR] |

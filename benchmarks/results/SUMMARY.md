# fast-adb 1:1 Fair Comparison — 3 Devices (Old `adb.exe` vs New `fast-adb`)

- **Stock ADB:** Android Debug Bridge version 1.0.41
- **fast-adb:** v0.1.0 (pure-Rust ADB stack + embedded `fast-adb-agent.dex`)
- **Method:** 30 iterations (dir sync also 30), 1 warmup, **old/new order alternated every iteration**, screen reset to Settings before UI measurements, resolution-normalized swipe gesture, 200 ms settle delay after Tap/Back and 180 ms after Scroll for both sides.
- **Same-output rows:** `screenshot (PNG full)` PNG/PNG; `screenshot (JPEG 1024w)` adb PNG + local resize/JPEG q80 vs fast JPEG q80 1024w; `ui-tree (XML full)` XML/XML. `ui-tree (compact)` is explicitly an optimized-output row (fast compact tree vs adb full XML).
- **UiAutomation exception:** `ui-tree` rows are measured in separate phases (not interleaved) because stock `uiautomator dump` cannot run while the warm agent holds UiAutomation.
- **Cold-start:** measured separately with daemon + agent stopped before each call (3 trials).
- **Benchmark script:** [`../run_comparison.ps1`](../run_comparison.ps1) (`-Serial`, `-TargetMenu`, `-ResultDir`)

## Summary

| Device | Android / SDK | Resolution | Parity | Visual OLD | Visual NEW | Speedup | Report |
| :--- | :--- | :--- | ---: | ---: | ---: | ---: | :--- |
| LDPlayer (`emulator-5554`) | 9 / 28 | 1600×900 | 17/17 | 7.49 s | **2.02 s** | **3.71x** | [ldplayer/benchmark_report.md](ldplayer/benchmark_report.md) |
| Android Studio AVD Pixel 8 (`emulator-5556`) | 15 / 35 | 1080×2340 | 17/17 | 12.81 s | **2.78 s** | **4.60x** | [avd-pixel8/benchmark_report.md](avd-pixel8/benchmark_report.md) |
| vivo V2502DA (`10AFA20AJT0027X`, USB) | 17 / 37 | 1260×2800 | 16/17* | 16.21 s | **3.87 s** | **4.19x** | [vivo-v2502da/benchmark_report.md](vivo-v2502da/benchmark_report.md) |

\* vivo: `logcat -d -t 5` returned 0 bytes from both stock `adb.exe` and `fast-adb` (empty device log buffer on Android 17); all other 16 parity checks passed. Visual race menu target: LDPlayer `System`, AVD `System`, vivo `Bảo mật` (Vietnamese locale).

## Cold-Start Overhead (fast-adb, cold daemon + agent, 3 trials)

| Call | LDPlayer | AVD Pixel 8 | vivo |
| :--- | ---: | ---: | ---: |
| `shell (echo ok)` (daemon startup) | 197.1 ms | 202.8 ms | 215.7 ms |
| `info` (daemon + agent startup) | 294.5 ms | 368.6 ms | 396.9 ms |
| `ui-tree --format compact` (daemon + agent + first dump) | 301.7 ms | 403.5 ms | 461.8 ms |

## Micro-Benchmark Highlights (Daemon/MCP IPC vs stock `adb.exe`)

| Operation | LDPlayer: `adb` → daemon | AVD Pixel 8: `adb` → daemon | vivo: `adb` → daemon |
| :--- | ---: | ---: | ---: |
| `devices -l` | 23.0 → **0.9 ms** (25.0x) | 25.8 → **1.2 ms** (21.3x) | 23.9 → **1.9 ms** (12.4x) |
| `get-serialno` | 23.8 → **0.4 ms** (54.1x) | 27.0 → **0.5 ms** (50.0x) | 26.6 → **0.5 ms** (49.2x) |
| `shell (echo ok)` | 25.6 → **3.9 ms** (6.6x) | 33.2 → **7.7 ms** (4.3x) | 40.1 → **16.0 ms** (2.5x) |
| `exec-out (id)` | 27.4 → **5.6 ms** (4.9x) | 40.0 → **13.3 ms** (3.0x) | 47.4 → **21.9 ms** (2.2x) |
| `screenshot (PNG full)` — same output | 150.5 → **69.5 ms** (2.2x) | 234.2 → **104.4 ms** (2.2x) | 278.4 → **152.1 ms** (1.8x) |
| `screenshot (JPEG 1024w)` — same output | 178.2 → **45.7 ms** (3.9x) | 334.9 → **60.9 ms** (5.5x) | 408.6 → **69.0 ms** (5.9x) |
| `ui-tree (XML full)` — same output | 1,172.2 → **13.1 ms** (89.6x) | 2,063.2 → **12.7 ms** (163.0x) | 2,123.0 → **9.0 ms** (237.2x) |
| `ui-tree (compact)` — optimized output | 1,172.2 → **12.3 ms** (95.5x) | 2,063.2 → **5.8 ms** (356.3x) | 2,123.0 → **6.2 ms** (340.2x) |
| `input tap (0,0)` | 146.2 → **13.9 ms** (10.6x) | 43.6 → **3.9 ms** (11.1x) | 73.0 → **14.6 ms** (5.0x) |
| `push (5 MB binary)` | 220.4 → **121.2 ms** (1.8x) | 78.7 → **53.8 ms** (1.5x) | 209.3 → **182.0 ms** (1.2x) |
| `pull (5 MB binary)` | 74.7 → **55.1 ms** (1.4x) | 66.3 → **38.7 ms** (1.7x) | 154.4 → **130.8 ms** (1.2x) |
| `push -r (50 files)` | 69.5 → **73.0 ms** (1.0x) | 85.4 → **107.3 ms** (0.8x) | 115.8 → **150.9 ms** (0.8x) |
| `push --sync (50 skip)` | 35.5 → **55.0 ms** (0.7x) | 35.5 → **78.0 ms** (0.5x) | 35.6 → **49.8 ms** (0.7x) |
| `pull -r (50 files)` | 172.6 → **173.3 ms** (1.0x) | 227.0 → **229.6 ms** (1.0x) | 160.8 → **158.4 ms** (1.0x) |

Full 19-operation tables, CLI-spawn column, p95, parity details, and cold-start samples are in each device's `benchmark_report.md` / `benchmark_results.json`.

## Videos

### LDPlayer — 7.49 s vs 2.02 s (3.71x)

<video controls preload="metadata" width="100%" src="ldplayer/comparison_old_vs_new.mp4">
  <a href="ldplayer/comparison_old_vs_new.mp4">Open LDPlayer comparison video</a>
</video>

Raw pair: [workflow_old_adb.mp4](ldplayer/workflow_old_adb.mp4) · [workflow_fast_adb.mp4](ldplayer/workflow_fast_adb.mp4)

### Android Studio AVD Pixel 8 — 12.81 s vs 2.78 s (4.60x)

<video controls preload="metadata" width="100%" src="avd-pixel8/comparison_old_vs_new.mp4">
  <a href="avd-pixel8/comparison_old_vs_new.mp4">Open AVD comparison video</a>
</video>

Raw pair: [workflow_old_adb.mp4](avd-pixel8/workflow_old_adb.mp4) · [workflow_fast_adb.mp4](avd-pixel8/workflow_fast_adb.mp4)

### vivo V2502DA — 16.21 s vs 3.87 s (4.19x)

<video controls preload="metadata" width="100%" src="vivo-v2502da/comparison_old_vs_new.mp4">
  <a href="vivo-v2502da/comparison_old_vs_new.mp4">Open vivo comparison video</a>
</video>

Raw pair: [workflow_old_adb.mp4](vivo-v2502da/workflow_old_adb.mp4) · [workflow_fast_adb.mp4](vivo-v2502da/workflow_fast_adb.mp4)

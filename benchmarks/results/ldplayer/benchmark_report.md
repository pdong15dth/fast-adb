# fast-adb 1:1 Comparison Report (Old `adb.exe` vs New `fast-adb`)

- **Device:** `emulator-5554` (ASUS_AI2401_A, Android 9 / API 28, 1600x900)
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

**OLD - stock `adb.exe` (7.49 s):**

<video controls preload="metadata" width="100%" src="workflow_old_adb.mp4">
  <a href="workflow_old_adb.mp4">Open old video</a>
</video>

**NEW - `fast-adb` (2.02 s, 3.71x):**

<video controls preload="metadata" width="100%" src="workflow_fast_adb.mp4">
  <a href="workflow_fast_adb.mp4">Open new video</a>
</video>

## 1. 1:1 Micro-Benchmark (3 Modes)

| Operation | `adb.exe` avg | `fast-adb` CLI spawn | `fast-adb` Daemon/MCP avg | Daemon p95 | Speedup (Daemon vs adb) | Throughput / Notes |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| `devices -l` | 23.0 ms | 61.5 ms | **0.9 ms** | 1.4 ms | **25.0x** | 341 B -> 659 B |
| `get-state` | 22.2 ms | 15.6 ms | **0.8 ms** | 1.2 ms | **26.8x** | 8 B -> 6 B |
| `get-serialno` | 23.8 ms | 13.4 ms | **0.4 ms** | 0.7 ms | **54.1x** | 15 B -> 13 B |
| `shell (echo ok)` | 25.6 ms | 16.7 ms | **3.9 ms** | 5.4 ms | **6.6x** | 4 B -> 3 B |
| `exec-out (id)` | 27.4 ms | 19.5 ms | **5.6 ms** | 5.9 ms | **4.9x** | 208 B -> 208 B |
| `forward + remove` | 45.0 ms | 30.0 ms | **1.3 ms** | 1.6 ms | **35.4x** | - |
| `reverse + remove` | 47.6 ms | 29.5 ms | **3.1 ms** | 4.8 ms | **15.5x** | - |
| `logcat -d -t 50` | 31.1 ms | 21.4 ms | **8.2 ms** | 9.8 ms | **3.8x** | 6920 B -> 6868 B |
| `screenshot (PNG full)` | 150.5 ms | 67.0 ms | **69.5 ms** | 88.7 ms | **2.2x** | 70591 B -> 63619 B; same output: full PNG |
| `screenshot (JPEG 1024w)` | 178.2 ms | 60.4 ms | **45.7 ms** | 53.5 ms | **3.9x** | 35637 B -> 26020 B; adb: PNG + local resize/JPEG q80; fast: JPEG q80 1024w |
| `ui-tree (XML full)` | 1172.2 ms | 19.4 ms | **13.1 ms** | 15.0 ms | **89.6x** | 17427 B -> 24572 B; same output: full XML; separate phases because stock UiAutomation is exclusive |
| `ui-tree (compact)` | 1172.2 ms | 17.5 ms | **12.3 ms** | 13.2 ms | **95.5x** | 17427 B -> 2499 B; optimized output: fast compact tree vs adb full XML |
| `input keyevent 0` | 126.6 ms | 15.7 ms | **7.0 ms** | 12.0 ms | **18.1x** | - |
| `input tap (0,0)` | 146.2 ms | 19.4 ms | **13.9 ms** | 45.7 ms | **10.6x** | - |
| `push (5 MB binary)` | 220.4 ms | 108.2 ms | **121.2 ms** | 172.4 ms | **1.8x** | adb 22.7 MB/s vs fast 41.3 MB/s |
| `pull (5 MB binary)` | 74.7 ms | 71.7 ms | **55.1 ms** | 61.2 ms | **1.4x** | adb 66.9 MB/s vs fast 90.8 MB/s |
| `push -r (50 files)` | 69.5 ms | 108.6 ms | **73.0 ms** | 81.8 ms | **1.0x** | 204800 B -> 204800 B |
| `push --sync (50 skip)` | 35.5 ms | 76.1 ms | **55.0 ms** | 68.0 ms | **0.7x** | - |
| `pull -r (50 files)` | 172.6 ms | 105.9 ms | **173.3 ms** | 223.0 ms | **1.0x** | 204800 B -> 204800 B |

## 2. Cold-Start Overhead (fast-adb, cold daemon + agent)

| Call | Avg (3 trials) | Samples (ms) |
| :--- | ---: | :--- |
| `shell (echo ok)` (daemon startup) | **197.1 ms** | 199.5, 194.3, 197.4 |
| `info` (daemon + agent startup) | **294.5 ms** | 291.2, 310.9, 281.5 |
| `ui-tree --format compact` (daemon + agent + first dump) | **301.7 ms** | 304.2, 296.4, 304.4 |

## 3. 8-Step Real-World Visual AI Agent Workflow (`android.settings.SETTINGS`)

Old uses full XML + full PNG; new uses compact UI tree + JPEG resize (optimized agent output). Both sides are warmed up before timing.

| Step | `adb.exe` (ms) | `fast-adb` HTTP/Agent (ms) | Speedup |
| :--- | ---: | ---: | ---: |
| 1. Launch Settings | 269.3 | **294.2** | **0.9x** |
| 2. Perceive #1 (UI+Shot) | 1416.8 | **120.3** | **11.8x** |
| 3. Scroll Down | 545.1 | **429.4** | **1.3x** |
| 4. Perceive #2 + Find 'System' | 1344.0 | **103.2** | **13.0x** |
| 5. Tap 'System' | 342.3 | **215.3** | **1.6x** |
| 6. Perceive #3 (Submenu) | 1307.9 | **100.2** | **13.1x** |
| 7. Navigate Back | 336.2 | **213.4** | **1.6x** |
| 8. Scroll Up + Perceive #4 | 1915.4 | **533.2** | **3.6x** |
| **TOTAL (end-to-end)** | **7.49 s** | **2.02 s** | **3.71x** |

## 4. Live 1:1 Feature Parity Smoke Tests

| Command | Status | Detail |
| :--- | :--- | :--- |
| `version` | **PASS** | Android Debug Bridge version 1.0.41 (fast-adb 0.1.0) Pure-Rust ADB + Warm Agent |
| `start-server` | **PASS** | fast-adb daemon running on 127.0.0.1:15037 |
| `devices -l` | **PASS** | emulator-5554          device product:ASUS_AI2401_A model:ASUS_AI2401_A device:star2qltechn transport_id:4 |
| `get-state` | **PASS** | device |
| `get-serialno` | **PASS** | emulator-5554 |
| `get-devpath` | **PASS** | unknown |
| `wait-for-device` | **PASS** | ready |
| `shell (exit code + stdout)` | **PASS** | parity-ok |
| `exec-out` | **PASS** | uid=0(root) gid=0(root) groups=0(root),1004(input),1007(log),1011(adb),1015(sdcard_rw),1028(sdcard_r),3001(net_bt_admin),3002(net_bt),3003(inet),3006(net_bw_stats),3009(readproc),3011(uhid) context=u:r:su:s0 |
| `mdns check` | **PASS** | mdns daemon version [adb discovery 0.0.0] |
| `forward tcp -> localabstract:fast-adb-agent` | **PASS** | tunnel ping OK ({"ok":true,"data":{"pong":true,"version":"2b2314ecc508","pid":13983,"sdk":28,"uia":true}}) |
| `reverse add/list/remove` | **PASS** | added/listed/removed tcp:19334 |
| `push -r / --sync / pull -r (50 files)` | **PASS** | 50 file(s) pushed, 0 skipped (740 bytes in 154.0ms) / sync: 0 file(s) pushed, 50 skipped (0 bytes in 92.8ms) / pull: 50 file(s) pulled (740 bytes in 151.4ms) |
| `logcat -d -t 5` | **PASS** | got 1012 chars |
| `jdwp` | **PASS** | pids_len=132 |
| `keygen` | **PASS** | PEM + .pub verified |
| `uninstall (non-existent error path)` | **PASS** | fast-adb.exe : 
At D:\GitHub\fast-adb\benchmarks\run_comparison.ps1:283 char:13
+     $out = (& $Exe -s $Serial uninstall com.nonexistent.fastadb.test  ...
+             ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
    + CategoryInfo          : NotSpecified: (:String) [], RemoteException
    + FullyQualifiedErrorId : NativeCommandError
 
Exception occurred while executing:
java.lang.IllegalArgumentException: Unknown package: com.nonexistent.fastadb.test
	at com.android.server.pm.Settings.isOrphaned(Settings.java:4289)
	at com.android.server.pm.PackageManagerService.isOrphaned(PackageManagerService.java:21761)
	at com.android.server.pm.PackageManagerService.deletePackageVersioned(PackageManagerService.java:18561)
	at com.android.server.pm.PackageInstallerService.uninstall(PackageInstallerService.java:736)
	at com.android.server.pm.PackageManagerShellCommand.runUninstall(PackageManagerShellCommand.java:1486)
	at com.android.server.pm.PackageManagerShellCommand.onCommand(PackageManagerShellCommand.java:193)
	at android.os.ShellCommand.exec(ShellCommand.java:103)
	at com.android.server.pm.PackageManagerService.onShellCommand(PackageManagerService.java:22012)
	at android.os.Binder.shellCommand(Binder.java:634)
	at android.os.Binder.onTransact(Binder.java:532)
	at android.content.pm.IPackageManager$Stub.onTransact(IPackageManager.java:2821)
	at com.android.server.pm.PackageManagerService.onTransact(PackageManagerService.java:4050)
	at android.os.Binder.execTransact(Binder.java:731) |

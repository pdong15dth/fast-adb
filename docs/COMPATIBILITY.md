# fast-adb Compatibility Matrix

Status as of **v0.1.1**. `adb.exe` reference: Android Debug Bridge 1.0.41 (platform-tools 37.0.0).

## Live-verified

| Area | Commands / flags | Verified on |
| :--- | :--- | :--- |
| Discovery & server | `version`, `devices -l`, `connect`, `disconnect`, `get-state`, `get-serialno`, `get-devpath`, `start-server`, `kill-server`, `mdns check`, `mdns services` | LDPlayer, AVD Pixel 8 (Android 15), vivo V2502DA (Android 17) |
| Shell & exec | `shell`, `exec-out`, `shell_v2` stdout/stderr/exit codes, `logcat -d -t 50` | LDPlayer, AVD, vivo |
| Files & sync | `push`, `pull`, `push --sync`, recursive 50-file dirs, `push -z zstd/brotli/lz4`, `pull -z zstd/brotli/lz4`, `sync -l`/`-n` dry-run with `ANDROID_PRODUCT_OUT` | LDPlayer, AVD, vivo (zstd/brotli/lz4 round-trip on vivo/AVD; LDPlayer falls back cleanly) |
| Forward / reverse | `forward` (incl. `tcp:0`, `--no-rebind`, `--list`, `--remove`, `--remove-all`), `reverse` add/list/remove | LDPlayer |
| UI / input / agent | `info`, `tap`, `double-tap`, `long-press`, `tap-text`, `find`, `swipe`, `text` (Unicode/Vietnamese), `key`, `screenshot` (PNG/JPEG/WebP), `ui-tree` (compact/XML), `act`, `app-launch`, `app-stop` | LDPlayer, AVD, vivo |
| App management | `install`, `install --streaming`, `install --no-streaming`, `install -r -g`, `install-multiple`, `install-multi-package` (AVD Android 15), `uninstall` (incl. failure exit code) | LDPlayer, AVD |
| System | `root`, `unroot`, `tcpip`, `reboot`, `wait-for-device`, `wait-for-any-device`, `wait-for-usb-device`, `wait-for-local-device`, `wait-for-*-recovery/rescue/sideload/bootloader/disconnect` (dispatch verified) | LDPlayer, AVD |
| Maintenance | `bugreport` (bugreportz → plain fallback), `emu` (console auth + command output), `remount`/`disable-verity`/`enable-verity` wire responses | LDPlayer, AVD (locked bootloader returned expected device error) |
| ADB-compatible server | `server nodaemon`, `nodaemon server`, stock `adb -P 5038 devices -l`, `wait-for-device`, `shell` over direct TCP, `features`, `tport`, `--one-device` filter | Stock `adb.exe` client against fast-adb server |
| AI APIs | HTTP `/health`, `/v1/devices`, `/info`, `/ui-tree`, `/screenshot`, `/shell`, `/swipe`, `/tap`, `/key`, `/logcat`, `/stream`; MCP stdio + HTTP (22 tools) | LDPlayer, AVD, vivo |
| Tools | `keygen` (PEM + `.pub`), `jdwp`, `mdns check/services`, `ADB_TRACE` debug logs, `ADB_VENDOR_KEYS` fallback key loading | LDPlayer, AVD, vivo |

## Implemented, unit-tested or hardware-dependent

| Area | Status | Notes |
| :--- | :--- | :--- |
| `sideload` | Unit-tested protocol | Needs device in recovery/sideload mode with a signed OTA package; not live-tested. |
| Direct USB (`nusb` WinUSB) | Enumeration live-verified; claim needs driver | `fast-adb devices --discover` lists USB ADB devices. On Windows the device must use a WinUSB-compatible driver (e.g. Zadig); without it `nusb` claim fails with `error 5`. |
| Wireless debugging `pair` | Crypto round-trip unit-tested | Needs the pairing code shown in Android 11+ Wireless Debugging UI; not live-paired yet. |
| `A_STLS` TLS 1.3 upgrade | Direct TCP live-verified; TLS upgrade unit/code path | Direct TCP transport works live; TLS upgrade path implemented with rustls 1.3. |
| Interactive PTY `shell` | Implemented (`crossterm`) | Interactive terminal session; not exercised by automated tests. |
| `usb` | Implemented | Not run on the physical phone to avoid disrupting adbd; `tcpip`/`root`/`unroot` live-verified. |
| `remount` / verity on unlocked device | Wire protocol live-verified | Locked AVD/LDPlayer returned expected `Device must be bootloader unlocked` / permission errors. |

## Known differences from stock `adb.exe`

- `sync -l` prints JSON transfer stats rather than the stock file list.
- `--fastdeploy` / `--no-fastdeploy` / agent-check flags are accepted for CLI compatibility; streaming `cmd package install` is used instead of adb fastdeploy.
- `kill-server` stops the fast-adb daemon; pass `--adb` to also stop the `:5037` adb server.
- `--exit-on-write-error` is accepted for CLI compatibility.
- Direct USB forwarding requires `tcp:<port>` local specs; other socket types delegate to the `:5037` adb server transport.
- `--one-device` filtering is enforced by `server nodaemon` / `adb-server`; accepted by `start-server` for CLI compatibility.

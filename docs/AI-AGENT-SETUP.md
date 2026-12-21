# AI Agent Quick Setup

Copy one of the prompts below into your AI coding agent (Claude Code, Cursor, Kimi Code, Cline, Codex, ...). The universal prompt installs the latest release and verifies it; the other prompts cover MCP, HTTP API, and CLI-only usage.

## 1. Universal quick setup prompt

```text
Set up fast-adb for Android automation on this Windows machine.

1. Download the latest Windows release from:
   https://github.com/pdong15dth/fast-adb/releases/latest
   Pick `fast-adb-*-windows-x64.zip` and its `.sha256` asset.
2. Verify the SHA256, extract to `C:\Tools\fast-adb` (or keep using
   `target\release\fast-adb.exe` if this repo is already checked out and built).
3. Run `fast-adb.exe version` and `fast-adb.exe devices -l`.
4. Configure MCP in your MCP client config:
   {"mcpServers":{"fast-adb":{"command":"C:\\Tools\\fast-adb\\fast-adb.exe","args":["mcp"]}}}
5. Smoke-test the connected device:
   - `fast-adb.exe -s <serial> info`
   - `fast-adb.exe -s <serial> ui-tree --format compact`
   - `fast-adb.exe -s <serial> screenshot -o screen.jpg --format jpeg --quality 80 --max-width 1024`
6. Report the device serial, model, Android version, and the MCP config path.
   If no device is connected, run `fast-adb.exe devices --discover` and report
   what is available (emulators are auto-discovered; direct USB needs a
   WinUSB-compatible driver on Windows).
```

If you prefer a script, run:

```powershell
powershell -ExecutionPolicy Bypass -File .\examples\agent-quickstart.ps1 -Serial emulator-5554
```

## 2. MCP setup prompt

```text
Enable the fast-adb MCP server for this session.

Use this server config:
{"mcpServers":{"fast-adb":{"command":"fast-adb","args":["mcp"]}}}

If `fast-adb` is not on PATH, point `command` to the extracted
`fast-adb.exe` absolute path (for example `C:\\Tools\\fast-adb\\fast-adb.exe`).

Then list the available tools, call `android_list_devices`, pick the target
serial, and call `android_info` on it. Prefer `android_ui_tree` with
`format: "compact"` for perception and `android_screenshot` with
`format: "jpeg", quality: 80, max_width: 1024` for images.
```

## 3. HTTP API setup prompt

```text
Start the fast-adb HTTP API and use it for Android automation.

1. Run `fast-adb serve --bind 127.0.0.1:8080` in the background.
2. Wait for `GET http://127.0.0.1:8080/health` to return `{"ok":true,...}`.
3. Pick a device from `GET /v1/devices`.
4. Perceive with `GET /v1/devices/<serial>/ui-tree?format=compact` and
   `GET /v1/devices/<serial>/screenshot?format=jpeg&quality=80&max_width=1024`.
5. Act with `POST /v1/devices/<serial>/tap`, `/swipe`, `/text`, `/key`, or batch
   actions through `/act`; run shell commands through `POST /shell`.
6. Use `examples/http-api.sh` or `examples/agent-workflow.ps1` as templates.
```

## 4. CLI-only setup prompt

```text
Use the `fast-adb` CLI for all Android automation instead of stock adb.

Rules:
- Always run `fast-adb devices -l` first and pass `-s <serial>` explicitly.
- Perceive with `fast-adb -s <serial> ui-tree --format compact` first; request
  `--format xml` only when the full XML tree is required.
- For images use `screenshot -o <file> --format jpeg --quality 80 --max-width 1024`;
  use `--format png --max-width 0` only when full PNG is required.
- Act with `tap-text`, `find`, `tap`, `swipe`, `text`, `key`, or batch actions
  with `act`; verify each action with a fresh compact `ui-tree`.
- Use `push`/`pull` with `-z zstd` when the device supports it; fast-adb falls
  back automatically on older devices.
- Use `fast-adb -P 5038 server nodaemon` if a tool needs a standard ADB
  smart-socket server instead of the CLI.
- Before running `reboot`, `root`, `unroot`, `remount`, `disable-verity`,
  `enable-verity`, `tcpip`, `sideload`, or `uninstall` on a physical phone,
  ask for explicit confirmation. Use an emulator for destructive tests.
- If a command fails, report the exact command and error; fall back to stock
  `adb` only when needed.
```

## 5. Minimal one-line prompt

```text
Use fast-adb for Android automation: run `fast-adb devices -l`, pick a serial, perceive with `fast-adb -s <serial> ui-tree --format compact` + `screenshot --format jpeg --quality 80 --max-width 1024`, act with `tap-text`/`tap`/`swipe`/`text`/`key`, and prefer the MCP server (`fast-adb mcp`) or HTTP API (`fast-adb serve --bind 127.0.0.1:8080`) when available. Ask before destructive commands on physical devices.
```

## Notes for agents

- **Warm agent:** the first fast-adb command on a device deploys and starts the embedded DEX via `app_process` (no root). Cold-start is ~300–460 ms; later calls use the warm agent.
- **UiAutomation exclusivity:** stock `adb shell uiautomator dump` cannot run while the warm agent holds UiAutomation. Stop fast-adb (`fast-adb daemon stop` + `adb shell pkill -f com.fastadb.agent.Main`) before using stock uiautomator.
- **MCP tools (22):** `android_list_devices`, `android_connect`, `android_info`, `android_screenshot`, `android_ui_tree`, `android_find`, `android_tap`, `android_swipe`, `android_type_text`, `android_press_key`, `android_act`, `android_shell`, `android_push`, `android_pull`, `android_app_launch`, `android_uninstall`, `android_forward`, `android_reverse`, `android_logcat`, `android_reboot`, `android_wait_for`, `android_mdns_services`.
- **HTTP routes:** `GET /health`, `GET /v1/devices`, `GET /v1/devices/{serial}/info|screenshot|ui-tree|logcat|stream`, `POST /v1/devices/{serial}/shell|tap|swipe|text|key|find|act|forward|reverse|reboot|app/launch|app/uninstall`, `POST /mcp`.
- **Direct USB on Windows:** devices are enumerated automatically, but claiming the USB interface requires a WinUSB-compatible driver (e.g. Zadig). Without it, use the ADB server transport (`adb` server on `:5037`).

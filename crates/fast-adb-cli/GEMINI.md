# crates/fast-adb-cli/
> L2 | Parent: ../../GEMINI.md
Member list
Cargo.toml: Binary crate manifest building `target/release/fast-adb.exe` with `fast-adb-protocol`, `fast-adb-core`, `fast-adb-daemon`, and `crossterm`.
src/commands.rs: Complete `clap` CLI definition covering all global stock `adb` flags (`-s`, `-d`, `-e`, `-t`, `-H`, `-P`, `-L`, `-a`), every stock `adb` 1.0.41 subcommand, and all `fast-adb` AI Agent commands.
src/agent_cmds.rs: Selector resolution helpers (`-s`/`-d`/`-e`/`-t`) and AI Agent subcommand dispatcher (`info`, `tap`, `double-tap`, `long-press`, `tap-text`, `find`, `swipe`, `text`, `key`, `screenshot`, `ui-tree`, `act`, `app-launch`, `app-stop`).
src/interactive.rs: Interactive PTY `shell` (`crossterm` raw mode + `shell_v2` resize), live streaming `logcat` / `jdwp`, `bugreport`, `sideload`, and local `keygen`.
src/daemon_client.rs: Persistent local TCP IPC client with Win32 `CreateProcessW(..., bInheritHandles=0)` background daemon auto-spawner.
src/bench.rs: Comprehensive 1:1 comparison suite measuring stock `adb.exe`, `fast-adb` CLI spawn, and hot `fast-adb` Daemon/MCP IPC across 18 operations including `devices -l`, `get-state`, `get-serialno`, `shell`, `exec-out`, `forward`, `reverse`, `logcat`, 5 MB `push`/`pull`, 50-file recursive `push`/`--sync`/`pull`, `screenshot`, `ui-tree`, `keyevent 0`, and `tap`.
src/main.rs: Slim CLI entrypoint dispatching core ADB commands and server modes (`daemon`, `mcp`, `serve`, `adb-server`, `bench`), delegating AI commands to `agent_cmds`.
[PROTOCOL]: Update this header on change, then check GEMINI.md

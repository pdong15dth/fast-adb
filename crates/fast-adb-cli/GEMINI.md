# crates/fast-adb-cli/
> L2 | Parent: ../../GEMINI.md
Member list
Cargo.toml: Binary crate manifest building `target/release/fast-adb.exe` with `fast-adb-protocol`, `fast-adb-core`, `fast-adb-daemon`, and `crossterm`.
src/commands.rs: Complete `clap` CLI definition covering all global stock `adb` flags (`-s`, `-d`, `-e`, `-t`, `-H`, `-P`, `-L`, `-a`, `--one-device`, `--exit-on-write-error`), every stock `adb` 1.0.41 subcommand (incl. full `wait-for-*` variants, hidden `server nodaemon`/`nodaemon server`, install/sync flags), and all `fast-adb` AI Agent commands.
src/agent_cmds.rs: Selector resolution helpers (`-s`/`-d`/`-e`/`-t`) and AI Agent subcommand dispatcher (`info`, `tap`, `double-tap`, `long-press`, `tap-text`, `find`, `swipe`, `text`, `key`, `screenshot`, `ui-tree`, `act`, `app-launch`, `app-stop`).
src/interactive.rs: Interactive PTY `shell` (`crossterm` raw mode + `shell_v2` resize), live streaming `logcat` / `jdwp`, `bugreport`, `sideload`, and local `keygen`.
src/daemon_client.rs: Persistent local TCP IPC client with Win32 `CreateProcessW(..., bInheritHandles=0)` background daemon auto-spawner.
src/bench.rs: Fair 1:1 comparison suite measuring stock `adb.exe`, `fast-adb` CLI spawn, and hot `fast-adb` Daemon/MCP IPC across 19 operations with old/new interleaved per iteration, same-output screenshot/UI-tree rows, screen reset, and `same_output`/`interleaved`/`note` metadata.
src/main.rs: Slim CLI entrypoint dispatching core ADB commands and server modes (`daemon`, `mcp`, `serve`, `adb-server`, `bench`), delegating AI commands to `agent_cmds`.
[PROTOCOL]: Update this header on change, then check GEMINI.md

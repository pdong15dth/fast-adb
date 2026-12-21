# fast-adb - High-speed pure-Rust ADB stack and on-device warm agent for AI agents

Rust (edition 2024) + Tokio + Axum + pure-Rust RSA/SHA + Android Java DEX (`app_process`, API 26+)

<directory>
device-agent/ - Android on-device warm helper compiled to `fast-adb-agent.dex` (0 subdirectories; source tree `src/com/fastadb/agent/`)
crates/fast-adb-protocol/ - Pure-Rust ADB wire protocol crate (smart-socket, transport packet, RSA auth, sync, shell_v2)
crates/fast-adb-core/ - Multi-transport engine, Windows emulator auto-discovery, warm agent client, fallbacks, and device pool (embeds `assets/fast-adb-agent.dex`)
crates/fast-adb-daemon/ - Persistent local IPC daemon, pure-Rust ADB-compatible smart-socket server, HTTP/WebSocket API, and MCP JSON-RPC 2.0 server
crates/fast-adb-cli/ - `fast-adb` CLI binary, daemon auto-launcher, and stock `adb.exe` vs `fast-adb` benchmark runner
benchmarks/ - Reproducible comparison script (`run_comparison.ps1`), JSON/Markdown reports, side-by-side proof video (`comparison_old_vs_new.mp4`), raw old/new video pair (`workflow_old_adb.mp4`, `workflow_fast_adb.mp4`), and per-device fair results (`results/`)
docs/ - Architecture (`ARCHITECTURE.md`), compatibility matrix (`COMPATIBILITY.md`), AI agent quick setup prompts (`AI-AGENT-SETUP.md`), banner SVG and demo GIFs (`assets/`)
examples/ - MCP config (`mcp-config.json`), agent bootstrap (`agent-quickstart.ps1`), HTTP API script (`http-api.sh`) and PowerShell agent workflow (`agent-workflow.ps1`)
.github/workflows/ - CI (`ci.yml`) and tagged GitHub Release (`release.yml`) pipelines
LICENSE - MIT license
</directory>

<config>
README.md - GitHub landing page: badges, banner, demo GIFs, quick start, CLI/API examples, architecture, fair benchmark results, compatibility summary
Cargo.toml - Cargo workspace definition (v0.1.1), shared pure-Rust dependency pins (incl. zstd), and release LTO profile
.gitignore - Excludes `/target`, `device-agent/build/`, logs, and temporary media files
README.md - Architecture guide, build/run commands, MCP/HTTP/WS usage, and verified emulator benchmark results
</config>

[PROTOCOL]: Update this header on change, then check GEMINI.md

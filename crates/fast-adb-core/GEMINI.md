# crates/fast-adb-core/
> L2 | Parent: ../../GEMINI.md
Member list
Cargo.toml: Crate manifest depending on `fast-adb-protocol`, `nusb`, `mdns-sd`, `tokio-rustls`, `rustls`, `tokio`, `serde`, `sha2`, and pure-Rust `image` codec.
assets/fast-adb-agent.dex: Compiled Android on-device warm agent bytecode embedded via `include_bytes!`.
src/error.rs: `CoreError` enum covering protocol, I/O, discovery, agent, timeout, and argument failures.
src/types.rs: Shared domain DTOs (`TransportMode`, `TransportKind`, `EmulatorKind`, `DeviceSelector`, `DiscoveredDevice`, `DeviceInfo`, screenshot/UI/action/shell types).
src/transport/mod.rs: `AdbStream` supertrait and `DeviceTransport` async trait abstracting transport multiplexing, reverse registries, and device `features()` (banner parser for direct transports).
src/transport/mux.rs: Shared multiplexed `adbd` packet engine (`AdbPacketMux`, `MuxAdbStream`, `ReverseTargetRegistry`) supporting `A_CNXN`, `A_AUTH`, `A_STLS` upgrade, and device-initiated `A_OPEN` for reverse forwarding.
src/transport/adb_server.rs: Zero-subprocess TCP client and transport bound to `:5037`, supporting full host commands (`devices-l`, `pair`, `mdns`, `forward`, `reconnect`, `wait-for`, `get-state`, `get-serialno`, `get-devpath`, `features`, `attach`, `detach`).
src/transport/direct_tcp.rs: Standalone multiplexed `adbd` TCP transport built on `AdbPacketMux` with `TCP_NODELAY` and TLS 1.3 `A_STLS` upgrade support.
src/transport/usb.rs: Pure-Rust direct USB transport using `nusb 0.2` (WinUSB bulk IN/OUT aligned to `max_packet_size`, ZLP handling, interface discovery, attach/detach registry).
src/discovery.rs: Parallel Windows emulator auto-discovery (BlueStacks 5 config, AVD/LDPlayer, MuMu 12/6, NoxPlayer, MEmu), merged with `:5037` and direct `nusb` USB devices.
src/mdns.rs: Pure-Rust mDNS browser (`mdns-sd`) discovering `_adb-tls-connect._tcp`, `_adb-tls-pairing._tcp`, and `_adb._tcp`.
src/forward.rs: `ForwardManager` (`forward` TCP listeners for direct transports + `:5037` delegation) and `reverse` forwarding helpers.
src/file_sync.rs: Single/multi/recursive `push` (`--sync`, `-n`, Zstd/LZ4/Brotli negotiated from device features with v1 fallback), `pull` (`-a`, `LIST`/`DENT`, compression), and `$ANDROID_PRODUCT_OUT` `sync` (product_out forwarded via daemon IPC).
src/app_mgmt.rs: Streaming APK `install` (flags `-r -t -d -g -l -s --instant --abi --streaming --no-streaming` + fastdeploy compat), `install-multiple`, atomic `install-multi-package`, `uninstall [-k]`, normalized failure exit codes.
src/system.rs: `reboot`, `root`, `unroot`, `tcpip`, `usb`, `remount`, `disable-verity`/`enable-verity`, `jdwp`, `bugreport`, `sideload`, `emu` (console auth sequence), `get-state`/`get-serialno`/`get-devpath`; restart commands tolerate adbd disconnect.
src/agent_protocol.rs: Async binary-framed JSON RPC codec matching `device-agent/Protocol.java`.
src/warm_agent.rs: Embedded DEX version manager, size-checked `sync_send`, `app_process` launcher, and persistent `localabstract:fast-adb-agent` session with auto-reconnect.
src/fallback.rs: Pure-Rust fallback operations including raw `exec:screencap` capture + desktop JPEG/WebP/PNG encoding and shell input/UI dump.
src/device.rs: High-level `Device` facade combining transport, warm agent, and fallbacks into unified async automation methods.
src/pool.rs: Thread-safe `DevicePool` caching `Arc<Device>` instances, owning `ForwardManager`, resolving `DeviceSelector` (`-s`/`-d`/`-e`/`-t`), and `wait_for_device`.
src/lib.rs: Crate root re-exporting core engine APIs and running unit tests.
[PROTOCOL]: Update this header on change, then check GEMINI.md

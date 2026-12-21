# crates/fast-adb-protocol/
> L2 | Parent: ../../GEMINI.md
Member list
Cargo.toml: Crate manifest pinning pure-Rust async I/O, RSA/SHA, LZ4/Brotli/Zstd, rustls/rcgen, SPAKE2, HKDF, and AES-GCM dependencies.
src/error.rs: `ProtocolError` enum covering I/O, framing, checksum/magic mismatch, auth, pairing/TLS, sync, sideload, and UTF-8 errors.
src/smart_socket.rs: ADB smart-socket codec (`{:04x}{cmd}`, `OKAY`/`FAIL` status parser, hex length-prefixed payload helpers).
src/transport_packet.rs: `adbd` 24-byte LE packet codec (`A_CNXN`, `A_OPEN`, `A_OKAY`, `A_CLSE`, `A_WRTE`, `A_AUTH`, `A_SYNC`, `A_STLS`), wrapping-sum checksum, and full feature banner.
src/auth.rs: `AdbKeyPair` loader/generator/saver (`~/.android/adbkey`, fallback to `ADB_VENDOR_KEYS` files/dirs), prehashed SHA-1 PKCS#1 v1.5 signing, Android 524-byte `RSAPublicKey` encoder, and self-signed TLS 1.3 X.509 identity generator (`rcgen`).
src/sync.rs: Async ADB `sync:` protocol client supporting v1 (`STAT`/`SEND`/`RECV`/`QUIT`) and v2 (`STA2`/`LIST`/`DENT`/`SND2`/`RCV2` per AOSP framing) with LZ4/Brotli/Zstd compression, dry-run flags, and v1 fallback.
src/shell_v2.rs: Async ADB `shell_v2` framing helpers (`encode_shell_v2_packet`, `encode_window_size`, `read_shell_v2_packet`, `read_shell_v2_output`).
src/pairing.rs: Android 11+ Wireless Debugging pairing protocol (`TLS 1.3` + `export_keying_material` + `SPAKE2` Ed25519 + `HKDF-SHA256` + `AES-128-GCM` 8192-byte `PeerInfo`) plus reusable `NoVerifyServerCert` helper.
src/sideload.rs: Streaming OTA `sideload-host` block-request protocol handler (`00000000`, `DONEDONE`, `FAILFAIL`).
src/lib.rs: Crate root re-exporting all protocol modules and hosting comprehensive unit tests.
[PROTOCOL]: Update this header on change, then check GEMINI.md

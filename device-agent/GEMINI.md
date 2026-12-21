# device-agent/
> L2 | Parent: ../GEMINI.md
Member list
build.ps1: PowerShell build script detecting JBR/JDK + Android SDK (`d8.bat`), compiling Java 8 bytecode to `classes.dex`, and copying it to `crates/fast-adb-core/assets/fast-adb-agent.dex`.
src/com/fastadb/agent/Protocol.java: Binary-framed JSON RPC codec (`[4B BE headerLen][UTF-8 JSON][4B BE payloadLen][raw bytes]`) with 4 MiB / 64 MiB bounds.
src/com/fastadb/agent/UiAutomatorBridge.java: Hidden API exemption, dedicated `HandlerThread` `Looper`, `UiAutomation` reflection connector, and display dimension reader.
src/com/fastadb/agent/InputController.java: Direct input injector (`InputManagerGlobal`/`InputManager`/`UiAutomation`), supporting tap, double-tap, long-press, swipe, key events, and Unicode text via accessibility/KeyCharacterMap/clipboard paste.
src/com/fastadb/agent/ScreenCapture.java: In-memory screen capture (`UiAutomation.takeScreenshot()` + `SurfaceControl` fallback), optional proportional resize, and JPEG/WebP/PNG/raw RGBA encoding.
src/com/fastadb/agent/UiTreeDumper.java: Interactive window accessibility tree dumper (`compact`/`json`/`xml`), query matcher, and cached `ref` coordinate table for fast `tap_element`.
src/com/fastadb/agent/Main.java: `app_process` entrypoint serving multi-client `LocalServerSocket` requests (`ping`, `info`, input, capture, UI tree, `find`, `tap_element`, batched `act`, `shell`, `shutdown`).
[PROTOCOL]: Update this header on change, then check GEMINI.md

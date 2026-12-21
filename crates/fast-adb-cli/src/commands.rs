/**
 * [INPUT]: depends on clap::{Parser, Subcommand}, fast_adb_daemon::DEFAULT_DAEMON_PORT, std::net::SocketAddr, std::path::PathBuf
 * [OUTPUT]: provides Cli, Commands, DaemonAction, ForwardAction, ReverseAction, MdnsAction covering 100% stock adb 1.0.41 + fast-adb AI Agent subcommands
 * [POS]: CLI schema module within fast-adb-cli; parsed by src/main.rs
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use fast_adb_daemon::DEFAULT_DAEMON_PORT;

#[derive(Parser)]
#[command(
    name = "fast-adb",
    version,
    about = "100% ADB-compatible pure-Rust stack + on-device warm agent for AI agents"
)]
pub struct Cli {
    /// Target device serial (overrides $ANDROID_SERIAL)
    #[arg(short = 's', long, global = true, env = "ANDROID_SERIAL")]
    pub serial: Option<String>,

    /// Use USB device (error if multiple USB devices connected)
    #[arg(short = 'd')]
    pub usb_only: bool,

    /// Use TCP/IP or emulator device
    #[arg(short = 'e')]
    pub emulator_only: bool,

    /// Use device with given transport id
    #[arg(short = 't')]
    pub transport_id: Option<u32>,

    /// Name of ADB server host [default: 127.0.0.1]
    #[arg(short = 'H')]
    pub adb_host: Option<String>,

    /// Port of ADB server [default: 5037]
    #[arg(short = 'P')]
    pub adb_port: Option<u16>,

    /// Listen on given socket spec for ADB server (e.g. tcp:localhost:5037)
    #[arg(short = 'L')]
    pub adb_socket: Option<String>,

    /// Listen on all network interfaces (for adb-server)
    #[arg(short = 'a')]
    pub listen_all: bool,

    /// Limit server to one USB device (only with start-server / server nodaemon)
    #[arg(long = "one-device")]
    pub one_device: Option<String>,

    /// Exit if stdout is closed (ADB compatibility flag)
    #[arg(long = "exit-on-write-error")]
    pub exit_on_write_error: bool,

    /// Background daemon TCP port
    #[arg(long, global = true, default_value_t = DEFAULT_DAEMON_PORT, env = "FAST_ADB_PORT")]
    pub port: u16,

    /// Transport mode: auto | direct | adb-server
    #[arg(long, global = true, default_value = "auto")]
    pub transport: String,

    /// Existing ADB server address (overrides -H/-P/-L)
    #[arg(long, global = true)]
    pub adb_server: Option<String>,

    /// Disable on-device warm agent and use pure-Rust/shell fallbacks
    #[arg(long, global = true)]
    pub no_agent: bool,

    /// Enable verbose tracing to stderr
    #[arg(short = 'v', long, global = true)]
    pub verbose: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    // --- General ADB commands ---
    /// Show version number (ADB-compatible)
    Version,
    /// Internal ADB compatibility: `adb server nodaemon`
    #[command(hide = true)]
    Server {
        #[command(subcommand)]
        action: ServerAction,
    },
    /// Internal ADB compatibility: `adb nodaemon server`
    #[command(hide = true)]
    Nodaemon {
        #[command(subcommand)]
        action: NodaemonAction,
    },
    /// List connected devices (optionally auto-discover emulators & USB)
    Devices {
        /// Long output with product/model/device/transport_id
        #[arg(short = 'l', long)]
        long: bool,
        /// Run parallel emulator & direct USB discovery
        #[arg(long)]
        discover: bool,
        #[arg(long)]
        json: bool,
    },
    /// Connect to a TCP/emulator endpoint (default port 5555)
    Connect { addr: String },
    /// Disconnect a TCP/emulator endpoint (or all if omitted)
    Disconnect { addr: Option<String> },
    /// Pair with an Android 11+ wireless debugging device via TLS 1.3 + SPAKE2
    Pair { addr: String, code: String },
    /// Forward host socket to device socket
    Forward {
        #[arg(long)]
        list: bool,
        #[arg(long)]
        no_rebind: bool,
        #[arg(long)]
        remove: Option<String>,
        #[arg(long)]
        remove_all: bool,
        /// Local spec (e.g. tcp:9000 or tcp:0)
        local: Option<String>,
        /// Remote spec (e.g. tcp:8080 or localabstract:foo)
        remote: Option<String>,
    },
    /// Reverse forward device socket to host socket
    Reverse {
        #[arg(long)]
        list: bool,
        #[arg(long)]
        no_rebind: bool,
        #[arg(long)]
        remove: Option<String>,
        #[arg(long)]
        remove_all: bool,
        /// Remote spec (e.g. tcp:8080 or tcp:0)
        remote: Option<String>,
        /// Local spec (e.g. tcp:9000)
        local: Option<String>,
    },
    /// mDNS wireless debugging discovery
    Mdns {
        #[command(subcommand)]
        action: MdnsAction,
    },
    // --- File transfer ---
    /// Push local files/directories to device
    Push {
        #[arg(long)]
        sync: bool,
        #[arg(short = 'n', long)]
        dry_run: bool,
        #[arg(short = 'q', long)]
        quiet: bool,
        #[arg(short = 'z', default_value = "")]
        compress: String,
        #[arg(short = 'Z', long)]
        no_compress: bool,
        /// Local source path(s) followed by remote destination
        #[arg(required = true, num_args = 2..)]
        paths: Vec<String>,
    },
    /// Pull remote files/directories from device
    Pull {
        #[arg(short = 'a', long)]
        preserve: bool,
        #[arg(short = 'q', long)]
        quiet: bool,
        #[arg(short = 'z', default_value = "")]
        compress: String,
        #[arg(short = 'Z', long)]
        no_compress: bool,
        /// Remote source path(s) followed by local destination
        #[arg(required = true, num_args = 2..)]
        paths: Vec<String>,
    },
    /// Sync $ANDROID_PRODUCT_OUT build directory to device
    Sync {
        #[arg(short = 'l', long)]
        list_only: bool,
        #[arg(short = 'n', long)]
        dry_run: bool,
        #[arg(short = 'z', default_value = "")]
        compress: String,
        #[arg(short = 'Z', long)]
        no_compress: bool,
        #[arg(default_value = "all")]
        partition: String,
    },
    // --- Shell & logs ---
    /// Run remote shell command via shell_v2 (interactive PTY if no command given)
    Shell {
        #[arg(short = 'T')]
        disable_pty: bool,
        #[arg(short = 't')]
        force_pty: bool,
        #[arg(short = 'n')]
        no_stdin: bool,
        #[arg(short = 'x')]
        no_exit_code: bool,
        #[arg(short = 'e')]
        escape: Option<String>,
        #[arg(trailing_var_arg = true)]
        args: Vec<String>,
    },
    /// Execute command and stream raw stdout bytes directly
    ExecOut {
        #[arg(trailing_var_arg = true, required = true)]
        args: Vec<String>,
    },
    /// Stream or dump device logcat
    Logcat {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// List PIDs of processes hosting a JDWP transport
    Jdwp {
        #[arg(long, default_value_t = 350)]
        timeout_ms: u64,
    },
    /// Capture device bugreport (bugreportz zip or plain text fallback)
    Bugreport {
        #[arg(default_value = "bugreport.zip")]
        output: PathBuf,
    },
    /// Run emulator console command
    Emu {
        #[arg(trailing_var_arg = true, required = true)]
        args: Vec<String>,
    },
    // --- App installation ---
    /// Install a single APK (streaming install with fallback)
    Install {
        #[command(flatten)]
        flags: InstallFlags,
        apk: PathBuf,
    },
    /// Install multiple split APKs for a single package
    InstallMultiple {
        #[command(flatten)]
        flags: InstallFlags,
        #[arg(short = 'p')]
        partial: bool,
        #[arg(required = true)]
        apks: Vec<PathBuf>,
    },
    /// Atomically install multiple packages
    InstallMultiPackage {
        #[command(flatten)]
        flags: InstallFlags,
        #[arg(required = true)]
        apks: Vec<PathBuf>,
    },
    /// Uninstall an app package
    Uninstall {
        #[arg(short = 'k')]
        keep_data: bool,
        package: String,
    },
    // --- Security / scripting / maintenance ---
    /// Disable dm-verity checking
    DisableVerity,
    /// Re-enable dm-verity checking
    EnableVerity,
    /// Generate ADB RSA-2048 keypair (`<file>` and `<file>.pub`)
    Keygen { file: PathBuf },
    /// Print device state (offline | bootloader | device)
    GetState,
    /// Print device serial number
    GetSerialno,
    /// Print device transport path
    GetDevpath,
    /// Wait for device state (any transport)
    WaitForDevice {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for device state (any transport)
    WaitForAnyDevice {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for USB device
    WaitForUsbDevice {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for local/emulator/TCP device
    WaitForLocalDevice {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for recovery mode
    WaitForRecovery {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for recovery mode (any transport)
    WaitForAnyRecovery {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for USB recovery mode
    WaitForUsbRecovery {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for local/emulator recovery mode
    WaitForLocalRecovery {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for rescue mode
    WaitForRescue {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for rescue mode (any transport)
    WaitForAnyRescue {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for USB rescue mode
    WaitForUsbRescue {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for local/emulator rescue mode
    WaitForLocalRescue {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for sideload mode
    WaitForSideload {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for sideload mode (any transport)
    WaitForAnySideload {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for USB sideload mode
    WaitForUsbSideload {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for local/emulator sideload mode
    WaitForLocalSideload {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for bootloader mode
    WaitForBootloader {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for bootloader mode (any transport)
    WaitForAnyBootloader {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for USB bootloader mode
    WaitForUsbBootloader {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for local/emulator bootloader mode
    WaitForLocalBootloader {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for device disconnect
    WaitForDisconnect {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for device disconnect (any transport)
    WaitForAnyDisconnect {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for USB device disconnect
    WaitForUsbDisconnect {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Wait for local/emulator device disconnect
    WaitForLocalDisconnect {
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
    },
    /// Remount partitions read-write
    Remount {
        #[arg(short = 'R')]
        auto_reboot: bool,
    },
    /// Reboot device (default, bootloader, recovery, sideload, sideload-auto-reboot)
    Reboot {
        #[arg(default_value = "")]
        target: String,
    },
    /// Sideload an OTA zip package
    Sideload { ota: PathBuf },
    /// Restart adbd with root permissions
    Root,
    /// Restart adbd without root permissions
    Unroot,
    /// Restart adbd listening on USB
    Usb,
    /// Restart adbd listening on TCP port
    Tcpip {
        #[arg(value_name = "PORT")]
        tcp_port: u16
    },
    /// Ensure fast-adb daemon is running
    StartServer,
    /// Stop fast-adb daemon (and optionally :5037 server with --adb)
    KillServer {
        #[arg(long)]
        adb: bool,
    },
    /// Force reconnect (default, device, offline)
    Reconnect {
        #[arg(default_value = "host")]
        scope: String,
    },
    /// Re-attach a detached USB device
    Attach,
    /// Detach a USB device so other processes can use it
    Detach,
    // --- fast-adb AI Agent commands ---
    /// Print device model, SDK, resolution, and warm agent status
    Info,
    /// Tap screen coordinates
    Tap {
        x: f64,
        y: f64,
        #[arg(long, default_value_t = 0)]
        duration_ms: u64,
    },
    /// Double-tap screen coordinates
    DoubleTap {
        x: f64,
        y: f64,
        #[arg(long, default_value_t = 80)]
        interval_ms: u64,
    },
    /// Long-press screen coordinates
    LongPress {
        x: f64,
        y: f64,
        #[arg(long, default_value_t = 600)]
        duration_ms: u64,
    },
    /// Tap an element by text, description, resource_id, or ref
    TapText {
        #[arg(default_value = "")]
        query: String,
        #[arg(long)]
        contains: bool,
        #[arg(long)]
        desc: Option<String>,
        #[arg(long)]
        resource_id: Option<String>,
        #[arg(long)]
        ref_id: Option<u32>,
    },
    /// Find UI elements matching query
    Find {
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        text_contains: Option<String>,
        #[arg(long)]
        desc: Option<String>,
        #[arg(long)]
        resource_id: Option<String>,
        #[arg(long)]
        class_name: Option<String>,
        #[arg(long)]
        ref_id: Option<u32>,
    },
    /// Swipe from (x1, y1) to (x2, y2)
    Swipe {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        #[arg(long, default_value_t = 250)]
        duration_ms: u64,
        #[arg(long, default_value_t = 0)]
        steps: u32,
    },
    /// Type text (supports Unicode/Vietnamese)
    Text {
        text: String,
        #[arg(long)]
        clear: bool,
    },
    /// Send a named key (home, back, enter, ...) or numeric keycode
    Key {
        key: String,
        #[arg(long)]
        long_press: bool,
    },
    /// Capture a screenshot via warm on-device agent
    Screenshot {
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value = "jpeg")]
        format: String,
        #[arg(long, default_value_t = 80)]
        quality: u8,
        #[arg(long, default_value_t = 0)]
        max_width: u32,
    },
    /// Dump UI accessibility tree
    UiTree {
        #[arg(long, default_value = "compact")]
        format: String,
        #[arg(long, default_value_t = true)]
        compact: bool,
        #[arg(long)]
        interactive_only: bool,
    },
    /// Execute a JSON array of actions in a single round-trip
    Act {
        actions_json: String,
        #[arg(short, long)]
        output_screenshot: Option<PathBuf>,
    },
    /// Launch an Android app by package name
    AppLaunch { package: String },
    /// Force-stop an Android app by package name
    AppStop { package: String },
    /// Manage the persistent background daemon
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// Run MCP JSON-RPC 2.0 server (stdio by default, or HTTP with --http)
    Mcp {
        #[arg(long)]
        http: Option<SocketAddr>,
    },
    /// Run HTTP + WebSocket API server (also serves POST /mcp)
    Serve {
        #[arg(long, default_value = "127.0.0.1:8080")]
        bind: SocketAddr,
    },
    /// Run pure-Rust ADB-compatible smart-socket server
    AdbServer {
        #[arg(long, default_value = "127.0.0.1:5038")]
        bind: SocketAddr,
    },
    /// Run 1:1 benchmark comparing stock adb.exe against fast-adb (Daemon/MCP IPC and CLI spawn)
    Bench {
        #[arg(long, default_value_t = 5)]
        iterations: usize,
        #[arg(long)]
        include_input: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        include_cli_spawn: bool,
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        include_transfer: bool,
        #[arg(long)]
        json_out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum MdnsAction {
    /// Check if mDNS discovery is available
    Check,
    /// List discovered wireless debugging ADB services
    Services {
        #[arg(long, default_value_t = 800)]
        timeout_ms: u64,
    },
}

#[derive(Subcommand)]
pub enum ServerAction {
    Nodaemon,
}

#[derive(Subcommand)]
pub enum NodaemonAction {
    Server,
}

#[derive(Args, Clone, Debug, Default)]
pub struct InstallFlags {
    /// Replace existing application
    #[arg(short = 'r')]
    pub replace: bool,
    /// Allow test packages
    #[arg(short = 't')]
    pub allow_test: bool,
    /// Allow version code downgrade
    #[arg(short = 'd')]
    pub downgrade: bool,
    /// Grant all runtime permissions
    #[arg(short = 'g')]
    pub grant_perms: bool,
    /// Forward lock the application
    #[arg(short = 'l')]
    pub forward_lock: bool,
    /// Install on sdcard
    #[arg(short = 's')]
    pub sdcard: bool,
    /// Install as an ephemeral instant app
    #[arg(long)]
    pub instant: bool,
    /// Override platform's default ABI
    #[arg(long)]
    pub abi: Option<String>,
    /// Force streaming APK directly into Package Manager
    #[arg(long)]
    pub streaming: bool,
    /// Always push APK and invoke Package Manager separately
    #[arg(long)]
    pub no_streaming: bool,
    /// Use fast deploy (accepted for adb compatibility)
    #[arg(long)]
    pub fastdeploy: bool,
    /// Disable fast deploy
    #[arg(long)]
    pub no_fastdeploy: bool,
    /// Force update of deployment agent
    #[arg(long)]
    pub force_agent: bool,
    /// Update deployment agent when local version is newer
    #[arg(long)]
    pub date_check_agent: bool,
    /// Update deployment agent when local version differs
    #[arg(long)]
    pub version_check_agent: bool,
}

#[derive(Subcommand)]
pub enum DaemonAction {
    Start,
    Stop,
    Status,
    Run,
}

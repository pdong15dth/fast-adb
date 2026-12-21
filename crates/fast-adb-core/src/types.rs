/**
 * [INPUT]: depends on serde::{Deserialize, Serialize}, serde_json::Value
 * [OUTPUT]: provides TransportMode, TransportKind, EmulatorKind, DeviceInfo, ScreenshotOptions/Result, UiTreeOptions/Result, ElementQuery, AgentAction, ActResult, ShellResult
 * [POS]: shared contract types within fast-adb-core; serialized across IPC, HTTP/WS, MCP, and CLI
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportMode {
    #[default]
    Auto,
    Direct,
    AdbServer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    DirectTcp,
    AdbServer,
    Usb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorKind {
    Avd,
    BlueStacks,
    LdPlayer,
    MuMu,
    Nox,
    Memu,
    TcpDevice,
    UsbDevice,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub serial: String,
    pub state: String,
    pub endpoint: Option<String>,
    pub emulator_kind: EmulatorKind,
    pub via_adb_server: bool,
    pub direct_reachable: bool,
    pub model: Option<String>,
    pub product: Option<String>,
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devpath: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeviceSelector {
    #[default]
    Default,
    Serial(String),
    UsbOnly,
    EmulatorOnly,
    TransportId(u32),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub serial: String,
    pub state: String,
    pub transport_kind: TransportKind,
    pub emulator_kind: EmulatorKind,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub product: Option<String>,
    pub device: Option<String>,
    pub android_version: Option<String>,
    pub sdk_int: Option<u32>,
    pub screen_width: Option<u32>,
    pub screen_height: Option<u32>,
    pub rotation: Option<u32>,
    pub agent_connected: bool,
    pub agent_version: Option<String>,
    pub agent_uia: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenshotOptions {
    #[serde(default = "default_jpeg_format")]
    pub format: String,
    #[serde(default = "default_quality")]
    pub quality: u8,
    #[serde(default)]
    pub max_width: u32,
}

impl Default for ScreenshotOptions {
    fn default() -> Self {
        Self {
            format: default_jpeg_format(),
            quality: default_quality(),
            max_width: 0,
        }
    }
}

fn default_jpeg_format() -> String {
    "jpeg".to_string()
}

fn default_quality() -> u8 {
    80
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenshotResult {
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub orig_width: u32,
    pub orig_height: u32,
    pub capture_ms: f64,
    pub encode_ms: f64,
    pub total_ms: f64,
    pub via_agent: bool,
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiTreeOptions {
    #[serde(default = "default_compact_format")]
    pub format: String,
    #[serde(default = "default_true")]
    pub compact: bool,
    #[serde(default)]
    pub interactive_only: bool,
}

impl Default for UiTreeOptions {
    fn default() -> Self {
        Self {
            format: default_compact_format(),
            compact: true,
            interactive_only: false,
        }
    }
}

fn default_compact_format() -> String {
    "compact".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiTreeResult {
    pub format: String,
    pub node_count: usize,
    pub dump_ms: f64,
    pub total_ms: f64,
    pub via_agent: bool,
    pub text: Option<String>,
    pub xml: Option<String>,
    pub nodes: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ElementQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_contains: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desc_contains: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentAction {
    Tap {
        x: f64,
        y: f64,
        #[serde(default)]
        duration_ms: u64,
    },
    DoubleTap {
        x: f64,
        y: f64,
        #[serde(default = "default_double_tap_interval")]
        interval_ms: u64,
    },
    LongPress {
        x: f64,
        y: f64,
        #[serde(default = "default_long_press_ms")]
        duration_ms: u64,
    },
    Swipe {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        #[serde(default = "default_swipe_ms")]
        duration_ms: u64,
        #[serde(default)]
        steps: u32,
    },
    Key {
        key: String,
        #[serde(default)]
        meta_state: i32,
        #[serde(default)]
        long_press: bool,
    },
    Text {
        text: String,
        #[serde(default)]
        clear: bool,
    },
    TapElement(ElementQuery),
    Sleep {
        #[serde(default = "default_sleep_ms")]
        ms: u64,
    },
    Screenshot {
        #[serde(default = "default_jpeg_format")]
        format: String,
        #[serde(default = "default_quality")]
        quality: u8,
        #[serde(default = "default_act_max_width")]
        max_width: u32,
    },
    UiTree {
        #[serde(default = "default_compact_format")]
        format: String,
        #[serde(default = "default_true")]
        compact: bool,
        #[serde(default)]
        interactive_only: bool,
    },
}

fn default_double_tap_interval() -> u64 {
    80
}
fn default_long_press_ms() -> u64 {
    600
}
fn default_swipe_ms() -> u64 {
    250
}
fn default_sleep_ms() -> u64 {
    150
}
fn default_act_max_width() -> u32 {
    1024
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActResult {
    pub steps: Vec<Value>,
    pub total_ms: f64,
    pub via_agent: bool,
    #[serde(skip)]
    pub screenshot_bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub elapsed_ms: f64,
}

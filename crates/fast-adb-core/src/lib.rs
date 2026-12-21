/**
 * [INPUT]: aggregates agent_protocol, app_mgmt, device, discovery, error, fallback, file_sync, forward, mdns, pool, system, transport, types, warm_agent
 * [OUTPUT]: re-exports core types, Device, DevicePool, ForwardManager, discovery/mDNS/sync/app/system APIs, and embedded DEX constants
 * [POS]: root of crate fast-adb-core; primary SDK crate for Rust-based Android AI agents and drop-in ADB parity
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
pub mod agent_protocol;
pub mod app_mgmt;
pub mod device;
pub mod discovery;
pub mod error;
pub mod fallback;
pub mod file_sync;
pub mod forward;
pub mod mdns;
pub mod pool;
pub mod system;
pub mod transport;
pub mod types;
pub mod warm_agent;

pub use app_mgmt::{
    InstallOptions, install_apk_streaming, install_multi_package, install_multiple,
    uninstall_package,
};
pub use device::Device;
pub use discovery::discover_devices;
pub use error::{CoreError, Result};
pub use file_sync::{PullOptions, PushOptions, TransferStats, pull_paths, push_paths, sync_product_out};
pub use forward::{
    ForwardManager, ForwardRule, parse_forward_list, reverse_add, reverse_list, reverse_remove,
    reverse_remove_all,
};
pub use mdns::{MdnsServiceInfo, discover_mdns_services, mdns_check};
pub use pool::DevicePool;
pub use system::{
    bugreport, emu_command, jdwp_list, reboot, remount, root, set_verity, sideload, tcpip, unroot,
    usb_mode,
};
pub use transport::adb_server::AdbServerClient;
pub use transport::direct_tcp::DirectTcpTransport;
pub use transport::usb::{DirectUsbTransport, UsbDeviceInfo, discover_usb_devices};
pub use transport::{AdbStream, DeviceTransport};
pub use types::{
    ActResult, AgentAction, DeviceInfo, DeviceSelector, DiscoveredDevice, ElementQuery,
    EmulatorKind, ScreenshotOptions, ScreenshotResult, ShellResult, TransportKind, TransportMode,
    UiTreeOptions, UiTreeResult,
};
pub use warm_agent::{AGENT_DEX_BYTES, agent_version_hash};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    struct MockStream(Vec<u8>);
    impl AsyncRead for MockStream {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            if self.0.is_empty() {
                return std::task::Poll::Ready(Ok(()));
            }
            let n = self.0.len().min(buf.remaining());
            buf.put_slice(&self.0[..n]);
            self.0.drain(..n);
            std::task::Poll::Ready(Ok(()))
        }
    }
    impl AsyncWrite for MockStream {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Ok(buf.len()))
        }
        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    struct RecordingTransport(Mutex<Vec<String>>);
    impl DeviceTransport for RecordingTransport {
        fn open_stream<'a>(
            &'a self,
            service: &'a str,
        ) -> transport::BoxFuture<'a, Result<Box<dyn AdbStream>>> {
            self.0.lock().unwrap().push(service.to_string());
            Box::pin(async { Ok(Box::new(MockStream(b"ok".to_vec())) as Box<dyn AdbStream>) })
        }
        fn serial(&self) -> &str {
            "mock-0"
        }
        fn kind(&self) -> TransportKind {
            TransportKind::DirectTcp
        }
        fn endpoint(&self) -> Option<&str> {
            None
        }
        fn is_alive(&self) -> bool {
            true
        }
    }

    #[test]
    fn embedded_dex_is_non_empty() {
        assert!(AGENT_DEX_BYTES.len() > 10_000);
        assert_eq!(&AGENT_DEX_BYTES[0..4], b"dex\n");
        assert_eq!(agent_version_hash().len(), 12);
    }

    #[test]
    fn bluestacks_conf_parser_extracts_ports() {
        let sample = r#"
bst.instance.Pie64.status.adb_port="5555"
bst.instance.Nougat64.status.adb_port="5565"
bst.instance.Pie64.display_name="BlueStacks"
bst.instance.Empty.status.adb_port="0"
"#;
        assert_eq!(discovery::parse_bluestacks_conf(sample), vec![5555, 5565]);
    }

    #[test]
    fn adb_devices_long_parser_with_transport_id() {
        let raw = "127.0.0.1:5555 device product:ASUS model:ROG device:star transport_id:7\nemulator-5554 offline\n";
        let list = transport::adb_server::parse_devices_long(raw);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].serial, "127.0.0.1:5555");
        assert_eq!(list[0].model.as_deref(), Some("ROG"));
        assert_eq!(list[0].transport_id, Some(7));
        assert_eq!(list[1].state, "offline");
    }

    #[tokio::test]
    async fn agent_protocol_frame_roundtrip() {
        let (mut client, mut server) = tokio::io::duplex(4096);
        let srv = tokio::spawn(async move {
            let hdr = json!({"ok": true, "data": {"pong": true}});
            let payload = b"jpeg-bytes";
            agent_protocol::send_request(&mut server, &hdr, payload)
                .await
                .unwrap();
        });
        let resp = agent_protocol::read_response(&mut client).await.unwrap();
        assert_eq!(resp.data.get("pong").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(resp.payload, b"jpeg-bytes");
        srv.await.unwrap();
    }

    #[test]
    fn raw_screencap_header_parser_supports_12_and_16_bytes() {
        let mut raw16 = Vec::new();
        raw16.extend_from_slice(&2u32.to_le_bytes());
        raw16.extend_from_slice(&2u32.to_le_bytes());
        raw16.extend_from_slice(&1u32.to_le_bytes());
        raw16.extend_from_slice(&0u32.to_le_bytes());
        raw16.extend_from_slice(&[255u8; 16]);
        let (w, h, px) = fallback::parse_raw_screencap(&raw16).unwrap();
        assert_eq!((w, h, px.len()), (2, 2, 16));

        let mut raw12 = Vec::new();
        raw12.extend_from_slice(&2u32.to_le_bytes());
        raw12.extend_from_slice(&1u32.to_le_bytes());
        raw12.extend_from_slice(&1u32.to_le_bytes());
        raw12.extend_from_slice(&[9u8; 8]);
        let (w2, h2, px2) = fallback::parse_raw_screencap(&raw12).unwrap();
        assert_eq!((w2, h2, px2.len()), (2, 1, 8));
    }

    #[tokio::test]
    async fn system_services_emit_exact_adb_wire_names() {
        let rec = Arc::new(RecordingTransport(Mutex::new(Vec::new())));
        let dev = Device::new(rec.clone() as Arc<dyn DeviceTransport>, EmulatorKind::Avd, false);
        let _ = reboot(&dev, "recovery").await.unwrap();
        let _ = root(&dev).await.unwrap();
        let _ = unroot(&dev).await.unwrap();
        let _ = tcpip(&dev, 5555).await.unwrap();
        let _ = usb_mode(&dev).await.unwrap();
        let _ = remount(&dev, true).await.unwrap();
        let _ = set_verity(&dev, false).await.unwrap();
        let _ = set_verity(&dev, true).await.unwrap();
        let calls = rec.0.lock().unwrap().clone();
        assert_eq!(
            calls,
            vec![
                "reboot:recovery",
                "root:",
                "unroot:",
                "tcpip:5555",
                "usb:",
                "remount:-R",
                "disable-verity:",
                "enable-verity:",
            ]
        );
    }

    #[test]
    fn forward_list_parser() {
        let raw = "emulator-5554 tcp:9000 tcp:8080\n127.0.0.1:5555 tcp:7000 localabstract:foo\n";
        let rules = parse_forward_list(raw);
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].local, "tcp:9000");
        assert_eq!(rules[1].remote, "localabstract:foo");
    }
}

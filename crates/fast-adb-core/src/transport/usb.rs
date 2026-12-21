/**
 * [INPUT]: depends on nusb 0.2, fast_adb_protocol::{AdbKeyPair, AdbMessage}, crate::transport::mux
 * [OUTPUT]: provides UsbDeviceInfo, discover_usb_devices, DirectUsbTransport, mark_usb_detached, clear_usb_detached
 * [POS]: pure-Rust direct USB transport within fast-adb-core; communicates with Android ADB bulk endpoints (0xFF/0x42/0x01) over WinUSB/libusb-free nusb
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::collections::HashSet;
use std::sync::{Arc, LazyLock, RwLock};
use std::time::Duration;

use bytes::Bytes;
use fast_adb_protocol::{
    A_AUTH, A_CNXN, ADB_AUTH_TOKEN, AdbKeyPair, AdbMessage, HEADER_SIZE,
    MAX_PAYLOAD_V2,
};
use nusb::transfer::{Bulk, Buffer, Direction, In, Out, TransferError};
use nusb::{Interface, MaybeFuture};
use tokio::sync::mpsc;

use crate::error::{CoreError, Result};
use crate::transport::mux::{AdbPacketMux, ReverseTargetRegistry};
use crate::transport::{AdbStream, BoxFuture, DeviceTransport};
use crate::types::TransportKind;

const ADB_CLASS: u8 = 0xff;
const ADB_SUBCLASS: u8 = 0x42;
const ADB_PROTOCOL: u8 = 0x01;
const USB_TIMEOUT: Duration = Duration::from_secs(5);

static DETACHED_SERIALS: LazyLock<RwLock<HashSet<String>>> =
    LazyLock::new(|| RwLock::new(HashSet::new()));

#[derive(Debug, Clone)]
pub struct UsbDeviceInfo {
    pub serial: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub devpath: String,
    pub interface_number: u8,
    pub ep_in: u8,
    pub ep_out: u8,
    pub max_packet_size: usize,
}

pub fn mark_usb_detached(serial: &str) {
    if let Ok(mut set) = DETACHED_SERIALS.write() {
        set.insert(serial.to_string());
    }
}

pub fn clear_usb_detached(serial: &str) {
    if let Ok(mut set) = DETACHED_SERIALS.write() {
        set.remove(serial);
    }
}

pub fn is_usb_detached(serial: &str) -> bool {
    DETACHED_SERIALS
        .read()
        .map(|s| s.contains(serial))
        .unwrap_or(false)
}

pub fn discover_usb_devices() -> Vec<UsbDeviceInfo> {
    let mut found = Vec::new();
    let Ok(iter) = nusb::list_devices().wait() else {
        return found;
    };
    for dev in iter {
        let mut adb_iface = None;
        for iface in dev.interfaces() {
            if iface.class() == ADB_CLASS
                && iface.subclass() == ADB_SUBCLASS
                && iface.protocol() == ADB_PROTOCOL
            {
                adb_iface = Some(iface.interface_number());
                break;
            }
        }
        let Some(iface_num) = adb_iface else {
            continue;
        };
        let serial = dev
            .serial_number()
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("usb-{:04x}:{:04x}", dev.vendor_id(), dev.product_id()));
        let devpath = format!("usb:{:04x}:{:04x}#{}", dev.vendor_id(), dev.product_id(), iface_num);
        found.push(UsbDeviceInfo {
            serial,
            vendor_id: dev.vendor_id(),
            product_id: dev.product_id(),
            manufacturer: dev.manufacturer_string().map(ToString::to_string),
            product: dev.product_string().map(ToString::to_string),
            devpath,
            interface_number: iface_num,
            ep_in: 0,
            ep_out: 0,
            max_packet_size: 512,
        });
    }
    found
}

pub struct DirectUsbTransport {
    serial: String,
    devpath: String,
    banner: String,
    mux: Arc<AdbPacketMux>,
}

impl DirectUsbTransport {
    pub async fn connect(serial: &str, keypair: Arc<AdbKeyPair>) -> Result<Arc<Self>> {
        if is_usb_detached(serial) {
            return Err(CoreError::DeviceNotFound(format!(
                "USB device {serial} is detached; run 'fast-adb -s {serial} attach' first"
            )));
        }
        let serial_owned = serial.to_string();
        let (iface, ep_in_addr, ep_out_addr, max_pkt, devpath) =
            tokio::task::spawn_blocking(move || open_adb_usb_interface(&serial_owned))
                .await
                .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))??;

        let (max_payload, banner, iface_arc) =
            handshake_usb(iface, ep_in_addr, ep_out_addr, max_pkt, keypair).await?;

        let reverse = ReverseTargetRegistry::new();
        let (write_tx, mut write_rx) = mpsc::unbounded_channel::<AdbMessage>();
        let mux = AdbPacketMux::new(write_tx, max_payload, reverse);

        // Writer thread tren blocking pool cua tokio (WinUSB bulk OUT + ZLP)
        let w_iface = Arc::clone(&iface_arc);
        let w_mux = Arc::clone(&mux);
        std::thread::spawn(move || {
            let Ok(mut ep_out) = w_iface.endpoint::<Bulk, Out>(ep_out_addr) else {
                w_mux.mark_dead();
                return;
            };
            while let Some(msg) = write_rx.blocking_recv() {
                if write_usb_message(&mut ep_out, &msg, max_pkt).is_err() {
                    break;
                }
            }
            w_mux.mark_dead();
        });

        // Reader thread tren blocking pool (WinUSB bulk IN aligned max_packet_size)
        let r_iface = Arc::clone(&iface_arc);
        let r_mux = Arc::clone(&mux);
        let rt_handle = tokio::runtime::Handle::current();
        std::thread::spawn(move || {
            let Ok(mut ep_in) = r_iface.endpoint::<Bulk, In>(ep_in_addr) else {
                rt_handle.block_on(r_mux.fail_all_slots("USB endpoint IN unavailable"));
                return;
            };
            loop {
                match read_usb_message(&mut ep_in, max_pkt, max_payload) {
                    Ok(msg) => rt_handle.block_on(r_mux.handle_incoming(msg)),
                    Err(_) => break,
                }
            }
            rt_handle.block_on(r_mux.fail_all_slots("Direct USB transport closed"));
        });

        Ok(Arc::new(Self {
            serial: serial.to_string(),
            devpath,
            banner,
            mux,
        }))
    }

    pub fn devpath(&self) -> &str {
        &self.devpath
    }

    pub fn banner(&self) -> &str {
        &self.banner
    }
}

fn open_adb_usb_interface(target_serial: &str) -> Result<(Interface, u8, u8, usize, String)> {
    let devices = nusb::list_devices()
        .wait()
        .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;

    let mut chosen = None;
    for dev in devices {
        let mut iface_num = None;
        for iface in dev.interfaces() {
            if iface.class() == ADB_CLASS
                && iface.subclass() == ADB_SUBCLASS
                && iface.protocol() == ADB_PROTOCOL
            {
                iface_num = Some(iface.interface_number());
                break;
            }
        }
        let Some(num) = iface_num else { continue };
        let serial = dev
            .serial_number()
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("usb-{:04x}:{:04x}", dev.vendor_id(), dev.product_id()));
        if serial == target_serial {
            chosen = Some((dev, num));
            break;
        }
    }

    let Some((info, iface_num)) = chosen else {
        return Err(CoreError::DeviceNotFound(format!(
            "USB ADB device not found: {target_serial}"
        )));
    };
    let devpath = format!(
        "usb:{:04x}:{:04x}#{}",
        info.vendor_id(),
        info.product_id(),
        iface_num
    );
    let device = info
        .open()
        .wait()
        .map_err(|e| CoreError::Io(std::io::Error::other(format!("USB open failed: {e}"))))?;
    let iface = device
        .claim_interface(iface_num)
        .wait()
        .map_err(|e| CoreError::Io(std::io::Error::other(format!("USB claim failed: {e}"))))?;

    let mut ep_in = None;
    let mut ep_out = None;
    let mut max_pkt = 512usize;
    if let Some(cfg) = device.active_configuration().ok() {
        for group in cfg.interfaces() {
            if group.interface_number() != iface_num {
                continue;
            }
            for alt in group.alt_settings() {
                if alt.class() == ADB_CLASS
                    && alt.subclass() == ADB_SUBCLASS
                    && alt.protocol() == ADB_PROTOCOL
                {
                    for ep in alt.endpoints() {
                        if ep.transfer_type() != nusb::descriptors::TransferType::Bulk {
                            continue;
                        }
                        max_pkt = ep.max_packet_size().max(64);
                        match ep.direction() {
                            Direction::In => ep_in = Some(ep.address()),
                            Direction::Out => ep_out = Some(ep.address()),
                        }
                    }
                }
            }
        }
    }

    let (Some(in_addr), Some(out_addr)) = (ep_in, ep_out) else {
        return Err(CoreError::DeviceNotFound(format!(
            "USB ADB bulk endpoints not found on {target_serial}"
        )));
    };
    Ok((iface, in_addr, out_addr, max_pkt, devpath))
}

async fn handshake_usb(
    iface: Interface,
    ep_in_addr: u8,
    ep_out_addr: u8,
    max_pkt: usize,
    keypair: Arc<AdbKeyPair>,
) -> Result<(usize, String, Arc<Interface>)> {
    let iface_arc = Arc::new(iface);
    let h_iface = Arc::clone(&iface_arc);
    let (max_payload, banner) = tokio::task::spawn_blocking(move || -> Result<(usize, String)> {
        let mut ep_out = h_iface
            .endpoint::<Bulk, Out>(ep_out_addr)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;
        let mut ep_in = h_iface
            .endpoint::<Bulk, In>(ep_in_addr)
            .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))?;

        write_usb_message(&mut ep_out, &AdbMessage::cnxn(MAX_PAYLOAD_V2 as u32), max_pkt)?;
        let mut sent_pubkey = false;
        loop {
            let msg = read_usb_message(&mut ep_in, max_pkt, MAX_PAYLOAD_V2)?;
            match msg.command {
                A_AUTH if msg.arg0 == ADB_AUTH_TOKEN => {
                    let resp = if !sent_pubkey {
                        sent_pubkey = true;
                        AdbMessage::auth_signature(keypair.sign_token(&msg.data)?)
                    } else {
                        AdbMessage::auth_pubkey(keypair.android_public_key_bytes())
                    };
                    write_usb_message(&mut ep_out, &resp, max_pkt)?;
                }
                A_CNXN => {
                    let negotiated = (msg.arg1 as usize).clamp(4096, MAX_PAYLOAD_V2);
                    let banner = String::from_utf8_lossy(&msg.data)
                        .trim_end_matches('\0')
                        .to_string();
                    return Ok((negotiated, banner));
                }
                other => {
                    return Err(CoreError::AgentError(format!(
                        "Unexpected USB ADB handshake command: {other:#010x}"
                    )));
                }
            }
        }
    })
    .await
    .map_err(|e| CoreError::Io(std::io::Error::other(e.to_string())))??;

    Ok((max_payload, banner, iface_arc))
}

fn write_usb_message(
    ep_out: &mut nusb::Endpoint<Bulk, Out>,
    msg: &AdbMessage,
    max_pkt: usize,
) -> Result<()> {
    let encoded = msg.encode();
    let hdr_bytes = encoded[..HEADER_SIZE].to_vec();
    ep_out
        .transfer_blocking(hdr_bytes.into(), USB_TIMEOUT)
        .into_result()
        .map_err(map_usb_err)?;
    if !msg.data.is_empty() {
        ep_out
            .transfer_blocking(msg.data.to_vec().into(), USB_TIMEOUT)
            .into_result()
            .map_err(map_usb_err)?;
        if max_pkt > 0 && msg.data.len() % max_pkt == 0 {
            // Zero-length packet de adbd ket thuc bulk transfer dung ranh gioi
            let _ = ep_out
                .transfer_blocking(Vec::<u8>::new().into(), USB_TIMEOUT)
                .into_result();
        }
    }
    Ok(())
}

fn read_usb_message(
    ep_in: &mut nusb::Endpoint<Bulk, In>,
    max_pkt: usize,
    max_payload: usize,
) -> Result<AdbMessage> {
    let read_size = max_pkt.max(512);
    let hdr_buf = ep_in
        .transfer_blocking(Buffer::new(read_size), USB_TIMEOUT)
        .into_result()
        .map_err(map_usb_err)?;
    if hdr_buf.len() < HEADER_SIZE {
        return Err(CoreError::Io(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            format!("Short USB ADB header: {} bytes", hdr_buf.len()),
        )));
    }
    let hdr = &hdr_buf[..HEADER_SIZE];
    let command = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
    let arg0 = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
    let arg1 = u32::from_le_bytes(hdr[8..12].try_into().unwrap());
    let data_len = u32::from_le_bytes(hdr[12..16].try_into().unwrap()) as usize;
    let magic = u32::from_le_bytes(hdr[20..24].try_into().unwrap());
    if magic != (command ^ 0xffff_ffff) {
        return Err(CoreError::AgentError(format!(
            "Invalid USB ADB packet magic: cmd={command:#x} magic={magic:#x}"
        )));
    }
    if data_len > max_payload {
        return Err(CoreError::AgentError(format!(
            "USB ADB payload too large: {data_len} > {max_payload}"
        )));
    }
    let mut payload = Vec::with_capacity(data_len);
    if hdr_buf.len() > HEADER_SIZE {
        let extra = &hdr_buf[HEADER_SIZE..];
        let take = extra.len().min(data_len);
        payload.extend_from_slice(&extra[..take]);
    }
    while payload.len() < data_len {
        let remaining = data_len - payload.len();
        let req_len = remaining.div_ceil(read_size) * read_size;
        let chunk = ep_in
            .transfer_blocking(Buffer::new(req_len.min(16 * 1024)), USB_TIMEOUT)
            .into_result()
            .map_err(map_usb_err)?;
        if chunk.is_empty() {
            break;
        }
        let take = chunk.len().min(remaining);
        payload.extend_from_slice(&chunk[..take]);
    }
    Ok(AdbMessage {
        command,
        arg0,
        arg1,
        data: Bytes::from(payload),
    })
}

fn map_usb_err(err: TransferError) -> CoreError {
    CoreError::Io(std::io::Error::other(format!("USB transfer error: {err}")))
}

impl DeviceTransport for DirectUsbTransport {
    fn open_stream<'a>(&'a self, service: &'a str) -> BoxFuture<'a, Result<Box<dyn AdbStream>>> {
        Box::pin(async move {
            let s = self.mux.open_stream(service).await?;
            Ok(Box::new(s) as Box<dyn AdbStream>)
        })
    }

    fn serial(&self) -> &str {
        &self.serial
    }

    fn kind(&self) -> TransportKind {
        TransportKind::Usb
    }

    fn endpoint(&self) -> Option<&str> {
        Some(&self.devpath)
    }

    fn is_alive(&self) -> bool {
        self.mux.is_alive()
    }

    fn reverse_registry(&self) -> Option<Arc<ReverseTargetRegistry>> {
        Some(self.mux.reverse_registry())
    }

    fn features(&self) -> BoxFuture<'_, Result<Vec<String>>> {
        let features = crate::transport::parse_banner_features(&self.banner);
        Box::pin(async move { Ok(features) })
    }
}

/**
 * [INPUT]: depends on fast_adb_protocol::{read_length_prefixed_string, run_sideload_stream}, tokio::net::TcpStream, tokio::io::AsyncReadExt, crate::device::Device
 * [OUTPUT]: provides reboot, root, unroot, tcpip, usb_mode, remount, set_verity, jdwp_list, bugreport, sideload, emu_command
 * [POS]: system & developer service layer within fast-adb-core; implements remaining stock adb maintenance/debug subcommands
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fast_adb_protocol::{
    SIDELOAD_BLOCK_SIZE, SideloadStats, read_length_prefixed_string, run_sideload_stream,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::device::Device;
use crate::error::{CoreError, Result};

async fn open_and_read_all(device: &Device, service: &str) -> Result<String> {
    let mut stream = match device.transport().open_stream(service).await {
        Ok(s) => s,
        Err(e) if is_disconnect_error(&e) => return Ok(String::new()),
        Err(e) => return Err(e),
    };
    let mut out = String::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), stream.read_to_string(&mut out)).await;
    Ok(out)
}

fn is_disconnect_error(e: &CoreError) -> bool {
    if let CoreError::Io(io) = e {
        if matches!(
            io.kind(),
            std::io::ErrorKind::UnexpectedEof
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
        ) {
            return true;
        }
    }
    let msg = e.to_string().to_lowercase();
    msg.contains("early eof")
        || msg.contains("connection reset")
        || msg.contains("broken pipe")
        || msg.contains("connection closed")
}

pub async fn reboot(device: &Device, target: &str) -> Result<String> {
    let service = if target.is_empty() {
        "reboot:".to_string()
    } else {
        format!("reboot:{target}")
    };
    open_and_read_all(device, &service).await
}

pub async fn root(device: &Device) -> Result<String> {
    let out = open_and_read_all(device, "root:").await?;
    if out.trim().is_empty() {
        Ok("restarting adbd as root\n".to_string())
    } else {
        Ok(out)
    }
}

pub async fn unroot(device: &Device) -> Result<String> {
    let out = open_and_read_all(device, "unroot:").await?;
    if out.trim().is_empty() {
        Ok("restarting adbd as non root\n".to_string())
    } else {
        Ok(out)
    }
}

pub async fn tcpip(device: &Device, port: u16) -> Result<String> {
    let out = open_and_read_all(device, &format!("tcpip:{port}")).await?;
    if out.trim().is_empty() {
        Ok(format!("restarting in TCP mode port: {port}\n"))
    } else {
        Ok(out)
    }
}

pub async fn usb_mode(device: &Device) -> Result<String> {
    let out = open_and_read_all(device, "usb:").await?;
    if out.trim().is_empty() {
        Ok("restarting in USB mode\n".to_string())
    } else {
        Ok(out)
    }
}

pub async fn remount(device: &Device, auto_reboot: bool) -> Result<String> {
    let service = if auto_reboot {
        "remount:-R"
    } else {
        "remount:"
    };
    open_and_read_all(device, service).await
}

pub async fn set_verity(device: &Device, enable: bool) -> Result<String> {
    let service = if enable {
        "enable-verity:"
    } else {
        "disable-verity:"
    };
    open_and_read_all(device, service).await
}

pub async fn jdwp_list(device: &Device, timeout_ms: u64) -> Result<String> {
    let wait = Duration::from_millis(timeout_ms.max(150));
    if let Ok(mut stream) = device.transport().open_stream("track-jdwp").await
        && let Ok(Ok(pids)) = tokio::time::timeout(wait, read_length_prefixed_string(&mut stream)).await
    {
        return Ok(pids);
    }
    let mut stream = device.transport().open_stream("jdwp").await?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    let deadline = tokio::time::Instant::now() + wait;
    while tokio::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, stream.read(&mut tmp)).await {
            Ok(Ok(0)) | Err(_) => break,
            Ok(Ok(n)) => buf.extend_from_slice(&tmp[..n]),
            Ok(Err(_)) => break,
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub async fn bugreport(device: &Device, output_path: Option<&Path>) -> Result<PathBuf> {
    let out_path = match output_path {
        Some(p) if p.is_dir() => p.join("bugreport.zip"),
        Some(p) => p.to_path_buf(),
        None => PathBuf::from("bugreport.zip"),
    };
    // Thu bugreportz (Android 7+), fallback sang bugreport text
    let mut stream = device.transport().open_stream("shell:bugreportz -s").await?;
    let mut data = Vec::new();
    stream.read_to_end(&mut data).await?;
    if data.starts_with(b"PK") {
        tokio::fs::write(&out_path, &data).await?;
        return Ok(out_path);
    }
    let fallback = device.shell("bugreport").await?;
    let txt_path = if out_path.extension().and_then(|s| s.to_str()) == Some("zip") {
        out_path.with_extension("txt")
    } else {
        out_path
    };
    tokio::fs::write(&txt_path, fallback.stdout.as_bytes()).await?;
    Ok(txt_path)
}

pub async fn sideload(device: &Device, ota_path: &Path) -> Result<SideloadStats> {
    let data = tokio::fs::read(ota_path).await?;
    let service = format!("sideload-host:{}:{SIDELOAD_BLOCK_SIZE}", data.len());
    let mut stream = device.transport().open_stream(&service).await?;
    Ok(run_sideload_stream(stream.as_mut(), &data, SIDELOAD_BLOCK_SIZE).await?)
}

pub async fn emu_command(serial: &str, command: &str) -> Result<String> {
    let console_port: u16 = serial
        .strip_prefix("emulator-")
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| CoreError::InvalidArgument(format!("Not an emulator console serial: {serial}")))?;

    let mut tcp = tokio::time::timeout(
        Duration::from_secs(2),
        TcpStream::connect(("127.0.0.1", console_port)),
    )
    .await
    .map_err(|_| CoreError::Timeout(format!("Emulator console timeout on port {console_port}")))?
    .map_err(CoreError::Io)?;
    let _ = tcp.set_nodelay(true);

    let _banner = read_console_until_ok(&mut tcp, Duration::from_millis(800)).await;

    if let Some(token) = read_emulator_auth_token() {
        tcp.write_all(format!("auth {token}\r\n").as_bytes()).await?;
        tcp.flush().await?;
        let _ = read_console_until_ok(&mut tcp, Duration::from_millis(1500)).await;
    }

    tcp.write_all(format!("{command}\r\n").as_bytes()).await?;
    tcp.flush().await?;

    let out = read_console_until_ok(&mut tcp, Duration::from_millis(2500)).await;
    let _ = tcp.write_all(b"quit\r\n").await;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn read_console_until_ok(tcp: &mut TcpStream, timeout: Duration) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 4096];
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match tokio::time::timeout(left, tcp.read(&mut chunk)).await {
            Ok(Ok(0)) | Err(_) => break,
            Ok(Ok(n)) => {
                out.extend_from_slice(&chunk[..n]);
                if String::from_utf8_lossy(&out).contains("\nOK") {
                    break;
                }
            }
            Ok(Err(_)) => break,
        }
    }
    out
}

fn read_emulator_auth_token() -> Option<String> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let path = PathBuf::from(home).join(".emulator_console_auth_token");
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

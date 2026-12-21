/**
 * [INPUT]: depends on crossterm, fast_adb_core::{DevicePool, bugreport, sideload}, fast_adb_protocol::{AdbKeyPair, shell_v2}
 * [OUTPUT]: provides run_interactive_shell, run_logcat_stream, run_bugreport, run_sideload, run_keygen
 * [POS]: direct streaming & terminal I/O handlers within fast-adb-cli; handles interactive PTY shell, Ctrl-C logcat, OTA sideload, bugreport, and local keygen
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::sync::Arc;

use crossterm::terminal;
use fast_adb_core::{DevicePool, bugreport, sideload};
use fast_adb_protocol::{
    AdbKeyPair, ID_CLOSE_STDIN, ID_EXIT, ID_STDERR, ID_STDIN, ID_STDOUT,
    encode_shell_v2_packet, encode_window_size, read_shell_v2_packet,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct RawModeGuard;

impl RawModeGuard {
    fn enter() -> Option<Self> {
        if std::io::stdin().is_terminal() && terminal::enable_raw_mode().is_ok() {
            Some(Self)
        } else {
            None
        }
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

// Shell tuong tac PTY qua shell,v2,TERM=xterm-256color: (ho tro resize + stdin/stdout/stderr)
pub async fn run_interactive_shell(
    pool: Arc<DevicePool>,
    serial: Option<&str>,
    disable_pty: bool,
) -> anyhow::Result<i32> {
    let dev = pool.get_device(serial).await?;
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".to_string());
    let service = if disable_pty {
        "shell,v2,raw:".to_string()
    } else {
        format!("shell,v2,pty,TERM={term}:")
    };
    let stream = dev.transport().open_stream(&service).await?;
    let (mut reader, mut writer) = tokio::io::split(stream);

    let _raw_guard = if disable_pty {
        None
    } else {
        RawModeGuard::enter()
    };

    if !disable_pty
        && let Ok((cols, rows)) = terminal::size()
    {
        let _ = writer.write_all(&encode_window_size(rows, cols)).await;
        let _ = writer.flush().await;
    }

    let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(32);
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut stdin = std::io::stdin();
        let mut buf = [0u8; 1024];
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 {
                break;
            }
            if stdin_tx.blocking_send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let writer_task = tokio::spawn(async move {
        while let Some(chunk) = stdin_rx.recv().await {
            if writer
                .write_all(&encode_shell_v2_packet(ID_STDIN, &chunk))
                .await
                .is_err()
            {
                break;
            }
            let _ = writer.flush().await;
        }
        let _ = writer.write_all(&encode_shell_v2_packet(ID_CLOSE_STDIN, &[])).await;
    });

    let mut exit_code = 0i32;
    loop {
        match read_shell_v2_packet(&mut reader).await {
            Ok(Some((id, data))) => match id {
                ID_STDOUT => {
                    let mut out = std::io::stdout().lock();
                    let _ = out.write_all(&data);
                    let _ = out.flush();
                }
                ID_STDERR => {
                    let mut err = std::io::stderr().lock();
                    let _ = err.write_all(&data);
                    let _ = err.flush();
                }
                ID_EXIT => {
                    exit_code = data.first().copied().unwrap_or(0) as i32;
                    break;
                }
                _ => {}
            },
            Ok(None) | Err(_) => break,
        }
    }
    writer_task.abort();
    Ok(exit_code)
}

pub async fn run_logcat_stream(
    pool: Arc<DevicePool>,
    serial: Option<&str>,
    args: &[String],
) -> anyhow::Result<()> {
    let dev = pool.get_device(serial).await?;
    let mut cmd_parts = vec!["logcat".to_string()];
    if args.is_empty()
        && let Ok(tags) = std::env::var("ANDROID_LOG_TAGS")
        && !tags.trim().is_empty()
    {
        cmd_parts.push(tags);
    } else {
        cmd_parts.extend(args.iter().cloned());
    }
    let service = format!("shell:{}", cmd_parts.join(" "));
    let mut stream = dev.transport().open_stream(&service).await?;
    let mut buf = [0u8; 8192];
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            res = stream.read(&mut buf) => match res {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut out = std::io::stdout().lock();
                    if out.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    let _ = out.flush();
                }
            }
        }
    }
    Ok(())
}

pub async fn run_bugreport(
    pool: Arc<DevicePool>,
    serial: Option<&str>,
    output: &Path,
) -> anyhow::Result<()> {
    let dev = pool.get_device(serial).await?;
    let saved = bugreport(&dev, Some(output)).await?;
    println!("Bugreport saved to {}", saved.display());
    Ok(())
}

pub async fn run_sideload(
    pool: Arc<DevicePool>,
    serial: Option<&str>,
    ota_path: &Path,
) -> anyhow::Result<()> {
    let dev = pool.get_device(serial).await?;
    let stats = sideload(&dev, ota_path).await?;
    println!(
        "Sideload complete: {} blocks, {} bytes",
        stats.blocks_sent, stats.bytes_sent
    );
    Ok(())
}

pub fn run_keygen(file: &Path) -> anyhow::Result<()> {
    let pub_path = Path::new(&format!("{}.pub", file.display())).to_path_buf();
    let kp = AdbKeyPair::generate()?;
    kp.save_to_files(file, &pub_path)?;
    println!("Generated ADB keypair: {} and {}", file.display(), pub_path.display());
    Ok(())
}

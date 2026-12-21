/**
 * [INPUT]: depends on fast_adb_daemon::ipc, tokio::net::TcpStream, Win32 CreateProcessW (bInheritHandles=0) on Windows / Command on Unix
 * [OUTPUT]: provides DaemonClient (connect_or_spawn, call, call_if_running)
 * [POS]: IPC client & daemon auto-launcher within fast-adb-cli; eliminates cold-start latency across CLI calls
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::net::SocketAddr;
#[cfg(not(windows))]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use fast_adb_daemon::ipc::{IpcRequest, IpcResponse, read_ipc_frame, write_ipc_frame};
use serde_json::Value;
use tokio::net::TcpStream;

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

pub struct DaemonClient {
    addr: SocketAddr,
    transport_mode: String,
    no_agent: bool,
    adb_server: Option<String>,
}

impl DaemonClient {
    pub fn new(
        port: u16,
        transport_mode: String,
        no_agent: bool,
        adb_server: Option<String>,
    ) -> Self {
        Self {
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            transport_mode,
            no_agent,
            adb_server,
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub async fn try_connect(&self) -> Option<TcpStream> {
        let stream = tokio::time::timeout(
            Duration::from_millis(120),
            TcpStream::connect(self.addr),
        )
        .await
        .ok()?
        .ok()?;
        let _ = stream.set_nodelay(true);
        Some(stream)
    }

    pub async fn connect_or_spawn(&self) -> anyhow::Result<TcpStream> {
        if let Some(s) = self.try_connect().await {
            return Ok(s);
        }
        self.spawn_detached_daemon()?;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Some(s) = self.try_connect().await {
                return Ok(s);
            }
        }
        anyhow::bail!(
            "Timed out waiting for fast-adb daemon on {}",
            self.addr
        );
    }

    pub fn spawn_detached_daemon(&self) -> anyhow::Result<()> {
        let exe = std::env::current_exe()?;
        let mut args = vec![
            "daemon".to_string(),
            "run".to_string(),
            "--port".to_string(),
            self.addr.port().to_string(),
            "--transport".to_string(),
            self.transport_mode.clone(),
        ];
        if self.no_agent {
            args.push("--no-agent".to_string());
        }
        if let Some(ref srv) = self.adb_server {
            args.push("--adb-server".to_string());
            args.push(srv.clone());
        }

        #[cfg(windows)]
        {
            return spawn_windows_no_inherit(&exe, &args);
        }

        #[cfg(not(windows))]
        {
            let mut cmd = Command::new(exe);
            cmd.args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let _child = cmd.spawn()?;
            Ok(())
        }
    }

    pub async fn call(
        &self,
        serial: Option<&str>,
        method: &str,
        params: Value,
        payload: &[u8],
    ) -> anyhow::Result<(Value, Vec<u8>)> {
        let mut stream = self.connect_or_spawn().await?;
        let req = IpcRequest {
            id: NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed),
            serial: serial.map(ToString::to_string),
            method: method.to_string(),
            params,
        };
        write_ipc_frame(&mut stream, &req, payload).await?;
        let (resp, bin): (IpcResponse, Vec<u8>) = read_ipc_frame(&mut stream).await?;
        if !resp.ok {
            anyhow::bail!(
                "{}",
                resp.error.unwrap_or_else(|| "daemon returned error".to_string())
            );
        }
        Ok((resp.data, bin))
    }

    pub async fn call_if_running(
        &self,
        method: &str,
        params: Value,
    ) -> anyhow::Result<Option<Value>> {
        let Some(mut stream) = self.try_connect().await else {
            return Ok(None);
        };
        let req = IpcRequest {
            id: NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed),
            serial: None,
            method: method.to_string(),
            params,
        };
        write_ipc_frame(&mut stream, &req, &[]).await?;
        let (resp, _): (IpcResponse, Vec<u8>) = read_ipc_frame(&mut stream).await?;
        if !resp.ok {
            anyhow::bail!("{}", resp.error.unwrap_or_default());
        }
        Ok(Some(resp.data))
    }
}

// Spawn daemon Windows voi bInheritHandles=0 de khong giu pipe cua PowerShell/CI caller
#[cfg(windows)]
fn spawn_windows_no_inherit(exe: &std::path::Path, args: &[String]) -> anyhow::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    #[repr(C)]
    struct StartupInfoW {
        cb: u32,
        reserved: *mut u16,
        desktop: *mut u16,
        title: *mut u16,
        x: u32,
        y: u32,
        x_size: u32,
        y_size: u32,
        x_count_chars: u32,
        y_count_chars: u32,
        fill_attribute: u32,
        flags: u32,
        show_window: u16,
        cb_reserved2: u16,
        lp_reserved2: *mut u8,
        h_std_input: *mut c_void,
        h_std_output: *mut c_void,
        h_std_error: *mut c_void,
    }

    #[repr(C)]
    struct ProcessInformation {
        h_process: *mut c_void,
        h_thread: *mut c_void,
        dw_process_id: u32,
        dw_thread_id: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateProcessW(
            lp_application_name: *const u16,
            lp_command_line: *mut u16,
            lp_process_attributes: *const c_void,
            lp_thread_attributes: *const c_void,
            b_inherit_handles: i32,
            dw_creation_flags: u32,
            lp_environment: *const c_void,
            lp_current_directory: *const u16,
            lp_startup_info: *const StartupInfoW,
            lp_process_information: *mut ProcessInformation,
        ) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    let mut cmd_str = format!("\"{}\"", exe.display());
    for a in args {
        cmd_str.push(' ');
        if a.contains(' ') || a.contains('"') {
            cmd_str.push('"');
            cmd_str.push_str(&a.replace('"', "\\\""));
            cmd_str.push('"');
        } else {
            cmd_str.push_str(a);
        }
    }
    let mut cmd_utf16: Vec<u16> = std::ffi::OsStr::new(&cmd_str)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let app_utf16: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let si = StartupInfoW {
        cb: std::mem::size_of::<StartupInfoW>() as u32,
        reserved: null_mut(),
        desktop: null_mut(),
        title: null_mut(),
        x: 0,
        y: 0,
        x_size: 0,
        y_size: 0,
        x_count_chars: 0,
        y_count_chars: 0,
        fill_attribute: 0,
        flags: 0,
        show_window: 0,
        cb_reserved2: 0,
        lp_reserved2: null_mut(),
        h_std_input: null_mut(),
        h_std_output: null_mut(),
        h_std_error: null_mut(),
    };
    let mut pi = ProcessInformation {
        h_process: null_mut(),
        h_thread: null_mut(),
        dw_process_id: 0,
        dw_thread_id: 0,
    };

    let ok = unsafe {
        CreateProcessW(
            app_utf16.as_ptr(),
            cmd_utf16.as_mut_ptr(),
            null(),
            null(),
            0, // bInheritHandles = FALSE
            CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW,
            null(),
            null(),
            &si,
            &mut pi,
        )
    };
    if ok == 0 {
        return Err(anyhow::anyhow!(
            "CreateProcessW failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    unsafe {
        CloseHandle(pi.h_thread);
        CloseHandle(pi.h_process);
    }
    Ok(())
}

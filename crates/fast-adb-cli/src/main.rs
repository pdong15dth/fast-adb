/**
 * [INPUT]: depends on clap, fast_adb_core, fast_adb_daemon, tracing_subscriber, crate::{agent_cmds, bench, commands, daemon_client, interactive}
 * [OUTPUT]: `fast-adb` executable providing 100% drop-in ADB parity plus warm-agent AI automation, MCP, HTTP/WS, and 1:1 benchmark
 * [POS]: binary entrypoint within fast-adb-cli; wires all workspace crates into one standalone Windows binary
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
mod agent_cmds;
mod bench;
mod commands;
mod daemon_client;
mod interactive;

use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use fast_adb_core::{DevicePool, DeviceSelector, TransportMode};
use fast_adb_daemon::{AdbCompatServer, DaemonServer, McpServer, serve_http};
use serde_json::json;
use tracing_subscriber::EnvFilter;

use crate::agent_cmds::{abs_path_buf, abs_path_str, handle_agent_cmd, resolve_optional_serial, resolve_serial};
use crate::commands::{Cli, Commands, DaemonAction, MdnsAction, NodaemonAction, ServerAction};
use crate::daemon_client::DaemonClient;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if cli.one_device.is_some()
        && !matches!(
            cli.command,
            Commands::StartServer
                | Commands::Server { action: ServerAction::Nodaemon }
                | Commands::Nodaemon { action: NodaemonAction::Server }
                | Commands::AdbServer { .. }
        )
    {
        anyhow::bail!("--one-device can only be used with 'start-server' or 'server nodaemon'");
    }
    init_tracing(cli.verbose);

    let mode = parse_transport_mode(&cli.transport)?;
    let adb_server_addr = resolve_adb_server_addr(&cli)?;
    let adb_server_str = adb_server_addr.map(|a| a.to_string());

    let client = DaemonClient::new(
        cli.port,
        cli.transport.clone(),
        cli.no_agent,
        adb_server_str,
    );

    let selector = build_selector(&cli);
    let make_pool = || -> anyhow::Result<Arc<DevicePool>> {
        Ok(Arc::new(DevicePool::new(mode, !cli.no_agent, adb_server_addr)?))
    };

    match cli.command {
        Commands::Version => {
            println!(
                "Android Debug Bridge version 1.0.41 (fast-adb {})\nPure-Rust ADB + Warm Agent",
                env!("CARGO_PKG_VERSION")
            );
        }
        Commands::Server { action: ServerAction::Nodaemon }
        | Commands::Nodaemon { action: NodaemonAction::Server } => {
            let bind = server_listen_addr(&cli)?;
            let pool = make_compat_pool(&cli, bind)?;
            let server = AdbCompatServer::new(bind, pool)
                .with_one_device(cli.one_device.clone());
            server.run().await?;
        }
        Commands::StartServer => {
            let (data, _) = client.call(None, "daemon.status", json!({}), &[]).await?;
            println!("fast-adb daemon running on {}", data["bind"].as_str().unwrap_or(""));
        }
        Commands::KillServer { adb } => {
            let _ = client.call_if_running("daemon.shutdown", json!({})).await?;
            if adb {
                let pool = make_pool()?;
                let _ = pool.adb_server().kill_server().await;
            }
        }
        Commands::Daemon { action } => match action {
            DaemonAction::Run => {
                let pool = make_pool()?;
                let bind = SocketAddr::from(([127, 0, 0, 1], cli.port));
                DaemonServer::new(bind, pool).run().await?;
            }
            DaemonAction::Start => {
                let _ = client.connect_or_spawn().await?;
                let (data, _) = client.call(None, "daemon.status", json!({}), &[]).await?;
                println!("{}", serde_json::to_string_pretty(&data)?);
            }
            DaemonAction::Status => {
                match client.call_if_running("daemon.status", json!({})).await? {
                    Some(data) => println!("{}", serde_json::to_string_pretty(&data)?),
                    None => println!("{}", json!({"running": false, "bind": client.addr().to_string()})),
                }
            }
            DaemonAction::Stop => {
                match client.call_if_running("daemon.shutdown", json!({})).await? {
                    Some(data) => println!("{}", serde_json::to_string_pretty(&data)?),
                    None => println!("{}", json!({"running": false, "stopped": false})),
                }
            }
        },
        Commands::Mcp { http } => {
            let pool = make_pool()?;
            if let Some(bind) = http {
                serve_http(bind, pool).await?;
            } else {
                McpServer::new(pool).run_stdio().await?;
            }
        }
        Commands::Serve { bind } => {
            let pool = make_pool()?;
            serve_http(bind, pool).await?;
        }
        Commands::AdbServer { bind } => {
            let actual = if cli.listen_all {
                SocketAddr::from(([0, 0, 0, 0], bind.port()))
            } else {
                bind
            };
            let pool = make_compat_pool(&cli, actual)?;
            let server = AdbCompatServer::new(actual, pool)
                .with_one_device(cli.one_device.clone());
            server.run().await?;
        }
        Commands::Keygen { file } => {
            interactive::run_keygen(&file)?;
        }
        Commands::Devices { long, discover, json: as_json } => {
            let (data, _) = client
                .call(None, "devices.list", json!({"discover": discover || long}), &[])
                .await?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&data)?);
            } else if let Some(arr) = data.as_array() {
                println!("List of devices attached");
                for d in arr {
                    let serial = d["serial"].as_str().unwrap_or("");
                    let state = d["state"].as_str().unwrap_or("");
                    if long {
                        let mut line = format!("{serial:<22} {state}");
                        if let Some(p) = d["product"].as_str() {
                            line.push_str(&format!(" product:{p}"));
                        }
                        if let Some(m) = d["model"].as_str() {
                            line.push_str(&format!(" model:{m}"));
                        }
                        if let Some(dev) = d["device"].as_str() {
                            line.push_str(&format!(" device:{dev}"));
                        }
                        if let Some(tid) = d["transport_id"].as_u64() {
                            line.push_str(&format!(" transport_id:{tid}"));
                        }
                        if discover {
                            line.push_str(&format!(
                                " kind:{} via_5037:{} direct:{}",
                                d["emulator_kind"].as_str().unwrap_or(""),
                                d["via_adb_server"].as_bool().unwrap_or(false),
                                d["direct_reachable"].as_bool().unwrap_or(false),
                            ));
                        }
                        println!("{line}");
                    } else {
                        println!("{serial}\t{state}");
                    }
                }
            }
        }
        Commands::Connect { addr } => {
            let (data, _) = client
                .call(None, "devices.connect", json!({"addr": addr}), &[])
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Disconnect { addr } => {
            let params = match addr {
                Some(a) => json!({"addr": a}),
                None => json!({}),
            };
            let (data, _) = client.call(None, "devices.disconnect", params, &[]).await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Pair { addr, code } => {
            let (data, _) = client
                .call(None, "devices.pair", json!({"addr": addr, "code": code}), &[])
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Mdns { action } => match action {
            MdnsAction::Check => {
                let (data, _) = client.call(None, "devices.mdns_check", json!({}), &[]).await?;
                println!("{}", data["message"].as_str().unwrap_or(""));
            }
            MdnsAction::Services { timeout_ms } => {
                let (data, _) = client
                    .call(None, "devices.mdns_services", json!({"timeout_ms": timeout_ms}), &[])
                    .await?;
                println!("{}", serde_json::to_string_pretty(&data)?);
            }
        },
        Commands::Forward {
            list,
            no_rebind,
            remove,
            remove_all,
            local,
            remote,
        } => {
            if list {
                let (data, _) = client.call(None, "device.forward_list", json!({}), &[]).await?;
                if let Some(arr) = data.as_array() {
                    for r in arr {
                        println!(
                            "{} {} {}",
                            r["serial"].as_str().unwrap_or(""),
                            r["local"].as_str().unwrap_or(""),
                            r["remote"].as_str().unwrap_or("")
                        );
                    }
                }
            } else if remove_all {
                let serial = resolve_optional_serial(&client, &selector).await?;
                let _ = client
                    .call(serial.as_deref(), "device.forward_remove_all", json!({}), &[])
                    .await?;
            } else if let Some(loc) = remove {
                let serial = resolve_serial(&client, &selector).await?;
                let _ = client
                    .call(Some(&serial), "device.forward_remove", json!({"local": loc}), &[])
                    .await?;
            } else if let (Some(loc), Some(rem)) = (local, remote) {
                let serial = resolve_serial(&client, &selector).await?;
                let (data, _) = client
                    .call(
                        Some(&serial),
                        "device.forward",
                        json!({"local": loc, "remote": rem, "no_rebind": no_rebind}),
                        &[],
                    )
                    .await?;
                if loc == "tcp:0"
                    && let Some(p) = data["local"].as_str().and_then(|s| s.strip_prefix("tcp:"))
                {
                    println!("{p}");
                }
            } else {
                anyhow::bail!("Specify --list, --remove, --remove-all, or <LOCAL> <REMOTE>");
            }
        }
        Commands::Reverse {
            list,
            no_rebind,
            remove,
            remove_all,
            remote,
            local,
        } => {
            let serial = resolve_serial(&client, &selector).await?;
            if list {
                let (data, _) = client
                    .call(Some(&serial), "device.reverse_list", json!({}), &[])
                    .await?;
                if let Some(arr) = data.as_array() {
                    for r in arr {
                        println!(
                            "{} {} {}",
                            r["serial"].as_str().unwrap_or(""),
                            r["remote"].as_str().unwrap_or(""),
                            r["local"].as_str().unwrap_or("")
                        );
                    }
                }
            } else if remove_all {
                let _ = client
                    .call(Some(&serial), "device.reverse_remove_all", json!({}), &[])
                    .await?;
            } else if let Some(rem) = remove {
                let _ = client
                    .call(Some(&serial), "device.reverse_remove", json!({"remote": rem}), &[])
                    .await?;
            } else if let (Some(rem), Some(loc)) = (remote, local) {
                let (data, _) = client
                    .call(
                        Some(&serial),
                        "device.reverse",
                        json!({"remote": rem, "local": loc, "no_rebind": no_rebind}),
                        &[],
                    )
                    .await?;
                if rem == "tcp:0"
                    && let Some(p) = data["remote"].as_str()
                {
                    println!("{p}");
                }
            } else {
                anyhow::bail!("Specify --list, --remove, --remove-all, or <REMOTE> <LOCAL>");
            }
        }
        Commands::Push {
            sync,
            dry_run,
            quiet,
            compress,
            no_compress,
            paths,
        } => {
            let serial = resolve_serial(&client, &selector).await?;
            let remote = paths.last().cloned().unwrap();
            let locals: Vec<String> = paths[..paths.len() - 1]
                .iter()
                .map(|p| abs_path_str(p))
                .collect();
            let comp = if no_compress { "" } else { compress.as_str() };
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.push_path",
                    json!({
                        "locals": locals,
                        "remote": remote,
                        "options": { "sync_only": sync, "dry_run": dry_run, "compression": comp }
                    }),
                    &[],
                )
                .await?;
            if !quiet {
                println!(
                    "{} file(s) pushed, {} skipped ({} bytes in {:.1}ms)",
                    data["files_transferred"].as_u64().unwrap_or(0),
                    data["files_skipped"].as_u64().unwrap_or(0),
                    data["bytes"].as_u64().unwrap_or(0),
                    data["elapsed_ms"].as_f64().unwrap_or(0.0),
                );
            }
        }
        Commands::Pull {
            preserve,
            quiet,
            compress,
            no_compress,
            paths,
        } => {
            let serial = resolve_serial(&client, &selector).await?;
            let local = abs_path_str(paths.last().unwrap());
            let remotes: Vec<String> = paths[..paths.len() - 1].to_vec();
            let comp = if no_compress { "" } else { compress.as_str() };
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.pull_path",
                    json!({
                        "remotes": remotes,
                        "local": local,
                        "options": { "preserve_attrs": preserve, "compression": comp }
                    }),
                    &[],
                )
                .await?;
            if !quiet {
                println!(
                    "{} file(s) pulled ({} bytes in {:.1}ms)",
                    data["files_transferred"].as_u64().unwrap_or(0),
                    data["bytes"].as_u64().unwrap_or(0),
                    data["elapsed_ms"].as_f64().unwrap_or(0.0),
                );
            }
        }
        Commands::Sync {
            list_only,
            dry_run,
            compress,
            no_compress,
            partition,
        } => {
            let serial = resolve_serial(&client, &selector).await?;
            let comp = if no_compress { "" } else { compress.as_str() };
            let product_out = std::env::var("ANDROID_PRODUCT_OUT").ok();
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.sync_tree",
                    json!({
                        "partition": partition,
                        "list_only": list_only,
                        "dry_run": dry_run,
                        "compression": comp,
                        "product_out": product_out,
                    }),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Shell {
            disable_pty,
            force_pty,
            no_stdin: _,
            no_exit_code,
            escape: _,
            args,
        } => {
            if args.is_empty() || force_pty {
                let pool = make_pool()?;
                let serial = pool.resolve_selector(&selector).await?;
                let code = interactive::run_interactive_shell(pool, Some(&serial), disable_pty).await?;
                if !no_exit_code && code != 0 {
                    std::process::exit(code);
                }
            } else {
                let serial = resolve_serial(&client, &selector).await?;
                let command = args.join(" ");
                let (data, _) = client
                    .call(Some(&serial), "device.shell", json!({"command": command}), &[])
                    .await?;
                if let Some(out) = data.get("stdout").and_then(|v| v.as_str()) {
                    print!("{out}");
                }
                if let Some(err) = data.get("stderr").and_then(|v| v.as_str())
                    && !err.is_empty()
                {
                    eprint!("{err}");
                }
                let code = data.get("exit_code").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                if !no_exit_code && code != 0 {
                    std::process::exit(code);
                }
            }
        }
        Commands::ExecOut { args } => {
            let serial = resolve_serial(&client, &selector).await?;
            let (_, bytes) = client
                .call(
                    Some(&serial),
                    "device.exec_out",
                    json!({"command": args.join(" ")}),
                    &[],
                )
                .await?;
            let mut out = std::io::stdout().lock();
            out.write_all(&bytes)?;
            out.flush()?;
        }
        Commands::Logcat { args } => {
            if args.iter().any(|a| a == "-d") {
                let serial = resolve_serial(&client, &selector).await?;
                let (data, _) = client
                    .call(
                        Some(&serial),
                        "device.logcat_dump",
                        json!({"args": args.join(" ")}),
                        &[],
                    )
                    .await?;
                if let Some(out) = data.get("stdout").and_then(|v| v.as_str()) {
                    print!("{out}");
                }
            } else {
                let pool = make_pool()?;
                let serial = pool.resolve_selector(&selector).await?;
                interactive::run_logcat_stream(pool, Some(&serial), &args).await?;
            }
        }
        Commands::Jdwp { timeout_ms } => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client
                .call(Some(&serial), "device.jdwp", json!({"timeout_ms": timeout_ms}), &[])
                .await?;
            print!("{}", data["pids"].as_str().unwrap_or(""));
        }
        Commands::Bugreport { output } => {
            let pool = make_pool()?;
            let serial = pool.resolve_selector(&selector).await?;
            interactive::run_bugreport(pool, Some(&serial), &output).await?;
        }
        Commands::Emu { args } => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client
                .call(Some(&serial), "device.emu", json!({"command": args.join(" ")}), &[])
                .await?;
            print!("{}", data["output"].as_str().unwrap_or(""));
        }
        Commands::Install { flags, apk } => {
            let serial = resolve_serial(&client, &selector).await?;
            let abs = abs_path_buf(&apk);
            let mut opts = install_options(&flags, false);
            opts.no_streaming = flags.no_streaming;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.install_apks",
                    json!({
                        "mode": "single",
                        "paths": [abs],
                        "options": opts
                    }),
                    &[],
                )
                .await?;
            print_shell_result(&data);
        }
        Commands::InstallMultiple { flags, partial, apks } => {
            let serial = resolve_serial(&client, &selector).await?;
            let paths: Vec<PathBuf> = apks.iter().map(|p| abs_path_buf(p)).collect();
            let opts = install_options(&flags, partial);
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.install_apks",
                    json!({
                        "mode": "multiple",
                        "paths": paths,
                        "options": opts
                    }),
                    &[],
                )
                .await?;
            print_shell_result(&data);
        }
        Commands::InstallMultiPackage { flags, apks } => {
            let serial = resolve_serial(&client, &selector).await?;
            let paths: Vec<PathBuf> = apks.iter().map(|p| abs_path_buf(p)).collect();
            let opts = install_options(&flags, false);
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.install_apks",
                    json!({
                        "mode": "multi-package",
                        "paths": paths,
                        "options": opts
                    }),
                    &[],
                )
                .await?;
            print_shell_result(&data);
        }
        Commands::Uninstall { keep_data, package } => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.uninstall",
                    json!({"package": package, "keep_data": keep_data}),
                    &[],
                )
                .await?;
            if let Some(out) = data.get("stdout").and_then(|v| v.as_str()) {
                print!("{out}");
            }
            if let Some(err) = data.get("stderr").and_then(|v| v.as_str())
                && !err.is_empty()
            {
                eprint!("{err}");
            }
            let code = data["exit_code"].as_i64().unwrap_or(0) as i32;
            if code != 0 {
                std::process::exit(code);
            }
        }
        Commands::DisableVerity => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.verity", json!({"enable": false}), &[]).await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::EnableVerity => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.verity", json!({"enable": true}), &[]).await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::GetState => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.get_state", json!({}), &[]).await?;
            println!("{}", data["state"].as_str().unwrap_or(""));
        }
        Commands::GetSerialno => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.get_serialno", json!({}), &[]).await?;
            println!("{}", data["serialno"].as_str().unwrap_or(""));
        }
        Commands::GetDevpath => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.get_devpath", json!({}), &[]).await?;
            println!("{}", data["devpath"].as_str().unwrap_or(""));
        }
        Commands::WaitForDevice { timeout_ms } | Commands::WaitForAnyDevice { timeout_ms } => {
            wait_cmd(&client, &selector, "any", "device", timeout_ms).await?;
        }
        Commands::WaitForUsbDevice { timeout_ms } => {
            wait_cmd(&client, &selector, "usb", "device", timeout_ms).await?;
        }
        Commands::WaitForLocalDevice { timeout_ms } => {
            wait_cmd(&client, &selector, "local", "device", timeout_ms).await?;
        }
        Commands::WaitForRecovery { timeout_ms } | Commands::WaitForAnyRecovery { timeout_ms } => {
            wait_cmd(&client, &selector, "any", "recovery", timeout_ms).await?;
        }
        Commands::WaitForUsbRecovery { timeout_ms } => {
            wait_cmd(&client, &selector, "usb", "recovery", timeout_ms).await?;
        }
        Commands::WaitForLocalRecovery { timeout_ms } => {
            wait_cmd(&client, &selector, "local", "recovery", timeout_ms).await?;
        }
        Commands::WaitForRescue { timeout_ms } | Commands::WaitForAnyRescue { timeout_ms } => {
            wait_cmd(&client, &selector, "any", "rescue", timeout_ms).await?;
        }
        Commands::WaitForUsbRescue { timeout_ms } => {
            wait_cmd(&client, &selector, "usb", "rescue", timeout_ms).await?;
        }
        Commands::WaitForLocalRescue { timeout_ms } => {
            wait_cmd(&client, &selector, "local", "rescue", timeout_ms).await?;
        }
        Commands::WaitForSideload { timeout_ms } | Commands::WaitForAnySideload { timeout_ms } => {
            wait_cmd(&client, &selector, "any", "sideload", timeout_ms).await?;
        }
        Commands::WaitForUsbSideload { timeout_ms } => {
            wait_cmd(&client, &selector, "usb", "sideload", timeout_ms).await?;
        }
        Commands::WaitForLocalSideload { timeout_ms } => {
            wait_cmd(&client, &selector, "local", "sideload", timeout_ms).await?;
        }
        Commands::WaitForBootloader { timeout_ms } | Commands::WaitForAnyBootloader { timeout_ms } => {
            wait_cmd(&client, &selector, "any", "bootloader", timeout_ms).await?;
        }
        Commands::WaitForUsbBootloader { timeout_ms } => {
            wait_cmd(&client, &selector, "usb", "bootloader", timeout_ms).await?;
        }
        Commands::WaitForLocalBootloader { timeout_ms } => {
            wait_cmd(&client, &selector, "local", "bootloader", timeout_ms).await?;
        }
        Commands::WaitForDisconnect { timeout_ms } | Commands::WaitForAnyDisconnect { timeout_ms } => {
            wait_cmd(&client, &selector, "any", "disconnect", timeout_ms).await?;
        }
        Commands::WaitForUsbDisconnect { timeout_ms } => {
            wait_cmd(&client, &selector, "usb", "disconnect", timeout_ms).await?;
        }
        Commands::WaitForLocalDisconnect { timeout_ms } => {
            wait_cmd(&client, &selector, "local", "disconnect", timeout_ms).await?;
        }
        Commands::Remount { auto_reboot } => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client
                .call(Some(&serial), "device.remount", json!({"auto_reboot": auto_reboot}), &[])
                .await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Reboot { target } => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client
                .call(Some(&serial), "device.reboot", json!({"target": target}), &[])
                .await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Sideload { ota } => {
            let pool = make_pool()?;
            let serial = pool.resolve_selector(&selector).await?;
            interactive::run_sideload(pool, Some(&serial), &ota).await?;
        }
        Commands::Root => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.root", json!({}), &[]).await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Unroot => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.unroot", json!({}), &[]).await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Usb => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.usb", json!({}), &[]).await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Tcpip { tcp_port } => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "device.tcpip", json!({"port": tcp_port}), &[]).await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Reconnect { scope } => {
            let serial = resolve_optional_serial(&client, &selector).await?;
            let (data, _) = client
                .call(serial.as_deref(), "devices.reconnect", json!({"scope": scope}), &[])
                .await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Attach => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "devices.attach", json!({}), &[]).await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Detach => {
            let serial = resolve_serial(&client, &selector).await?;
            let (data, _) = client.call(Some(&serial), "devices.detach", json!({}), &[]).await?;
            println!("{}", data["message"].as_str().unwrap_or(""));
        }
        Commands::Bench { iterations, include_input, include_cli_spawn, include_transfer, json_out } => {
            let serial = resolve_serial(&client, &selector).await?;
            bench::run_benchmark(
                &client,
                &serial,
                bench::BenchOptions {
                    iterations,
                    include_input_tap: include_input,
                    include_cli_spawn,
                    include_transfer,
                    json_out,
                },
            )
            .await?;
        }
        other => {
            let _ = handle_agent_cmd(&client, &selector, other).await?;
        }
    }

    Ok(())
}

async fn wait_cmd(
    client: &DaemonClient,
    selector: &DeviceSelector,
    transport: &str,
    state: &str,
    timeout_ms: u64,
) -> anyhow::Result<()> {
    let serial = resolve_optional_serial(client, selector).await?;
    let _ = client
        .call(
            serial.as_deref(),
            "devices.wait_for",
            json!({"transport": transport, "state": state, "timeout_ms": timeout_ms}),
            &[],
        )
        .await?;
    Ok(())
}

fn build_selector(cli: &Cli) -> DeviceSelector {
    if let Some(ref s) = cli.serial
        && !s.trim().is_empty()
    {
        return DeviceSelector::Serial(s.trim().to_string());
    }
    if cli.usb_only {
        return DeviceSelector::UsbOnly;
    }
    if cli.emulator_only {
        return DeviceSelector::EmulatorOnly;
    }
    if let Some(tid) = cli.transport_id {
        return DeviceSelector::TransportId(tid);
    }
    DeviceSelector::Default
}

fn print_shell_result(data: &serde_json::Value) {
    if let Some(out) = data.get("stdout").and_then(|v| v.as_str()) {
        print!("{out}");
    }
    if let Some(err) = data.get("stderr").and_then(|v| v.as_str())
        && !err.is_empty()
    {
        eprint!("{err}");
    }
    let code = data["exit_code"].as_i64().unwrap_or(0) as i32;
    if code != 0 {
        std::process::exit(code);
    }
}

fn install_options(flags: &crate::commands::InstallFlags, partial: bool) -> fast_adb_core::InstallOptions {
    fast_adb_core::InstallOptions {
        replace: flags.replace,
        allow_test: flags.allow_test,
        downgrade: flags.downgrade,
        grant_perms: flags.grant_perms,
        instant: flags.instant,
        partial,
        no_streaming: flags.no_streaming,
        abi: flags.abi.clone(),
        forward_lock: flags.forward_lock,
        sdcard: flags.sdcard,
        streaming: flags.streaming,
        fastdeploy: flags.fastdeploy,
        no_fastdeploy: flags.no_fastdeploy,
        force_agent: flags.force_agent,
        date_check_agent: flags.date_check_agent,
        version_check_agent: flags.version_check_agent,
    }
}

fn server_listen_addr(cli: &Cli) -> anyhow::Result<SocketAddr> {
    if let Some(ref spec) = cli.adb_socket {
        let stripped = spec.strip_prefix("tcp:").unwrap_or(spec);
        let normalized = stripped.replace("localhost:", "127.0.0.1:");
        if let Ok(addr) = normalized.parse::<SocketAddr>() {
            return Ok(addr);
        }
    }
    let host = if cli.listen_all { "0.0.0.0" } else { "127.0.0.1" };
    let port = cli.adb_port.unwrap_or(5037);
    Ok(format!("{host}:{port}").parse()?)
}

fn make_compat_pool(cli: &Cli, bind: SocketAddr) -> anyhow::Result<Arc<DevicePool>> {
    let mode = parse_transport_mode(&cli.transport)?;
    let mut addr = resolve_adb_server_addr(cli)?;
    if addr.is_none() || addr.is_some_and(|a| a.port() == bind.port()) {
        // Avoid self-recursion when the compatibility server itself owns the ADB server port.
        addr = Some(SocketAddr::from(([127, 0, 0, 1], 0)));
    }
    Ok(Arc::new(DevicePool::new(mode, !cli.no_agent, addr)?))
}

fn resolve_adb_server_addr(cli: &Cli) -> anyhow::Result<Option<SocketAddr>> {
    if let Some(ref srv) = cli.adb_server {
        return Ok(Some(srv.parse::<SocketAddr>()?));
    }
    if let Some(ref spec) = cli.adb_socket {
        let stripped = spec.strip_prefix("tcp:").unwrap_or(spec);
        let normalized = stripped.replace("localhost:", "127.0.0.1:");
        return Ok(Some(normalized.parse::<SocketAddr>()?));
    }
    if cli.adb_host.is_some() || cli.adb_port.is_some() {
        let host = cli
            .adb_host
            .as_deref()
            .unwrap_or("127.0.0.1")
            .replace("localhost", "127.0.0.1");
        let port = cli.adb_port.unwrap_or(5037);
        return Ok(Some(format!("{host}:{port}").parse::<SocketAddr>()?));
    }
    Ok(None)
}

fn parse_transport_mode(s: &str) -> anyhow::Result<TransportMode> {
    match s.to_lowercase().as_str() {
        "auto" => Ok(TransportMode::Auto),
        "direct" => Ok(TransportMode::Direct),
        "adb-server" | "adb_server" | "server" => Ok(TransportMode::AdbServer),
        other => anyhow::bail!("Invalid --transport value '{other}' (expected auto|direct|adb-server)"),
    }
}

fn init_tracing(verbose: bool) {
    let adb_trace = std::env::var("ADB_TRACE")
        .ok()
        .is_some_and(|v| !v.trim().is_empty());
    let default_filter = if verbose || adb_trace { "debug" } else { "warn" };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

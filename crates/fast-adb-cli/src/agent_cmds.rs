/**
 * [INPUT]: depends on crate::daemon_client::DaemonClient, fast_adb_core::DeviceSelector, serde_json::{Value, json}, std::path::PathBuf
 * [OUTPUT]: provides selector resolution helpers and handle_agent_cmd dispatching AI Agent CLI subcommands
 * [POS]: AI-agent subcommand handler within fast-adb-cli; extracted from main.rs to keep both files well under 800 lines
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::path::PathBuf;

use fast_adb_core::DeviceSelector;
use serde_json::{Value, json};

use crate::commands::Commands;
use crate::daemon_client::DaemonClient;

pub async fn resolve_optional_serial(
    client: &DaemonClient,
    selector: &DeviceSelector,
) -> anyhow::Result<Option<String>> {
    match selector {
        DeviceSelector::Serial(s) => Ok(Some(s.clone())),
        DeviceSelector::Default => Ok(None),
        _ => Ok(Some(resolve_serial(client, selector).await?)),
    }
}

pub async fn resolve_serial(
    client: &DaemonClient,
    selector: &DeviceSelector,
) -> anyhow::Result<String> {
    match selector {
        DeviceSelector::Serial(s) => Ok(s.clone()),
        DeviceSelector::Default => {
            let (data, _) = client.call(None, "device.info", json!({}), &[]).await?;
            data["serial"]
                .as_str()
                .map(ToString::to_string)
                .ok_or_else(|| anyhow::anyhow!("No Android device connected"))
        }
        DeviceSelector::UsbOnly => {
            let (data, _) = client
                .call(None, "devices.list", json!({"discover": true}), &[])
                .await?;
            let list = data.as_array().cloned().unwrap_or_default();
            let hits: Vec<_> = list
                .into_iter()
                .filter(|d| {
                    let s = d["serial"].as_str().unwrap_or("");
                    !s.contains(':') && !s.starts_with("emulator-")
                })
                .collect();
            match hits.len() {
                0 => anyhow::bail!("No USB device connected"),
                1 => Ok(hits[0]["serial"].as_str().unwrap().to_string()),
                _ => anyhow::bail!("Multiple USB devices connected; specify -s <serial>"),
            }
        }
        DeviceSelector::EmulatorOnly => {
            let (data, _) = client
                .call(None, "devices.list", json!({"discover": true}), &[])
                .await?;
            let list = data.as_array().cloned().unwrap_or_default();
            list.into_iter()
                .find(|d| {
                    let s = d["serial"].as_str().unwrap_or("");
                    s.contains(':') || s.starts_with("emulator-")
                })
                .and_then(|d| d["serial"].as_str().map(ToString::to_string))
                .ok_or_else(|| anyhow::anyhow!("No emulator/TCP device connected"))
        }
        DeviceSelector::TransportId(tid) => {
            let (data, _) = client
                .call(None, "devices.list", json!({"discover": false}), &[])
                .await?;
            let list = data.as_array().cloned().unwrap_or_default();
            list.into_iter()
                .find(|d| d["transport_id"].as_u64() == Some(*tid as u64))
                .and_then(|d| d["serial"].as_str().map(ToString::to_string))
                .ok_or_else(|| anyhow::anyhow!("No device with transport_id:{tid}"))
        }
    }
}

pub async fn handle_agent_cmd(
    client: &DaemonClient,
    selector: &DeviceSelector,
    cmd: Commands,
) -> anyhow::Result<Option<Commands>> {
    match cmd {
        Commands::Info => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client.call(Some(&serial), "device.info", json!({}), &[]).await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Tap { x, y, duration_ms } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.tap",
                    json!({"x": x, "y": y, "duration_ms": duration_ms}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::DoubleTap { x, y, interval_ms } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.double_tap",
                    json!({"x": x, "y": y, "interval_ms": interval_ms}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::LongPress { x, y, duration_ms } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.long_press",
                    json!({"x": x, "y": y, "duration_ms": duration_ms}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::TapText {
            query,
            contains,
            desc,
            resource_id,
            ref_id,
        } => {
            let serial = resolve_serial(client, selector).await?;
            let mut params = serde_json::Map::new();
            if let Some(r) = ref_id {
                params.insert("ref".to_string(), json!(r));
            }
            if !query.is_empty() {
                if contains {
                    params.insert("text_contains".to_string(), json!(query));
                } else {
                    params.insert("text".to_string(), json!(query));
                }
            }
            if let Some(d) = desc {
                params.insert("desc_contains".to_string(), json!(d));
            }
            if let Some(id) = resource_id {
                params.insert("resource_id".to_string(), json!(id));
            }
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.tap_element",
                    Value::Object(params),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Find {
            text,
            text_contains,
            desc,
            resource_id,
            class_name,
            ref_id,
        } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.find",
                    json!({"ref": ref_id, "text": text, "text_contains": text_contains, "desc": desc, "resource_id": resource_id, "class_name": class_name}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
            steps,
        } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.swipe",
                    json!({"x1": x1, "y1": y1, "x2": x2, "y2": y2, "duration_ms": duration_ms, "steps": steps}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Text { text, clear } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.text",
                    json!({"text": text, "clear": clear}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Key { key, long_press } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.key",
                    json!({"key": key, "long_press": long_press}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::Screenshot {
            output,
            format,
            quality,
            max_width,
        } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, bin) = client
                .call(
                    Some(&serial),
                    "device.screenshot",
                    json!({"format": format, "quality": quality, "max_width": max_width}),
                    &[],
                )
                .await?;
            tokio::fs::write(&output, &bin).await?;
            println!(
                "Saved {} ({} bytes, {}x{}, total={:.1}ms, capture={:.1}ms, encode={:.1}ms, via_agent={})",
                output.display(),
                bin.len(),
                data["width"].as_u64().unwrap_or(0),
                data["height"].as_u64().unwrap_or(0),
                data["total_ms"].as_f64().unwrap_or(0.0),
                data["capture_ms"].as_f64().unwrap_or(0.0),
                data["encode_ms"].as_f64().unwrap_or(0.0),
                data["via_agent"].as_bool().unwrap_or(false),
            );
        }
        Commands::UiTree {
            format,
            compact,
            interactive_only,
        } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.ui_tree",
                    json!({"format": format, "compact": compact, "interactive_only": interactive_only}),
                    &[],
                )
                .await?;
            if format == "compact"
                && let Some(text) = data.get("text").and_then(|v| v.as_str())
            {
                println!(
                    "# {} nodes ({:.1}ms, via_agent={})",
                    data["node_count"].as_u64().unwrap_or(0),
                    data["total_ms"].as_f64().unwrap_or(0.0),
                    data["via_agent"].as_bool().unwrap_or(false),
                );
                println!("{text}");
            } else if format == "xml"
                && let Some(xml) = data.get("xml").and_then(|v| v.as_str())
            {
                println!("{xml}");
            } else {
                println!("{}", serde_json::to_string_pretty(&data)?);
            }
        }
        Commands::Act {
            actions_json,
            output_screenshot,
        } => {
            let serial = resolve_serial(client, selector).await?;
            let actions: Value = serde_json::from_str(&actions_json)?;
            let (data, bin) = client
                .call(
                    Some(&serial),
                    "device.act",
                    json!({"actions": actions}),
                    &[],
                )
                .await?;
            if let Some(path) = output_screenshot
                && !bin.is_empty()
            {
                tokio::fs::write(&path, &bin).await?;
            }
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::AppLaunch { package } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.app_launch",
                    json!({"package": package}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        Commands::AppStop { package } => {
            let serial = resolve_serial(client, selector).await?;
            let (data, _) = client
                .call(
                    Some(&serial),
                    "device.app_stop",
                    json!({"package": package}),
                    &[],
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        other => return Ok(Some(other)),
    }
    Ok(None)
}

pub fn abs_path_buf(p: &PathBuf) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| {
        if p.is_absolute() {
            p.clone()
        } else {
            std::env::current_dir()
                .map(|d| d.join(p))
                .unwrap_or_else(|_| p.clone())
        }
    })
}

pub fn abs_path_str(s: &str) -> String {
    abs_path_buf(&PathBuf::from(s))
        .to_string_lossy()
        .into_owned()
}

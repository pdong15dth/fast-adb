/**
 * [INPUT]: depends on crate::daemon_client::DaemonClient, std::process::Command (`adb.exe` & current_exe), image, serde::Serialize, serde_json::json
 * [OUTPUT]: provides BenchOptions and run_benchmark comparing stock adb.exe, fast-adb CLI spawn, and hot fast-adb Daemon/MCP IPC across 19 same-output/interleaved operations
 * [POS]: 1:1 verification & profiling tool within fast-adb-cli; covers discovery, shell, exec-out, forwarding, logcat, 5 MB transfer, 50-file recursive sync, screenshot, ui-tree, and input
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, ImageFormat};
use serde::Serialize;
use serde_json::json;

use crate::daemon_client::DaemonClient;

const TRANSFER_SIZE_BYTES: usize = 5 * 1024 * 1024;
const DIR_FILE_COUNT: usize = 50;
const DIR_FILE_BYTES: usize = 4096;
const REMOTE_BENCH_XML: &str = "/data/local/tmp/adb_bench.xml";
const REMOTE_BENCH_BIN: &str = "/data/local/tmp/fast_adb_bench_5m.bin";
const REMOTE_BENCH_DIR: &str = "/data/local/tmp/fast_adb_bench_dir";

pub struct BenchOptions {
    pub iterations: usize,
    pub include_input_tap: bool,
    pub include_cli_spawn: bool,
    pub include_transfer: bool,
    pub json_out: Option<PathBuf>,
}

#[derive(Clone, Serialize)]
pub struct StatSummary {
    pub min_ms: f64,
    pub avg_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub last_size: usize,
    pub throughput_mb_s: Option<f64>,
}

#[derive(Clone, Serialize)]
pub struct BenchRow {
    pub operation: String,
    pub adb: StatSummary,
    pub fast_daemon: StatSummary,
    pub fast_cli_spawn: Option<StatSummary>,
    pub speedup_daemon_vs_adb: f64,
    pub speedup_cli_vs_adb: Option<f64>,
    pub same_output: bool,
    pub interleaved: bool,
    pub note: String,
}

#[derive(Serialize)]
pub struct BenchReport {
    pub serial: String,
    pub iterations: usize,
    pub dir_iterations: usize,
    pub measurement_order: String,
    pub adb_version: String,
    pub fast_adb_version: String,
    pub device_model: Option<String>,
    pub android_version: Option<String>,
    pub sdk_int: Option<u64>,
    pub resolution: Option<String>,
    pub rows: Vec<BenchRow>,
}

pub async fn run_benchmark(
    client: &DaemonClient,
    serial: &str,
    opts: BenchOptions,
) -> anyhow::Result<()> {
    let iters = opts.iterations.max(1);
    let dir_iters = iters;
    let temp_dir = std::env::temp_dir().join("fast_adb_1to1_bench");
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir)?;

    let local_bin_src = temp_dir.join("bench_5m_src.bin");
    let local_bin_dst = temp_dir.join("bench_5m_dst.bin");
    let local_dir_src = temp_dir.join("dir_src");
    let local_dir_dst = temp_dir.join("dir_dst");
    let local_shot_out = temp_dir.join("shot.bin");

    let adb_version = read_adb_version();
    println!("=== fast-adb 1:1 Fair Benchmark Suite (19 Operations) ===");
    println!(
        "serial={serial}, iterations={iters} (dir={dir_iters}), warmup=1, order=interleaved, cli_spawn={}, transfer={}",
        opts.include_cli_spawn, opts.include_transfer
    );
    println!("adb={adb_version}");

    if opts.include_transfer {
        std::fs::write(&local_bin_src, make_pseudo_random_bytes(TRANSFER_SIZE_BYTES))?;
        std::fs::create_dir_all(&local_dir_src)?;
        let chunk = make_pseudo_random_bytes(DIR_FILE_BYTES);
        for i in 0..DIR_FILE_COUNT {
            std::fs::write(local_dir_src.join(format!("file_{i:02}.dat")), &chunk)?;
        }
    }

    // -------------------------------------------------------------------------
    // Phase 1: Stop warm agent so stock adb.exe has exclusive UiAutomation.
    // Stock adb ui-tree cannot run while the warm agent holds UiAutomation, so
    // the two ui-tree rows are measured in separate phases (noted in JSON).
    // -------------------------------------------------------------------------
    let _ = client.call_if_running("daemon.shutdown", json!({})).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    let _ = run_stock_adb(serial, &["shell", "pkill -f com.fastadb.agent.Main || true"]);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Warm up stock adb.exe (exclusive UiAutomation)
    let _ = run_stock_adb(serial, &["shell", "echo", "ok"])?;
    let _ = run_stock_adb(serial, &["exec-out", "screencap", "-p"])?;
    let _ = run_stock_adb(serial, &["logcat", "-d", "-t", "50"])?;
    let _ = run_stock_adb(
        serial,
        &[
            "shell",
            &format!("uiautomator dump {REMOTE_BENCH_XML} >/dev/null 2>&1 && cat {REMOTE_BENCH_XML}"),
        ],
    )?;
    if opts.include_transfer {
        let _ = run_stock_adb(serial, &["push", s(&local_bin_src), REMOTE_BENCH_BIN])?;
        let _ = run_stock_adb(serial, &["pull", REMOTE_BENCH_BIN, s(&local_bin_dst)])?;
    }

    // Known screen state for UI measurements
    prepare_ui_state(serial).await;
    let adb_ui_xml = measure_sync(iters, None, || {
        Ok(run_stock_adb(
            serial,
            &["shell", &format!("uiautomator dump {REMOTE_BENCH_XML} >/dev/null 2>&1 && cat {REMOTE_BENCH_XML}")],
        )?
        .len())
    })?;

    // -------------------------------------------------------------------------
    // Phase 2: Warm up fast-adb Daemon + on-device warm agent
    // -------------------------------------------------------------------------
    let (info, _) = client.call(Some(serial), "device.info", json!({}), &[]).await?;
    let _ = client.call(Some(serial), "device.shell", json!({"command": "echo ok"}), &[]).await?;
    let _ = client.call(Some(serial), "device.screenshot", json!({"format": "jpeg", "quality": 80, "max_width": 1024}), &[]).await?;
    let _ = client.call(Some(serial), "device.screenshot", json!({"format": "png", "quality": 100, "max_width": 0}), &[]).await?;
    let _ = client.call(Some(serial), "device.ui_tree", json!({"format": "xml", "compact": false}), &[]).await?;
    let _ = client.call(Some(serial), "device.ui_tree", json!({"format": "compact", "compact": true}), &[]).await?;

    prepare_ui_state(serial).await;
    let fast_ui_xml = measure_async(iters, None, || async {
        let (v, _) = client.call(Some(serial), "device.ui_tree", json!({"format": "xml", "compact": false}), &[]).await?;
        Ok(v["xml"].as_str().map(|x| x.len()).unwrap_or(0))
    }).await?;
    let fast_ui_compact = measure_async(iters, None, || async {
        let (v, _) = client.call(Some(serial), "device.ui_tree", json!({"format": "compact", "compact": true}), &[]).await?;
        Ok(v["text"].as_str().map(|x| x.len()).unwrap_or(0))
    }).await?;

    // -------------------------------------------------------------------------
    // Interleaved measurements: alternate old/new order every iteration so
    // drift, thermal state, and background load affect both sides equally.
    // -------------------------------------------------------------------------
    println!("[1/3] Measuring stock adb.exe vs fast-adb Daemon/MCP (interleaved per iteration)...");

    let (adb_devices, fast_devices) = measure_pair(iters, None,
        || Ok(run_stock_adb_global(&["devices", "-l"])?.len()),
        || async {
            let (v, _) = client.call(None, "devices.list", json!({"discover": false}), &[]).await?;
            Ok(serde_json::to_vec(&v).unwrap_or_default().len())
        }).await?;

    let (adb_state, fast_state) = measure_pair(iters, None,
        || Ok(run_stock_adb(serial, &["get-state"])?.len()),
        || async {
            let (v, _) = client.call(Some(serial), "device.get_state", json!({}), &[]).await?;
            Ok(v["state"].as_str().map(|x| x.len()).unwrap_or(0))
        }).await?;

    let (adb_serialno, fast_serialno) = measure_pair(iters, None,
        || Ok(run_stock_adb(serial, &["get-serialno"])?.len()),
        || async {
            let (v, _) = client.call(Some(serial), "device.get_serialno", json!({}), &[]).await?;
            Ok(v["serialno"].as_str().map(|x| x.len()).unwrap_or(0))
        }).await?;

    let (adb_shell, fast_shell) = measure_pair(iters, None,
        || Ok(run_stock_adb(serial, &["shell", "echo", "ok"])?.len()),
        || async {
            let (v, _) = client.call(Some(serial), "device.shell", json!({"command": "echo ok"}), &[]).await?;
            Ok(v["stdout"].as_str().map(|x| x.len()).unwrap_or(0))
        }).await?;

    let (adb_exec_out, fast_exec_out) = measure_pair(iters, None,
        || Ok(run_stock_adb(serial, &["exec-out", "id"])?.len()),
        || async {
            let (_, bin) = client.call(Some(serial), "device.exec_out", json!({"command": "id"}), &[]).await?;
            Ok(bin.len())
        }).await?;

    let (adb_forward, fast_forward) = measure_pair(iters, None,
        || {
            let _ = run_stock_adb(serial, &["forward", "tcp:19123", "tcp:19124"])?;
            let _ = run_stock_adb(serial, &["forward", "--remove", "tcp:19123"])?;
            Ok(0)
        },
        || async {
            let _ = client.call(Some(serial), "device.forward", json!({"local": "tcp:19123", "remote": "tcp:19124"}), &[]).await?;
            let _ = client.call(Some(serial), "device.forward_remove", json!({"local": "tcp:19123"}), &[]).await?;
            Ok(0)
        }).await?;

    let (adb_reverse, fast_reverse) = measure_pair(iters, None,
        || {
            let _ = run_stock_adb(serial, &["reverse", "tcp:19125", "tcp:19126"])?;
            let _ = run_stock_adb(serial, &["reverse", "--remove", "tcp:19125"])?;
            Ok(0)
        },
        || async {
            let _ = client.call(Some(serial), "device.reverse", json!({"remote": "tcp:19125", "local": "tcp:19126"}), &[]).await?;
            let _ = client.call(Some(serial), "device.reverse_remove", json!({"remote": "tcp:19125"}), &[]).await?;
            Ok(0)
        }).await?;

    let (adb_logcat, fast_logcat) = measure_pair(iters, None,
        || Ok(run_stock_adb(serial, &["logcat", "-d", "-t", "50"])?.len()),
        || async {
            let (v, _) = client.call(Some(serial), "device.logcat_dump", json!({"args": "-d -t 50"}), &[]).await?;
            Ok(v["stdout"].as_str().map(|x| x.len()).unwrap_or(0))
        }).await?;

    // Same-output screenshot comparison: full PNG vs full PNG
    prepare_ui_state(serial).await;
    let (adb_shot_png, fast_shot_png) = measure_pair(iters, None,
        || Ok(run_stock_adb(serial, &["exec-out", "screencap", "-p"])?.len()),
        || async {
            let (_, bin) = client.call(Some(serial), "device.screenshot", json!({"format": "png", "quality": 100, "max_width": 0}), &[]).await?;
            Ok(bin.len())
        }).await?;

    // Same-output screenshot comparison: JPEG 1024w q80 vs JPEG 1024w q80
    prepare_ui_state(serial).await;
    let (adb_shot_jpg, fast_shot_jpg) = measure_pair(iters, None,
        || {
            let png = run_stock_adb(serial, &["exec-out", "screencap", "-p"])?;
            let jpg = png_to_jpeg_1024(&png, 80)?;
            Ok(jpg.len())
        },
        || async {
            let (_, bin) = client.call(Some(serial), "device.screenshot", json!({"format": "jpeg", "quality": 80, "max_width": 1024}), &[]).await?;
            Ok(bin.len())
        }).await?;

    let (adb_key, fast_key) = measure_pair(iters, None,
        || {
            let _ = run_stock_adb(serial, &["shell", "input", "keyevent", "0"])?;
            Ok(0)
        },
        || async {
            let _ = client.call(Some(serial), "device.key", json!({"key": "0"}), &[]).await?;
            Ok(0)
        }).await?;

    let (adb_tap, fast_tap) = if opts.include_input_tap {
        let (a, f) = measure_pair(iters, None,
            || {
                let _ = run_stock_adb(serial, &["shell", "input", "tap", "0", "0"])?;
                Ok(0)
            },
            || async {
                let _ = client.call(Some(serial), "device.tap", json!({"x": 0.0, "y": 0.0}), &[]).await?;
                Ok(0)
            }).await?;
        (Some(a), Some(f))
    } else {
        (None, None)
    };

    let (adb_push, fast_push, adb_pull, fast_pull, adb_push_dir, fast_push_dir, adb_push_sync, fast_push_sync, adb_pull_dir, fast_pull_dir) = if opts.include_transfer {
        let payload = std::fs::read(&local_bin_src)?;

        let (adb_push, fast_push) = measure_pair(iters, Some(TRANSFER_SIZE_BYTES),
            || {
                let _ = run_stock_adb(serial, &["push", s(&local_bin_src), REMOTE_BENCH_BIN])?;
                Ok(TRANSFER_SIZE_BYTES)
            },
            || {
                let data = payload.clone();
                async move {
                    let _ = client.call(Some(serial), "device.push", json!({"remote": REMOTE_BENCH_BIN}), &data).await?;
                    Ok(TRANSFER_SIZE_BYTES)
                }
            }).await?;

        let (adb_pull, fast_pull) = measure_pair(iters, Some(TRANSFER_SIZE_BYTES),
            || {
                let _ = run_stock_adb(serial, &["pull", REMOTE_BENCH_BIN, s(&local_bin_dst)])?;
                Ok(TRANSFER_SIZE_BYTES)
            },
            || async {
                let (_, bytes) = client.call(Some(serial), "device.pull", json!({"remote": REMOTE_BENCH_BIN}), &[]).await?;
                Ok(bytes.len())
            }).await?;

        let (adb_push_dir, fast_push_dir) = measure_pair(dir_iters, None,
            || {
                let _ = run_stock_adb(serial, &["shell", &format!("rm -rf {REMOTE_BENCH_DIR}")])?;
                let _ = run_stock_adb(serial, &["push", s(&local_dir_src), REMOTE_BENCH_DIR])?;
                Ok(DIR_FILE_COUNT * DIR_FILE_BYTES)
            },
            || async {
                let _ = client.call(Some(serial), "device.shell", json!({"command": format!("rm -rf {REMOTE_BENCH_DIR}")}), &[]).await?;
                let _ = client.call(Some(serial), "device.push_path", json!({"locals": [s(&local_dir_src)], "remote": REMOTE_BENCH_DIR}), &[]).await?;
                Ok(DIR_FILE_COUNT * DIR_FILE_BYTES)
            }).await?;

        let (adb_push_sync, fast_push_sync) = measure_pair(dir_iters, None,
            || {
                let _ = run_stock_adb(serial, &["push", "--sync", s(&local_dir_src), REMOTE_BENCH_DIR])?;
                Ok(0)
            },
            || async {
                let _ = client.call(Some(serial), "device.push_path", json!({"locals": [s(&local_dir_src)], "remote": REMOTE_BENCH_DIR, "options": {"sync_only": true}}), &[]).await?;
                Ok(0)
            }).await?;

        let (adb_pull_dir, fast_pull_dir) = measure_pair(dir_iters, None,
            || {
                let _ = std::fs::remove_dir_all(&local_dir_dst);
                let _ = run_stock_adb(serial, &["pull", REMOTE_BENCH_DIR, s(&local_dir_dst)])?;
                Ok(DIR_FILE_COUNT * DIR_FILE_BYTES)
            },
            || async {
                let _ = std::fs::remove_dir_all(&local_dir_dst);
                let _ = client.call(Some(serial), "device.pull_path", json!({"remotes": [REMOTE_BENCH_DIR], "local": s(&local_dir_dst)}), &[]).await?;
                Ok(DIR_FILE_COUNT * DIR_FILE_BYTES)
            }).await?;

        (
            Some(adb_push), Some(fast_push),
            Some(adb_pull), Some(fast_pull),
            Some(adb_push_dir), Some(fast_push_dir),
            Some(adb_push_sync), Some(fast_push_sync),
            Some(adb_pull_dir), Some(fast_pull_dir),
        )
    } else {
        (None, None, None, None, None, None, None, None, None, None)
    };

    // -------------------------------------------------------------------------
    // Phase 3: fast-adb CLI spawn mode
    // -------------------------------------------------------------------------
    let exe = std::env::current_exe()?;
    let port_str = client.addr().port().to_string();
    let cli = if opts.include_cli_spawn {
        println!("[2/3] Measuring fast-adb (CLI process spawn)...");
        let shot_path = s(&local_shot_out).to_string();
        let d = measure_sync(iters, None, || Ok(run_fast_cli(&exe, &port_str, None, &["devices", "-l"])?.len()))?;
        let st = measure_sync(iters, None, || Ok(run_fast_cli(&exe, &port_str, Some(serial), &["get-state"])?.len()))?;
        let sn = measure_sync(iters, None, || Ok(run_fast_cli(&exe, &port_str, Some(serial), &["get-serialno"])?.len()))?;
        let sh = measure_sync(iters, None, || Ok(run_fast_cli(&exe, &port_str, Some(serial), &["shell", "echo", "ok"])?.len()))?;
        let eo = measure_sync(iters, None, || Ok(run_fast_cli(&exe, &port_str, Some(serial), &["exec-out", "id"])?.len()))?;
        let fw = measure_sync(iters, None, || {
            let _ = run_fast_cli(&exe, &port_str, Some(serial), &["forward", "tcp:19123", "tcp:19124"])?;
            let _ = run_fast_cli(&exe, &port_str, Some(serial), &["forward", "--remove", "tcp:19123"])?;
            Ok(0)
        })?;
        let rv = measure_sync(iters, None, || {
            let _ = run_fast_cli(&exe, &port_str, Some(serial), &["reverse", "tcp:19125", "tcp:19126"])?;
            let _ = run_fast_cli(&exe, &port_str, Some(serial), &["reverse", "--remove", "tcp:19125"])?;
            Ok(0)
        })?;
        let lc = measure_sync(iters, None, || Ok(run_fast_cli(&exe, &port_str, Some(serial), &["logcat", "-d", "-t", "50"])?.len()))?;
        let sj = measure_sync(iters, None, || {
            let _ = run_fast_cli(&exe, &port_str, Some(serial), &["screenshot", "-o", &shot_path, "--format", "jpeg", "--quality", "80", "--max-width", "1024"])?;
            Ok(std::fs::metadata(&local_shot_out).map(|m| m.len() as usize).unwrap_or(0))
        })?;
        let sp = measure_sync(iters, None, || {
            let _ = run_fast_cli(&exe, &port_str, Some(serial), &["screenshot", "-o", &shot_path, "--format", "png", "--quality", "100", "--max-width", "0"])?;
            Ok(std::fs::metadata(&local_shot_out).map(|m| m.len() as usize).unwrap_or(0))
        })?;
        let ui = measure_sync(iters, None, || Ok(run_fast_cli(&exe, &port_str, Some(serial), &["ui-tree", "--format", "compact"])?.len()))?;
        let uix = measure_sync(iters, None, || Ok(run_fast_cli(&exe, &port_str, Some(serial), &["ui-tree", "--format", "xml"])?.len()))?;
        let k = measure_sync(iters, None, || { let _ = run_fast_cli(&exe, &port_str, Some(serial), &["key", "0"])?; Ok(0) })?;
        let t = if opts.include_input_tap {
            Some(measure_sync(iters, None, || { let _ = run_fast_cli(&exe, &port_str, Some(serial), &["tap", "0", "0"])?; Ok(0) })?)
        } else { None };
        let (pu, pl, pd, ps, pld) = if opts.include_transfer {
            let pu = measure_sync(iters, Some(TRANSFER_SIZE_BYTES), || {
                let _ = run_fast_cli(&exe, &port_str, Some(serial), &["push", "-q", s(&local_bin_src), REMOTE_BENCH_BIN])?;
                Ok(TRANSFER_SIZE_BYTES)
            })?;
            let pl = measure_sync(iters, Some(TRANSFER_SIZE_BYTES), || {
                let _ = run_fast_cli(&exe, &port_str, Some(serial), &["pull", "-q", REMOTE_BENCH_BIN, s(&local_bin_dst)])?;
                Ok(TRANSFER_SIZE_BYTES)
            })?;
            let pd = measure_sync(dir_iters, None, || {
                let _ = run_fast_cli(&exe, &port_str, Some(serial), &["shell", &format!("rm -rf {REMOTE_BENCH_DIR}")])?;
                let _ = run_fast_cli(&exe, &port_str, Some(serial), &["push", "-q", s(&local_dir_src), REMOTE_BENCH_DIR])?;
                Ok(DIR_FILE_COUNT * DIR_FILE_BYTES)
            })?;
            let ps = measure_sync(dir_iters, None, || {
                let _ = run_fast_cli(&exe, &port_str, Some(serial), &["push", "-q", "--sync", s(&local_dir_src), REMOTE_BENCH_DIR])?;
                Ok(0)
            })?;
            let pld = measure_sync(dir_iters, None, || {
                let _ = std::fs::remove_dir_all(&local_dir_dst);
                let _ = run_fast_cli(&exe, &port_str, Some(serial), &["pull", "-q", REMOTE_BENCH_DIR, s(&local_dir_dst)])?;
                Ok(DIR_FILE_COUNT * DIR_FILE_BYTES)
            })?;
            (Some(pu), Some(pl), Some(pd), Some(ps), Some(pld))
        } else { (None, None, None, None, None) };
        Some((d, st, sn, sh, eo, fw, rv, lc, sj, sp, ui, uix, k, t, pu, pl, pd, ps, pld))
    } else {
        None
    };

    // Cleanup remote and local temp files
    let _ = client
        .call(Some(serial), "device.shell", json!({"command": format!("rm -rf {REMOTE_BENCH_XML} {REMOTE_BENCH_BIN} {REMOTE_BENCH_DIR}")}), &[])
        .await;
    let _ = std::fs::remove_dir_all(&temp_dir);

    let (cd, cst, csn, csh, ceo, cfw, crv, clc, csj, csp, cui, cuix, ck, ct, cpu, cpl, cpd, cps, cpld) = match cli {
        Some(t) => (
            Some(t.0), Some(t.1), Some(t.2), Some(t.3), Some(t.4), Some(t.5), Some(t.6), Some(t.7),
            Some(t.8), Some(t.9), Some(t.10), Some(t.11), Some(t.12), t.13, t.14, t.15, t.16, t.17, t.18,
        ),
        None => (None, None, None, None, None, None, None, None, None, None, None, None, None, None, None, None, None, None, None),
    };

    let mut rows = vec![
        make_row("devices -l", adb_devices, fast_devices, cd, true, true, ""),
        make_row("get-state", adb_state, fast_state, cst, true, true, ""),
        make_row("get-serialno", adb_serialno, fast_serialno, csn, true, true, ""),
        make_row("shell (echo ok)", adb_shell, fast_shell, csh, true, true, ""),
        make_row("exec-out (id)", adb_exec_out, fast_exec_out, ceo, true, true, ""),
        make_row("forward + remove", adb_forward, fast_forward, cfw, true, true, ""),
        make_row("reverse + remove", adb_reverse, fast_reverse, crv, true, true, ""),
        make_row("logcat -d -t 50", adb_logcat, fast_logcat, clc, true, true, ""),
        make_row("screenshot (PNG full)", adb_shot_png, fast_shot_png, csp, true, true, "same output: full PNG"),
        make_row("screenshot (JPEG 1024w)", adb_shot_jpg, fast_shot_jpg, csj, true, true, "adb: PNG + local resize/JPEG q80; fast: JPEG q80 1024w"),
        make_row("ui-tree (XML full)", adb_ui_xml.clone(), fast_ui_xml, cuix, true, false, "same output: full XML; separate phases because stock UiAutomation is exclusive"),
        make_row("ui-tree (compact)", adb_ui_xml, fast_ui_compact, cui, false, false, "optimized output: fast compact tree vs adb full XML"),
        make_row("input keyevent 0", adb_key, fast_key, ck, true, true, ""),
    ];
    if let (Some(a), Some(f)) = (adb_tap, fast_tap) {
        rows.push(make_row("input tap (0,0)", a, f, ct, true, true, ""));
    }
    if let (Some(a), Some(f)) = (adb_push, fast_push) {
        rows.push(make_row("push (5 MB binary)", a, f, cpu, true, true, ""));
    }
    if let (Some(a), Some(f)) = (adb_pull, fast_pull) {
        rows.push(make_row("pull (5 MB binary)", a, f, cpl, true, true, ""));
    }
    if let (Some(a), Some(f)) = (adb_push_dir, fast_push_dir) {
        rows.push(make_row("push -r (50 files)", a, f, cpd, true, true, ""));
    }
    if let (Some(a), Some(f)) = (adb_push_sync, fast_push_sync) {
        rows.push(make_row("push --sync (50 skip)", a, f, cps, true, true, ""));
    }
    if let (Some(a), Some(f)) = (adb_pull_dir, fast_pull_dir) {
        rows.push(make_row("pull -r (50 files)", a, f, cpld, true, true, ""));
    }

    print_table(&rows);

    let resolution = match (info["screen_width"].as_u64(), info["screen_height"].as_u64()) {
        (Some(w), Some(h)) => Some(format!("{w}x{h}")),
        _ => None,
    };
    let report = BenchReport {
        serial: serial.to_string(),
        iterations: iters,
        dir_iterations: dir_iters,
        measurement_order: "old/new alternate every iteration; ui-tree rows measured in separate phases (stock UiAutomation exclusive)".to_string(),
        adb_version,
        fast_adb_version: env!("CARGO_PKG_VERSION").to_string(),
        device_model: info["model"].as_str().map(ToString::to_string),
        android_version: info["android_version"].as_str().map(ToString::to_string),
        sdk_int: info["sdk_int"].as_u64(),
        resolution,
        rows,
    };
    if let Some(path) = opts.json_out {
        if let Some(parent) = path.parent() && !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, serde_json::to_string_pretty(&report)?)?;
        println!("Saved JSON report: {}", path.display());
    }
    Ok(())
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap_or("")
}

fn make_row(
    name: &str,
    adb: StatSummary,
    fast_daemon: StatSummary,
    fast_cli_spawn: Option<StatSummary>,
    same_output: bool,
    interleaved: bool,
    note: &str,
) -> BenchRow {
    let speedup_daemon_vs_adb = if fast_daemon.avg_ms > 0.0 { round2(adb.avg_ms / fast_daemon.avg_ms) } else { 0.0 };
    let speedup_cli_vs_adb = fast_cli_spawn.as_ref().map(|c| if c.avg_ms > 0.0 { round2(adb.avg_ms / c.avg_ms) } else { 0.0 });
    BenchRow {
        operation: name.to_string(),
        adb,
        fast_daemon,
        fast_cli_spawn,
        speedup_daemon_vs_adb,
        speedup_cli_vs_adb,
        same_output,
        interleaved,
        note: note.to_string(),
    }
}

fn print_table(rows: &[BenchRow]) {
    println!();
    println!("{:<24} | {:>10} | {:>10} | {:>10} | {:>9} | {:>10}", "Operation", "adb avg", "CLI spawn", "Daemon avg", "Daemon p95", "IPC Speedup");
    println!("{:-<24}-+-{:-<10}-+-{:-<10}-+-{:-<10}-+-{:-<9}-+-{:-<10}", "", "", "", "", "", "");
    for r in rows {
        let cli_str = r.fast_cli_spawn.as_ref().map(|c| format!("{:.1} ms", c.avg_ms)).unwrap_or_else(|| "-".to_string());
        println!("{:<24} | {:>7.1} ms | {:>10} | {:>7.1} ms | {:>6.1} ms | {:>9.1}x", r.operation, r.adb.avg_ms, cli_str, r.fast_daemon.avg_ms, r.fast_daemon.p95_ms, r.speedup_daemon_vs_adb);
    }
    println!();
    for r in rows {
        if let (Some(a_mb), Some(f_mb)) = (r.adb.throughput_mb_s, r.fast_daemon.throughput_mb_s) {
            println!("Throughput [{}]: adb={:.1} MB/s, fast-adb daemon={:.1} MB/s", r.operation, a_mb, f_mb);
        }
    }
    println!();
    for r in rows {
        if !r.note.is_empty() {
            println!("[{}] {}", r.operation, r.note);
        }
    }
}

fn read_adb_version() -> String {
    Command::new("adb").arg("version").output().ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .unwrap_or_else(|| "unknown".to_string())
}

fn run_stock_adb_global(args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let output = Command::new("adb").args(args).output()?;
    if !output.status.success() {
        anyhow::bail!("adb failed ({}): {}", output.status, String::from_utf8_lossy(&output.stderr));
    }
    Ok(output.stdout)
}

fn run_stock_adb(serial: &str, args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let output = Command::new("adb").arg("-s").arg(serial).args(args).output()?;
    if !output.status.success() {
        anyhow::bail!("adb failed ({}): {}", output.status, String::from_utf8_lossy(&output.stderr));
    }
    Ok(output.stdout)
}

fn run_fast_cli(exe: &Path, port: &str, serial: Option<&str>, args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let mut cmd = Command::new(exe);
    cmd.arg("--port").arg(port);
    if let Some(ser) = serial {
        cmd.arg("-s").arg(ser);
    }
    let output = cmd.args(args).output()?;
    if !output.status.success() {
        anyhow::bail!("fast-adb cli failed ({}): {}", output.status, String::from_utf8_lossy(&output.stderr));
    }
    Ok(output.stdout)
}

fn png_to_jpeg_1024(png: &[u8], quality: u8) -> anyhow::Result<Vec<u8>> {
    let img = image::load_from_memory_with_format(png, ImageFormat::Png)?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let resized = if w > 1024 {
        let target_h = ((h as f64) * 1024.0 / (w as f64)).round().max(1.0) as u32;
        image::imageops::resize(&rgba, 1024, target_h, FilterType::Triangle)
    } else {
        rgba
    };
    let rgb = DynamicImage::ImageRgba8(resized).to_rgb8();
    let (ow, oh) = rgb.dimensions();
    let mut buf = Vec::with_capacity(128 * 1024);
    let mut enc = JpegEncoder::new_with_quality(&mut buf, quality);
    enc.encode(rgb.as_raw(), ow, oh, ColorType::Rgb8.into())?;
    Ok(buf)
}

async fn prepare_ui_state(serial: &str) {
    let _ = run_stock_adb(serial, &["shell", "input", "keyevent", "KEYCODE_WAKEUP"]);
    let _ = run_stock_adb(serial, &["shell", "am force-stop com.android.settings"]);
    let _ = run_stock_adb(serial, &["shell", "am start -W -a android.settings.SETTINGS"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
}

async fn measure_pair<A, F, Fut>(
    iters: usize,
    transfer_bytes: Option<usize>,
    mut adb: A,
    mut fast: F,
) -> anyhow::Result<(StatSummary, StatSummary)>
where
    A: FnMut() -> anyhow::Result<usize>,
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<usize>>,
{
    let mut adb_samples = Vec::with_capacity(iters);
    let mut fast_samples = Vec::with_capacity(iters);
    let mut adb_last = 0usize;
    let mut fast_last = 0usize;
    for i in 0..iters {
        if i % 2 == 0 {
            let t0 = Instant::now();
            adb_last = adb()?;
            adb_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
            let t0 = Instant::now();
            fast_last = fast().await?;
            fast_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        } else {
            let t0 = Instant::now();
            fast_last = fast().await?;
            fast_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
            let t0 = Instant::now();
            adb_last = adb()?;
            adb_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    Ok((
        summarize(adb_samples, adb_last, transfer_bytes),
        summarize(fast_samples, fast_last, transfer_bytes),
    ))
}

fn measure_sync<F>(iters: usize, transfer_bytes: Option<usize>, mut f: F) -> anyhow::Result<StatSummary>
where F: FnMut() -> anyhow::Result<usize> {
    let mut samples = Vec::with_capacity(iters);
    let mut last_size = 0;
    for _ in 0..iters {
        let t0 = Instant::now();
        last_size = f()?;
        samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(summarize(samples, last_size, transfer_bytes))
}

async fn measure_async<F, Fut>(iters: usize, transfer_bytes: Option<usize>, mut f: F) -> anyhow::Result<StatSummary>
where F: FnMut() -> Fut, Fut: std::future::Future<Output = anyhow::Result<usize>> {
    let mut samples = Vec::with_capacity(iters);
    let mut last_size = 0;
    for _ in 0..iters {
        let t0 = Instant::now();
        last_size = f().await?;
        samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(summarize(samples, last_size, transfer_bytes))
}

fn summarize(mut samples: Vec<f64>, last_size: usize, transfer_bytes: Option<usize>) -> StatSummary {
    samples.sort_by(|a, b| a.total_cmp(b));
    let n = samples.len();
    let avg_ms = samples.iter().sum::<f64>() / n as f64;
    let p50_ms = samples[(n - 1) / 2];
    let p95_ms = samples[((n as f64 * 0.95).ceil() as usize).saturating_sub(1).min(n - 1)];
    let throughput_mb_s = transfer_bytes.map(|b| round2((b as f64 / (1024.0 * 1024.0)) / (avg_ms / 1000.0).max(0.0001)));
    StatSummary { min_ms: round2(samples[0]), avg_ms: round2(avg_ms), p50_ms: round2(p50_ms), p95_ms: round2(p95_ms), last_size, throughput_mb_s }
}

fn make_pseudo_random_bytes(size: usize) -> Vec<u8> {
    let mut buf = vec![0u8; size];
    let mut state: u64 = 0x5f37_59df_1234_5678;
    for byte in &mut buf {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        *byte = (state >> 33) as u8;
    }
    buf
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

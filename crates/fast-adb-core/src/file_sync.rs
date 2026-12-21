/**
 * [INPUT]: depends on fast_adb_protocol::sync, serde::{Deserialize, Serialize}, crate::device::Device
 * [OUTPUT]: provides PushOptions, PullOptions, TransferStats, push_paths, pull_paths, sync_product_out
 * [POS]: recursive file & partition transfer engine within fast-adb-core; implements `--sync`, `-n` dry-run, `-a` preserve mtime, and v2 LZ4/Brotli/Zstd compression with v1 fallback
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use fast_adb_protocol::{
    SyncCompression, sync_list, sync_quit, sync_recv, sync_recv_v2, sync_send, sync_send_v2,
    sync_stat,
};
use serde::{Deserialize, Serialize};

use crate::device::Device;
use crate::error::{CoreError, Result};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PushOptions {
    #[serde(default)]
    pub sync_only: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub compression: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullOptions {
    #[serde(default)]
    pub preserve_attrs: bool,
    #[serde(default)]
    pub compression: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransferStats {
    pub files_transferred: usize,
    pub files_skipped: usize,
    pub bytes: u64,
    pub elapsed_ms: f64,
    pub dry_run: bool,
}

pub async fn push_paths(
    device: &Device,
    local_paths: &[PathBuf],
    remote: &str,
    opts: &PushOptions,
) -> Result<TransferStats> {
    let t0 = Instant::now();
    let features = device.features().await.unwrap_or_default();
    let comp = resolve_compression(&opts.compression, &features);
    let mut stats = TransferStats {
        dry_run: opts.dry_run,
        ..Default::default()
    };

    let multiple = local_paths.len() > 1 || remote.ends_with('/');
    let mut sync = device.transport().open_stream("sync:").await?;

    for local in local_paths {
        if !local.exists() {
            let _ = sync_quit(&mut sync).await;
            return Err(CoreError::InvalidArgument(format!(
                "Local path not found: {}",
                local.display()
            )));
        }
        if local.is_dir() {
            let base_remote = if multiple {
                let name = local.file_name().unwrap_or_default().to_string_lossy();
                join_remote(remote, &name)
            } else {
                remote.trim_end_matches('/').to_string()
            };
            let mut files = Vec::new();
            collect_local_files(local, local, &mut files)?;
            for (abs_path, rel_path) in files {
                let dest = join_remote(&base_remote, &rel_path);
                push_one_file(&mut sync, &abs_path, &dest, opts, comp, &mut stats).await?;
            }
        } else {
            let dest = if multiple {
                let name = local.file_name().unwrap_or_default().to_string_lossy();
                join_remote(remote, &name)
            } else {
                remote.to_string()
            };
            push_one_file(&mut sync, local, &dest, opts, comp, &mut stats).await?;
        }
    }

    let _ = sync_quit(&mut sync).await;
    stats.elapsed_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    Ok(stats)
}

async fn push_one_file(
    sync: &mut Box<dyn crate::transport::AdbStream>,
    local: &Path,
    remote: &str,
    opts: &PushOptions,
    comp: SyncCompression,
    stats: &mut TransferStats,
) -> Result<()> {
    let meta = tokio::fs::metadata(local).await?;
    let local_len = meta.len();
    let local_mtime = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0);

    if opts.sync_only
        && let Ok(st) = sync_stat(sync.as_mut(), remote).await
        && st.exists()
        && st.size as u64 == local_len
        && st.mtime >= local_mtime
    {
        stats.files_skipped += 1;
        return Ok(());
    }

    if opts.dry_run {
        stats.files_transferred += 1;
        stats.bytes += local_len;
        return Ok(());
    }

    let data = tokio::fs::read(local).await?;
    let mode = 0o100644u32;
    if comp != SyncCompression::None {
        match sync_send_v2(sync.as_mut(), remote, mode, &data, comp, false).await {
            Ok(()) => {}
            Err(_) => {
                // Fallback sang v1 SEND neu adbd cu khong ho tro SND2
                sync_send(sync.as_mut(), remote, mode, &data).await?;
            }
        }
    } else {
        sync_send(sync.as_mut(), remote, mode, &data).await?;
    }
    stats.files_transferred += 1;
    stats.bytes += data.len() as u64;
    Ok(())
}

pub async fn pull_paths(
    device: &Device,
    remote_paths: &[String],
    local: &Path,
    opts: &PullOptions,
) -> Result<TransferStats> {
    let t0 = Instant::now();
    let features = device.features().await.unwrap_or_default();
    let comp = resolve_compression(&opts.compression, &features);
    let mut stats = TransferStats::default();
    let mut sync = device.transport().open_stream("sync:").await?;
    let multiple = remote_paths.len() > 1;

    for remote in remote_paths {
        let st = sync_stat(sync.as_mut(), remote).await?;
        if !st.exists() {
            let _ = sync_quit(&mut sync).await;
            return Err(CoreError::InvalidArgument(format!(
                "Remote path does not exist: {remote}"
            )));
        }
        let is_dir = (st.mode & 0o170000) == 0o040000;
        if is_dir {
            let root_local = if multiple {
                local.join(remote_basename(remote))
            } else {
                local.to_path_buf()
            };
            tokio::fs::create_dir_all(&root_local).await?;
            let mut stack = vec![(remote.trim_end_matches('/').to_string(), root_local)];
            while let Some((r_dir, l_dir)) = stack.pop() {
                let entries = sync_list(sync.as_mut(), &r_dir).await?;
                for e in entries {
                    if e.name == "." || e.name == ".." {
                        continue;
                    }
                    let child_r = join_remote(&r_dir, &e.name);
                    let child_l = l_dir.join(&e.name);
                    if e.is_dir() {
                        tokio::fs::create_dir_all(&child_l).await?;
                        stack.push((child_r, child_l));
                    } else {
                        pull_one_file(&mut sync, &child_r, &child_l, e.mtime, opts, comp, &mut stats)
                            .await?;
                    }
                }
            }
        } else {
            let dest = if multiple || local.is_dir() {
                tokio::fs::create_dir_all(local).await?;
                local.join(remote_basename(remote))
            } else {
                if let Some(parent) = local.parent()
                    && !parent.as_os_str().is_empty()
                {
                    tokio::fs::create_dir_all(parent).await?;
                }
                local.to_path_buf()
            };
            pull_one_file(&mut sync, remote, &dest, st.mtime, opts, comp, &mut stats).await?;
        }
    }

    let _ = sync_quit(&mut sync).await;
    stats.elapsed_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    Ok(stats)
}

async fn pull_one_file(
    sync: &mut Box<dyn crate::transport::AdbStream>,
    remote: &str,
    local: &Path,
    mtime: u32,
    opts: &PullOptions,
    comp: SyncCompression,
    stats: &mut TransferStats,
) -> Result<()> {
    let data = if comp != SyncCompression::None {
        match sync_recv_v2(sync.as_mut(), remote, comp).await {
            Ok(bytes) => bytes,
            Err(_) => sync_recv(sync.as_mut(), remote).await?,
        }
    } else {
        sync_recv(sync.as_mut(), remote).await?
    };
    tokio::fs::write(local, &data).await?;
    if opts.preserve_attrs && mtime > 0 {
        let _ = set_file_mtime(local, mtime);
    }
    stats.files_transferred += 1;
    stats.bytes += data.len() as u64;
    Ok(())
}

pub async fn sync_product_out(
    device: &Device,
    partition: &str,
    list_only: bool,
    dry_run: bool,
    compression: &str,
    product_out: Option<&str>,
) -> Result<TransferStats> {
    let out_dir = match product_out.filter(|p| !p.trim().is_empty()) {
        Some(p) => p.to_string(),
        None => std::env::var("ANDROID_PRODUCT_OUT").map_err(|_| {
            CoreError::InvalidArgument("ANDROID_PRODUCT_OUT environment variable is not set".to_string())
        })?,
    };
    let root = PathBuf::from(out_dir);
    let partitions: Vec<&str> = match partition {
        "all" | "" => vec!["system", "vendor", "product", "system_ext", "odm", "oem", "data"],
        other => vec![other],
    };
    let mut total = TransferStats {
        dry_run: list_only || dry_run,
        ..Default::default()
    };
    let opts = PushOptions {
        sync_only: true,
        dry_run: list_only || dry_run,
        compression: compression.to_string(),
    };
    for part in partitions {
        let local_part = root.join(part);
        if local_part.is_dir() {
            let st = push_paths(device, &[local_part], &format!("/{part}"), &opts).await?;
            total.files_transferred += st.files_transferred;
            total.files_skipped += st.files_skipped;
            total.bytes += st.bytes;
            total.elapsed_ms += st.elapsed_ms;
        }
    }
    Ok(total)
}

fn collect_local_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(PathBuf, String)>,
) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_local_files(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((path, rel));
        }
    }
    Ok(())
}

fn resolve_compression(requested: &str, features: &[String]) -> SyncCompression {
    let has = |f: &str| features.iter().any(|x| x == f);
    if !has("sendrecv_v2") {
        return SyncCompression::None;
    }
    match requested.trim().to_lowercase().as_str() {
        "brotli" if has("sendrecv_v2_brotli") => SyncCompression::Brotli,
        "lz4" if has("sendrecv_v2_lz4") => SyncCompression::Lz4,
        "zstd" if has("sendrecv_v2_zstd") => SyncCompression::Zstd,
        "any" => {
            if has("sendrecv_v2_zstd") {
                SyncCompression::Zstd
            } else if has("sendrecv_v2_lz4") {
                SyncCompression::Lz4
            } else if has("sendrecv_v2_brotli") {
                SyncCompression::Brotli
            } else {
                SyncCompression::None
            }
        }
        _ => SyncCompression::None,
    }
}

fn join_remote(base: &str, child: &str) -> String {    let b = base.trim_end_matches('/');
    let c = child.trim_start_matches('/');
    if b.is_empty() {
        format!("/{c}")
    } else {
        format!("{b}/{c}")
    }
}

fn remote_basename(remote: &str) -> &str {
    remote
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(remote)
}

fn set_file_mtime(path: &Path, unix_secs: u32) -> std::io::Result<()> {
    let file = std::fs::File::options().write(true).open(path)?;
    let t = UNIX_EPOCH + std::time::Duration::from_secs(unix_secs as u64);
    let _ = SystemTime::now();
    file.set_modified(t)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

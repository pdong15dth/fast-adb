/**
 * [INPUT]: depends on tokio::io::{AsyncReadExt, AsyncWriteExt}, serde::{Deserialize, Serialize}, crate::{device::Device, types::ShellResult}
 * [OUTPUT]: provides InstallOptions, install_apk_streaming, install_multiple, install_multi_package, uninstall_package
 * [POS]: app package management subsystem within fast-adb-core; implements streaming APK install, split APKs, atomic multi-package, and uninstall
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::device::Device;
use crate::error::{CoreError, Result};
use crate::types::ShellResult;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstallOptions {
    #[serde(default)]
    pub replace: bool,
    #[serde(default)]
    pub allow_test: bool,
    #[serde(default)]
    pub downgrade: bool,
    #[serde(default)]
    pub grant_perms: bool,
    #[serde(default)]
    pub instant: bool,
    #[serde(default)]
    pub partial: bool,
    #[serde(default)]
    pub no_streaming: bool,
    #[serde(default)]
    pub abi: Option<String>,
    #[serde(default)]
    pub forward_lock: bool,
    #[serde(default)]
    pub sdcard: bool,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub fastdeploy: bool,
    #[serde(default)]
    pub no_fastdeploy: bool,
    #[serde(default)]
    pub force_agent: bool,
    #[serde(default)]
    pub date_check_agent: bool,
    #[serde(default)]
    pub version_check_agent: bool,
}

impl InstallOptions {
    fn to_pm_flags(&self) -> Vec<String> {
        let mut flags = Vec::new();
        if self.replace {
            flags.push("-r".to_string());
        }
        if self.allow_test {
            flags.push("-t".to_string());
        }
        if self.downgrade {
            flags.push("-d".to_string());
        }
        if self.grant_perms {
            flags.push("-g".to_string());
        }
        if self.partial {
            flags.push("-p".to_string());
        }
        if self.forward_lock {
            flags.push("-l".to_string());
        }
        if self.sdcard {
            flags.push("-s".to_string());
        }
        if self.instant {
            flags.push("--instant".to_string());
        }
        if let Some(ref abi) = self.abi {
            flags.push("--abi".to_string());
            flags.push(abi.clone());
        }
        flags
    }
}

pub async fn install_apk_streaming(
    device: &Device,
    apk_path: &PathBuf,
    opts: &InstallOptions,
) -> Result<ShellResult> {
    let t0 = Instant::now();
    let bytes = tokio::fs::read(apk_path).await?;
    let flags = opts.to_pm_flags().join(" ");

    let use_streaming = opts.streaming || !opts.no_streaming;
    if use_streaming {
        let cmd = format!("exec:cmd package install -S {} {flags}", bytes.len());
        if let Ok(mut stream) = device.transport().open_stream(&cmd).await {
            if stream.write_all(&bytes).await.is_ok() && stream.flush().await.is_ok() {
                let mut out = String::new();
                let _ = tokio::time::timeout(
                    Duration::from_secs(120),
                    stream.read_to_string(&mut out),
                )
                .await;
                if out.contains("Success") {
                    return Ok(ShellResult {
                        stdout: out,
                        stderr: String::new(),
                        exit_code: 0,
                        elapsed_ms: round2(t0.elapsed().as_secs_f64() * 1000.0),
                    });
                }
            }
        }
    }

    // Fallback sang push /data/local/tmp + pm install
    let name = apk_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "fast-adb-install.apk".to_string());
    let remote = format!("/data/local/tmp/{name}");
    device.push(&remote, 0o100644, &bytes).await?;
    let mut res = device
        .shell(&format!("pm install {flags} \"{remote}\" && rm -f \"{remote}\""))
        .await?;
    if !res.stdout.contains("Success") {
        res.exit_code = 1;
    }
    Ok(res)
}

pub async fn install_multiple(
    device: &Device,
    apk_paths: &[PathBuf],
    opts: &InstallOptions,
) -> Result<ShellResult> {
    if apk_paths.is_empty() {
        return Err(CoreError::InvalidArgument("No APK files provided".to_string()));
    }
    let t0 = Instant::now();
    let mut total_size = 0u64;
    for p in apk_paths {
        total_size += tokio::fs::metadata(p).await?.len();
    }
    let flags = opts.to_pm_flags().join(" ");
    let create = device
        .shell(&format!("cmd package install-create -S {total_size} {flags}"))
        .await?;
    let session_id = parse_session_id(&create.stdout)
        .ok_or_else(|| CoreError::AgentError(format!("Failed to create install session: {}", create.stdout)))?;

    for (idx, path) in apk_paths.iter().enumerate() {
        let bytes = tokio::fs::read(path).await?;
        let name = format!("split_{idx}.apk");
        let cmd = format!(
            "exec:cmd package install-write -S {} {session_id} {name} -",
            bytes.len()
        );
        let write_ok = async {
            let mut stream = device.transport().open_stream(&cmd).await?;
            stream.write_all(&bytes).await?;
            stream.flush().await?;
            let mut out = String::new();
            tokio::time::timeout(Duration::from_secs(120), stream.read_to_string(&mut out))
                .await
                .map_err(|_| CoreError::Timeout("install-write timed out".to_string()))??;
            if out.contains("Success") {
                Ok(())
            } else {
                Err(CoreError::AgentError(format!("install-write failed: {out}")))
            }
        }
        .await;
        if let Err(e) = write_ok {
            let _ = device
                .shell(&format!("cmd package install-abandon {session_id}"))
                .await;
            return Err(e);
        }
    }

    let mut commit = device
        .shell(&format!("cmd package install-commit {session_id}"))
        .await?;
    if !commit.stdout.contains("Success") {
        commit.exit_code = 1;
    }
    commit.elapsed_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    Ok(commit)
}

pub async fn install_multi_package(
    device: &Device,
    apk_paths: &[PathBuf],
    opts: &InstallOptions,
) -> Result<ShellResult> {
    if apk_paths.is_empty() {
        return Err(CoreError::InvalidArgument("No APK files provided".to_string()));
    }
    let t0 = Instant::now();
    let flags = opts.to_pm_flags().join(" ");
    let parent_res = device
        .shell(&format!("cmd package install-create --multi-package {flags}"))
        .await?;
    let parent_id = parse_session_id(&parent_res.stdout).ok_or_else(|| {
        CoreError::AgentError(format!(
            "Failed to create multi-package session: {}",
            parent_res.stdout
        ))
    })?;

    let mut child_ids = Vec::new();
    for (idx, path) in apk_paths.iter().enumerate() {
        let bytes = tokio::fs::read(path).await?;
        let child_res = device
            .shell(&format!("cmd package install-create -S {} {flags}", bytes.len()))
            .await?;
        let Some(cid) = parse_session_id(&child_res.stdout) else {
            let _ = device
                .shell(&format!("cmd package install-abandon {parent_id}"))
                .await;
            return Err(CoreError::AgentError("Failed creating child install session".to_string()));
        };
        let cmd = format!(
            "exec:cmd package install-write -S {} {cid} pkg_{idx}.apk -",
            bytes.len()
        );
        let mut stream = device.transport().open_stream(&cmd).await?;
        stream.write_all(&bytes).await?;
        stream.flush().await?;
        let mut out = String::new();
        let _ = tokio::time::timeout(Duration::from_secs(120), stream.read_to_string(&mut out)).await;
        child_ids.push(cid);
    }

    let ids_joined = child_ids.join(" ");
    let _ = device
        .shell(&format!("cmd package install-add-session {parent_id} {ids_joined}"))
        .await?;
    let mut commit = device
        .shell(&format!("cmd package install-commit {parent_id}"))
        .await?;
    if !commit.stdout.contains("Success") {
        commit.exit_code = 1;
    }
    commit.elapsed_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    Ok(commit)
}

pub async fn uninstall_package(
    device: &Device,
    package: &str,
    keep_data: bool,
) -> Result<ShellResult> {
    let flag = if keep_data { "-k " } else { "" };
    device.shell(&format!("pm uninstall {flag}{package}")).await
}

fn parse_session_id(stdout: &str) -> Option<String> {
    let start = stdout.find('[')?;
    let end = stdout[start + 1..].find(']')?;
    let id = stdout[start + 1..start + 1 + end].trim();
    if id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() {
        Some(id.to_string())
    } else {
        None
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

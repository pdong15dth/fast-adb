/**
 * [INPUT]: depends on image crate, tokio::io::AsyncReadExt, crate::transport::DeviceTransport, crate::types
 * [OUTPUT]: provides fallback_screenshot (raw `exec:screencap` + desktop JPEG/WebP/PNG encode), parse_raw_screencap, fallback_tap, fallback_swipe, fallback_key, fallback_text, fallback_ui_tree
 * [POS]: zero-agent fallback subsystem within fast-adb-core; keeps CLI/API functional when `--no-agent` is set or agent fails
 * [PROTOCOL]: Update this header on change, then check GEMINI.md
 */
use std::io::Cursor;
use std::time::Instant;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ColorType, ImageEncoder, RgbaImage};
use tokio::io::AsyncReadExt;

use crate::error::{CoreError, Result};
use crate::transport::DeviceTransport;
use crate::types::{ScreenshotOptions, ScreenshotResult, UiTreeOptions, UiTreeResult};

// --- Giai ma raw framebuffer cua Android `screencap` (w, h, format[, colorspace], pixels) ---
pub fn parse_raw_screencap(raw: &[u8]) -> Result<(u32, u32, &[u8])> {
    if raw.len() < 12 {
        return Err(CoreError::Image("Raw screencap output too short".to_string()));
    }
    let width = u32::from_le_bytes(raw[0..4].try_into().unwrap());
    let height = u32::from_le_bytes(raw[4..8].try_into().unwrap());
    if width == 0 || height == 0 {
        return Err(CoreError::Image(format!(
            "Invalid raw screencap dimensions: {width}x{height}"
        )));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| CoreError::Image("Screenshot pixel buffer overflow".to_string()))?;

    // Android 8/9+ co them 4 byte colorspace (header 16 byte), ban cu la 12 byte
    let header_len = if raw.len() == expected + 16 {
        16
    } else if raw.len() == expected + 12 {
        12
    } else if raw.len() > expected + 16 {
        16
    } else if raw.len() >= expected + 12 {
        12
    } else {
        return Err(CoreError::Image(format!(
            "Raw screencap truncated: got {} bytes, expected at least {}",
            raw.len(),
            expected + 12
        )));
    };
    Ok((width, height, &raw[header_len..header_len + expected]))
}

pub async fn fallback_screenshot(
    transport: &dyn DeviceTransport,
    opts: &ScreenshotOptions,
) -> Result<ScreenshotResult> {
    let t0 = Instant::now();
    let mut stream = transport.open_stream("exec:screencap").await?;
    let mut raw = Vec::with_capacity(1600 * 900 * 4 + 16);
    stream.read_to_end(&mut raw).await?;
    let capture_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let (orig_w, orig_h, pixels) = parse_raw_screencap(&raw)?;
    let img = RgbaImage::from_raw(orig_w, orig_h, pixels.to_vec())
        .ok_or_else(|| CoreError::Image("Failed to wrap raw RGBA buffer".to_string()))?;

    let t1 = Instant::now();
    let fmt = opts.format.to_lowercase();
    let quality = opts.quality.clamp(1, 100);
    let max_width = opts.max_width;

    let (out_w, out_h, encoded) = tokio::task::spawn_blocking(move || -> Result<(u32, u32, Vec<u8>)> {
        let resized = if max_width > 0 && orig_w > max_width {
            let target_h = ((orig_h as f64) * (max_width as f64) / (orig_w as f64))
                .round()
                .max(1.0) as u32;
            image::imageops::resize(&img, max_width, target_h, FilterType::Triangle)
        } else {
            img
        };
        let ow = resized.width();
        let oh = resized.height();
        let mut buf = Vec::with_capacity(64 * 1024);
        match fmt.as_str() {
            "png" => {
                let enc = PngEncoder::new(Cursor::new(&mut buf));
                enc.write_image(resized.as_raw(), ow, oh, ColorType::Rgba8.into())
                    .map_err(|e| CoreError::Image(e.to_string()))?;
            }
            "webp" => {
                resized
                    .write_to(&mut Cursor::new(&mut buf), image::ImageFormat::WebP)
                    .map_err(|e| CoreError::Image(e.to_string()))?;
            }
            "raw" => {
                buf = resized.into_raw();
            }
            _ => {
                let rgb = image::DynamicImage::ImageRgba8(resized).to_rgb8();
                let mut enc = JpegEncoder::new_with_quality(&mut buf, quality);
                enc.encode(rgb.as_raw(), ow, oh, ColorType::Rgb8.into())
                    .map_err(|e| CoreError::Image(e.to_string()))?;
            }
        }
        Ok((ow, oh, buf))
    })
    .await
    .map_err(|e| CoreError::Image(format!("encode task failed: {e}")))??;

    let encode_ms = t1.elapsed().as_secs_f64() * 1000.0;
    Ok(ScreenshotResult {
        format: opts.format.clone(),
        width: out_w,
        height: out_h,
        orig_width: orig_w,
        orig_height: orig_h,
        capture_ms: round2(capture_ms),
        encode_ms: round2(encode_ms),
        total_ms: round2(t0.elapsed().as_secs_f64() * 1000.0),
        via_agent: false,
        bytes: encoded,
    })
}

pub async fn fallback_shell_cmd(transport: &dyn DeviceTransport, cmd: &str) -> Result<String> {
    let mut stream = transport.open_stream(&format!("shell:{cmd}")).await?;
    let mut out = String::new();
    stream.read_to_string(&mut out).await?;
    Ok(out)
}

pub async fn fallback_tap(transport: &dyn DeviceTransport, x: f64, y: f64) -> Result<()> {
    let cmd = format!("input tap {} {}", x.round() as i32, y.round() as i32);
    let _ = fallback_shell_cmd(transport, &cmd).await?;
    Ok(())
}

pub async fn fallback_swipe(
    transport: &dyn DeviceTransport,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    duration_ms: u64,
) -> Result<()> {
    let cmd = format!(
        "input swipe {} {} {} {} {}",
        x1.round() as i32,
        y1.round() as i32,
        x2.round() as i32,
        y2.round() as i32,
        duration_ms
    );
    let _ = fallback_shell_cmd(transport, &cmd).await?;
    Ok(())
}

pub async fn fallback_key(transport: &dyn DeviceTransport, key: &str) -> Result<()> {
    let key_lower = key.to_lowercase();
    let code = match key_lower.as_str() {
        "home" => "3",
        "back" => "4",
        "recent" | "recents" | "app_switch" => "187",
        "enter" | "return" => "66",
        "tab" => "61",
        "space" => "62",
        "delete" | "del" | "backspace" => "67",
        "escape" | "esc" => "111",
        "power" => "26",
        "menu" => "82",
        "volume_up" => "24",
        "volume_down" => "25",
        "up" => "19",
        "down" => "20",
        "left" => "21",
        "right" => "22",
        "unknown" => "0",
        other => other,
    };
    let _ = fallback_shell_cmd(transport, &format!("input keyevent {code}")).await?;
    Ok(())
}

pub async fn fallback_text(transport: &dyn DeviceTransport, text: &str) -> Result<()> {
    let escaped = text.replace(' ', "%s").replace('\'', "'\\''");
    let _ = fallback_shell_cmd(transport, &format!("input text '{escaped}'")).await?;
    Ok(())
}

pub async fn fallback_ui_tree(
    transport: &dyn DeviceTransport,
    opts: &UiTreeOptions,
) -> Result<UiTreeResult> {
    let t0 = Instant::now();
    let raw = fallback_shell_cmd(
        transport,
        "uiautomator dump /data/local/tmp/fast_adb_dump.xml >/dev/null 2>&1 && cat /data/local/tmp/fast_adb_dump.xml",
    )
    .await?;
    let total_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
    let node_count = raw.matches("<node ").count();
    Ok(UiTreeResult {
        format: if opts.format == "xml" {
            "xml".to_string()
        } else {
            "xml".to_string()
        },
        node_count,
        dump_ms: total_ms,
        total_ms,
        via_agent: false,
        text: None,
        xml: Some(raw),
        nodes: None,
    })
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

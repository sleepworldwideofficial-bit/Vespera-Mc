use anyhow::{bail, Context, Result};
use reqwest::Client;
use sha1::{Digest, Sha1};
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::Semaphore;

use crate::config::Config;
use crate::core::download::rewrite_mod_url;

/// 缩略图最大边长（像素），控制 GPU 纹理显存与常驻内存
pub const ICON_MAX_PX: u32 = 64;
/// 单个图标下载大小上限（2 MB）
const ICON_MAX_BYTES: usize = 2 * 1024 * 1024;
/// 磁盘图标缓存最大条目数
const MAX_DISK_ICONS: usize = 400;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// 已解码为 RGBA8 的缩略图数据
#[derive(Debug, Clone)]
pub struct DecodedIcon {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// 基于图标 URL 计算确定性的 SHA-1 缓存键
pub fn icon_cache_key(url: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(url.as_bytes());
    hex::encode(hasher.finalize())
}

/// 解码内存中的 PNG 并按需缩放到 `<= ICON_MAX_PX`
pub fn decode_png_bytes(bytes: &[u8]) -> Result<DecodedIcon> {
    let (icon, _) = decode_and_maybe_resize_png(bytes)?;
    Ok(icon)
}

fn decode_and_maybe_resize_png(bytes: &[u8]) -> Result<(DecodedIcon, Option<Vec<u8>>)> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .context("解码 PNG 图标失败")?;
    let needs_resize = img.width() > ICON_MAX_PX || img.height() > ICON_MAX_PX;
    let resized = if needs_resize {
        img.thumbnail(ICON_MAX_PX, ICON_MAX_PX)
    } else {
        img
    };

    let png_to_save = if needs_resize {
        let mut buf = Cursor::new(Vec::new());
        resized
            .write_to(&mut buf, image::ImageFormat::Png)
            .context("重编码 PNG 缩略图失败")?;
        Some(buf.into_inner())
    } else {
        None
    };

    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        bail!("图标尺寸无效");
    }
    Ok((
        DecodedIcon {
            width: w as usize,
            height: h as usize,
            rgba: rgba.into_raw(),
        },
        png_to_save,
    ))
}

async fn download_icon_bytes(client: &Client, url: &str) -> Result<Vec<u8>> {
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(12))
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("HTTP {}", resp.status());
    }
    if let Some(len) = resp.content_length() {
        if len > ICON_MAX_BYTES as u64 {
            bail!("图标文件过大 ({len} bytes)");
        }
    }
    let bytes = resp.bytes().await?;
    if bytes.is_empty() || bytes.len() > ICON_MAX_BYTES {
        bail!("图标体积超出允许范围");
    }
    Ok(bytes.to_vec())
}

/// 异步获取并解码内容图标（优先读取本地磁盘缓存；PNG 进程内解码，WebP/JPEG/GIF 经 macOS `sips` 转换）
pub async fn fetch_and_decode_icon(
    client: &Client,
    url: &str,
    prefer_mcim: bool,
    sem: &Arc<Semaphore>,
) -> Result<DecodedIcon> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        bail!("图标地址为空");
    }

    let key = icon_cache_key(trimmed);
    let cache_dir = Config::icon_cache_dir();
    let cache_path = cache_dir.join(format!("{key}.png"));

    if let Ok(disk_bytes) = tokio::fs::read(&cache_path).await {
        if let Ok(icon) = decode_png_bytes(&disk_bytes) {
            return Ok(icon);
        }
    }

    let _permit = sem.acquire().await.context("等待图标下载信号量失败")?;

    if let Ok(disk_bytes) = tokio::fs::read(&cache_path).await {
        if let Ok(icon) = decode_png_bytes(&disk_bytes) {
            return Ok(icon);
        }
    }

    let bytes = if prefer_mcim {
        let rewritten = rewrite_mod_url(trimmed, true);
        match download_icon_bytes(client, &rewritten).await {
            Ok(b) => b,
            Err(_) if rewritten != trimmed => download_icon_bytes(client, trimmed).await?,
            Err(e) => return Err(e),
        }
    } else {
        download_icon_bytes(client, trimmed).await?
    };

    tokio::fs::create_dir_all(&cache_dir).await?;

    let icon = if let Ok((decoded, resized_png)) = decode_and_maybe_resize_png(&bytes) {
        let data_to_write = resized_png.as_deref().unwrap_or(&bytes);
        let _ = tokio::fs::write(&cache_path, data_to_write).await;
        decoded
    } else {
        // 非 PNG 图标（WebP/JPEG/GIF）：macOS 交由 sips，Windows 交由 System.Drawing 转换
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = cache_dir.join(format!("{key}.tmp.{}.{seq}", std::process::id()));
        tokio::fs::write(&tmp_path, &bytes).await?;

        #[cfg(target_os = "macos")]
        let convert_res = {
            let output = tokio::process::Command::new("/usr/bin/sips")
                .args(["-s", "format", "png", "-Z", "64"])
                .arg(&tmp_path)
                .arg("--out")
                .arg(&cache_path)
                .output()
                .await
                .context("调用 /usr/bin/sips 转换图标失败")?;
            if output.status.success() {
                Ok(())
            } else {
                Err(anyhow::anyhow!("sips 转换图标失败 ({})", output.status))
            }
        };

        #[cfg(target_os = "windows")]
        let convert_res = {
            let src_esc = tmp_path.to_string_lossy().replace('\'', "''");
            let dst_esc = cache_path.to_string_lossy().replace('\'', "''");
            let ps = format!(
                "Add-Type -AssemblyName System.Drawing; \
                 $img = [System.Drawing.Image]::FromFile('{src_esc}'); \
                 $bmp = New-Object System.Drawing.Bitmap(64, 64); \
                 $g = [System.Drawing.Graphics]::FromImage($bmp); \
                 $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic; \
                 $g.DrawImage($img, 0, 0, 64, 64); \
                 $bmp.Save('{dst_esc}', [System.Drawing.Imaging.ImageFormat]::Png); \
                 $g.Dispose(); $bmp.Dispose(); $img.Dispose()"
            );
            let mut cmd = tokio::process::Command::new("powershell");
            cmd.args(["-NoProfile", "-Command", &ps]);
            crate::core::platform::apply_no_window_tokio(&mut cmd);
            let output = cmd.output().await.context("调用 PowerShell 转换图标失败")?;
            if output.status.success() {
                Ok(())
            } else {
                Err(anyhow::anyhow!("Windows 转换图标失败"))
            }
        };

        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        let convert_res: Result<()> = Err(anyhow::anyhow!("暂不支持的非 PNG 图标格式"));

        let _ = tokio::fs::remove_file(&tmp_path).await;
        if let Err(e) = convert_res {
            let _ = tokio::fs::remove_file(&cache_path).await;
            return Err(e);
        }

        let png_bytes = tokio::fs::read(&cache_path)
            .await
            .context("读取转换后的 PNG 图标失败")?;
        decode_png_bytes(&png_bytes)?
    };

    let dir_for_prune = cache_dir.clone();
    let _ = tokio::task::spawn_blocking(move || prune_disk_cache(&dir_for_prune)).await;

    Ok(icon)
}

fn prune_disk_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, std::path::PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        files.push((mtime, path));
    }
    if files.len() <= MAX_DISK_ICONS {
        return;
    }
    files.sort_by_key(|(t, _)| *t);
    let remove_count = files.len() - MAX_DISK_ICONS;
    for (_, path) in files.into_iter().take(remove_count) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_icon_cache_key_deterministic() {
        let k1 = icon_cache_key("https://cdn.modrinth.com/data/AANobbMI/icon.png");
        let k2 = icon_cache_key("https://cdn.modrinth.com/data/AANobbMI/icon.png");
        let k3 = icon_cache_key("https://cdn.modrinth.com/data/OTHER/icon.png");
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_eq!(k1.len(), 40);
    }

    #[test]
    fn test_decode_png_bytes_and_thumbnail() {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            100,
            100,
            image::Rgba([16, 185, 129, 255]),
        ));
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        let decoded = decode_png_bytes(&buf.into_inner()).unwrap();
        assert_eq!(decoded.width, ICON_MAX_PX as usize);
        assert_eq!(decoded.height, ICON_MAX_PX as usize);
        assert_eq!(decoded.rgba.len(), (ICON_MAX_PX * ICON_MAX_PX * 4) as usize);
    }
}

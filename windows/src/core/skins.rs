use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::model::account::Account;

pub const SKIN_PACK_NAME: &str = "vespera-offline-skin";
pub const SKIN_PACK_ENTRY: &str = "file/vespera-offline-skin";

const DEFAULT_PLAYER_VARIANTS: &[&str] = &[
    "alex", "ari", "efe", "kai", "makena", "noor", "steve", "sunny", "zuri",
];

/// 跨平台打开原生文件选择框挑选 PNG 皮肤文件
pub fn pick_skin_png_macos() -> Option<PathBuf> {
    crate::core::platform::pick_file(
        "选择 Minecraft 皮肤 (.png，64x64 或 64x32)",
        "PNG Skin",
        &["png"],
    )
}

/// 校验并将玩家选择的皮肤 PNG 复制到启动器皮肤目录 `vespera/skins/{account_id}.png`
pub fn import_skin_for_account(account_id: &str, src: &Path) -> Result<PathBuf> {
    let bytes = std::fs::read(src)
        .with_context(|| format!("读取皮肤文件失败: {}", src.display()))?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .context("皮肤文件不是有效的 PNG 格式")?;
    let (w, h) = (img.width(), img.height());
    if !((w == 64 && h == 64) || (w == 64 && h == 32)) {
        bail!("仅支持标准 64×64 或 64×32 尺寸的 PNG 皮肤文件（当前为 {w}×{h}）");
    }

    let skins_dir = Config::skins_dir();
    std::fs::create_dir_all(&skins_dir)?;
    let safe_id: String = account_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let dest = skins_dir.join(format!("{safe_id}.png"));
    std::fs::write(&dest, &bytes)
        .with_context(|| format!("保存皮肤文件失败: {}", dest.display()))?;
    Ok(dest)
}

/// 从标准 Minecraft 皮肤贴图中裁剪 8×8 头部（自动按 Alpha 叠加帽子外层）
pub fn render_skin_head_rgba(path: &Path) -> Result<(usize, usize, Vec<u8>)> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("读取皮肤失败: {}", path.display()))?;
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .context("解码皮肤 PNG 失败")?
        .to_rgba8();
    let (w, h) = img.dimensions();
    if w < 16 || h < 16 {
        bail!("皮肤贴图尺寸过小 ({w}×{h})");
    }

    let has_hat = w >= 48 && h >= 16;
    let mut out = Vec::with_capacity(8 * 8 * 4);
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let base = img.get_pixel(8 + dx, 8 + dy).0;
            let mut r = base[0] as f32;
            let mut g = base[1] as f32;
            let mut b = base[2] as f32;
            let mut a = base[3] as f32;
            if has_hat {
                let hat = img.get_pixel(40 + dx, 8 + dy).0;
                let ha = hat[3] as f32 / 255.0;
                if ha > 0.0 {
                    r = hat[0] as f32 * ha + r * (1.0 - ha);
                    g = hat[1] as f32 * ha + g * (1.0 - ha);
                    b = hat[2] as f32 * ha + b * (1.0 - ha);
                    a = a.max(hat[3] as f32);
                }
            }
            out.push(r.round().clamp(0.0, 255.0) as u8);
            out.push(g.round().clamp(0.0, 255.0) as u8);
            out.push(b.round().clamp(0.0, 255.0) as u8);
            out.push(a.round().clamp(0.0, 255.0) as u8);
        }
    }

    Ok((8, 8, out))
}

/// 同步当前账号皮肤到实例本地资源包（单人游戏直接生效），并在无皮肤时自动清理
pub fn sync_skin_resource_pack(run_dir: &Path, account: &Account) -> Result<()> {
    let pack_dir = run_dir.join("resourcepacks").join(SKIN_PACK_NAME);
    if let Some(skin_path) = account.skin_path.as_ref().filter(|p| p.is_file()) {
        let skin_bytes = std::fs::read(skin_path)
            .with_context(|| format!("读取账号皮肤文件失败: {}", skin_path.display()))?;
        std::fs::create_dir_all(&pack_dir)?;

        let mcmeta = serde_json::json!({
            "pack": {
                "pack_format": 15,
                "supported_formats": [1, 64],
                "description": format!("Vespera 离线皮肤 ({})", account.skin_model.display_name())
            }
        });
        std::fs::write(
            pack_dir.join("pack.mcmeta"),
            serde_json::to_string_pretty(&mcmeta)?,
        )?;

        let entity_dir = pack_dir
            .join("assets")
            .join("minecraft")
            .join("textures")
            .join("entity");
        std::fs::create_dir_all(&entity_dir)?;
        std::fs::write(entity_dir.join("steve.png"), &skin_bytes)?;
        std::fs::write(entity_dir.join("alex.png"), &skin_bytes)?;

        for folder in ["wide", "slim"] {
            let sub = entity_dir.join("player").join(folder);
            std::fs::create_dir_all(&sub)?;
            for variant in DEFAULT_PLAYER_VARIANTS {
                std::fs::write(sub.join(format!("{variant}.png")), &skin_bytes)?;
            }
        }

        update_options_resource_packs(run_dir, true)?;
    } else {
        if pack_dir.exists() {
            let _ = std::fs::remove_dir_all(&pack_dir);
        }
        if run_dir.join("options.txt").is_file() {
            update_options_resource_packs(run_dir, false)?;
        }
    }
    Ok(())
}

fn update_options_resource_packs(run_dir: &Path, enable: bool) -> Result<()> {
    let options_path = run_dir.join("options.txt");
    let mut lines: Vec<String> = if options_path.is_file() {
        std::fs::read_to_string(&options_path)?
            .lines()
            .map(ToString::to_string)
            .collect()
    } else {
        if !enable {
            return Ok(());
        }
        std::fs::create_dir_all(run_dir)?;
        Vec::new()
    };

    let mut found = false;
    for line in &mut lines {
        if let Some(rest) = line.strip_prefix("resourcePacks:") {
            found = true;
            let mut list: Vec<String> = serde_json::from_str(rest.trim())
                .unwrap_or_else(|_| vec!["vanilla".to_string()]);
            list.retain(|item| item != SKIN_PACK_ENTRY);
            if enable {
                if list.is_empty() {
                    list.push("vanilla".to_string());
                }
                list.push(SKIN_PACK_ENTRY.to_string());
            }
            let encoded = serde_json::to_string(&list)?;
            *line = format!("resourcePacks:{encoded}");
        }
    }

    if !found && enable {
        let encoded = serde_json::to_string(&["vanilla", SKIN_PACK_ENTRY])?;
        lines.push(format!("resourcePacks:{encoded}"));
    }

    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    std::fs::write(&options_path, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_png(w: u32, h: u32, color: [u8; 4], hat_color: Option<[u8; 4]>) -> Vec<u8> {
        let mut rgba = image::RgbaImage::from_pixel(w, h, image::Rgba(color));
        if let Some(hc) = hat_color {
            if w >= 48 && h >= 16 {
                rgba.put_pixel(40, 8, image::Rgba(hc));
            }
        }
        let mut buf = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        buf.into_inner()
    }

    #[test]
    fn test_skin_head_crop_and_dimension_check() {
        let base = std::env::temp_dir().join(format!("vespera_skin_crop_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let valid64 = base.join("valid64.png");
        std::fs::write(
            &valid64,
            make_png(64, 64, [200, 150, 120, 255], Some([20, 200, 160, 255])),
        )
        .unwrap();
        let (w, h, rgba) = render_skin_head_rgba(&valid64).unwrap();
        assert_eq!((w, h), (8, 8));
        assert_eq!(rgba.len(), 256);
        assert_eq!(&rgba[0..4], &[20, 200, 160, 255]);
        assert_eq!(&rgba[4..8], &[200, 150, 120, 255]);

        let invalid = base.join("bad32.png");
        std::fs::write(&invalid, make_png(32, 32, [10, 10, 10, 255], None)).unwrap();
        assert!(import_skin_for_account("test", &invalid).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_sync_skin_resource_pack_and_cleanup() {
        let run_dir = std::env::temp_dir().join(format!("vespera_skin_sync_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&run_dir);
        std::fs::create_dir_all(&run_dir).unwrap();

        let skin_src = run_dir.join("my_skin.png");
        std::fs::write(&skin_src, make_png(64, 64, [100, 140, 220, 255], None)).unwrap();

        let mut acc = Account::new_offline("SkinTester").unwrap();
        acc.skin_path = Some(skin_src);

        sync_skin_resource_pack(&run_dir, &acc).unwrap();
        assert!(run_dir
            .join("resourcepacks")
            .join(SKIN_PACK_NAME)
            .join("pack.mcmeta")
            .is_file());
        assert!(run_dir
            .join("resourcepacks")
            .join(SKIN_PACK_NAME)
            .join("assets/minecraft/textures/entity/player/wide/steve.png")
            .is_file());
        let opts = std::fs::read_to_string(run_dir.join("options.txt")).unwrap();
        assert!(opts.contains(SKIN_PACK_ENTRY));

        acc.skin_path = None;
        sync_skin_resource_pack(&run_dir, &acc).unwrap();
        assert!(!run_dir.join("resourcepacks").join(SKIN_PACK_NAME).exists());
        let opts_after = std::fs::read_to_string(run_dir.join("options.txt")).unwrap();
        assert!(!opts_after.contains(SKIN_PACK_ENTRY));

        let _ = std::fs::remove_dir_all(&run_dir);
    }
}

use anyhow::{bail, Context, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::core::nbt::{
    compound_get, get_i32, get_i64, get_i8, get_string, read_gzip_nbt, set_i32, set_i64, set_i8,
    set_string, write_gzip_nbt, NbtValue,
};

/// 本地 Minecraft 世界存档信息
#[derive(Debug, Clone)]
pub struct WorldInfo {
    pub folder_name: String,
    pub path: PathBuf,
    pub level_name: String,
    pub game_type: i32,
    pub difficulty: i8,
    pub allow_commands: bool,
    pub hardcore: bool,
    pub raining: bool,
    pub thundering: bool,
    pub day_time: i64,
    pub seed: Option<i64>,
    pub last_played_ms: i64,
    pub mc_version: String,
    pub size_bytes: u64,
}

impl WorldInfo {
    pub fn game_type_label(&self) -> &'static str {
        match self.game_type {
            0 => "生存",
            1 => "创造",
            2 => "冒险",
            3 => "旁观",
            _ => "未知",
        }
    }

    pub fn difficulty_label(&self) -> &'static str {
        match self.difficulty {
            0 => "和平",
            1 => "简单",
            2 => "普通",
            3 => "困难",
            _ => "未知",
        }
    }

    pub fn to_edit_patch(&self) -> WorldEditPatch {
        WorldEditPatch {
            level_name: self.level_name.clone(),
            game_type: self.game_type,
            difficulty: self.difficulty,
            allow_commands: self.allow_commands,
            raining: self.raining,
            thundering: self.thundering,
            day_time: self.day_time,
        }
    }
}

/// 编辑世界 `level.dat` 的变更补丁
#[derive(Debug, Clone)]
pub struct WorldEditPatch {
    pub level_name: String,
    pub game_type: i32,
    pub difficulty: i8,
    pub allow_commands: bool,
    pub raining: bool,
    pub thundering: bool,
    pub day_time: i64,
}

/// 扫描指定 `saves/` 目录下的所有世界（按最后游玩时间降序排列）
pub fn scan_worlds(saves_dir: &Path) -> Vec<WorldInfo> {
    let Ok(entries) = std::fs::read_dir(saves_dir) else {
        return Vec::new();
    };

    let mut list = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let level_dat = dir.join("level.dat");
        if !level_dat.is_file() {
            continue;
        }
        let Some(folder_name) = dir
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
        else {
            continue;
        };

        let size_bytes = dir_size_bytes(&dir);
        let info = match read_gzip_nbt(&level_dat) {
            Ok(root) => {
                if let Some(data) = root.data_compound() {
                    let level_name =
                        get_string(data, "LevelName").unwrap_or_else(|| folder_name.to_string());
                    let game_type = get_i32(data, "GameType").unwrap_or(0);
                    let difficulty = get_i8(data, "Difficulty").unwrap_or(2);
                    let allow_commands = get_i8(data, "allowCommands").unwrap_or(0) != 0;
                    let hardcore = get_i8(data, "hardcore").unwrap_or(0) != 0;
                    let raining = get_i8(data, "raining").unwrap_or(0) != 0;
                    let thundering = get_i8(data, "thundering").unwrap_or(0) != 0;
                    let day_time = get_i64(data, "DayTime").unwrap_or(0);
                    let last_played_ms = get_i64(data, "LastPlayed").unwrap_or(0);
                    let seed = extract_seed(data);
                    let mc_version = extract_world_mc_version(data);

                    WorldInfo {
                        folder_name: folder_name.clone(),
                        path: dir,
                        level_name,
                        game_type,
                        difficulty,
                        allow_commands,
                        hardcore,
                        raining,
                        thundering,
                        day_time,
                        seed,
                        last_played_ms,
                        mc_version,
                        size_bytes,
                    }
                } else {
                    fallback_world_info(&folder_name, dir, size_bytes)
                }
            }
            Err(_) => fallback_world_info(&folder_name, dir, size_bytes),
        };
        list.push(info);
    }

    list.sort_by_key(|a| std::cmp::Reverse(a.last_played_ms));
    list
}

fn fallback_world_info(folder_name: &str, dir: PathBuf, size_bytes: u64) -> WorldInfo {
    WorldInfo {
        folder_name: folder_name.to_string(),
        path: dir,
        level_name: folder_name.to_string(),
        game_type: 0,
        difficulty: 2,
        allow_commands: false,
        hardcore: false,
        raining: false,
        thundering: false,
        day_time: 0,
        seed: None,
        last_played_ms: 0,
        mc_version: "未知".to_string(),
        size_bytes,
    }
}

fn extract_seed(data: &[(Vec<u8>, NbtValue)]) -> Option<i64> {
    if let Some(s) = get_i64(data, "RandomSeed") {
        return Some(s);
    }
    if let Some(NbtValue::Compound(world_gen)) = compound_get(data, "WorldGenSettings") {
        if let Some(s) = get_i64(world_gen, "seed") {
            return Some(s);
        }
    }
    None
}

fn extract_world_mc_version(data: &[(Vec<u8>, NbtValue)]) -> String {
    if let Some(NbtValue::Compound(ver)) = compound_get(data, "Version") {
        if let Some(name) = get_string(ver, "Name") {
            return name;
        }
    }
    "未知".to_string()
}

/// 将编辑后的属性无损写回世界 `level.dat`（首次修改自动创建 `level.dat.bak`）
pub fn save_world_edit(world_dir: &Path, patch: &WorldEditPatch) -> Result<()> {
    let level_dat = world_dir.join("level.dat");
    if !level_dat.is_file() {
        bail!("找不到世界配置文件: {}", level_dat.display());
    }
    let backup = world_dir.join("level.dat.bak");
    if !backup.exists() {
        std::fs::copy(&level_dat, &backup)?;
    }

    let mut root = read_gzip_nbt(&level_dat)?;
    let data = root
        .data_compound_mut()
        .context("level.dat 缺少 Data 节点")?;

    let trimmed_name = patch.level_name.trim();
    if !trimmed_name.is_empty() {
        set_string(data, "LevelName", trimmed_name);
    }
    set_i32(data, "GameType", patch.game_type.clamp(0, 3));
    set_i8(data, "Difficulty", patch.difficulty.clamp(0, 3));
    set_i8(data, "allowCommands", i8::from(patch.allow_commands));
    set_i8(data, "raining", i8::from(patch.raining));
    set_i8(data, "thundering", i8::from(patch.thundering));
    set_i64(data, "DayTime", patch.day_time.max(0));

    write_gzip_nbt(&level_dat, &root)
}

/// 从 `.zip` 导入世界到 `saves/`（支持根目录或嵌套一层文件夹，防止路径穿越与重名覆盖）
pub fn import_world_zip(zip_path: &Path, saves_dir: &Path) -> Result<String> {
    let file = std::fs::File::open(zip_path)
        .with_context(|| format!("打开世界压缩包失败: {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("读取世界 zip 压缩包失败")?;

    // 扫描压缩包内 level.dat 的相对位置
    let mut prefix_to_strip: Option<String> = None;
    let mut found_level_dat = false;
    let mut root_folder_name = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ImportedWorld")
        .to_string();

    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let parts: Vec<String> = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
            .collect();
        if parts.last().is_some_and(|p| p == "level.dat") {
            if parts.len() == 1 {
                prefix_to_strip = Some(String::new());
                found_level_dat = true;
                break;
            } else if parts.len() == 2 {
                prefix_to_strip = Some(format!("{}/", parts[0]));
                root_folder_name = parts[0].clone();
                found_level_dat = true;
                break;
            }
        }
    }

    if !found_level_dat {
        bail!("压缩包内未检测到合法的 Minecraft 世界文件 (level.dat)");
    }

    std::fs::create_dir_all(saves_dir)?;
    let target_name = unique_dir_name(saves_dir, &root_folder_name);
    let target_dir = saves_dir.join(&target_name);
    std::fs::create_dir_all(&target_dir)?;

    let strip = prefix_to_strip.unwrap_or_default();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let norm = enclosed.to_string_lossy().replace('\\', "/");
        if norm.starts_with("__MACOSX/") {
            continue;
        }
        let rel_str = if strip.is_empty() {
            norm.as_str()
        } else if let Some(rest) = norm.strip_prefix(&strip) {
            rest
        } else {
            continue;
        };
        if rel_str.is_empty() {
            continue;
        }
        let out_path = target_dir.join(rel_str);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out_file = std::fs::File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out_file)?;
        }
    }

    Ok(target_name)
}

/// 将指定世界导出备份为 `.zip` 压缩包
pub fn export_world_zip(world_dir: &Path, dest_zip: &Path) -> Result<()> {
    if !world_dir.is_dir() {
        bail!("世界目录不存在: {}", world_dir.display());
    }
    if let Some(parent) = dest_zip.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let root_name = world_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("world");

    let file = std::fs::File::create(dest_zip)?;
    let mut zip_writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    add_dir_to_zip(world_dir, Path::new(root_name), &mut zip_writer, options)?;
    zip_writer.finish()?;
    Ok(())
}

fn add_dir_to_zip<W: Write + std::io::Seek>(
    src_dir: &Path,
    zip_prefix: &Path,
    writer: &mut zip::ZipWriter<W>,
    options: zip::write::SimpleFileOptions,
) -> Result<()> {
    for entry in std::fs::read_dir(src_dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let rel = zip_prefix.join(&name);
        if path.is_dir() {
            add_dir_to_zip(&path, &rel, writer, options)?;
        } else if path.is_file() {
            // 跳过 session.lock 等临时锁文件
            if name == "session.lock" {
                continue;
            }
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            writer.start_file(rel_str, options)?;
            let mut f = std::fs::File::open(&path)?;
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)?;
            writer.write_all(&buf)?;
        }
    }
    Ok(())
}

/// 复制世界副本
pub fn duplicate_world(world_dir: &Path, saves_dir: &Path) -> Result<String> {
    let base = world_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("world");
    let new_name = unique_dir_name(saves_dir, &format!("{base}-副本"));
    let dst = saves_dir.join(&new_name);
    copy_dir_recursive(world_dir, &dst)?;
    Ok(new_name)
}

/// 删除世界目录
pub fn delete_world(world_dir: &Path) -> Result<()> {
    if world_dir.exists() {
        std::fs::remove_dir_all(world_dir)
            .with_context(|| format!("删除世界目录失败: {}", world_dir.display()))?;
    }
    Ok(())
}

/// 跨平台选择世界 `.zip` 文件
pub fn pick_zip_file_macos() -> Option<PathBuf> {
    crate::core::platform::pick_file(
        "选择要导入的 Minecraft 世界压缩包",
        "World Zip",
        &["zip"],
    )
}

pub fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else if p.is_file() {
            if entry.file_name() == "session.lock" {
                continue;
            }
            std::fs::copy(&p, &target)?;
        }
    }
    Ok(())
}

fn unique_dir_name(parent: &Path, base: &str) -> String {
    let clean: String = base
        .chars()
        .map(|c| if c == '/' || c == '\\' || c == ':' { '_' } else { c })
        .collect();
    let clean = if clean.trim().is_empty() {
        "World".to_string()
    } else {
        clean
    };
    if !parent.join(&clean).exists() {
        return clean;
    }
    for idx in 1..1000 {
        let cand = format!("{clean}-{idx}");
        if !parent.join(&cand).exists() {
            return cand;
        }
    }
    format!("{clean}-copy")
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                total += dir_size_bytes(&p);
            } else if let Ok(m) = e.metadata() {
                total += m.len();
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::nbt::NbtRoot;

    #[test]
    fn test_world_import_nested_and_edit() {
        let base = std::env::temp_dir().join(format!("vespera_world_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src_world = base.join("src_world");
        let saves_dir = base.join("saves");
        std::fs::create_dir_all(&src_world).unwrap();

        let root = NbtRoot {
            name: Vec::new(),
            value: NbtValue::Compound(vec![(
                b"Data".to_vec(),
                NbtValue::Compound(vec![
                    (b"LevelName".to_vec(), NbtValue::String(b"OldName".to_vec())),
                    (b"GameType".to_vec(), NbtValue::Int(0)),
                    (b"Difficulty".to_vec(), NbtValue::Byte(2)),
                    (b"allowCommands".to_vec(), NbtValue::Byte(0)),
                    (b"raining".to_vec(), NbtValue::Byte(0)),
                    (b"thundering".to_vec(), NbtValue::Byte(0)),
                    (b"DayTime".to_vec(), NbtValue::Long(1000)),
                ]),
            )]),
        };
        write_gzip_nbt(&src_world.join("level.dat"), &root).unwrap();

        let zip_path = base.join("test_world.zip");
        export_world_zip(&src_world, &zip_path).unwrap();

        let imported_name = import_world_zip(&zip_path, &saves_dir).unwrap();
        assert_eq!(imported_name, "src_world");

        let scanned = scan_worlds(&saves_dir);
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].level_name, "OldName");

        save_world_edit(
            &scanned[0].path,
            &WorldEditPatch {
                level_name: "Sky Island".to_string(),
                game_type: 1,
                difficulty: 3,
                allow_commands: true,
                raining: true,
                thundering: false,
                day_time: 18000,
            },
        )
        .unwrap();

        assert!(scanned[0].path.join("level.dat.bak").is_file());
        let rescanned = scan_worlds(&saves_dir);
        assert_eq!(rescanned[0].level_name, "Sky Island");
        assert_eq!(rescanned[0].game_type, 1);
        assert_eq!(rescanned[0].difficulty, 3);
        assert!(rescanned[0].allow_commands);
        assert!(rescanned[0].raining);
        assert_eq!(rescanned[0].day_time, 18000);

        let _ = std::fs::remove_dir_all(&base);
    }
}

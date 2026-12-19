use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

use crate::core::download::{download_file_fastest, DownloadControl, DownloadItem};
use crate::core::nbt::{compound_get, get_i32, get_i64, get_string, read_gzip_nbt, NbtValue};
use crate::model::task::AppEvent;

/// 在线投影搜索结果（来自 MineMev 公开 API）
#[derive(Debug, Clone)]
pub struct SchematicSearchResult {
    pub uuid: String,
    pub vendor: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub downloads: u64,
    pub versions: Vec<String>,
    pub tags_zh: Vec<String>,
    pub tags_en: Vec<String>,
    pub thumbnail_url: Option<String>,
    pub web_url: String,
}

/// 在线投影分页结果
#[derive(Debug, Clone)]
pub struct SchematicSearchPage {
    pub results: Vec<SchematicSearchResult>,
    pub page: usize,
    pub total_pages: usize,
    pub total_items: usize,
}

/// 投影条目下的单个可下载文件
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct SchematicFileEntry {
    pub id: u64,
    pub file_name: String,
    pub download_url: String,
    pub file_size: Option<u64>,
    pub versions: Vec<String>,
    pub downloads: u64,
    pub file_type: String,
    pub is_verified: bool,
}

/// 本地实例 `schematics/` 扫描到的投影文件与 NBT 元数据
#[derive(Debug, Clone)]
pub struct LocalSchematicInfo {
    pub file_name: String,
    pub rel_path: String,
    pub path: PathBuf,
    pub format: String,
    pub size_bytes: u64,
    pub title: Option<String>,
    pub author: Option<String>,
    pub dimensions: Option<(i32, i32, i32)>,
    pub total_blocks: Option<i64>,
    pub region_count: Option<usize>,
    pub mc_data_version: Option<i32>,
}

// ==================== MineMev API 模型 ====================

#[derive(Debug, Deserialize)]
struct MineMevSearchResp {
    #[serde(default)]
    posts: Vec<MineMevPost>,
    #[serde(default)]
    total_pages: usize,
    #[serde(default)]
    total_items: usize,
}

#[derive(Debug, Deserialize)]
struct MineMevPost {
    #[serde(default)]
    post_name: String,
    uuid: String,
    #[serde(default)]
    vendor: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(rename = "User", default)]
    user: Option<String>,
    #[serde(default)]
    downloads: Option<u64>,
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    tag_details: Vec<MineMevTagDetail>,
    #[serde(default)]
    thumbnail_url: Option<String>,
    #[serde(default)]
    images: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct MineMevTagDetail {
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    translations: Option<std::collections::HashMap<String, String>>,
}

#[derive(Debug, Deserialize)]
struct MineMevFileRaw {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    default_file_name: String,
    #[serde(default)]
    file: String,
    #[serde(default)]
    file_size: Option<u64>,
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    file_type: String,
    #[serde(default)]
    is_verified: bool,
}

/// 在 MineMev 公开投影平台搜索 Litematica / Schematics
pub async fn search_minemev_schematics(
    client: &Client,
    query: &str,
    mc_version: Option<&str>,
    tag: Option<&str>,
    page_0based: usize,
    page_size: usize,
) -> Result<SchematicSearchPage> {
    let api_page = page_0based + 1;
    let ps = page_size.clamp(10, 50);
    let mut url = format!("https://www.minemev.com/api/search?page={api_page}&pagesize={ps}");
    if !query.trim().is_empty() {
        url.push_str(&format!("&search={}", urlencoding::encode(query.trim())));
    }
    if let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) {
        url.push_str(&format!("&versions={}", urlencoding::encode(mc)));
    }
    if let Some(t) = tag.map(str::trim).filter(|s| !s.is_empty()) {
        url.push_str(&format!("&tags={}", urlencoding::encode(t)));
    }

    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("连接 MineMev 投影平台失败")?;
    if !resp.status().is_success() {
        bail!("MineMev 搜索返回 HTTP {}", resp.status());
    }
    let text = resp.text().await.context("读取 MineMev 搜索响应失败")?;
    parse_minemev_search_json(&text, page_0based)
}

/// 解析 MineMev 搜索 JSON（抽离供单元测试复用）
pub fn parse_minemev_search_json(raw: &str, page_0based: usize) -> Result<SchematicSearchPage> {
    let parsed: MineMevSearchResp =
        serde_json::from_str(raw).context("解析 MineMev 搜索 JSON 失败")?;
    let results = parsed
        .posts
        .into_iter()
        .map(|p| {
            let mut tags_zh = Vec::new();
            let mut tags_en = Vec::new();
            if !p.tag_details.is_empty() {
                for td in p.tag_details {
                    let en = td.display_name.clone();
                    let zh = td
                        .translations
                        .as_ref()
                        .and_then(|m| m.get("zh-hans"))
                        .cloned()
                        .unwrap_or_else(|| en.clone());
                    if !zh.is_empty() {
                        tags_zh.push(zh);
                    }
                    if !en.is_empty() {
                        tags_en.push(en);
                    }
                }
            } else {
                for t in p.tags {
                    tags_zh.push(t.clone());
                    tags_en.push(t);
                }
            }

            let thumb = p
                .thumbnail_url
                .filter(|s| !s.trim().is_empty())
                .or_else(|| p.images.into_iter().find(|s| !s.trim().is_empty()));
            let vendor = p
                .vendor
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "minemev".to_string());
            let web_url = format!("https://www.minemev.com/p/{}", p.uuid);

            SchematicSearchResult {
                uuid: p.uuid,
                vendor,
                name: p.post_name,
                description: p.description.unwrap_or_default(),
                author: p.user.unwrap_or_else(|| "未知作者".to_string()),
                downloads: p.downloads.unwrap_or(0),
                versions: p.versions,
                tags_zh,
                tags_en,
                thumbnail_url: thumb,
                web_url,
            }
        })
        .collect::<Vec<_>>();

    let total_items = if parsed.total_items > 0 {
        parsed.total_items
    } else {
        results.len()
    };
    let total_pages = parsed.total_pages.max(1);
    Ok(SchematicSearchPage {
        results,
        page: page_0based,
        total_pages,
        total_items,
    })
}

/// 获取指定 MineMev 投影项的可下载文件列表
pub async fn fetch_minemev_files(
    client: &Client,
    vendor: &str,
    uuid: &str,
) -> Result<Vec<SchematicFileEntry>> {
    let v = if vendor.trim().is_empty() {
        "minemev"
    } else {
        vendor.trim()
    };
    let url = format!("https://www.minemev.com/api/files/{v}/{uuid}/");
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("获取投影文件列表失败")?;
    if !resp.status().is_success() {
        bail!("MineMev 文件列表返回 HTTP {}", resp.status());
    }
    let text = resp.text().await?;
    parse_minemev_files_json(&text)
}

/// 解析 MineMev 文件列表 JSON
pub fn parse_minemev_files_json(raw: &str) -> Result<Vec<SchematicFileEntry>> {
    let list: Vec<MineMevFileRaw> =
        serde_json::from_str(raw).context("解析 MineMev 文件列表 JSON 失败")?;
    Ok(list
        .into_iter()
        .filter(|f| !f.file.trim().is_empty())
        .map(|f| {
            let fname = if f.default_file_name.trim().is_empty() {
                sanitize_schematic_filename(&format!("schematic_{}.litematic", f.id))
            } else {
                sanitize_schematic_filename(&f.default_file_name)
            };
            SchematicFileEntry {
                id: f.id,
                file_name: fname,
                download_url: f.file,
                file_size: f.file_size,
                versions: f.versions,
                downloads: f.downloads,
                file_type: if f.file_type.trim().is_empty() {
                    "litematic".to_string()
                } else {
                    f.file_type
                },
                is_verified: f.is_verified,
            }
        })
        .collect())
}

/// 下载投影文件到目标实例 `schematics/` 目录
pub async fn download_schematic_file(
    client: &Client,
    url: &str,
    file_name: &str,
    dest_dir: &Path,
    ctrl: Option<&Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<PathBuf> {
    tokio::fs::create_dir_all(dest_dir).await?;
    let safe_name = sanitize_schematic_filename(file_name);
    let dest = dest_dir.join(&safe_name);
    let item = DownloadItem {
        url: url.to_string(),
        dest: dest.clone(),
        sha1: None,
        size: None,
        label: safe_name.clone(),
    };
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!("正在下载投影: {safe_name}"),
        completed: 0,
        total: 1,
    });
    download_file_fastest(client, &item, false, ctrl).await?;
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!("已完成: {safe_name}"),
        completed: 1,
        total: 1,
    });
    Ok(dest)
}

pub fn sanitize_schematic_filename(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.is_empty() {
        "schematic.litematic".to_string()
    } else {
        cleaned
    }
}

// ==================== 本地 schematics/ 扫描与 NBT 元数据解析 ====================

/// 扫描目标实例 `schematics/` 目录（含深度 <= 2 的子目录）中的投影文件
pub fn scan_local_schematics(schematics_dir: &Path) -> Vec<LocalSchematicInfo> {
    let mut out = Vec::new();
    if !schematics_dir.is_dir() {
        return out;
    }
    scan_dir_recursive(schematics_dir, schematics_dir, 0, &mut out);
    out.sort_by_key(|s| s.rel_path.to_lowercase());
    out
}

fn scan_dir_recursive(root: &Path, dir: &Path, depth: usize, out: &mut Vec<LocalSchematicInfo>) {
    if depth > 2 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            scan_dir_recursive(root, &path, depth + 1, out);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let lower = name.to_lowercase();
        let format = if lower.ends_with(".litematic") {
            "litematic"
        } else if lower.ends_with(".schem") {
            "schem"
        } else if lower.ends_with(".schematic") {
            "schematic"
        } else if lower.ends_with(".nbt") {
            "nbt"
        } else {
            continue;
        };
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let rel_path = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");

        let mut info = LocalSchematicInfo {
            file_name: name,
            rel_path,
            path: path.clone(),
            format: format.to_string(),
            size_bytes,
            title: None,
            author: None,
            dimensions: None,
            total_blocks: None,
            region_count: None,
            mc_data_version: None,
        };
        populate_schematic_metadata(&mut info);
        out.push(info);
    }
}

/// 复用 `nbt.rs` 解析 `.litematic` / `.schem` / `.schematic` / `.nbt` 元数据
pub fn populate_schematic_metadata(info: &mut LocalSchematicInfo) {
    let Ok(root) = read_gzip_nbt(&info.path) else {
        return;
    };
    let NbtValue::Compound(fields) = &root.value else {
        return;
    };

    match info.format.as_str() {
        "litematic" => {
            info.mc_data_version = get_i32(fields, "MinecraftDataVersion");
            if let Some(NbtValue::Compound(meta)) = compound_get(fields, "Metadata") {
                info.title = get_string(meta, "Name").filter(|s| !s.trim().is_empty());
                info.author = get_string(meta, "Author").filter(|s| !s.trim().is_empty());
                info.total_blocks = get_i64(meta, "TotalBlocks")
                    .or_else(|| get_i32(meta, "TotalBlocks").map(|v| v as i64));
                info.region_count = get_i32(meta, "RegionCount").map(|v| v.max(0) as usize);
                if let Some(NbtValue::Compound(size)) = compound_get(meta, "EnclosingSize") {
                    if let (Some(x), Some(y), Some(z)) =
                        (get_i32(size, "x"), get_i32(size, "y"), get_i32(size, "z"))
                    {
                        info.dimensions = Some((x.abs(), y.abs(), z.abs()));
                    }
                }
            }
            if info.region_count.is_none() {
                if let Some(NbtValue::Compound(regions)) = compound_get(fields, "Regions") {
                    info.region_count = Some(regions.len());
                }
            }
        }
        "schem" | "schematic" => {
            let target = match compound_get(fields, "Schematic") {
                Some(NbtValue::Compound(inner)) => inner,
                _ => fields,
            };
            info.mc_data_version = get_i32(target, "DataVersion");
            let w = get_short_or_int(target, "Width");
            let h = get_short_or_int(target, "Height");
            let l = get_short_or_int(target, "Length");
            if let (Some(w), Some(h), Some(l)) = (w, h, l) {
                info.dimensions = Some((w.abs(), h.abs(), l.abs()));
            }
            if let Some(NbtValue::Compound(meta)) = compound_get(target, "Metadata") {
                info.title = get_string(meta, "Name").filter(|s| !s.trim().is_empty());
                info.author = get_string(meta, "Author").filter(|s| !s.trim().is_empty());
            }
        }
        "nbt" => {
            info.mc_data_version = get_i32(fields, "DataVersion");
            if let Some(NbtValue::List(_, vals)) = compound_get(fields, "size") {
                if vals.len() == 3 {
                    let nums: Vec<i32> = vals
                        .iter()
                        .filter_map(|v| match v {
                            NbtValue::Int(i) => Some(*i),
                            _ => None,
                        })
                        .collect();
                    if nums.len() == 3 {
                        info.dimensions = Some((nums[0].abs(), nums[1].abs(), nums[2].abs()));
                    }
                }
            }
        }
        _ => {}
    }
}

fn get_short_or_int(fields: &[(Vec<u8>, NbtValue)], key: &str) -> Option<i32> {
    match compound_get(fields, key) {
        Some(NbtValue::Short(v)) => Some(*v as i32),
        Some(NbtValue::Int(v)) => Some(*v),
        _ => None,
    }
}

/// 将本地投影文件导入目标 `schematics/`（自动避免同名覆盖）
pub fn import_schematic_file(src: &Path, schematics_dir: &Path) -> Result<PathBuf> {
    if !src.is_file() {
        bail!("找不到待导入的投影文件: {}", src.display());
    }
    std::fs::create_dir_all(schematics_dir)?;
    let orig_name = src
        .file_name()
        .and_then(|s| s.to_str())
        .context("无效的文件名")?;
    let safe = sanitize_schematic_filename(orig_name);
    let mut dest = schematics_dir.join(&safe);
    if dest.exists() {
        let stem = Path::new(&safe)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("schematic");
        let ext = Path::new(&safe)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("litematic");
        for i in 1..1000 {
            let cand = schematics_dir.join(format!("{stem}_{i}.{ext}"));
            if !cand.exists() {
                dest = cand;
                break;
            }
        }
    }
    std::fs::copy(src, &dest)?;
    Ok(dest)
}

/// 重命名本地投影文件（保留原有扩展名）
pub fn rename_schematic_file(path: &Path, new_stem: &str) -> Result<PathBuf> {
    let clean = sanitize_schematic_filename(new_stem);
    let stem = clean.trim_end_matches('.');
    if stem.is_empty() {
        bail!("新名称不能为空");
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("litematic");
    let target_name = if stem.to_lowercase().ends_with(&format!(".{}", ext.to_lowercase())) {
        stem.to_string()
    } else {
        format!("{stem}.{ext}")
    };
    let dest = path.with_file_name(target_name);
    if dest == path {
        return Ok(dest);
    }
    if dest.exists() {
        bail!("已存在同名投影文件: {}", dest.display());
    }
    std::fs::rename(path, &dest)?;
    Ok(dest)
}

/// 删除本地投影文件
pub fn delete_schematic_file(path: &Path) -> Result<()> {
    if path.exists() {
        std::fs::remove_file(path)
            .with_context(|| format!("删除投影文件失败: {}", path.display()))?;
    }
    Ok(())
}

/// 跨平台选择 `.litematic` / `.schem` / `.schematic` / `.nbt` 投影文件
pub fn pick_schematic_file_macos() -> Option<PathBuf> {
    crate::core::platform::pick_file(
        "选择 Litematica 投影文件 (.litematic / .schem / .schematic / .nbt)",
        "Schematics",
        &["litematic", "schem", "schematic", "nbt"],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::nbt::{write_gzip_nbt, NbtRoot};

    #[test]
    fn test_parse_minemev_search_and_files_json() {
        let search_raw = r#"{
            "posts": [{
                "post_name": "Iron Farm",
                "uuid": "abc-123",
                "vendor": "minemev",
                "description": "Fast iron farm",
                "User": "Tester",
                "downloads": 500,
                "versions": ["1.20.1", "1.21.1"],
                "tag_details": [{
                    "display_name": "Iron Golem",
                    "translations": {"zh-hans": "铁傀儡"}
                }],
                "thumbnail_url": "https://cdn.minemev.com/thumb.png"
            }],
            "total_pages": 3,
            "total_items": 42
        }"#;
        let page = parse_minemev_search_json(search_raw, 0).unwrap();
        assert_eq!(page.total_pages, 3);
        assert_eq!(page.total_items, 42);
        assert_eq!(page.results[0].tags_zh, vec!["铁傀儡"]);
        assert_eq!(page.results[0].tags_en, vec!["Iron Golem"]);

        let files_raw = r#"[{
            "id": 9,
            "default_file_name": "farm.litematic",
            "file": "https://www.minemev.com/api/minemev/download/abc/farm.litematic",
            "file_size": 12345,
            "versions": ["1.21.1"],
            "downloads": 120,
            "file_type": "litematic",
            "is_verified": true
        }]"#;
        let files = parse_minemev_files_json(files_raw).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].file_name, "farm.litematic");
        assert!(files[0].is_verified);
    }

    #[test]
    fn test_parse_litematic_metadata_and_manage() {
        let dir = std::env::temp_dir().join(format!("vespera_schem_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let path = dir.join("tower.litematic");
        let root = NbtRoot {
            name: Vec::new(),
            value: NbtValue::Compound(vec![
                (b"MinecraftDataVersion".to_vec(), NbtValue::Int(3953)),
                (
                    b"Metadata".to_vec(),
                    NbtValue::Compound(vec![
                        (b"Name".to_vec(), NbtValue::String(b"Raid Tower".to_vec())),
                        (b"Author".to_vec(), NbtValue::String(b"Vespera".to_vec())),
                        (b"TotalBlocks".to_vec(), NbtValue::Long(4096)),
                        (b"RegionCount".to_vec(), NbtValue::Int(2)),
                        (
                            b"EnclosingSize".to_vec(),
                            NbtValue::Compound(vec![
                                (b"x".to_vec(), NbtValue::Int(16)),
                                (b"y".to_vec(), NbtValue::Int(64)),
                                (b"z".to_vec(), NbtValue::Int(16)),
                            ]),
                        ),
                    ]),
                ),
            ]),
        };
        write_gzip_nbt(&path, &root).unwrap();

        let list = scan_local_schematics(&dir);
        assert_eq!(list.len(), 1);
        let item = &list[0];
        assert_eq!(item.title.as_deref(), Some("Raid Tower"));
        assert_eq!(item.author.as_deref(), Some("Vespera"));
        assert_eq!(item.dimensions, Some((16, 64, 16)));
        assert_eq!(item.total_blocks, Some(4096));
        assert_eq!(item.region_count, Some(2));
        assert_eq!(item.mc_data_version, Some(3953));

        let renamed = rename_schematic_file(&path, "new_tower").unwrap();
        assert!(renamed.ends_with("new_tower.litematic"));
        delete_schematic_file(&renamed).unwrap();
        assert!(!renamed.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

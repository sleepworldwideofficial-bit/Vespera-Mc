use anyhow::{bail, Context, Result};
use reqwest::Client;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::DownloadSource;
use crate::core::download::{
    download_batch, download_file, fetch_text_with_fallback, DownloadControl, DownloadItem,
};
use crate::core::rules::{
    current_os_arch, current_os_name, is_native_library_for_os, is_wrong_arch_native,
    maven_dedup_key, maven_name_to_path, resolve_native_classifier_key, rules_allow,
};
use crate::model::loader::LoaderKind;
use crate::model::minecraft::{
    ArgEntry, AssetIndexFile, AssetIndexRef, InstalledVersion, Library, LoggingInfo,
    VersionDownloads, VersionJson, VersionManifest,
};
use crate::model::task::AppEvent;

pub const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

/// 解析并合并 `inheritsFrom` 继承链后的完整版本信息
#[derive(Debug, Clone)]
pub struct ResolvedVersion {
    pub id: String,
    pub inherits_from: Option<String>,
    pub client_jar_id: String,
    pub main_class: String,
    pub version_type: String,
    pub asset_index: Option<AssetIndexRef>,
    pub assets_id: String,
    pub downloads: Option<VersionDownloads>,
    pub libraries: Vec<Library>,
    pub game_args: Vec<ArgEntry>,
    pub jvm_args: Vec<ArgEntry>,
    pub minecraft_arguments: Option<String>,
    pub java_major: u32,
    pub logging: Option<LoggingInfo>,
}

/// 获取 Minecraft 官方/镜像版本清单
pub async fn fetch_manifest(client: &Client, source: DownloadSource) -> Result<VersionManifest> {
    let text = fetch_text_with_fallback(client, VERSION_MANIFEST_URL, source).await?;
    let manifest: VersionManifest =
        serde_json::from_str(&text).context("解析 Minecraft version_manifest_v2.json 失败")?;
    Ok(manifest)
}

/// 从本地读取 `<id>.json` 并沿 `inheritsFrom` 链向上加载合并
pub fn load_merged_version(game_dir: &Path, version_id: &str) -> Result<ResolvedVersion> {
    let mut chain_rev = Vec::new();
    let mut visited = HashSet::new();
    let mut current_id = Some(version_id.to_string());

    while let Some(id) = current_id {
        if !visited.insert(id.clone()) {
            bail!("检测到版本继承循环引用: {id}");
        }
        let json_path = game_dir
            .join("versions")
            .join(&id)
            .join(format!("{id}.json"));
        let content = std::fs::read_to_string(&json_path)
            .with_context(|| format!("无法读取版本 JSON: {}", json_path.display()))?;
        let parsed: VersionJson = serde_json::from_str(&content)
            .with_context(|| format!("解析版本 JSON 失败: {}", json_path.display()))?;
        current_id = parsed.inherits_from.clone();
        chain_rev.push(parsed);
    }

    // 反转为 [最顶层父版本, ..., 当前子版本]
    chain_rev.reverse();
    merge_version_chain(&chain_rev, game_dir)
}

/// 将按父->子顺序排列的 VersionJson 链合并为单一 ResolvedVersion
pub fn merge_version_chain(chain: &[VersionJson], game_dir: &Path) -> Result<ResolvedVersion> {
    let Some(leaf) = chain.last() else {
        bail!("版本链为空");
    };

    let mut merged_libs: Vec<Library> = Vec::new();
    let mut lib_indices: HashMap<String, usize> = HashMap::new();
    let mut game_args = Vec::new();
    let mut jvm_args = Vec::new();

    let mut main_class = None;
    let mut version_type = None;
    let mut asset_index = None;
    let mut assets_id = None;
    let mut downloads = None;
    let mut minecraft_arguments = None;
    let mut java_major_opt = None;
    let mut logging = None;
    let mut client_jar_candidate = None;

    for v in chain {
        for lib in &v.libraries {
            let key = maven_dedup_key(&lib.name);
            if let Some(&idx) = lib_indices.get(&key) {
                merged_libs[idx] = lib.clone();
            } else {
                let idx = merged_libs.len();
                lib_indices.insert(key, idx);
                merged_libs.push(lib.clone());
            }
        }

        if let Some(args) = &v.arguments {
            jvm_args.extend(args.jvm.iter().cloned());
            game_args.extend(args.game.iter().cloned());
        }

        if let Some(mc) = &v.main_class {
            main_class = Some(mc.clone());
        }
        if let Some(vt) = &v.version_type {
            version_type = Some(vt.clone());
        }
        if let Some(ai) = &v.asset_index {
            asset_index = Some(ai.clone());
        }
        if let Some(a) = &v.assets {
            assets_id = Some(a.clone());
        }
        if let Some(dl) = &v.downloads {
            if dl.client.is_some() {
                client_jar_candidate = Some(v.id.clone());
            }
            downloads = Some(dl.clone());
        }
        if let Some(ma) = &v.minecraft_arguments {
            minecraft_arguments = Some(ma.clone());
        }
        if let Some(jv) = &v.java_version {
            java_major_opt = Some(jv.major_version);
        }
        if let Some(lg) = &v.logging {
            logging = Some(lg.clone());
        }
    }

    // 确定实际使用的 client jar 归属版本 ID
    let client_jar_id = if let Some(explicit_jar) = &leaf.jar {
        explicit_jar.clone()
    } else {
        let leaf_own_jar = game_dir
            .join("versions")
            .join(&leaf.id)
            .join(format!("{}.jar", leaf.id));
        if leaf_own_jar.is_file() {
            leaf.id.clone()
        } else if let Some(cand) = client_jar_candidate {
            cand
        } else {
            chain.first().map(|v| v.id.clone()).unwrap_or_else(|| leaf.id.clone())
        }
    };

    let java_major = java_major_opt.unwrap_or_else(|| infer_java_major_from_mc(&client_jar_id));
    let resolved_assets_id = assets_id
        .or_else(|| asset_index.as_ref().map(|a| a.id.clone()))
        .unwrap_or_else(|| "legacy".to_string());

    Ok(ResolvedVersion {
        id: leaf.id.clone(),
        inherits_from: leaf.inherits_from.clone(),
        client_jar_id,
        main_class: main_class
            .unwrap_or_else(|| "net.minecraft.client.main.Main".to_string()),
        version_type: version_type.unwrap_or_else(|| "release".to_string()),
        asset_index,
        assets_id: resolved_assets_id,
        downloads,
        libraries: merged_libs,
        game_args,
        jvm_args,
        minecraft_arguments,
        java_major,
        logging,
    })
}

/// 当版本 JSON 未声明 javaVersion 时，根据 MC 版本号推断所需 Java 主版本
pub fn infer_java_major_from_mc(mc_version: &str) -> u32 {
    let clean = mc_version.split(['-', '_']).next().unwrap_or(mc_version);
    let mut parts = clean.split('.');
    let major = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(1);
    let minor = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);

    if major > 1 {
        return 21;
    }
    if minor >= 21 || (minor == 20 && patch >= 5) {
        21
    } else if minor >= 18 {
        17
    } else if minor == 17 {
        16
    } else {
        8
    }
}

/// 安装原版 Minecraft（JSON + Client JAR + Libraries + Assets + Natives）
#[allow(clippy::too_many_arguments)]
pub async fn install_vanilla(
    client: &Client,
    game_dir: &Path,
    version_id: &str,
    manifest_opt: Option<&VersionManifest>,
    source: DownloadSource,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<()> {
    let _ = tx.send(AppEvent::TaskStarted {
        task_id: 0,
        title: format!("安装 Minecraft {version_id}"),
        total: 1,
    });

    // 1. 定位版本 JSON URL
    let manifest_owned;
    let manifest = match manifest_opt {
        Some(m) => m,
        None => {
            let _ = tx.send(AppEvent::TaskProgress {
                task_id: 0,
                message: "正在获取版本清单...".to_string(),
                completed: 0,
                total: 1,
            });
            manifest_owned = fetch_manifest(client, source).await?;
            &manifest_owned
        }
    };

    let summary = manifest
        .versions
        .iter()
        .find(|v| v.id == version_id)
        .with_context(|| format!("在版本清单中找不到 Minecraft {version_id}"))?;

    // 2. 下载版本 JSON
    let ver_dir = game_dir.join("versions").join(version_id);
    let json_path = ver_dir.join(format!("{version_id}.json"));
    let json_item = DownloadItem {
        url: summary.url.clone(),
        dest: json_path.clone(),
        sha1: None,
        size: None,
        label: format!("{version_id}.json"),
    };
    download_file(client, &json_item, source, ctrl.as_ref()).await?;

    // 3. 确保库、资源、客户端 JAR 完整
    ensure_libraries_and_natives(
        client,
        game_dir,
        version_id,
        source,
        concurrency,
        ctrl,
        tx,
    )
    .await?;

    Ok(())
}

/// 检查并补全指定版本（含继承链）的 client.jar、libraries、assets、logging 与 natives
pub async fn ensure_libraries_and_natives(
    client: &Client,
    game_dir: &Path,
    version_id: &str,
    source: DownloadSource,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<()> {
    let resolved = load_merged_version(game_dir, version_id)?;
    let mut items = Vec::new();

    // 1. Client JAR
    if let Some(dl) = &resolved.downloads {
        if let Some(client_art) = &dl.client {
            let jar_path = game_dir
                .join("versions")
                .join(&resolved.client_jar_id)
                .join(format!("{}.jar", resolved.client_jar_id));
            items.push(DownloadItem {
                url: client_art.url.clone(),
                dest: jar_path,
                sha1: client_art.sha1.clone(),
                size: client_art.size,
                label: format!("{}.jar", resolved.client_jar_id),
            });
        }
    }

    // 2. Libraries & Natives
    items.extend(collect_library_download_items(game_dir, &resolved));

    // 3. Log4j 配置文件
    if let Some(logging) = &resolved.logging {
        if let Some(client_log) = &logging.client {
            if let Some(file) = &client_log.file {
                let log_cfg_path = game_dir
                    .join("assets")
                    .join("log_configs")
                    .join(&file.id);
                items.push(DownloadItem {
                    url: file.url.clone(),
                    dest: log_cfg_path,
                    sha1: file.sha1.clone(),
                    size: file.size,
                    label: file.id.clone(),
                });
            }
        }
    }

    // 4. Asset Index + Assets
    if let Some(ai) = &resolved.asset_index {
        let index_path = game_dir
            .join("assets")
            .join("indexes")
            .join(format!("{}.json", ai.id));
        let index_item = DownloadItem {
            url: ai.url.clone(),
            dest: index_path.clone(),
            sha1: ai.sha1.clone(),
            size: ai.size,
            label: format!("assets/{}.json", ai.id),
        };
        let _ = tx.send(AppEvent::TaskProgress {
            task_id: 0,
            message: format!("正在获取资源索引 {}.json...", ai.id),
            completed: 0,
            total: 1,
        });
        download_file(client, &index_item, source, ctrl.as_ref()).await?;

        let index_text = tokio::fs::read_to_string(&index_path).await?;
        let index_file: AssetIndexFile =
            serde_json::from_str(&index_text).context("解析资源索引 JSON 失败")?;

        for (asset_name, obj) in index_file.objects {
            if obj.hash.len() < 2 {
                continue;
            }
            let prefix = &obj.hash[..2];
            let dest = game_dir
                .join("assets")
                .join("objects")
                .join(prefix)
                .join(&obj.hash);
            let url = format!("https://resources.download.minecraft.net/{prefix}/{}", obj.hash);
            items.push(DownloadItem {
                url,
                dest,
                sha1: Some(obj.hash),
                size: Some(obj.size),
                label: asset_name,
            });
        }
    }

    // 对完全相同的目标路径去重
    let mut seen_dest = HashSet::new();
    items.retain(|it| seen_dest.insert(it.dest.clone()));

    let total = items.len();
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!("准备校验/下载 {total} 个文件..."),
        completed: 0,
        total,
    });

    let tx_progress = tx.clone();
    download_batch(
        client,
        items,
        source,
        concurrency,
        ctrl,
        move |completed, total, label| {
            let _ = tx_progress.send(AppEvent::TaskProgress {
                task_id: 0,
                message: format!("正在下载 ({completed}/{total}): {label}"),
                completed,
                total,
            });
        },
    )
    .await?;

    // 5. 解压 natives
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: "正在解压本地动态库 (natives)...".to_string(),
        completed: total,
        total,
    });
    extract_natives(game_dir, version_id, &resolved)?;

    Ok(())
}

/// 收集当前平台所需的库文件下载项
pub fn collect_library_download_items(
    game_dir: &Path,
    resolved: &ResolvedVersion,
) -> Vec<DownloadItem> {
    let os_name = current_os_name();
    let os_arch = current_os_arch();
    let empty_features = HashMap::new();
    let mut items = Vec::new();

    for lib in &resolved.libraries {
        if !rules_allow(&lib.rules, os_name, os_arch, &empty_features) {
            continue;
        }
        if is_wrong_arch_native(&lib.name, os_arch) {
            continue;
        }

        // 1. 主 artifact
        if let Some(artifact) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
            if !artifact.url.is_empty() {
                let rel_path = artifact
                    .path
                    .clone()
                    .or_else(|| maven_name_to_path(&lib.name));
                if let Some(rel) = rel_path {
                    items.push(DownloadItem {
                        url: artifact.url.clone(),
                        dest: game_dir.join("libraries").join(&rel),
                        sha1: artifact.sha1.clone(),
                        size: artifact.size,
                        label: rel,
                    });
                }
            }
        } else if let Some(rel) = maven_name_to_path(&lib.name) {
            // Fabric / Forge 等常使用 { name, url } 简写格式
            let base = lib
                .url
                .as_deref()
                .filter(|u| !u.is_empty())
                .unwrap_or("https://libraries.minecraft.net/");
            let base_trimmed = base.trim_end_matches('/');
            let dest = game_dir.join("libraries").join(&rel);
            // 若是 Forge/NeoForge 本地处理器生成的包且无 url，不强行从 libraries.minecraft.net 下载
            if (lib.url.is_some() || !dest.exists())
                && (lib.url.is_some() || !lib.name.contains("minecraftforge"))
            {
                items.push(DownloadItem {
                    url: format!("{base_trimmed}/{rel}"),
                    dest,
                    sha1: None,
                    size: None,
                    label: rel,
                });
            }
        }

        // 2. 旧版 natives classifier
        if let Some(natives_map) = &lib.natives {
            if let Some(classifier_key) = resolve_native_classifier_key(natives_map, os_name) {
                if let Some(classifiers) = lib
                    .downloads
                    .as_ref()
                    .and_then(|d| d.classifiers.as_ref())
                {
                    if let Some(native_art) = classifiers.get(&classifier_key) {
                        if !native_art.url.is_empty() {
                            let rel_path = native_art
                                .path
                                .clone()
                                .or_else(|| maven_name_to_path(&format!("{}:{classifier_key}", lib.name)));
                            if let Some(rel) = rel_path {
                                items.push(DownloadItem {
                                    url: native_art.url.clone(),
                                    dest: game_dir.join("libraries").join(&rel),
                                    sha1: native_art.sha1.clone(),
                                    size: native_art.size,
                                    label: rel,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    items
}

/// 解析某个库在本地 `libraries/` 中的路径列表（用于构建 classpath）
pub fn resolve_library_jar_paths(game_dir: &Path, resolved: &ResolvedVersion) -> Vec<PathBuf> {
    let os_name = current_os_name();
    let os_arch = current_os_arch();
    let empty_features = HashMap::new();
    let mut paths = Vec::new();
    let mut seen = HashSet::new();

    for lib in &resolved.libraries {
        if !rules_allow(&lib.rules, os_name, os_arch, &empty_features) {
            continue;
        }
        if is_wrong_arch_native(&lib.name, os_arch) {
            continue;
        }

        let rel = lib
            .downloads
            .as_ref()
            .and_then(|d| d.artifact.as_ref())
            .and_then(|a| a.path.clone())
            .or_else(|| maven_name_to_path(&lib.name));

        if let Some(rel_path) = rel {
            let full = game_dir.join("libraries").join(rel_path);
            if full.is_file() && seen.insert(full.clone()) {
                paths.push(full);
            }
        }
    }

    paths
}

/// 解压当前系统匹配的 native JAR 中的动态库（.dylib / .jnilib 等）到 `<version>-natives/`
pub fn extract_natives(
    game_dir: &Path,
    version_id: &str,
    resolved: &ResolvedVersion,
) -> Result<PathBuf> {
    let natives_dir = game_dir
        .join("versions")
        .join(version_id)
        .join(format!("{version_id}-natives"));
    std::fs::create_dir_all(&natives_dir)?;

    let os_name = current_os_name();
    let os_arch = current_os_arch();
    let empty_features = HashMap::new();

    for lib in &resolved.libraries {
        if !rules_allow(&lib.rules, os_name, os_arch, &empty_features) {
            continue;
        }
        if is_wrong_arch_native(&lib.name, os_arch) {
            continue;
        }

        let excludes: Vec<String> = lib
            .extract
            .as_ref()
            .map(|e| e.exclude.clone())
            .unwrap_or_default();

        // 情况 A：旧版 natives classifier
        if let Some(natives_map) = &lib.natives {
            if let Some(classifier_key) = resolve_native_classifier_key(natives_map, os_name) {
                let rel_opt = lib
                    .downloads
                    .as_ref()
                    .and_then(|d| d.classifiers.as_ref())
                    .and_then(|c| c.get(&classifier_key))
                    .and_then(|a| a.path.clone())
                    .or_else(|| maven_name_to_path(&format!("{}:{classifier_key}", lib.name)));

                if let Some(rel) = rel_opt {
                    let jar_path = game_dir.join("libraries").join(rel);
                    if jar_path.is_file() {
                        unzip_natives_from_jar(&jar_path, &natives_dir, &excludes)?;
                    }
                }
            }
        }

        // 情况 B：新版独立 natives-macos / natives-osx JAR
        if is_native_library_for_os(&lib.name, os_name, os_arch) {
            let rel_opt = lib
                .downloads
                .as_ref()
                .and_then(|d| d.artifact.as_ref())
                .and_then(|a| a.path.clone())
                .or_else(|| maven_name_to_path(&lib.name));
            if let Some(rel) = rel_opt {
                let jar_path = game_dir.join("libraries").join(rel);
                if jar_path.is_file() {
                    unzip_natives_from_jar(&jar_path, &natives_dir, &excludes)?;
                }
            }
        }
    }

    Ok(natives_dir)
}

fn unzip_natives_from_jar(jar_path: &Path, dest_dir: &Path, excludes: &[String]) -> Result<()> {
    let file = std::fs::File::open(jar_path)
        .with_context(|| format!("打开 native jar 失败: {}", jar_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("读取 native zip 失败: {}", jar_path.display()))?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let entry_str = enclosed.to_string_lossy();
        if entry_str.starts_with("META-INF/")
            || excludes.iter().any(|ex| entry_str.starts_with(ex.as_str()))
        {
            continue;
        }
        let lower = entry_str.to_lowercase();
        let is_native_bin = lower.ends_with(".dylib")
            || lower.ends_with(".jnilib")
            || lower.ends_with(".so")
            || lower.ends_with(".dll");
        if !is_native_bin {
            continue;
        }

        let Some(file_name) = enclosed.file_name() else {
            continue;
        };
        let out_path = dest_dir.join(file_name);
        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
    }
    Ok(())
}

/// 扫描本地 `<game_dir>/versions/` 目录中所有已安装版本
pub fn scan_installed_versions(game_dir: &Path) -> Vec<InstalledVersion> {
    let versions_dir = game_dir.join("versions");
    let Ok(entries) = std::fs::read_dir(&versions_dir) else {
        return Vec::new();
    };

    let mut list = Vec::new();
    for entry in entries.flatten() {
        let dir_path = entry.path();
        if !dir_path.is_dir() {
            continue;
        }
        let Some(dir_name) = dir_path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let json_path = dir_path.join(format!("{dir_name}.json"));
        if !json_path.is_file() {
            continue;
        }

        let Ok(content) = std::fs::read_to_string(&json_path) else {
            continue;
        };
        let Ok(vj) = serde_json::from_str::<VersionJson>(&content) else {
            continue;
        };

        let loader_kind = detect_loader_kind(&vj);
        let mc_version_hint = vj
            .inherits_from
            .clone()
            .or_else(|| vj.jar.clone())
            .unwrap_or_else(|| vj.id.clone());

        list.push(InstalledVersion {
            id: vj.id,
            loader_kind,
            mc_version_hint,
            path: dir_path,
        });
    }

    list.sort_by(|a, b| b.id.cmp(&a.id));
    list
}

fn detect_loader_kind(vj: &VersionJson) -> LoaderKind {
    let id_lower = vj.id.to_lowercase();
    let main_lower = vj
        .main_class
        .as_deref()
        .unwrap_or("")
        .to_lowercase();
    let libs_text: String = vj
        .libraries
        .iter()
        .map(|l| l.name.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");

    if id_lower.contains("fabric") || main_lower.contains("fabric") || libs_text.contains("net.fabricmc") {
        LoaderKind::Fabric
    } else if id_lower.contains("neoforge") || libs_text.contains("net.neoforged") {
        LoaderKind::NeoForge
    } else if id_lower.contains("forge")
        || main_lower.contains("fml")
        || main_lower.contains("cpw.mods")
        || libs_text.contains("net.minecraftforge")
    {
        LoaderKind::Forge
    } else {
        LoaderKind::Vanilla
    }
}

/// 删除本地已安装版本目录
pub fn delete_installed_version(game_dir: &Path, version_id: &str) -> Result<()> {
    let dir = game_dir.join("versions").join(version_id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .with_context(|| format!("删除版本目录失败: {}", dir.display()))?;
    }
    Ok(())
}

/// 复制已安装版本实例（完整复制目录、重命名版本 JSON 并更新 `id` 字段）
pub fn clone_installed_version(game_dir: &Path, src_id: &str, dst_id: &str) -> Result<()> {
    let clean_dst = dst_id.trim();
    if clean_dst.is_empty() || clean_dst.contains(['/', '\\', ':']) {
        bail!("目标实例名称无效");
    }
    let versions_dir = game_dir.join("versions");
    let src_dir = versions_dir.join(src_id);
    let dst_dir = versions_dir.join(clean_dst);
    if !src_dir.is_dir() {
        bail!("源实例不存在: {src_id}");
    }
    if dst_dir.exists() {
        bail!("目标实例已存在: {clean_dst}");
    }

    crate::core::worlds::copy_dir_recursive(&src_dir, &dst_dir)?;
    rewrite_version_json_id(&dst_dir, src_id, clean_dst)?;
    let src_jar = dst_dir.join(format!("{src_id}.jar"));
    if src_jar.is_file() {
        let _ = std::fs::rename(src_jar, dst_dir.join(format!("{clean_dst}.jar")));
    }
    Ok(())
}

/// 重命名已安装版本实例（重命名目录、版本 JSON 并更新 `id` 字段）
pub fn rename_installed_version(game_dir: &Path, old_id: &str, new_id: &str) -> Result<()> {
    let clean_new = new_id.trim();
    if clean_new.is_empty() || clean_new.contains(['/', '\\', ':']) {
        bail!("新实例名称无效");
    }
    if old_id == clean_new {
        return Ok(());
    }
    let versions_dir = game_dir.join("versions");
    let old_dir = versions_dir.join(old_id);
    let new_dir = versions_dir.join(clean_new);
    if !old_dir.is_dir() {
        bail!("实例不存在: {old_id}");
    }
    if new_dir.exists() {
        bail!("目标实例名已存在: {clean_new}");
    }

    std::fs::rename(&old_dir, &new_dir)?;
    rewrite_version_json_id(&new_dir, old_id, clean_new)?;
    let old_jar = new_dir.join(format!("{old_id}.jar"));
    if old_jar.is_file() {
        let _ = std::fs::rename(old_jar, new_dir.join(format!("{clean_new}.jar")));
    }
    Ok(())
}

fn rewrite_version_json_id(ver_dir: &Path, old_id: &str, new_id: &str) -> Result<()> {
    let old_json = ver_dir.join(format!("{old_id}.json"));
    let new_json = ver_dir.join(format!("{new_id}.json"));
    if old_json.is_file() {
        let raw = std::fs::read_to_string(&old_json)?;
        let mut val: serde_json::Value = serde_json::from_str(&raw)?;
        if let Some(obj) = val.as_object_mut() {
            obj.insert("id".to_string(), serde_json::Value::String(new_id.to_string()));
        }
        std::fs::write(&new_json, serde_json::to_string_pretty(&val)?)?;
        if old_json != new_json {
            let _ = std::fs::remove_file(&old_json);
        }
    }
    Ok(())
}

/// 清理指定运行目录下的历史压缩日志与崩溃报告，释放磁盘空间
pub fn clear_old_logs(run_dir: &Path) -> Result<usize> {
    let mut removed = 0usize;
    let logs_dir = run_dir.join("logs");
    if let Ok(entries) = std::fs::read_dir(&logs_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file()
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.ends_with(".log.gz"))
                && std::fs::remove_file(&p).is_ok()
            {
                removed += 1;
            }
        }
    }
    let crash_dir = run_dir.join("crash-reports");
    if let Ok(entries) = std::fs::read_dir(&crash_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() && std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_merge_version_chain_overrides_library() {
        let parent = VersionJson {
            id: "1.20.1".into(),
            inherits_from: None,
            jar: None,
            main_class: Some("net.minecraft.client.main.Main".into()),
            version_type: Some("release".into()),
            assets: Some("5".into()),
            asset_index: None,
            downloads: None,
            libraries: vec![
                Library {
                    name: "org.ow2.asm:asm:9.5".into(),
                    downloads: None,
                    url: None,
                    natives: None,
                    extract: None,
                    rules: vec![],
                },
                Library {
                    name: "com.google.guava:guava:31.1-jre".into(),
                    downloads: None,
                    url: None,
                    natives: None,
                    extract: None,
                    rules: vec![],
                },
            ],
            arguments: None,
            minecraft_arguments: None,
            java_version: None,
            logging: None,
        };

        let child = VersionJson {
            id: "fabric-loader-0.16.5-1.20.1".into(),
            inherits_from: Some("1.20.1".into()),
            jar: None,
            main_class: Some("net.fabricmc.loader.impl.launch.knot.KnotClient".into()),
            version_type: Some("release".into()),
            assets: None,
            asset_index: None,
            downloads: None,
            libraries: vec![
                Library {
                    name: "org.ow2.asm:asm:9.7".into(),
                    downloads: None,
                    url: Some("https://maven.fabricmc.net/".into()),
                    natives: None,
                    extract: None,
                    rules: vec![],
                },
                Library {
                    name: "net.fabricmc:fabric-loader:0.16.5".into(),
                    downloads: None,
                    url: Some("https://maven.fabricmc.net/".into()),
                    natives: None,
                    extract: None,
                    rules: vec![],
                },
            ],
            arguments: None,
            minecraft_arguments: None,
            java_version: None,
            logging: None,
        };

        let merged = merge_version_chain(&[parent, child], Path::new("/tmp/nonexistent")).unwrap();
        assert_eq!(merged.id, "fabric-loader-0.16.5-1.20.1");
        assert_eq!(merged.client_jar_id, "1.20.1");
        assert_eq!(
            merged.main_class,
            "net.fabricmc.loader.impl.launch.knot.KnotClient"
        );
        // asm 9.7 应覆盖 asm 9.5，而不是保留重复的两条 asm
        assert_eq!(merged.libraries.len(), 3);
        assert_eq!(merged.libraries[0].name, "org.ow2.asm:asm:9.7");
        assert_eq!(merged.libraries[1].name, "com.google.guava:guava:31.1-jre");
        assert_eq!(merged.libraries[2].name, "net.fabricmc:fabric-loader:0.16.5");
    }
}

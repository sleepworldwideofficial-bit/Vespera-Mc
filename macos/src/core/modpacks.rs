use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::DownloadSource;
use crate::core::download::{download_batch_fastest, DownloadControl, DownloadItem};
use crate::core::fabric::{fetch_fabric_loaders, install_fabric};
use crate::core::forge::{fetch_forge_versions, install_forge};
use crate::core::java::{select_best_java, JavaInstallation};
use crate::core::minecraft::{
    clone_installed_version, infer_java_major_from_mc, install_vanilla, load_merged_version,
    rename_installed_version,
};
use crate::core::neoforge::{fetch_neoforge_versions, install_neoforge};
use crate::model::loader::LoaderKind;
use crate::model::task::AppEvent;

/// 整合包导出参数配置（通用 `.mrpack` 格式）
#[derive(Debug, Clone)]
pub struct ModpackExportOptions {
    pub name: String,
    pub version: String,
    pub summary: String,
    pub author: String,
    pub include_mods: bool,
    pub include_config: bool,
    pub include_shaderpacks: bool,
    pub include_resourcepacks: bool,
    pub include_options: bool,
    pub selected_worlds: Vec<String>,
}

impl Default for ModpackExportOptions {
    fn default() -> Self {
        Self {
            name: "My Vespera Modpack".to_string(),
            version: "1.0.0".to_string(),
            summary: String::new(),
            author: String::new(),
            include_mods: true,
            include_config: true,
            include_shaderpacks: true,
            include_resourcepacks: true,
            include_options: true,
            selected_worlds: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MrpackIndex {
    format_version: u32,
    game: String,
    version_id: String,
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    files: Vec<MrpackFile>,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MrpackFile {
    path: String,
    #[serde(default)]
    hashes: HashMap<String, String>,
    env: Option<MrpackEnv>,
    #[serde(default)]
    downloads: Vec<String>,
    #[serde(rename = "fileSize")]
    file_size: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MrpackEnv {
    client: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfPackManifest {
    name: String,
    #[serde(default)]
    overrides: String,
    minecraft: CfPackMinecraft,
    #[serde(default)]
    files: Vec<CfPackFileRef>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfPackMinecraft {
    version: String,
    #[serde(default)]
    mod_loaders: Vec<CfPackLoader>,
}

#[derive(Debug, Deserialize)]
struct CfPackLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CfPackFileRef {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
}

/// 从已安装实例推断 `.mrpack` 所需的 `dependencies` 映射
fn resolve_mrpack_dependencies(game_dir: &Path, version_id: &str) -> BTreeMap<String, String> {
    let mut deps = BTreeMap::new();
    let Ok(resolved) = load_merged_version(game_dir, version_id) else {
        deps.insert("minecraft".to_string(), version_id.to_string());
        return deps;
    };

    let mc_ver = resolved.client_jar_id.clone();
    deps.insert("minecraft".to_string(), mc_ver.clone());

    for lib in &resolved.libraries {
        let parts: Vec<&str> = lib.name.split(':').collect();
        if parts.len() < 3 {
            continue;
        }
        let (group, artifact, ver) = (parts[0], parts[1], parts[2]);
        if group == "net.fabricmc" && artifact == "fabric-loader" {
            deps.insert("fabric-loader".to_string(), ver.to_string());
            break;
        } else if group == "net.neoforged" && artifact == "neoforge" {
            deps.insert("neoforge".to_string(), ver.to_string());
            break;
        } else if group == "net.minecraftforge" && artifact == "forge" {
            let clean = ver.strip_prefix(&format!("{mc_ver}-")).unwrap_or(ver);
            deps.insert("forge".to_string(), clean.to_string());
            break;
        }
    }

    deps
}

/// 将指定实例按 Modrinth `.mrpack` 通用格式导出为整合包
pub fn export_mrpack(
    game_dir: &Path,
    version_id: &str,
    opts: &ModpackExportOptions,
    dest_path: &Path,
) -> Result<()> {
    let run_dir = game_dir.join("versions").join(version_id);
    if !run_dir.is_dir() {
        bail!("找不到实例目录: {}", run_dir.display());
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let summary_text = if opts.author.trim().is_empty() {
        opts.summary.trim().to_string()
    } else if opts.summary.trim().is_empty() {
        format!("作者: {}", opts.author.trim())
    } else {
        format!("{} (作者: {})", opts.summary.trim(), opts.author.trim())
    };

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_string(),
        version_id: if opts.version.trim().is_empty() {
            "1.0.0".to_string()
        } else {
            opts.version.trim().to_string()
        },
        name: if opts.name.trim().is_empty() {
            version_id.to_string()
        } else {
            opts.name.trim().to_string()
        },
        summary: summary_text,
        files: Vec::new(),
        dependencies: resolve_mrpack_dependencies(game_dir, version_id),
    };

    let file = std::fs::File::create(dest_path)?;
    let mut writer = zip::ZipWriter::new(file);
    let zip_opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    writer.start_file("modrinth.index.json", zip_opts)?;
    let index_json = serde_json::to_string_pretty(&index)?;
    writer.write_all(index_json.as_bytes())?;

    let dir_flags = [
        (opts.include_mods, "mods"),
        (opts.include_config, "config"),
        (opts.include_shaderpacks, "shaderpacks"),
        (opts.include_resourcepacks, "resourcepacks"),
    ];
    for (enabled, sub) in dir_flags {
        if enabled {
            let src = run_dir.join(sub);
            if src.is_dir() {
                add_dir_to_overrides(&src, &PathBuf::from("overrides").join(sub), &mut writer, zip_opts)?;
            }
        }
    }

    if opts.include_options {
        let opt_file = run_dir.join("options.txt");
        if opt_file.is_file() {
            writer.start_file("overrides/options.txt", zip_opts)?;
            let bytes = std::fs::read(&opt_file)?;
            writer.write_all(&bytes)?;
        }
    }

    for world_folder in &opts.selected_worlds {
        let src_world = run_dir.join("saves").join(world_folder);
        if src_world.is_dir() {
            add_dir_to_overrides(
                &src_world,
                &PathBuf::from("overrides").join("saves").join(world_folder),
                &mut writer,
                zip_opts,
            )?;
        }
    }

    writer.finish()?;
    Ok(())
}

fn add_dir_to_overrides<W: Write + std::io::Seek>(
    src_dir: &Path,
    zip_prefix: &Path,
    writer: &mut zip::ZipWriter<W>,
    options: zip::write::SimpleFileOptions,
) -> Result<()> {
    for entry in std::fs::read_dir(src_dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "session.lock" || name_str.ends_with(".part") {
            continue;
        }
        let rel = zip_prefix.join(&name);
        if path.is_dir() {
            add_dir_to_overrides(&path, &rel, writer, options)?;
        } else if path.is_file() {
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

/// 生成不重名的整合包实例 ID
pub fn unique_instance_id(game_dir: &Path, raw_name: &str) -> String {
    let clean: String = raw_name
        .trim()
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c == ':' {
                '_'
            } else {
                c
            }
        })
        .collect();
    let base = if clean.is_empty() {
        "ImportedModpack".to_string()
    } else {
        clean
    };
    let versions_dir = game_dir.join("versions");
    if !versions_dir.join(&base).exists() {
        return base;
    }
    for i in 1..1000 {
        let cand = format!("{base}-{i}");
        if !versions_dir.join(&cand).exists() {
            return cand;
        }
    }
    format!("{base}-new")
}

/// 通用整合包导入（自动识别 Modrinth `.mrpack` 或 CurseForge `.zip`）
#[allow(clippy::too_many_arguments)]
pub async fn import_modpack(
    client: &Client,
    game_dir: &Path,
    pack_path: &Path,
    javas: &[JavaInstallation],
    source: DownloadSource,
    cf_api_key: &str,
    concurrency: usize,
    prefer_mcim: bool,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<(String, Option<String>)> {
    let file = std::fs::File::open(pack_path)
        .with_context(|| format!("打开整合包失败: {}", pack_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("读取整合包压缩文件失败")?;

    let has_mrpack = archive.by_name("modrinth.index.json").is_ok();
    let has_cf = archive.by_name("manifest.json").is_ok();

    if has_mrpack {
        let mut idx_entry = archive.by_name("modrinth.index.json")?;
        let mut idx_text = String::new();
        idx_entry.read_to_string(&mut idx_text)?;
        drop(idx_entry);
        let index: MrpackIndex =
            serde_json::from_str(&idx_text).context("解析 modrinth.index.json 失败")?;
        drop(archive);

        let mc_ver = index
            .dependencies
            .get("minecraft")
            .cloned()
            .context("整合包缺少 minecraft 版本依赖声明")?;

        let (loader_kind, loader_ver_opt) = if let Some(v) = index.dependencies.get("fabric-loader")
        {
            (LoaderKind::Fabric, Some(v.clone()))
        } else if let Some(v) = index.dependencies.get("neoforge") {
            (LoaderKind::NeoForge, Some(v.clone()))
        } else if let Some(v) = index.dependencies.get("forge") {
            (LoaderKind::Forge, Some(v.clone()))
        } else {
            (LoaderKind::Vanilla, None)
        };

        let instance_id = install_base_for_pack(
            client,
            game_dir,
            &index.name,
            &mc_ver,
            loader_kind,
            loader_ver_opt.as_deref(),
            false,
            javas,
            source,
            concurrency,
            ctrl.clone(),
            tx,
        )
        .await?;

        let instance_dir = game_dir.join("versions").join(&instance_id);
        let mut dl_items = Vec::new();
        for f in index.files {
            if let Some(env) = &f.env {
                if env.client.as_deref() == Some("unsupported") {
                    continue;
                }
            }
            let Some(url) = f.downloads.into_iter().next() else {
                continue;
            };
            let Some(safe_rel) = sanitize_relative_path(&f.path) else {
                continue;
            };
            let dest = instance_dir.join(&safe_rel);
            let sha1 = f.hashes.get("sha1").cloned();
            dl_items.push(DownloadItem {
                url,
                dest,
                sha1,
                size: f.file_size,
                label: safe_rel.to_string_lossy().into_owned(),
            });
        }

        let total = dl_items.len();
        let _ = tx.send(AppEvent::TaskProgress {
            task_id: 0,
            message: format!("正在并发下载整合包内 {total} 个模组/资源文件..."),
            completed: 0,
            total: total.max(1),
        });
        let tx_p = tx.clone();
        download_batch_fastest(
            client,
            dl_items,
            prefer_mcim,
            concurrency,
            ctrl.clone(),
            move |completed, total, label| {
                let _ = tx_p.send(AppEvent::TaskProgress {
                    task_id: 0,
                    message: format!("正在下载整合包文件 ({completed}/{total}): {label}"),
                    completed,
                    total,
                });
            },
        )
        .await?;

        let _ = tx.send(AppEvent::TaskProgress {
            task_id: 0,
            message: "正在解压整合包 overrides 配置...".to_string(),
            completed: total,
            total: total.max(1),
        });
        extract_overrides_prefixes(
            pack_path,
            &["overrides/", "client-overrides/"],
            &instance_dir,
        )?;
        return Ok((instance_id, None));
    }

    if has_cf {
        let mut mf_entry = archive.by_name("manifest.json")?;
        let mut mf_text = String::new();
        mf_entry.read_to_string(&mut mf_text)?;
        drop(mf_entry);
        let mf: CfPackManifest =
            serde_json::from_str(&mf_text).context("解析 CurseForge manifest.json 失败")?;
        drop(archive);

        let primary_loader = mf
            .minecraft
            .mod_loaders
            .iter()
            .find(|l| l.primary)
            .or_else(|| mf.minecraft.mod_loaders.first());

        let (loader_kind, loader_ver_opt) = match primary_loader.map(|l| l.id.as_str()) {
            Some(id) if id.starts_with("fabric-") => (
                LoaderKind::Fabric,
                Some(id.trim_start_matches("fabric-").to_string()),
            ),
            Some(id) if id.starts_with("neoforge-") => (
                LoaderKind::NeoForge,
                Some(id.trim_start_matches("neoforge-").to_string()),
            ),
            Some(id) if id.starts_with("forge-") => (
                LoaderKind::Forge,
                Some(id.trim_start_matches("forge-").to_string()),
            ),
            _ => (LoaderKind::Vanilla, None),
        };

        let instance_id = install_base_for_pack(
            client,
            game_dir,
            &mf.name,
            &mf.minecraft.version,
            loader_kind,
            loader_ver_opt.as_deref(),
            false,
            javas,
            source,
            concurrency,
            ctrl.clone(),
            tx,
        )
        .await?;

        let instance_dir = game_dir.join("versions").join(&instance_id);
        let mods_dir = instance_dir.join("mods");
        std::fs::create_dir_all(&mods_dir)?;

        let mut skipped_count = 0usize;
        if !mf.files.is_empty() {
            if cf_api_key.trim().is_empty() {
                skipped_count = mf.files.len();
            } else {
                let mut dl_items = Vec::new();
                let total_refs = mf.files.len();
                for (i, fref) in mf.files.iter().enumerate() {
                    if ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
                        bail!(crate::core::download::DOWNLOAD_CANCELLED_MSG);
                    }
                    let _ = tx.send(AppEvent::TaskProgress {
                        task_id: 0,
                        message: format!(
                            "正在解析 CurseForge 清单文件 ({}/{total_refs})...",
                            i + 1
                        ),
                        completed: i,
                        total: total_refs,
                    });
                    if let Some(item) = fetch_cf_file_item(
                        client,
                        cf_api_key.trim(),
                        fref.project_id,
                        fref.file_id,
                        &mods_dir,
                    )
                    .await
                    {
                        dl_items.push(item);
                    } else {
                        skipped_count += 1;
                    }
                }
                let _total_dl = dl_items.len();
                let tx_p = tx.clone();
                download_batch_fastest(
                    client,
                    dl_items,
                    prefer_mcim,
                    concurrency,
                    ctrl.clone(),
                    move |completed, total, label| {
                        let _ = tx_p.send(AppEvent::TaskProgress {
                            task_id: 0,
                            message: format!("正在下载整合包 Mod ({completed}/{total}): {label}"),
                            completed,
                            total,
                        });
                    },
                )
                .await?;
            }
        }

        let overrides_prefix = if mf.overrides.trim().is_empty() {
            "overrides/".to_string()
        } else {
            format!("{}/", mf.overrides.trim().trim_end_matches('/'))
        };
        extract_overrides_prefixes(pack_path, &[overrides_prefix.as_str()], &instance_dir)?;

        let notice = if skipped_count > 0 {
            Some(format!(
                "有 {skipped_count} 个 CurseForge Mod 因未配置 API Key 或作者禁止第三方下载未自动拉取，其余已就绪"
            ))
        } else {
            None
        };
        return Ok((instance_id, notice));
    }

    bail!("无法识别的整合包格式（未找到 modrinth.index.json 或 manifest.json）")
}

/// 安装整合包底包（MC 原版 + 可选自动解析最新稳定版加载器）并重命名为独立实例目录
#[allow(clippy::too_many_arguments)]
pub async fn install_base_for_pack(
    client: &Client,
    game_dir: &Path,
    pack_name: &str,
    mc_ver: &str,
    loader_kind: LoaderKind,
    loader_ver_opt: Option<&str>,
    install_fabric_api: bool,
    javas: &[JavaInstallation],
    source: DownloadSource,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<String> {
    let target_id = unique_instance_id(game_dir, pack_name);

    let created_id = match loader_kind {
        LoaderKind::Vanilla => {
            install_vanilla(
                client,
                game_dir,
                mc_ver,
                None,
                source,
                concurrency,
                ctrl.clone(),
                tx,
            )
            .await?;
            clone_installed_version(game_dir, mc_ver, &target_id)?;
            return Ok(target_id);
        }
        LoaderKind::Fabric => {
            let resolved_lv = match loader_ver_opt.filter(|s| !s.trim().is_empty()) {
                Some(lv) => lv.to_string(),
                None => {
                    let loaders = fetch_fabric_loaders(client, source, mc_ver).await?;
                    loaders
                        .iter()
                        .find(|l| l.loader.stable)
                        .or_else(|| loaders.first())
                        .map(|l| l.loader.version.clone())
                        .with_context(|| format!("未找到适配 MC {mc_ver} 的 Fabric Loader 版本"))?
                }
            };
            let (fid, _) = install_fabric(
                client,
                game_dir,
                mc_ver,
                &resolved_lv,
                install_fabric_api,
                source,
                concurrency,
                ctrl.clone(),
                tx,
            )
            .await?;
            fid
        }
        LoaderKind::Forge => {
            let resolved_fv = match loader_ver_opt.filter(|s| !s.trim().is_empty()) {
                Some(fv) => fv.to_string(),
                None => {
                    let list = fetch_forge_versions(client, source, mc_ver).await?;
                    list.into_iter()
                        .next()
                        .map(|v| v.full_version)
                        .with_context(|| format!("未找到适配 MC {mc_ver} 的 Forge 版本"))?
                }
            };
            let full = if resolved_fv.starts_with(mc_ver) {
                resolved_fv
            } else {
                format!("{mc_ver}-{resolved_fv}")
            };
            let java_path = pick_java_path_for_mc(javas, mc_ver)?;
            install_forge(
                client,
                game_dir,
                mc_ver,
                &full,
                &java_path,
                source,
                concurrency,
                ctrl.clone(),
                tx,
            )
            .await?
        }
        LoaderKind::NeoForge => {
            let resolved_nv = match loader_ver_opt.filter(|s| !s.trim().is_empty()) {
                Some(nv) => nv.to_string(),
                None => {
                    let list = fetch_neoforge_versions(client, source, mc_ver).await?;
                    list.into_iter()
                        .next()
                        .map(|v| v.version)
                        .with_context(|| format!("未找到适配 MC {mc_ver} 的 NeoForge 版本"))?
                }
            };
            let java_path = pick_java_path_for_mc(javas, mc_ver)?;
            install_neoforge(
                client,
                game_dir,
                mc_ver,
                &resolved_nv,
                &java_path,
                source,
                concurrency,
                ctrl.clone(),
                tx,
            )
            .await?
        }
    };

    if created_id != target_id {
        rename_installed_version(game_dir, &created_id, &target_id)?;
    }
    Ok(target_id)
}

fn pick_java_path_for_mc(javas: &[JavaInstallation], mc_ver: &str) -> Result<PathBuf> {
    let req = infer_java_major_from_mc(mc_ver);
    let j = select_best_java(javas, req)
        .with_context(|| format!("安装整合包加载器需要 Java {req}，请先在本机安装对应 Java"))?;
    Ok(j.path.clone())
}

async fn fetch_cf_file_item(
    client: &Client,
    api_key: &str,
    project_id: u64,
    file_id: u64,
    mods_dir: &Path,
) -> Option<DownloadItem> {
    #[derive(Deserialize)]
    struct SingleFileResp {
        data: SingleFileData,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SingleFileData {
        file_name: String,
        download_url: Option<String>,
        file_length: Option<u64>,
    }

    let url = format!("https://api.curseforge.com/v1/mods/{project_id}/files/{file_id}");
    let resp = client
        .get(&url)
        .header("x-api-key", api_key)
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let parsed: SingleFileResp = resp.json().await.ok()?;
    let dl_url = parsed.data.download_url?;
    Some(DownloadItem {
        url: dl_url,
        dest: mods_dir.join(&parsed.data.file_name),
        sha1: None,
        size: parsed.data.file_length,
        label: parsed.data.file_name,
    })
}

fn sanitize_relative_path(raw: &str) -> Option<PathBuf> {
    let clean = raw.replace('\\', "/");
    let mut pb = PathBuf::new();
    for comp in Path::new(&clean).components() {
        if let std::path::Component::Normal(seg) = comp {
            pb.push(seg);
        } else {
            return None;
        }
    }
    if pb.as_os_str().is_empty() {
        None
    } else {
        Some(pb)
    }
}

fn extract_overrides_prefixes(
    pack_path: &Path,
    prefixes: &[&str],
    dest_dir: &Path,
) -> Result<()> {
    let file = std::fs::File::open(pack_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let norm = enclosed.to_string_lossy().replace('\\', "/");
        let mut matched_rel = None;
        for prefix in prefixes {
            if let Some(rest) = norm.strip_prefix(prefix) {
                if !rest.is_empty() {
                    matched_rel = Some(rest);
                }
                break;
            }
        }
        let Some(rel_str) = matched_rel else {
            continue;
        };
        let out_path = dest_dir.join(rel_str);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = std::fs::File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

/// 跨平台选择 `.mrpack` 或 `.zip` 整合包
pub fn pick_modpack_file_macos() -> Option<PathBuf> {
    crate::core::platform::pick_file(
        "选择要导入的整合包 (.mrpack / .zip)",
        "Modpack",
        &["mrpack", "zip"],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_export_and_read_mrpack_index() {
        let base = std::env::temp_dir().join(format!("vespera_mrpack_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let ver_dir = base.join("versions").join("test-pack");
        std::fs::create_dir_all(ver_dir.join("mods")).unwrap();
        std::fs::create_dir_all(ver_dir.join("saves").join("world1")).unwrap();
        std::fs::write(
            ver_dir.join("test-pack.json"),
            r#"{"id":"test-pack","libraries":[{"name":"net.fabricmc:fabric-loader:0.16.5"}]}"#,
        )
        .unwrap();
        std::fs::write(ver_dir.join("mods").join("sodium.jar"), b"fakejar").unwrap();
        std::fs::write(ver_dir.join("saves").join("world1").join("level.dat"), b"fakedat").unwrap();
        std::fs::write(ver_dir.join("options.txt"), b"fov:1.0\n").unwrap();

        let out_pack = base.join("out.mrpack");
        export_mrpack(
            &base,
            "test-pack",
            &ModpackExportOptions {
                name: "Vespera Pack".to_string(),
                version: "1.2.0".to_string(),
                summary: "测试导出".to_string(),
                author: "Tester".to_string(),
                include_mods: true,
                include_config: false,
                include_shaderpacks: false,
                include_resourcepacks: false,
                include_options: true,
                selected_worlds: vec!["world1".to_string()],
            },
            &out_pack,
        )
        .unwrap();

        let f = std::fs::File::open(&out_pack).unwrap();
        let mut zip = zip::ZipArchive::new(f).unwrap();
        let mut idx_txt = String::new();
        zip.by_name("modrinth.index.json")
            .unwrap()
            .read_to_string(&mut idx_txt)
            .unwrap();
        let idx: MrpackIndex = serde_json::from_str(&idx_txt).unwrap();
        assert_eq!(idx.name, "Vespera Pack");
        assert_eq!(idx.version_id, "1.2.0");
        assert_eq!(
            idx.dependencies.get("fabric-loader").map(String::as_str),
            Some("0.16.5")
        );
        assert!(zip.by_name("overrides/mods/sodium.jar").is_ok());
        assert!(zip.by_name("overrides/options.txt").is_ok());
        assert!(zip.by_name("overrides/saves/world1/level.dat").is_ok());

        let _ = std::fs::remove_dir_all(&base);
    }
}

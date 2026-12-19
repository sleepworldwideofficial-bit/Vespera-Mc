use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

use crate::core::download::{download_file_fastest, DownloadControl, DownloadItem};
use crate::core::mod_dedup::{CommitJarResult, ModDedupIndex, ModInstallCandidate};
use crate::model::loader::LoaderKind;
use crate::model::mods::{
    ContentKind, LocalModFile, LocalShaderFile, ModDependency, ModDependencyType, ModFileVersion,
    ModPlatform, ModSearchPage, ModSearchResult,
};
use crate::model::task::AppEvent;

// ==================== Modrinth API 模型 ====================

#[derive(Debug, Deserialize)]
struct ModrinthSearchResponse {
    hits: Vec<ModrinthHit>,
    #[serde(default)]
    total_hits: usize,
}

#[derive(Debug, Deserialize)]
struct ModrinthHit {
    project_id: String,
    slug: String,
    title: String,
    description: String,
    author: Option<String>,
    downloads: u64,
    icon_url: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ModrinthVersion {
    id: String,
    project_id: String,
    name: String,
    version_number: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    files: Vec<ModrinthFile>,
    #[serde(default)]
    dependencies: Vec<ModrinthDep>,
}

#[derive(Debug, Deserialize)]
struct ModrinthFile {
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
    size: Option<u64>,
    hashes: Option<ModrinthHashes>,
}

#[derive(Debug, Deserialize)]
struct ModrinthHashes {
    sha1: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModrinthDep {
    project_id: Option<String>,
    version_id: Option<String>,
    dependency_type: String,
}

// ==================== CurseForge API 模型 ====================

#[derive(Debug, Deserialize)]
struct CfSearchResponse {
    data: Vec<CfMod>,
    pagination: Option<CfPagination>,
}

#[derive(Debug, Deserialize)]
struct CfPagination {
    #[serde(default, rename = "totalCount")]
    total_count: usize,
}

#[derive(Debug, Deserialize)]
struct CfSingleModResponse {
    data: CfMod,
}

#[derive(Debug, Deserialize)]
struct CfFeaturedResponse {
    data: CfFeaturedData,
}

#[derive(Debug, Deserialize, Default)]
struct CfFeaturedData {
    #[serde(default)]
    featured: Vec<CfMod>,
    #[serde(default)]
    popular: Vec<CfMod>,
    #[serde(default, rename = "recentlyUpdated")]
    recently_updated: Vec<CfMod>,
}

#[derive(Debug, Deserialize)]
struct CfMod {
    id: u64,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(rename = "classId")]
    class_id: Option<u32>,
    #[serde(rename = "downloadCount")]
    download_count: Option<f64>,
    #[serde(default)]
    authors: Vec<CfAuthor>,
    links: Option<CfLinks>,
    logo: Option<CfLogo>,
    #[serde(default)]
    categories: Vec<CfCategory>,
}

#[derive(Debug, Deserialize)]
struct CfLogo {
    #[serde(rename = "thumbnailUrl")]
    thumbnail_url: Option<String>,
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfAuthor {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct CfLinks {
    #[serde(rename = "websiteUrl")]
    website_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfCategory {
    name: String,
}

#[derive(Debug, Deserialize)]
struct CfFilesResponse {
    data: Vec<CfFile>,
}

#[derive(Debug, Deserialize)]
struct CfFile {
    id: u64,
    #[serde(rename = "modId")]
    mod_id: u64,
    #[serde(rename = "displayName")]
    display_name: String,
    #[serde(rename = "fileName")]
    file_name: String,
    #[serde(rename = "fileLength")]
    file_length: Option<u64>,
    #[serde(rename = "downloadUrl")]
    download_url: Option<String>,
    #[serde(default, rename = "gameVersions")]
    game_versions: Vec<String>,
    #[serde(default)]
    dependencies: Vec<CfDep>,
    #[serde(default)]
    hashes: Vec<CfHash>,
}

#[derive(Debug, Deserialize)]
struct CfDep {
    #[serde(rename = "modId")]
    mod_id: u64,
    #[serde(rename = "relationType")]
    relation_type: u32,
}

#[derive(Debug, Deserialize)]
struct CfHash {
    value: String,
    algo: u32, // 1 = Sha1, 2 = Md5
}

// ==================== Modrinth 操作 ====================

/// 在 Modrinth 搜索模组、光影包或整合包（支持 MCIM 加速接口与分页，单页最多 100 条）
#[allow(clippy::too_many_arguments)]
pub async fn search_modrinth(
    client: &Client,
    kind: ContentKind,
    query: &str,
    mc_version: Option<&str>,
    loader_slug: Option<&str>,
    category_slug: Option<&str>,
    offset: usize,
    limit: usize,
    prefer_mcim: bool,
) -> Result<ModSearchPage> {
    if kind == ContentKind::World {
        bail!("Modrinth 暂不托管世界地图，请切换到右上角 CurseForge 搜索世界，或在下方直接输入地图 .zip 下载链接。");
    }

    let page_size = limit.clamp(1, 100);
    let ptype = kind.modrinth_project_type();
    let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{ptype}")]];
    if let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) {
        facets.push(vec![format!("versions:{mc}")]);
    }
    if let Some(ld) = loader_slug.map(str::trim).filter(|s| !s.is_empty()) {
        facets.push(vec![format!("categories:{ld}")]);
    }
    if let Some(cat) = category_slug.map(str::trim).filter(|s| !s.is_empty()) {
        facets.push(vec![format!("categories:{cat}")]);
    }

    let facets_json = serde_json::to_string(&facets)?;
    let suffix = format!(
        "v2/search?query={}&facets={}&limit={page_size}&offset={offset}",
        urlencoding::encode(query.trim()),
        urlencoding::encode(&facets_json)
    );

    let data: ModrinthSearchResponse = fetch_modrinth_json(client, &suffix, prefer_mcim).await?;
    let web_seg = match kind {
        ContentKind::Shader => "shader",
        ContentKind::ResourcePack => "resourcepack",
        ContentKind::Modpack => "modpack",
        _ => "mod",
    };

    let results: Vec<ModSearchResult> = data
        .hits
        .into_iter()
        .map(|h| ModSearchResult {
            platform: ModPlatform::Modrinth,
            id: h.project_id,
            website_url: format!("https://modrinth.com/{web_seg}/{}", h.slug),
            slug: h.slug,
            name: h.title,
            summary: h.description,
            author: h.author.unwrap_or_else(|| "未知作者".to_string()),
            downloads: h.downloads,
            icon_url: h.icon_url.filter(|s| !s.trim().is_empty()),
            categories: h.categories,
        })
        .collect();

    let total_count = if data.total_hits > 0 {
        data.total_hits
    } else {
        results.len()
    };

    Ok(ModSearchPage {
        results,
        total_count,
        page: offset / page_size,
        page_size,
        notice: None,
    })
}

async fn fetch_modrinth_json<T: serde::de::DeserializeOwned>(
    client: &Client,
    path_and_query: &str,
    prefer_mcim: bool,
) -> Result<T> {
    if prefer_mcim {
        let mcim_url = format!("https://mod.mcimirror.top/modrinth/{path_and_query}");
        if let Ok(resp) = client.get(&mcim_url).send().await {
            if resp.status().is_success() {
                if let Ok(parsed) = resp.json::<T>().await {
                    return Ok(parsed);
                }
            }
        }
    }
    let official_url = format!("https://api.modrinth.com/{path_and_query}");
    let resp = client.get(&official_url).send().await?;
    if !resp.status().is_success() {
        bail!("Modrinth 接口返回 HTTP {}", resp.status());
    }
    Ok(resp.json::<T>().await?)
}

/// 查询指定 Modrinth 项目的版本列表（支持 MCIM 加速接口与自动回退）
pub async fn fetch_modrinth_versions(
    client: &Client,
    project_id: &str,
    mc_version: Option<&str>,
    loader_slug: Option<&str>,
    prefer_mcim: bool,
) -> Result<Vec<ModFileVersion>> {
    let mut params = Vec::new();
    if let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) {
        let gv = serde_json::to_string(&[mc])?;
        params.push(format!("game_versions={}", urlencoding::encode(&gv)));
    }
    if let Some(ld) = loader_slug.map(str::trim).filter(|s| !s.is_empty()) {
        let ld_arr = serde_json::to_string(&[ld])?;
        params.push(format!("loaders={}", urlencoding::encode(&ld_arr)));
    }

    let query = if params.is_empty() {
        String::new()
    } else {
        format!("?{}", params.join("&"))
    };

    let suffix = format!("v2/project/{project_id}/version{query}");
    let versions: Vec<ModrinthVersion> = fetch_modrinth_json(client, &suffix, prefer_mcim).await?;

    Ok(versions
        .into_iter()
        .filter_map(modrinth_version_to_model)
        .collect())
}

fn modrinth_version_to_model(v: ModrinthVersion) -> Option<ModFileVersion> {
    let file = v
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| v.files.first())?;
    let deps = v
        .dependencies
        .into_iter()
        .filter_map(|d| {
            let pid = d.project_id?;
            let dtype = match d.dependency_type.as_str() {
                "required" => ModDependencyType::Required,
                "optional" => ModDependencyType::Optional,
                "incompatible" => ModDependencyType::Incompatible,
                _ => ModDependencyType::Embedded,
            };
            Some(ModDependency {
                project_id: pid,
                version_id: d.version_id,
                dependency_type: dtype,
            })
        })
        .collect();

    Some(ModFileVersion {
        platform: ModPlatform::Modrinth,
        id: v.id.clone(),
        project_id: v.project_id.clone(),
        name: v.name,
        version_number: v.version_number,
        file_name: file.filename.clone(),
        download_url: Some(file.url.clone()),
        sha1: file.hashes.as_ref().and_then(|h| h.sha1.clone()),
        size: file.size,
        game_versions: v.game_versions,
        loaders: v.loaders,
        dependencies: deps,
        website_url: format!("https://modrinth.com/project/{}/version/{}", v.project_id, v.id),
    })
}

/// 下载单个内容文件（适用于光影包、整合包、世界压缩包或单个 Mod 文件）
pub async fn download_content_file(
    client: &Client,
    version: &ModFileVersion,
    dest_dir: &Path,
    prefer_mcim: bool,
    ctrl: Option<&Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<PathBuf> {
    let Some(url) = &version.download_url else {
        bail!(
            "该文件禁止第三方客户端直接下载（{}），请前往官网手动获取：{}",
            version.file_name,
            version.website_url
        );
    };
    tokio::fs::create_dir_all(dest_dir).await?;
    let dest = dest_dir.join(&version.file_name);
    let item = DownloadItem {
        url: url.clone(),
        dest: dest.clone(),
        sha1: version.sha1.clone(),
        size: version.size,
        label: version.file_name.clone(),
    };
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!("正在下载: {}", version.file_name),
        completed: 0,
        total: 1,
    });
    download_file_fastest(client, &item, prefer_mcim, ctrl).await?;
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!("已完成: {}", version.file_name),
        completed: 1,
        total: 1,
    });
    Ok(dest)
}

/// 模组下载与前置依赖安装结果（含重复检测跳过记录）
#[derive(Debug, Clone, Default)]
pub struct ModDownloadOutcome {
    pub installed_main: bool,
    pub extra_deps_installed: usize,
    pub skipped_duplicates: Vec<String>,
    pub restricted_deps: Vec<String>,
}

/// 下载 Modrinth 模组，并自动递归下载所有 `required` 前置依赖（内置下载前+落盘前重复检测）
#[allow(clippy::too_many_arguments)]
pub async fn download_modrinth_with_deps(
    client: &Client,
    version: &ModFileVersion,
    mods_dir: &Path,
    mc_version: Option<&str>,
    loader_slug: Option<&str>,
    prefer_mcim: bool,
    ctrl: Option<&Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<ModDownloadOutcome> {
    tokio::fs::create_dir_all(mods_dir).await?;
    let mut dedup = ModDedupIndex::load(mods_dir);
    download_modrinth_with_deps_indexed(
        client,
        version,
        None,
        mods_dir,
        mc_version,
        loader_slug,
        prefer_mcim,
        ctrl,
        &mut dedup,
        tx,
    )
    .await
}

/// 复用已有 `ModDedupIndex` 下载 Modrinth 模组及其 `required` 前置依赖（适合批量安装）
#[allow(clippy::too_many_arguments)]
pub async fn download_modrinth_with_deps_indexed(
    client: &Client,
    version: &ModFileVersion,
    main_slug: Option<&str>,
    mods_dir: &Path,
    mc_version: Option<&str>,
    loader_slug: Option<&str>,
    prefer_mcim: bool,
    ctrl: Option<&Arc<DownloadControl>>,
    dedup: &mut ModDedupIndex,
    tx: &UnboundedSender<AppEvent>,
) -> Result<ModDownloadOutcome> {
    tokio::fs::create_dir_all(mods_dir).await?;
    let mut visited_projects = HashSet::new();
    visited_projects.insert(version.project_id.clone());

    let mut queue: Vec<(ModFileVersion, Option<String>, bool)> =
        vec![(version.clone(), main_slug.map(|s| s.to_string()), true)];
    let mut outcome = ModDownloadOutcome::default();
    let mut processed = 0usize;

    while let Some((current, cur_slug, is_main)) = queue.pop() {
        let Some(url) = &current.download_url else {
            continue;
        };

        // 1. 下载前快速查重
        if let Some(dup) = dedup.check_before_download(&ModInstallCandidate {
            file_name: &current.file_name,
            sha1: current.sha1.as_deref(),
            platform: Some("modrinth"),
            project_id: Some(&current.project_id),
            slug: cur_slug.as_deref(),
        }) {
            let note = format!("{}（{}）", current.file_name, dup.describe());
            let _ = tx.send(AppEvent::TaskProgress {
                task_id: 0,
                message: format!("跳过重复模组: {note}"),
                completed: processed,
                total: processed + queue.len() + 1,
            });
            outcome.skipped_duplicates.push(note);
            processed += 1;
            continue;
        }

        // 2. 下载到临时 .part 文件
        let temp_path = mods_dir.join(format!(".vespera_tmp_{}.part", current.file_name));
        let item = DownloadItem {
            url: url.clone(),
            dest: temp_path.clone(),
            sha1: current.sha1.clone(),
            size: current.size,
            label: current.file_name.clone(),
        };
        let _ = tx.send(AppEvent::TaskProgress {
            task_id: 0,
            message: format!("正在下载模组: {}", current.file_name),
            completed: processed,
            total: processed + queue.len() + 1,
        });
        if let Err(e) = download_file_fastest(client, &item, prefer_mcim, ctrl).await {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }

        // 3. 落盘前 JAR 元数据查重并提交
        match dedup.verify_and_commit_jar(
            &temp_path,
            &current.file_name,
            Some("modrinth"),
            Some(&current.project_id),
            cur_slug.as_deref(),
        )? {
            CommitJarResult::SkippedDuplicate(dup) => {
                let note = format!("{}（{}）", current.file_name, dup.describe());
                outcome.skipped_duplicates.push(note);
                processed += 1;
                continue;
            }
            CommitJarResult::Installed(_) => {
                if is_main {
                    outcome.installed_main = true;
                } else {
                    outcome.extra_deps_installed += 1;
                }
                processed += 1;
            }
        }

        for dep in &current.dependencies {
            if dep.dependency_type != ModDependencyType::Required {
                continue;
            }
            if !visited_projects.insert(dep.project_id.clone()) {
                continue;
            }

            let dep_ver = if let Some(vid) = &dep.version_id {
                let suffix = format!("v2/version/{vid}");
                fetch_modrinth_json::<ModrinthVersion>(client, &suffix, prefer_mcim)
                    .await
                    .ok()
                    .and_then(modrinth_version_to_model)
            } else {
                fetch_modrinth_versions(client, &dep.project_id, mc_version, loader_slug, prefer_mcim)
                    .await
                    .ok()
                    .and_then(|list| list.into_iter().next())
            };

            if let Some(dv) = dep_ver {
                queue.push((dv, None, false));
            }
        }
    }

    Ok(outcome)
}

// ==================== CurseForge 操作 ====================

/// CurseForge API Key 权限诊断结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfKeyStatus {
    /// 全部接口（包含关键词搜索）均可用
    FullAccess,
    /// Key 本身有效（详情/文件/热门接口可用），但官方服务端禁止该 Key 访问 /v1/mods/search
    SearchRestricted,
    /// Key 无效、格式错误或已吊销
    Invalid(String),
    /// 网络连接失败或上游返回异常状态码
    NetworkError(String),
}

fn curseforge_loader_id(loader: LoaderKind) -> Option<u32> {
    match loader {
        LoaderKind::Forge => Some(1),
        LoaderKind::Fabric => Some(4),
        LoaderKind::NeoForge => Some(6),
        LoaderKind::Vanilla => None,
    }
}

fn cf_mod_to_result(m: CfMod) -> ModSearchResult {
    let website_url = m
        .links
        .and_then(|l| l.website_url)
        .unwrap_or_else(|| format!("https://www.curseforge.com/minecraft/mc-mods/{}", m.slug));
    let icon_url = m
        .logo
        .and_then(|l| l.thumbnail_url.or(l.url))
        .filter(|s| !s.trim().is_empty());
    ModSearchResult {
        platform: ModPlatform::CurseForge,
        id: m.id.to_string(),
        slug: m.slug,
        name: m.name,
        summary: m.summary,
        author: m
            .authors
            .first()
            .map(|a| a.name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "未知作者".to_string()),
        downloads: m.download_count.unwrap_or(0.0) as u64,
        website_url,
        icon_url,
        categories: m.categories.into_iter().map(|c| c.name).collect(),
    }
}

fn cf_get(client: &Client, url: &str, key: &str) -> reqwest::RequestBuilder {
    client
        .get(url)
        .header("x-api-key", key)
        .header("Accept", "application/json")
}

/// 诊断 CurseForge API Key 是否有效及是否具备关键词搜索权限
pub async fn test_curseforge_key(client: &Client, api_key: &str) -> CfKeyStatus {
    let key = api_key.trim();
    if key.is_empty() {
        return CfKeyStatus::Invalid("未填写 API Key".to_string());
    }

    // 1. 先检查基础游戏元数据接口，验证 Key 自身是否有效
    let game_resp = match cf_get(client, "https://api.curseforge.com/v1/games/432", key)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return CfKeyStatus::NetworkError(format!("连接 CurseForge 失败: {e}")),
    };
    let game_status = game_resp.status();
    if game_status.as_u16() == 401 || game_status.as_u16() == 403 {
        let body = game_resp.text().await.unwrap_or_default();
        return CfKeyStatus::Invalid(format!(
            "HTTP {}: {}",
            game_status.as_u16(),
            body.chars().take(120).collect::<String>()
        ));
    }
    if !game_status.is_success() {
        return CfKeyStatus::NetworkError(format!("CurseForge 返回 HTTP {game_status}"));
    }

    // 2. 再探测 /v1/mods/search 端点权限
    let search_resp = match cf_get(
        client,
        "https://api.curseforge.com/v1/mods/search?gameId=432&pageSize=1",
        key,
    )
    .send()
    .await
    {
        Ok(r) => r,
        Err(e) => return CfKeyStatus::NetworkError(format!("测试搜索接口失败: {e}")),
    };
    let search_status = search_resp.status();
    if search_status.is_success() {
        CfKeyStatus::FullAccess
    } else if search_status.as_u16() == 403 {
        CfKeyStatus::SearchRestricted
    } else {
        CfKeyStatus::NetworkError(format!("搜索接口返回 HTTP {search_status}"))
    }
}

/// 按 CurseForge 数字 Project ID 直接查询单个模组详情
pub async fn fetch_curseforge_mod_by_id(
    client: &Client,
    api_key: &str,
    mod_id: &str,
) -> Result<Vec<ModSearchResult>> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("未配置 CurseForge API Key，请先前往「设置」页面填入你的 API Key");
    }
    let url = format!("https://api.curseforge.com/v1/mods/{mod_id}");
    let resp = cf_get(client, &url, key).send().await?;
    let status = resp.status();
    if status.as_u16() == 404 {
        bail!("未找到 ID 为 {mod_id} 的 CurseForge 模组");
    }
    if status.as_u16() == 403 || status.as_u16() == 401 {
        bail!("CurseForge API Key 无效或无权访问 (HTTP {status})");
    }
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let preview: String = body.chars().take(200).collect();
        bail!("按 ID 查询 CurseForge 失败 (HTTP {status}): {preview}");
    }
    let parsed: CfSingleModResponse = resp.json().await?;
    Ok(vec![cf_mod_to_result(parsed.data)])
}

/// 拉取 CurseForge 官方热门/精选/近期更新内容（按 ContentKind 过滤 classId）
pub async fn fetch_curseforge_featured(
    client: &Client,
    api_key: &str,
    kind: ContentKind,
) -> Result<Vec<ModSearchResult>> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("未配置 CurseForge API Key，请先前往「设置」页面填入你的 API Key");
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct FeaturedReq {
        game_id: u32,
        excluded_mod_ids: Vec<u64>,
    }

    let resp = client
        .post("https://api.curseforge.com/v1/mods/featured")
        .header("x-api-key", key)
        .header("Accept", "application/json")
        .json(&FeaturedReq {
            game_id: 432,
            excluded_mod_ids: Vec::new(),
        })
        .send()
        .await?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let preview: String = body.chars().take(200).collect();
        bail!("获取 CurseForge 热门列表失败 (HTTP {status}): {preview}");
    }

    let parsed: CfFeaturedResponse = resp.json().await?;
    let mut all = Vec::new();
    all.extend(parsed.data.popular);
    all.extend(parsed.data.featured);
    all.extend(parsed.data.recently_updated);

    let target_class = kind.curseforge_class_id();
    let has_target_class = all.iter().any(|m| m.class_id == Some(target_class));
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for m in all {
        if has_target_class && m.class_id.is_some_and(|cid| cid != target_class) {
            continue;
        }
        if seen.insert(m.id) {
            out.push(cf_mod_to_result(m));
        }
    }
    Ok(out)
}

/// 在 CurseForge 搜索内容（支持 Mod/Shader/Modpack/World、数字 ID 精确查找、分页与热门回退，单页上限 50 条）
#[allow(clippy::too_many_arguments)]
pub async fn search_curseforge(
    client: &Client,
    api_key: &str,
    kind: ContentKind,
    query: &str,
    mc_version: Option<&str>,
    loader: Option<LoaderKind>,
    category_id: Option<u32>,
    offset: usize,
    page_size: usize,
) -> Result<ModSearchPage> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("未配置 CurseForge API Key，请先前往「设置」页面填入你的 API Key");
    }

    let page_size = page_size.clamp(1, 50);
    let q_trimmed = query.trim();
    if !q_trimmed.is_empty() && q_trimmed.chars().all(|c| c.is_ascii_digit()) {
        let list = fetch_curseforge_mod_by_id(client, key, q_trimmed).await?;
        let total_count = list.len();
        let notice = Some(format!("已按 CurseForge 数字 ID {q_trimmed} 精确查询到项目。"));
        return Ok(ModSearchPage {
            results: list,
            total_count,
            page: 0,
            page_size,
            notice,
        });
    }

    // CurseForge 官方 /v1/mods/search 的 index + pageSize 最大只允许到 10000
    let safe_offset = offset.min(10_000usize.saturating_sub(page_size));
    let class_id = kind.curseforge_class_id();
    let mut url = format!(
        "https://api.curseforge.com/v1/mods/search?gameId=432&classId={class_id}&sortField=2&sortOrder=desc&pageSize={page_size}&index={safe_offset}"
    );
    if !q_trimmed.is_empty() {
        url.push_str(&format!("&searchFilter={}", urlencoding::encode(q_trimmed)));
    }
    if let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) {
        url.push_str(&format!("&gameVersion={}", urlencoding::encode(mc)));
    }
    if kind == ContentKind::Mod {
        if let Some(ld) = loader.and_then(curseforge_loader_id) {
            url.push_str(&format!("&modLoaderType={ld}"));
        }
    }
    if let Some(cid) = category_id {
        url.push_str(&format!("&categoryId={cid}"));
    }

    let resp = cf_get(client, &url, key).send().await?;
    let status = resp.status();
    if status.as_u16() == 403 {
        match test_curseforge_key(client, key).await {
            CfKeyStatus::SearchRestricted => {
                if q_trimmed.is_empty() {
                    let featured = fetch_curseforge_featured(client, key, kind).await?;
                    let total_count = featured.len();
                    let paged: Vec<ModSearchResult> = featured
                        .into_iter()
                        .skip(offset)
                        .take(page_size)
                        .collect();
                    return Ok(ModSearchPage {
                        results: paged,
                        total_count,
                        page: offset / page_size,
                        page_size,
                        notice: Some(
                            "当前 CurseForge API Key 受服务端限制无法使用关键词搜索，已为你加载官方热门列表；也可输入数字 Project ID 直接查找。"
                                .to_string(),
                        ),
                    });
                }
                bail!(
                    "你的 CurseForge API Key 本身有效，但 CurseForge 官方服务端拒绝了该 Key 访问 /v1/mods/search 关键词搜索接口（HTTP 403）。请在 console.curseforge.com 检查 Key 权限或重新申请；你也可以直接输入数字 ID 查找下载，或留空查看官方热门。"
                );
            }
            CfKeyStatus::Invalid(msg) => {
                bail!("CurseForge API Key 无效或已过期 (HTTP 403)，请检查是否完整复制。({msg})");
            }
            CfKeyStatus::NetworkError(msg) => {
                bail!("CurseForge 接口访问受限且诊断失败：{msg}");
            }
            CfKeyStatus::FullAccess => {
                bail!("CurseForge 搜索暂时返回 HTTP 403，请稍后重试");
            }
        }
    }
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let preview: String = body.chars().take(200).collect();
        bail!("CurseForge 搜索返回 HTTP {status}: {preview}");
    }

    let parsed: CfSearchResponse = resp.json().await?;
    let list: Vec<ModSearchResult> = parsed.data.into_iter().map(cf_mod_to_result).collect();
    let total_count = parsed
        .pagination
        .map(|p| p.total_count)
        .unwrap_or(list.len())
        .min(10_000);
    Ok(ModSearchPage {
        results: list,
        total_count,
        page: safe_offset / page_size,
        page_size,
        notice: None,
    })
}

/// 获取指定 CurseForge 模组的文件列表
pub async fn fetch_curseforge_files(
    client: &Client,
    api_key: &str,
    mod_id: &str,
    mc_version: Option<&str>,
    loader: Option<LoaderKind>,
) -> Result<Vec<ModFileVersion>> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("未配置 CurseForge API Key，请先在「设置」页填入");
    }

    let mut url = format!("https://api.curseforge.com/v1/mods/{mod_id}/files?pageSize=25");
    if let Some(mc) = mc_version.map(str::trim).filter(|s| !s.is_empty()) {
        url.push_str(&format!("&gameVersion={}", urlencoding::encode(mc)));
    }
    if let Some(ld) = loader.and_then(curseforge_loader_id) {
        url.push_str(&format!("&modLoaderType={ld}"));
    }

    let resp = cf_get(client, &url, key).send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let preview: String = body.chars().take(200).collect();
        bail!("获取 CurseForge 文件列表失败 (HTTP {status}): {preview}");
    }
    let parsed: CfFilesResponse = resp.json().await?;
    let website = format!("https://www.curseforge.com/projects/{mod_id}");

    Ok(parsed
        .data
        .into_iter()
        .map(|f| {
            let sha1 = f
                .hashes
                .into_iter()
                .find(|h| h.algo == 1)
                .map(|h| h.value);
            let deps = f
                .dependencies
                .into_iter()
                .filter_map(|d| {
                    let dtype = match d.relation_type {
                        3 => ModDependencyType::Required,
                        2 => ModDependencyType::Optional,
                        5 => ModDependencyType::Incompatible,
                        _ => return None,
                    };
                    Some(ModDependency {
                        project_id: d.mod_id.to_string(),
                        version_id: None,
                        dependency_type: dtype,
                    })
                })
                .collect();

            ModFileVersion {
                platform: ModPlatform::CurseForge,
                id: f.id.to_string(),
                project_id: f.mod_id.to_string(),
                name: f.display_name,
                version_number: f.file_name.clone(),
                file_name: f.file_name,
                download_url: f.download_url,
                sha1,
                size: f.file_length,
                game_versions: f.game_versions,
                loaders: Vec::new(),
                dependencies: deps,
                website_url: website.clone(),
            }
        })
        .collect())
}

/// 下载 CurseForge 模组，并尽量自动解析下载 `Required` 前置依赖（内置下载前+落盘前重复检测）
#[allow(clippy::too_many_arguments)]
pub async fn download_curseforge_with_deps(
    client: &Client,
    api_key: &str,
    file: &ModFileVersion,
    mods_dir: &Path,
    mc_version: Option<&str>,
    loader: Option<LoaderKind>,
    prefer_mcim: bool,
    ctrl: Option<&Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<ModDownloadOutcome> {
    tokio::fs::create_dir_all(mods_dir).await?;
    let mut dedup = ModDedupIndex::load(mods_dir);
    download_curseforge_with_deps_indexed(
        client,
        api_key,
        file,
        None,
        mods_dir,
        mc_version,
        loader,
        prefer_mcim,
        ctrl,
        &mut dedup,
        tx,
    )
    .await
}

/// 复用已有 `ModDedupIndex` 下载 CurseForge 模组及其 `Required` 前置依赖
#[allow(clippy::too_many_arguments)]
pub async fn download_curseforge_with_deps_indexed(
    client: &Client,
    api_key: &str,
    file: &ModFileVersion,
    main_slug: Option<&str>,
    mods_dir: &Path,
    mc_version: Option<&str>,
    loader: Option<LoaderKind>,
    prefer_mcim: bool,
    ctrl: Option<&Arc<DownloadControl>>,
    dedup: &mut ModDedupIndex,
    tx: &UnboundedSender<AppEvent>,
) -> Result<ModDownloadOutcome> {
    if file.download_url.is_none() {
        bail!(
            "该模组作者禁止第三方客户端直接下载（{}），请前往 CurseForge 网页手动下载并放入 mods 目录：{}",
            file.file_name,
            file.website_url
        );
    }

    tokio::fs::create_dir_all(mods_dir).await?;
    let mut visited_mods = HashSet::new();
    visited_mods.insert(file.project_id.clone());

    let mut queue: Vec<(ModFileVersion, Option<String>, bool)> =
        vec![(file.clone(), main_slug.map(|s| s.to_string()), true)];
    let mut outcome = ModDownloadOutcome::default();
    let mut processed = 0usize;

    while let Some((current, cur_slug, is_main)) = queue.pop() {
        let Some(url) = &current.download_url else {
            outcome
                .restricted_deps
                .push(format!("{} ({})", current.file_name, current.website_url));
            continue;
        };

        // 1. 下载前快速查重
        if let Some(dup) = dedup.check_before_download(&ModInstallCandidate {
            file_name: &current.file_name,
            sha1: current.sha1.as_deref(),
            platform: Some("curseforge"),
            project_id: Some(&current.project_id),
            slug: cur_slug.as_deref(),
        }) {
            let note = format!("{}（{}）", current.file_name, dup.describe());
            let _ = tx.send(AppEvent::TaskProgress {
                task_id: 0,
                message: format!("跳过重复模组: {note}"),
                completed: processed,
                total: processed + queue.len() + 1,
            });
            outcome.skipped_duplicates.push(note);
            processed += 1;
            continue;
        }

        // 2. 下载到临时 .part 文件
        let temp_path = mods_dir.join(format!(".vespera_tmp_{}.part", current.file_name));
        let item = DownloadItem {
            url: url.clone(),
            dest: temp_path.clone(),
            sha1: current.sha1.clone(),
            size: current.size,
            label: current.file_name.clone(),
        };
        let _ = tx.send(AppEvent::TaskProgress {
            task_id: 0,
            message: format!("正在下载模组: {}", current.file_name),
            completed: processed,
            total: processed + queue.len() + 1,
        });
        if let Err(e) = download_file_fastest(client, &item, prefer_mcim, ctrl).await {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }

        // 3. 落盘前 JAR 元数据查重并提交
        match dedup.verify_and_commit_jar(
            &temp_path,
            &current.file_name,
            Some("curseforge"),
            Some(&current.project_id),
            cur_slug.as_deref(),
        )? {
            CommitJarResult::SkippedDuplicate(dup) => {
                let note = format!("{}（{}）", current.file_name, dup.describe());
                outcome.skipped_duplicates.push(note);
                processed += 1;
                continue;
            }
            CommitJarResult::Installed(_) => {
                if is_main {
                    outcome.installed_main = true;
                } else {
                    outcome.extra_deps_installed += 1;
                }
                processed += 1;
            }
        }

        for dep in &current.dependencies {
            if dep.dependency_type != ModDependencyType::Required {
                continue;
            }
            if !visited_mods.insert(dep.project_id.clone()) {
                continue;
            }
            if let Ok(files) =
                fetch_curseforge_files(client, api_key, &dep.project_id, mc_version, loader).await
            {
                if let Some(first) = files.into_iter().next() {
                    queue.push((first, None, false));
                }
            }
        }
    }

    Ok(outcome)
}

// ==================== 本地 mods/ 管理 ====================

/// 扫描本地 `mods/` 目录下的 .jar 与 .jar.disabled 文件
pub fn list_local_mods(mods_dir: &Path) -> Vec<LocalModFile> {
    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let enabled = if name.ends_with(".jar") {
            true
        } else if name.ends_with(".jar.disabled") {
            false
        } else {
            continue;
        };
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        list.push(LocalModFile {
            file_name: name.to_string(),
            path,
            enabled,
            size_bytes,
        });
    }
    list.sort_by_key(|a| a.file_name.to_lowercase());
    list
}

/// 切换本地文件启用/禁用状态（`.jar`/`.zip` <-> `.disabled`）
fn toggle_disabled_suffix(path: &Path, active_ext: &str) -> Result<()> {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        bail!("无效的文件路径");
    };
    let new_name = if let Some(stripped) = name.strip_suffix(".disabled") {
        stripped.to_string()
    } else if name.ends_with(active_ext) {
        format!("{name}.disabled")
    } else {
        bail!("仅支持切换 {active_ext} 或 {active_ext}.disabled 文件");
    };
    let new_path = path.with_file_name(new_name);
    std::fs::rename(path, &new_path)
        .with_context(|| format!("重命名文件失败: {}", path.display()))?;
    Ok(())
}

/// 切换本地 Mod 启用/禁用状态（`.jar` <-> `.jar.disabled`）
pub fn toggle_local_mod(path: &Path) -> Result<()> {
    toggle_disabled_suffix(path, ".jar")
}

/// 删除本地 Mod 文件
pub fn delete_local_mod(path: &Path) -> Result<()> {
    if path.exists() {
        std::fs::remove_file(path)
            .with_context(|| format!("删除 Mod 文件失败: {}", path.display()))?;
    }
    Ok(())
}

// ==================== 本地 shaderpacks/ 管理 ====================

/// 扫描本地 `shaderpacks/` 目录下的光影包（`.zip` / `.zip.disabled` / 文件夹）
pub fn list_local_shaders(shader_dir: &Path) -> Vec<LocalShaderFile> {
    let Ok(entries) = std::fs::read_dir(shader_dir) else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.is_dir() {
            list.push(LocalShaderFile {
                file_name: name.to_string(),
                path,
                is_dir: true,
                enabled: true,
                size_bytes: 0,
            });
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let enabled = if name.ends_with(".zip") {
            true
        } else if name.ends_with(".zip.disabled") {
            false
        } else {
            continue;
        };
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        list.push(LocalShaderFile {
            file_name: name.to_string(),
            path,
            is_dir: false,
            enabled,
            size_bytes,
        });
    }
    list.sort_by_key(|a| a.file_name.to_lowercase());
    list
}

/// 切换本地光影包压缩包启用/禁用状态（`.zip` <-> `.zip.disabled`）
pub fn toggle_local_shader(path: &Path) -> Result<()> {
    toggle_disabled_suffix(path, ".zip")
}

/// 删除本地光影包（支持文件或目录）
pub fn delete_local_shader(path: &Path) -> Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
            .with_context(|| format!("删除光影包目录失败: {}", path.display()))?;
    } else if path.exists() {
        std::fs::remove_file(path)
            .with_context(|| format!("删除光影包失败: {}", path.display()))?;
    }
    Ok(())
}

/// 扫描本地 `resourcepacks/` 材质包/资源包（自动忽略启动器内置离线皮肤目录）
pub fn list_local_resourcepacks(rp_dir: &Path) -> Vec<LocalShaderFile> {
    list_local_shaders(rp_dir)
        .into_iter()
        .filter(|it| it.file_name != "vespera-offline-skin")
        .collect()
}

/// 切换本地资源包压缩包启用/禁用状态（`.zip` <-> `.zip.disabled`）
pub fn toggle_local_resourcepack(path: &Path) -> Result<()> {
    toggle_disabled_suffix(path, ".zip")
}

/// 删除本地资源包（支持文件或目录）
pub fn delete_local_resourcepack(path: &Path) -> Result<()> {
    delete_local_shader(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_curseforge_mod_tolerant_deserialization() {
        let json = r#"{
            "data": {
                "id": 238222,
                "name": "Just Enough Items (JEI)",
                "authors": [],
                "downloadCount": 12345678
            }
        }"#;
        let parsed: CfSingleModResponse = serde_json::from_str(json).unwrap();
        let res = cf_mod_to_result(parsed.data);
        assert_eq!(res.id, "238222");
        assert_eq!(res.name, "Just Enough Items (JEI)");
        assert_eq!(res.author, "未知作者");
        assert_eq!(res.downloads, 12345678);
        assert!(res.icon_url.is_none());
    }

    #[test]
    fn test_curseforge_pagination_and_logo_deserialization() {
        let json = r#"{
            "data": [{
                "id": 238222,
                "name": "JEI",
                "logo": {
                    "thumbnailUrl": "https://media.forgecdn.net/avatars/thumbnails/1/1/64/64/jei.png",
                    "url": "https://media.forgecdn.net/avatars/1/1/jei.png"
                }
            }],
            "pagination": {
                "totalCount": 421
            }
        }"#;
        let parsed: CfSearchResponse = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.pagination.unwrap().total_count, 421);
        let res = cf_mod_to_result(parsed.data.into_iter().next().unwrap());
        assert_eq!(
            res.icon_url.as_deref(),
            Some("https://media.forgecdn.net/avatars/thumbnails/1/1/64/64/jei.png")
        );
    }

    #[test]
    fn test_modrinth_search_response_pagination_and_icon() {
        let json = r#"{
            "hits": [{
                "project_id": "AANobbMI",
                "slug": "sodium",
                "title": "Sodium",
                "description": "Fast renderer",
                "author": "jellysquid3",
                "downloads": 50000000,
                "icon_url": "https://cdn.modrinth.com/data/AANobbMI/icon.png",
                "categories": ["optimization"]
            }],
            "total_hits": 380
        }"#;
        let parsed: ModrinthSearchResponse = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.total_hits, 380);
        assert_eq!(
            parsed.hits[0].icon_url.as_deref(),
            Some("https://cdn.modrinth.com/data/AANobbMI/icon.png")
        );
        let page = ModSearchPage {
            results: vec![],
            total_count: 41,
            page: 0,
            page_size: 20,
            notice: None,
        };
        assert_eq!(page.total_pages(), 3);
    }

    #[test]
    fn test_categories_for_platforms() {
        use crate::model::mods::{categories_for, find_category};
        let mr_mods = categories_for(ContentKind::Mod, ModPlatform::Modrinth);
        assert!(mr_mods.iter().all(|c| c.modrinth_slug.is_some()));
        assert!(mr_mods.iter().any(|c| c.id == "technology" && c.label == "科技"));

        let cf_mods = categories_for(ContentKind::Mod, ModPlatform::CurseForge);
        assert!(cf_mods.iter().all(|c| c.curseforge_id.is_some()));
        assert_eq!(
            find_category(ContentKind::Mod, "optimization").and_then(|c| c.curseforge_id),
            Some(6814)
        );

        let cf_worlds = categories_for(ContentKind::World, ModPlatform::CurseForge);
        assert_eq!(
            find_category(ContentKind::World, "adventure").and_then(|c| c.curseforge_id),
            Some(248)
        );
        assert!(!cf_worlds.is_empty());
        assert!(categories_for(ContentKind::Shader, ModPlatform::Modrinth).len() >= 10);
        assert!(categories_for(ContentKind::Modpack, ModPlatform::CurseForge).len() >= 10);

        let mr_rp = categories_for(ContentKind::ResourcePack, ModPlatform::Modrinth);
        let cf_rp = categories_for(ContentKind::ResourcePack, ModPlatform::CurseForge);
        assert!(mr_rp.len() >= 15);
        assert!(cf_rp.len() >= 10);
        assert_eq!(
            find_category(ContentKind::ResourcePack, "realistic").and_then(|c| c.curseforge_id),
            Some(400)
        );
        assert_eq!(
            find_category(ContentKind::ResourcePack, "16x").and_then(|c| c.curseforge_id),
            Some(393)
        );
    }
}

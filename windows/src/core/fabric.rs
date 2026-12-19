use anyhow::{Context, Result};
use reqwest::Client;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::DownloadSource;
use crate::core::download::{
    download_file_fastest, fetch_text_with_fallback, is_cancelled_err, DownloadControl,
    DownloadItem,
};
use crate::core::minecraft::{ensure_libraries_and_natives, install_vanilla};
use crate::core::mod_dedup::{CommitJarResult, ModDedupIndex, ModInstallCandidate};
use crate::core::mods::fetch_modrinth_versions;
use crate::model::loader::FabricLoaderEntry;
use crate::model::minecraft::VersionJson;
use crate::model::task::AppEvent;

const FABRIC_API_PROJECT_ID: &str = "P7dR8mSH";

/// 获取指定 MC 版本可用的 Fabric Loader 版本列表
pub async fn fetch_fabric_loaders(
    client: &Client,
    source: DownloadSource,
    mc_version: &str,
) -> Result<Vec<FabricLoaderEntry>> {
    let url = format!("https://meta.fabricmc.net/v2/versions/loader/{mc_version}");
    let text = fetch_text_with_fallback(client, &url, source).await?;
    let list: Vec<FabricLoaderEntry> =
        serde_json::from_str(&text).context("解析 Fabric 加载器列表失败")?;
    Ok(list)
}

/// 安装 Fabric（若底层原版缺失则自动一并安装；可选同时下载 Fabric API 到新实例 mods/）
#[allow(clippy::too_many_arguments)]
pub async fn install_fabric(
    client: &Client,
    game_dir: &Path,
    mc_version: &str,
    loader_version: &str,
    install_fabric_api: bool,
    source: DownloadSource,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<(String, Option<String>)> {
    let _ = tx.send(AppEvent::TaskStarted {
        task_id: 0,
        title: format!("安装 Fabric {loader_version} (MC {mc_version})"),
        total: 1,
    });

    // 1. 确保原版已安装
    let vanilla_dir = game_dir.join("versions").join(mc_version);
    let vanilla_json = vanilla_dir.join(format!("{mc_version}.json"));
    let vanilla_jar = vanilla_dir.join(format!("{mc_version}.jar"));
    if !vanilla_json.is_file() || !vanilla_jar.is_file() {
        install_vanilla(
            client,
            game_dir,
            mc_version,
            None,
            source,
            concurrency,
            ctrl.clone(),
            tx,
        )
        .await?;
    }

    // 2. 拉取 Fabric Profile JSON
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: "正在获取 Fabric Profile JSON...".to_string(),
        completed: 0,
        total: 1,
    });
    let profile_url = format!(
        "https://meta.fabricmc.net/v2/versions/loader/{mc_version}/{loader_version}/profile/json"
    );
    let profile_text = fetch_text_with_fallback(client, &profile_url, source).await?;
    let mut profile: VersionJson =
        serde_json::from_str(&profile_text).context("解析 Fabric Profile JSON 失败")?;

    let version_id = format!("fabric-loader-{loader_version}-{mc_version}");
    profile.id = version_id.clone();

    let ver_dir = game_dir.join("versions").join(&version_id);
    tokio::fs::create_dir_all(&ver_dir).await?;
    let json_path = ver_dir.join(format!("{version_id}.json"));
    let pretty = serde_json::to_string_pretty(&profile)?;
    tokio::fs::write(&json_path, pretty).await?;

    // 3. 补全 Fabric 依赖库与 natives
    ensure_libraries_and_natives(
        client,
        game_dir,
        &version_id,
        source,
        concurrency,
        ctrl.clone(),
        tx,
    )
    .await?;

    // 4. 可选同时安装 Fabric API 到该版本的 mods/ 目录
    let mut notice = None;
    if install_fabric_api {
        let _ = tx.send(AppEvent::TaskProgress {
            task_id: 0,
            message: format!("正在从 Modrinth 匹配 Fabric API ({mc_version})..."),
            completed: 0,
            total: 1,
        });
        let mods_dir = ver_dir.join("mods");
        match fetch_modrinth_versions(
            client,
            FABRIC_API_PROJECT_ID,
            Some(mc_version),
            Some("fabric"),
            true,
        )
        .await
        {
            Ok(versions) => {
                if let Some(first) = versions.into_iter().next() {
                    let _ = tokio::fs::create_dir_all(&mods_dir).await;
                    let mut dedup = ModDedupIndex::load(&mods_dir);
                    if let Some(dup) = dedup.check_before_download(&ModInstallCandidate {
                        file_name: &first.file_name,
                        sha1: first.sha1.as_deref(),
                        platform: Some("modrinth"),
                        project_id: Some(FABRIC_API_PROJECT_ID),
                        slug: Some("fabric-api"),
                    }) {
                        notice = Some(format!(
                            "已检测到重复 Fabric API，跳过安装（{}）",
                            dup.describe()
                        ));
                    } else if let Some(url) = &first.download_url {
                        let temp_path =
                            mods_dir.join(format!(".vespera_tmp_{}.part", first.file_name));
                        let item = DownloadItem {
                            url: url.clone(),
                            dest: temp_path.clone(),
                            sha1: first.sha1.clone(),
                            size: first.size,
                            label: first.file_name.clone(),
                        };
                        match download_file_fastest(client, &item, true, ctrl.as_ref()).await {
                            Ok(_) => match dedup.verify_and_commit_jar(
                                &temp_path,
                                &first.file_name,
                                Some("modrinth"),
                                Some(FABRIC_API_PROJECT_ID),
                                Some("fabric-api"),
                            ) {
                                Ok(CommitJarResult::Installed(_)) => {
                                    notice = Some(format!(
                                        "同时已自动安装 Fabric API ({})",
                                        first.file_name
                                    ));
                                }
                                Ok(CommitJarResult::SkippedDuplicate(dup)) => {
                                    notice = Some(format!(
                                        "已跳过重复 Fabric API（{}）",
                                        dup.describe()
                                    ));
                                }
                                Err(e) => {
                                    let _ = std::fs::remove_file(&temp_path);
                                    notice = Some(format!(
                                        "Fabric 已安装，但校验 Fabric API 失败: {e}"
                                    ));
                                }
                            },
                            Err(e) if is_cancelled_err(&e) => {
                                let _ = std::fs::remove_file(&temp_path);
                                return Err(e);
                            }
                            Err(e) => {
                                let _ = std::fs::remove_file(&temp_path);
                                notice = Some(format!(
                                    "Fabric 已安装，但下载 Fabric API 失败: {e}"
                                ));
                            }
                        }
                    } else {
                        notice = Some("Fabric 已安装，但 Fabric API 缺少下载地址".to_string());
                    }
                } else {
                    notice = Some(format!(
                        "Fabric 已安装，但 Modrinth 暂未收录适配 {mc_version} 的 Fabric API，请稍后手动下载"
                    ));
                }
            }
            Err(e) => {
                notice = Some(format!("Fabric 已安装，但获取 Fabric API 列表失败: {e}"));
            }
        }
    }

    Ok((version_id, notice))
}

use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::DownloadSource;
use crate::core::download::{fetch_text_with_fallback, resolve_effective_source, DownloadControl};
use crate::core::installer::{parse_maven_metadata_versions, run_loader_installer};
use crate::model::loader::ForgeVersionEntry;
use crate::model::task::AppEvent;

#[derive(Debug, Deserialize)]
struct BmclForgeItem {
    version: String,
    #[serde(default)]
    mcversion: String,
}

/// 获取指定 MC 版本可用的 Forge 版本列表（倒序排列，最新在前）
pub async fn fetch_forge_versions(
    client: &Client,
    source: DownloadSource,
    mc_version: &str,
) -> Result<Vec<ForgeVersionEntry>> {
    // 1. 若实际生效源为 BMCLAPI，优先尝试 BMCLAPI 专用 Forge 列表接口，失败回退官方 Maven
    if resolve_effective_source(source) == DownloadSource::Bmclapi {
        let bmcl_url = format!("https://bmclapi2.bangbang93.com/forge/minecraft/{mc_version}");
        if let Ok(resp) = client.get(&bmcl_url).send().await {
            if resp.status().is_success() {
                if let Ok(items) = resp.json::<Vec<BmclForgeItem>>().await {
                    let mut list: Vec<ForgeVersionEntry> = items
                        .into_iter()
                        .map(|it| {
                            let mc = if it.mcversion.is_empty() {
                                mc_version.to_string()
                            } else {
                                it.mcversion
                            };
                            ForgeVersionEntry {
                                full_version: format!("{mc}-{}", it.version),
                                forge_version: it.version,
                            }
                        })
                        .collect();
                    list.reverse();
                    if !list.is_empty() {
                        return Ok(list);
                    }
                }
            }
        }
    }

    // 2. 官方 Maven metadata
    let meta_url =
        "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
    let xml = fetch_text_with_fallback(client, meta_url, source)
        .await
        .context("获取 Forge maven-metadata.xml 失败")?;
    let all_versions = parse_maven_metadata_versions(&xml);
    let prefix = format!("{mc_version}-");

    let mut matched: Vec<ForgeVersionEntry> = all_versions
        .into_iter()
        .filter(|v| {
            v.starts_with(&prefix) && !v.ends_with("-latest") && !v.ends_with("-recommended")
        })
        .map(|full| {
            let forge_ver = full.strip_prefix(&prefix).unwrap_or(&full).to_string();
            ForgeVersionEntry {
                full_version: full,
                forge_version: forge_ver,
            }
        })
        .collect();

    matched.reverse();
    Ok(matched)
}

/// 安装 Forge（通过官方 installer --installClient 执行并补全依赖）
#[allow(clippy::too_many_arguments)]
pub async fn install_forge(
    client: &Client,
    game_dir: &Path,
    mc_version: &str,
    forge_full_version: &str,
    java_path: &Path,
    source: DownloadSource,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<String> {
    let installer_filename = format!("forge-{forge_full_version}-installer.jar");
    let installer_url = format!(
        "https://maven.minecraftforge.net/net/minecraftforge/forge/{forge_full_version}/{installer_filename}"
    );
    run_loader_installer(
        client,
        game_dir,
        mc_version,
        &installer_url,
        &installer_filename,
        java_path,
        &format!("Forge {forge_full_version}"),
        "forge",
        source,
        concurrency,
        ctrl,
        tx,
    )
    .await
}

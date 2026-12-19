use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::DownloadSource;
use crate::core::download::{fetch_text_with_fallback, resolve_effective_source, DownloadControl};
use crate::core::installer::{parse_maven_metadata_versions, run_loader_installer};
use crate::model::loader::NeoForgeVersionEntry;
use crate::model::task::AppEvent;

#[derive(Debug, Deserialize)]
struct BmclNeoForgeItem {
    version: String,
}

/// 将 Minecraft 版本号转换为 NeoForge 版本前缀
/// 例如 `1.20.4` -> `20.4.`，`1.21` -> `21.0.`，`1.21.1` -> `21.1.`；`1.20.1` 返回 `None`
pub fn mc_to_neoforge_prefix(mc_version: &str) -> Option<String> {
    let clean = mc_version.trim();
    if clean == "1.20.1" {
        return None;
    }
    let mut parts = clean.split('.');
    let major = parts.next()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch_part = parts.next();

    if major != "1" || minor < 20 {
        return None;
    }

    let patch = match patch_part {
        Some(p) => p.parse::<u32>().ok()?,
        None => 0,
    };

    if minor == 20 && patch < 2 {
        return None;
    }

    Some(format!("{minor}.{patch}."))
}

/// 获取指定 MC 版本可用的 NeoForge 版本列表（倒序排列，最新在前）
pub async fn fetch_neoforge_versions(
    client: &Client,
    source: DownloadSource,
    mc_version: &str,
) -> Result<Vec<NeoForgeVersionEntry>> {
    let Some(prefix) = mc_to_neoforge_prefix(mc_version) else {
        return Ok(Vec::new());
    };

    if resolve_effective_source(source) == DownloadSource::Bmclapi {
        let bmcl_url = format!("https://bmclapi2.bangbang93.com/neoforge/list/{mc_version}");
        if let Ok(resp) = client.get(&bmcl_url).send().await {
            if resp.status().is_success() {
                if let Ok(items) = resp.json::<Vec<BmclNeoForgeItem>>().await {
                    let mut list: Vec<NeoForgeVersionEntry> = items
                        .into_iter()
                        .filter(|it| it.version.starts_with(&prefix))
                        .map(|it| NeoForgeVersionEntry {
                            version: it.version,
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

    let meta_url =
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml";
    let xml = fetch_text_with_fallback(client, meta_url, source)
        .await
        .context("获取 NeoForge maven-metadata.xml 失败")?;
    let all_versions = parse_maven_metadata_versions(&xml);

    let mut matched: Vec<NeoForgeVersionEntry> = all_versions
        .into_iter()
        .filter(|v| v.starts_with(&prefix))
        .map(|version| NeoForgeVersionEntry { version })
        .collect();

    matched.reverse();
    Ok(matched)
}

/// 安装 NeoForge（通过官方 installer --installClient 执行并补全依赖）
#[allow(clippy::too_many_arguments)]
pub async fn install_neoforge(
    client: &Client,
    game_dir: &Path,
    mc_version: &str,
    neoforge_version: &str,
    java_path: &Path,
    source: DownloadSource,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<String> {
    let installer_filename = format!("neoforge-{neoforge_version}-installer.jar");
    let installer_url = format!(
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/{neoforge_version}/{installer_filename}"
    );
    run_loader_installer(
        client,
        game_dir,
        mc_version,
        &installer_url,
        &installer_filename,
        java_path,
        &format!("NeoForge {neoforge_version}"),
        "neoforge",
        source,
        concurrency,
        ctrl,
        tx,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mc_to_neoforge_prefix() {
        assert_eq!(mc_to_neoforge_prefix("1.20.4"), Some("20.4.".to_string()));
        assert_eq!(mc_to_neoforge_prefix("1.21"), Some("21.0.".to_string()));
        assert_eq!(mc_to_neoforge_prefix("1.21.1"), Some("21.1.".to_string()));
        assert_eq!(mc_to_neoforge_prefix("1.20.1"), None);
        assert_eq!(mc_to_neoforge_prefix("1.19.4"), None);
    }
}

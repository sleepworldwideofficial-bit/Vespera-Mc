use anyhow::{bail, Context, Result};
use reqwest::Client;
use std::collections::HashSet;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::DownloadSource;
use crate::core::download::{download_file, DownloadControl, DownloadItem};
use crate::core::minecraft::{ensure_libraries_and_natives, install_vanilla};
use crate::model::task::{AppEvent, LogLine};

/// 从 maven-metadata.xml 中提取所有 `<version>...</version>` 标签
pub fn parse_maven_metadata_versions(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<version>") {
        let after_start = &rest[start + "<version>".len()..];
        if let Some(end) = after_start.find("</version>") {
            let ver = after_start[..end].trim();
            if !ver.is_empty() {
                out.push(ver.to_string());
            }
            rest = &after_start[end + "</version>".len()..];
        } else {
            break;
        }
    }
    out
}

/// Forge 与 NeoForge 共用的官方 `--installClient` 安装器执行流程
#[allow(clippy::too_many_arguments)]
pub async fn run_loader_installer(
    client: &Client,
    game_dir: &Path,
    mc_version: &str,
    installer_url: &str,
    installer_filename: &str,
    java_path: &Path,
    loader_label: &str,
    keyword_hint: &str,
    source: DownloadSource,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<String> {
    let _ = tx.send(AppEvent::TaskStarted {
        task_id: 0,
        title: format!("安装 {loader_label} (MC {mc_version})"),
        total: 3,
    });

    if !java_path.is_file() {
        bail!("未找到可用的 Java 可执行文件: {}", java_path.display());
    }

    // 1. 确保原版已安装
    let vanilla_dir = game_dir.join("versions").join(mc_version);
    if !vanilla_dir.join(format!("{mc_version}.json")).is_file()
        || !vanilla_dir.join(format!("{mc_version}.jar")).is_file()
    {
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

    // 2. 确保 launcher_profiles.json 存在（官方 installer 前置检查需要）
    let profiles_path = game_dir.join("launcher_profiles.json");
    if !profiles_path.is_file() {
        tokio::fs::create_dir_all(game_dir).await?;
        tokio::fs::write(&profiles_path, r#"{"profiles":{}}"#).await?;
    }

    // 3. 记录安装前已有版本目录，便于识别新生成的版本 ID
    let versions_dir = game_dir.join("versions");
    let before_dirs = list_version_dir_names(&versions_dir);

    // 4. 下载 installer.jar
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!("正在下载安装器 {installer_filename}..."),
        completed: 1,
        total: 3,
    });
    let installer_path = game_dir
        .join("cache")
        .join("installers")
        .join(installer_filename);
    let dl_item = DownloadItem {
        url: installer_url.to_string(),
        dest: installer_path.clone(),
        sha1: None,
        size: None,
        label: installer_filename.to_string(),
    };
    download_file(client, &dl_item, source, ctrl.as_ref()).await?;

    // 5. 运行 `java -jar <installer.jar> --installClient <game_dir>`
    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!("正在运行 {loader_label} 官方安装器（可能需要 1-2 分钟）..."),
        completed: 2,
        total: 3,
    });

    let mut child = Command::new(java_path)
        .arg("-jar")
        .arg(&installer_path)
        .arg("--installClient")
        .arg(game_dir)
        .current_dir(game_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("启动 {loader_label} 安装器失败"))?;

    let stdout_handle = child.stdout.take().map(|out| {
        let tx_out = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(out).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let _ = tx_out.send(AppEvent::GameLog(LogLine::from_text(line)));
            }
        })
    });

    let stderr_handle = child.stderr.take().map(|err| {
        let tx_err = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(err).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let _ = tx_err.send(AppEvent::GameLog(LogLine::from_text(format!("[STDERR] {line}"))));
            }
        })
    });

    let status = child.wait().await?;
    if let Some(h) = stdout_handle {
        let _ = h.await;
    }
    if let Some(h) = stderr_handle {
        let _ = h.await;
    }

    // 清理临时 installer（忽略失败）
    let _ = tokio::fs::remove_file(&installer_path).await;

    if !status.success() {
        bail!("{loader_label} 安装器退出码非零 ({:?})，请查看日志页了解详情", status.code());
    }

    // 6. 定位新生成的版本目录
    let after_dirs = list_version_dir_names(&versions_dir);
    let new_id = after_dirs
        .difference(&before_dirs)
        .find(|name| versions_dir.join(name).join(format!("{name}.json")).is_file())
        .cloned()
        .or_else(|| find_latest_matching_version(&versions_dir, mc_version, keyword_hint))
        .context("安装器执行完毕，但未在 versions/ 目录找到生成的版本 JSON")?;

    // 7. 补全依赖与 natives
    ensure_libraries_and_natives(client, game_dir, &new_id, source, concurrency, ctrl, tx)
        .await?;

    Ok(new_id)
}

fn list_version_dir_names(versions_dir: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Ok(entries) = std::fs::read_dir(versions_dir) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                if let Some(name) = e.file_name().to_str() {
                    set.insert(name.to_string());
                }
            }
        }
    }
    set
}

fn find_latest_matching_version(
    versions_dir: &Path,
    mc_version: &str,
    keyword_hint: &str,
) -> Option<String> {
    let entries = std::fs::read_dir(versions_dir).ok()?;
    let mut candidates: Vec<(std::time::SystemTime, String)> = Vec::new();
    let kw = keyword_hint.to_lowercase();

    for e in entries.flatten() {
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = name.to_lowercase();
        let json_path = path.join(format!("{name}.json"));
        if json_path.is_file() && lower.contains(&kw) && lower.contains(mc_version) {
            let mtime = std::fs::metadata(&json_path)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            candidates.push((mtime, name.to_string()));
        }
    }

    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    candidates.into_iter().next().map(|(_, id)| id)
}

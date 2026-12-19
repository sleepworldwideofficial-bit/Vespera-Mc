use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use reqwest::Client;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncWriteExt, BufWriter};
use tokio::sync::Semaphore;

use crate::config::DownloadSource;
use crate::ui::i18n;

const BMCLAPI_BASE: &str = "https://bmclapi2.bangbang93.com";
pub const DOWNLOAD_CANCELLED_MSG: &str = "下载已取消";
/// 大文件启用 Range 多线程分片下载的阈值（4 MB）
const RANGE_THRESHOLD_BYTES: u64 = 4 * 1024 * 1024;
/// 大文件并发分片数
const RANGE_SEGMENTS: usize = 6;
/// 写盘缓冲区大小（128 KB，大幅降低异步阻塞池调度次数）
const WRITE_BUF_BYTES: usize = 128 * 1024;
/// 测速记录的最快 MC 本体源：0=未测速(默认优先 BMCLAPI), 1=BMCLAPI, 2=Official
static FASTEST_MC_SOURCE: AtomicU8 = AtomicU8::new(0);

/// Mod/光影/整合包下载最优线路
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastestModSource {
    OfficialModrinth,
    McimMirror,
}

impl FastestModSource {
    pub fn display_name(self) -> &'static str {
        match self {
            FastestModSource::OfficialModrinth => {
                i18n::tr("Modrinth 官方 CDN", "Modrinth Official CDN")
            }
            FastestModSource::McimMirror => i18n::tr("MCIM 国内加速镜像", "MCIM Mirror"),
        }
    }
}

/// 测速结果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeedProbeResult {
    pub fastest: FastestModSource,
    pub official_ms: Option<u64>,
    pub mcim_ms: Option<u64>,
}

/// 判断错误是否源于用户主动取消下载
pub fn is_cancelled_err(err: &anyhow::Error) -> bool {
    err.to_string().contains(DOWNLOAD_CANCELLED_MSG)
}

/// 全局下载任务实时控制与流量统计句柄
#[derive(Debug, Default)]
pub struct DownloadControl {
    paused: AtomicBool,
    cancelled: AtomicBool,
    bytes_downloaded: AtomicU64,
}

impl DownloadControl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    #[allow(dead_code)]
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    #[allow(dead_code)]
    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }

    pub fn toggle_pause(&self) -> bool {
        let was_paused = self.paused.fetch_xor(true, Ordering::SeqCst);
        !was_paused
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn add_bytes(&self, n: u64) {
        self.bytes_downloaded.fetch_add(n, Ordering::Relaxed);
    }

    pub fn bytes_downloaded(&self) -> u64 {
        self.bytes_downloaded.load(Ordering::Relaxed)
    }

    /// 若暂停则异步等待直到继续或被取消；若已取消则立即返回取消错误
    pub async fn wait_if_paused_or_cancelled(&self) -> Result<()> {
        loop {
            if self.is_cancelled() {
                bail!(DOWNLOAD_CANCELLED_MSG);
            }
            if !self.is_paused() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }
}

/// 单个待下载文件描述
#[derive(Debug, Clone)]
pub struct DownloadItem {
    pub url: String,
    pub dest: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub label: String,
}

/// 构建全局共享 HTTP 客户端（高并发连接池 + TCP_NODELAY + 规范 User-Agent）
pub fn build_http_client() -> Client {
    Client::builder()
        .user_agent("Vespera/0.9.0-beta (Minecraft Launcher)")
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(180))
        .pool_max_idle_per_host(64)
        .pool_idle_timeout(Duration::from_secs(60))
        .tcp_nodelay(true)
        .build()
        .expect("创建 reqwest HTTP 客户端失败")
}

/// 解析实际生效的 MC 本体下载源（`Auto` 时使用测速结果，未测速前默认优先国内更快的 BMCLAPI）
pub fn resolve_effective_source(source: DownloadSource) -> DownloadSource {
    match source {
        DownloadSource::Auto => match FASTEST_MC_SOURCE.load(Ordering::Relaxed) {
            2 => DownloadSource::Official,
            _ => DownloadSource::Bmclapi,
        },
        other => other,
    }
}

/// 并发测速 BMCLAPI 镜像与 Mojang 官方源，更新全局最快 MC 下载源
pub async fn probe_mc_download_source(client: &Client) -> DownloadSource {
    let bmcl_url = "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json";
    let official_url = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
    let (bmcl_ms, official_ms) = tokio::join!(
        probe_head_ms(client, bmcl_url),
        probe_head_ms(client, official_url),
    );
    let fastest = match (bmcl_ms, official_ms) {
        (Some(b), Some(o)) if b <= o => DownloadSource::Bmclapi,
        (Some(_), None) => DownloadSource::Bmclapi,
        (None, Some(_)) => DownloadSource::Official,
        (Some(_), Some(_)) => DownloadSource::Official,
        (None, None) => DownloadSource::Bmclapi,
    };
    let flag = if fastest == DownloadSource::Official { 2 } else { 1 };
    FASTEST_MC_SOURCE.store(flag, Ordering::Relaxed);
    fastest
}

/// 将官方下载地址按配置重写为镜像地址
pub fn rewrite_url(url: &str, source: DownloadSource) -> String {
    if resolve_effective_source(source) == DownloadSource::Official {
        return url.to_string();
    }

    let replacements = [
        ("https://launchermeta.mojang.com", BMCLAPI_BASE),
        ("https://piston-meta.mojang.com", BMCLAPI_BASE),
        ("https://piston-data.mojang.com", BMCLAPI_BASE),
        ("https://launcher.mojang.com", BMCLAPI_BASE),
        (
            "https://resources.download.minecraft.net",
            "https://bmclapi2.bangbang93.com/assets",
        ),
        (
            "https://libraries.minecraft.net",
            "https://bmclapi2.bangbang93.com/maven",
        ),
        (
            "https://meta.fabricmc.net",
            "https://bmclapi2.bangbang93.com/fabric-meta",
        ),
        (
            "https://maven.fabricmc.net",
            "https://bmclapi2.bangbang93.com/maven",
        ),
        (
            "https://maven.minecraftforge.net",
            "https://bmclapi2.bangbang93.com/maven",
        ),
        (
            "https://files.minecraftforge.net/maven",
            "https://bmclapi2.bangbang93.com/maven",
        ),
        (
            "https://maven.neoforged.net/releases",
            "https://bmclapi2.bangbang93.com/maven",
        ),
    ];

    for (from, to) in replacements {
        if let Some(rest) = url.strip_prefix(from) {
            return format!("{to}{rest}");
        }
    }

    url.to_string()
}

/// 校验本地文件是否已存在且完整
pub fn verify_file(path: &Path, expected_sha1: Option<&str>, expected_size: Option<u64>) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if let Some(size) = expected_size {
        if meta.len() != size {
            return false;
        }
    }
    if let Some(sha1_hex) = expected_sha1 {
        let Ok(mut file) = std::fs::File::open(path) else {
            return false;
        };
        let mut hasher = Sha1::new();
        if std::io::copy(&mut file, &mut hasher).is_err() {
            return false;
        }
        let actual = hex::encode(hasher.finalize());
        return actual.eq_ignore_ascii_case(sha1_hex);
    }
    meta.len() > 0
}

/// 异步校验本地文件是否已存在且完整（`assets/objects/` 大小一致快速跳过，其余放入阻塞线程池）
pub async fn verify_file_async(
    path: &Path,
    expected_sha1: Option<&str>,
    expected_size: Option<u64>,
) -> bool {
    let path_str = path.to_string_lossy();
    let is_content_addressed_asset =
        path_str.contains("/assets/objects/") || path_str.contains("\\assets\\objects\\");
    if is_content_addressed_asset {
        if let Some(size) = expected_size {
            if let Ok(meta) = tokio::fs::metadata(path).await {
                if meta.is_file() && meta.len() == size {
                    return true;
                }
            }
        }
    }
    let path_owned = path.to_path_buf();
    let sha1_owned = expected_sha1.map(|s| s.to_string());
    tokio::task::spawn_blocking(move || {
        verify_file(&path_owned, sha1_owned.as_deref(), expected_size)
    })
    .await
    .unwrap_or(false)
}

/// 拉取文本/JSON，支持镜像源（含 Auto 择优为 BMCLAPI）失败自动回退官方源
pub async fn fetch_text_with_fallback(
    client: &Client,
    official_url: &str,
    source: DownloadSource,
) -> Result<String> {
    let eff = resolve_effective_source(source);
    let primary = rewrite_url(official_url, eff);
    match fetch_text_once(client, &primary).await {
        Ok(text) => Ok(text),
        Err(err) if primary != official_url => fetch_text_once(client, official_url)
            .await
            .with_context(|| format!("镜像与官方源均请求失败（镜像错误: {err}）")),
        Err(err) => Err(err),
    }
}

async fn fetch_text_once(client: &Client, url: &str) -> Result<String> {
    let resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("请求失败: {url}"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("HTTP {status}: {url}");
    }
    resp.text()
        .await
        .with_context(|| format!("读取响应文本失败: {url}"))
}

/// 下载单个文件（先写 .part 临时文件，校验 SHA1 后原子重命名；大文件自动尝试 Range 多线程分片）
pub async fn download_file(
    client: &Client,
    item: &DownloadItem,
    source: DownloadSource,
    ctrl: Option<&Arc<DownloadControl>>,
) -> Result<()> {
    if let Some(c) = ctrl {
        c.wait_if_paused_or_cancelled().await?;
    }
    if verify_file_async(&item.dest, item.sha1.as_deref(), item.size).await {
        return Ok(());
    }

    if let Some(parent) = item.dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let eff = resolve_effective_source(source);
    let primary_url = rewrite_url(&item.url, eff);
    let mut last_err = None;

    // 主源最多尝试 2 次（被取消时立即中止不重试）
    for attempt in 0..2 {
        let allow_range = attempt == 0;
        match download_smart(
            client,
            &primary_url,
            &item.dest,
            item.sha1.as_deref(),
            item.size,
            allow_range,
            ctrl,
        )
        .await
        {
            Ok(()) => return Ok(()),
            Err(e) if is_cancelled_err(&e) => return Err(e),
            Err(e) => last_err = Some(e),
        }
    }

    // 镜像源失败时自动回退到原始官方 URL
    if primary_url != item.url {
        match download_smart(
            client,
            &item.url,
            &item.dest,
            item.sha1.as_deref(),
            item.size,
            true,
            ctrl,
        )
        .await
        {
            Ok(()) => return Ok(()),
            Err(e) if is_cancelled_err(&e) => return Err(e),
            Err(e) => last_err = Some(e),
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("下载失败: {}", item.url)))
}

fn part_path_for(dest: &Path) -> PathBuf {
    dest.with_extension(format!(
        "{}part",
        dest.extension()
            .and_then(|e| e.to_str())
            .map(|e| format!("{e}."))
            .unwrap_or_default()
    ))
}

/// 智能下载：对 >= 4MB 且支持 HTTP Range 的大文件启用 6 分片并发下载，其余或失败时回退单流
#[allow(clippy::too_many_arguments)]
async fn download_smart(
    client: &Client,
    url: &str,
    dest: &Path,
    expected_sha1: Option<&str>,
    expected_size: Option<u64>,
    allow_range: bool,
    ctrl: Option<&Arc<DownloadControl>>,
) -> Result<()> {
    if allow_range && expected_size.is_none_or(|s| s >= RANGE_THRESHOLD_BYTES) {
        if let Some(total_len) = probe_range_support(client, url).await {
            if total_len >= RANGE_THRESHOLD_BYTES {
                match download_ranged_parallel(
                    client,
                    url,
                    dest,
                    total_len,
                    expected_sha1,
                    ctrl,
                )
                .await
                {
                    Ok(()) => return Ok(()),
                    Err(e) if is_cancelled_err(&e) => return Err(e),
                    Err(_) => {
                        // Range 分片遇到限速或服务端不兼容时自动回退单流
                    }
                }
            }
        }
    }
    download_once(client, url, dest, expected_sha1, ctrl).await
}

/// 探测目标 URL 是否支持 `Accept-Ranges: bytes` 及返回真实总长度（跟随重定向）
async fn probe_range_support(client: &Client, url: &str) -> Option<u64> {
    let resp = tokio::time::timeout(Duration::from_secs(4), client.head(url).send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let accept_ranges = resp
        .headers()
        .get(reqwest::header::ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !accept_ranges.eq_ignore_ascii_case("bytes") {
        return None;
    }
    resp.headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
}

/// 对大文件按 6 分片并发 Range 下载，随后按序写入并计算 SHA-1 后原子落盘
async fn download_ranged_parallel(
    client: &Client,
    url: &str,
    dest: &Path,
    total_len: u64,
    expected_sha1: Option<&str>,
    ctrl: Option<&Arc<DownloadControl>>,
) -> Result<()> {
    let seg_count = RANGE_SEGMENTS as u64;
    let chunk_size = total_len.div_ceil(seg_count);
    let base_part = part_path_for(dest);
    let mut seg_paths = Vec::with_capacity(RANGE_SEGMENTS);
    let mut handles = Vec::with_capacity(RANGE_SEGMENTS);

    for idx in 0..seg_count {
        let start = idx * chunk_size;
        if start >= total_len {
            break;
        }
        let end = ((idx + 1) * chunk_size - 1).min(total_len - 1);
        let seg_path = PathBuf::from(format!("{}.seg{idx}", base_part.display()));
        seg_paths.push(seg_path.clone());

        let cli = client.clone();
        let u = url.to_string();
        let c_opt = ctrl.cloned();
        handles.push(tokio::spawn(async move {
            if let Some(c) = &c_opt {
                c.wait_if_paused_or_cancelled().await?;
            }
            let resp = cli
                .get(&u)
                .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                .send()
                .await
                .with_context(|| format!("分片请求失败 bytes={start}-{end}"))?;
            if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                bail!("服务端未返回 HTTP 206 Partial Content");
            }

            let file = tokio::fs::File::create(&seg_path).await?;
            let mut writer = BufWriter::with_capacity(WRITE_BUF_BYTES, file);
            let mut stream = resp.bytes_stream();
            while let Some(chunk_res) = stream.next().await {
                if let Some(c) = &c_opt {
                    c.wait_if_paused_or_cancelled().await?;
                }
                let chunk = chunk_res?;
                writer.write_all(&chunk).await?;
                if let Some(c) = &c_opt {
                    c.add_bytes(chunk.len() as u64);
                }
            }
            writer.flush().await?;
            Ok::<(), anyhow::Error>(())
        }));
    }

    let mut first_err = None;
    for h in handles {
        match h.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if first_err.is_none() || is_cancelled_err(&e) {
                    first_err = Some(e);
                }
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(anyhow::anyhow!("分片任务异常: {e}"));
                }
            }
        }
    }

    if let Some(err) = first_err {
        for sp in &seg_paths {
            let _ = tokio::fs::remove_file(sp).await;
        }
        return Err(err);
    }

    // 在阻塞线程池顺序合并分片并校验 SHA-1，绝不阻塞异步 worker
    let seg_paths_merge = seg_paths.clone();
    let merge_part = base_part.clone();
    let sha1_owned = expected_sha1.map(|s| s.to_string());
    let merge_res = tokio::task::spawn_blocking(move || -> Result<()> {
        use std::io::{BufReader, BufWriter as StdBufWriter, Read, Write};
        let out_file = std::fs::File::create(&merge_part)?;
        let mut out_w = StdBufWriter::with_capacity(WRITE_BUF_BYTES, out_file);
        let mut hasher = Sha1::new();
        let mut buf = vec![0u8; WRITE_BUF_BYTES];

        for sp in &seg_paths_merge {
            let f = std::fs::File::open(sp)?;
            let mut r = BufReader::with_capacity(WRITE_BUF_BYTES, f);
            loop {
                let n = r.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out_w.write_all(&buf[..n])?;
                if sha1_owned.is_some() {
                    hasher.update(&buf[..n]);
                }
            }
        }
        out_w.flush()?;
        drop(out_w);

        if let Some(expect) = sha1_owned.as_deref() {
            let actual = hex::encode(hasher.finalize());
            if !actual.eq_ignore_ascii_case(expect) {
                let _ = std::fs::remove_file(&merge_part);
                bail!("分片合并 SHA1 不匹配（期望 {expect}，实际 {actual}）");
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| anyhow::anyhow!("合并分片任务异常: {e}"))?;

    for sp in &seg_paths {
        let _ = tokio::fs::remove_file(sp).await;
    }
    merge_res?;

    if tokio::fs::try_exists(dest).await.unwrap_or(false) {
        let _ = tokio::fs::remove_file(dest).await;
    }
    tokio::fs::rename(&base_part, dest).await?;
    Ok(())
}

async fn download_once(
    client: &Client,
    url: &str,
    dest: &Path,
    expected_sha1: Option<&str>,
    ctrl: Option<&Arc<DownloadControl>>,
) -> Result<()> {
    if let Some(c) = ctrl {
        c.wait_if_paused_or_cancelled().await?;
    }

    let resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("下载连接失败: {url}"))?;
    if !resp.status().is_success() {
        bail!("下载返回 HTTP {}: {url}", resp.status());
    }

    let part_path = part_path_for(dest);
    let file = tokio::fs::File::create(&part_path)
        .await
        .with_context(|| format!("创建临时文件失败: {}", part_path.display()))?;
    let mut writer = BufWriter::with_capacity(WRITE_BUF_BYTES, file);
    let mut hasher = Sha1::new();
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        if let Some(c) = ctrl {
            if let Err(e) = c.wait_if_paused_or_cancelled().await {
                drop(writer);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(e);
            }
        }
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                drop(writer);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(e).with_context(|| format!("读取下载流失败: {url}"));
            }
        };
        if let Err(e) = writer.write_all(&chunk).await {
            drop(writer);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(e.into());
        }
        if let Some(c) = ctrl {
            c.add_bytes(chunk.len() as u64);
        }
        if expected_sha1.is_some() {
            hasher.update(&chunk);
        }
    }
    writer.flush().await?;
    drop(writer);

    if let Some(c) = ctrl {
        if let Err(e) = c.wait_if_paused_or_cancelled().await {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(e);
        }
    }

    if let Some(sha1_hex) = expected_sha1 {
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(sha1_hex) {
            let _ = tokio::fs::remove_file(&part_path).await;
            bail!(
                "SHA1 校验不匹配（期望 {sha1_hex}，实际 {actual}）: {}",
                dest.display()
            );
        }
    }

    if tokio::fs::try_exists(dest).await.unwrap_or(false) {
        let _ = tokio::fs::remove_file(dest).await;
    }
    tokio::fs::rename(&part_path, dest).await?;
    Ok(())
}

/// 并发测速 Modrinth 官方 CDN 与 MCIM 国内镜像，返回最快源与毫秒延时
pub async fn probe_mod_download_speed(client: &Client) -> SpeedProbeResult {
    let official_url = "https://cdn.modrinth.com/data/AANobbMI/versions/RncWhTxD/sodium-fabric-0.5.11%2Bmc1.21.jar";
    let mcim_url = "https://mod.mcimirror.top/data/AANobbMI/versions/RncWhTxD/sodium-fabric-0.5.11%2Bmc1.21.jar";

    let (official_ms, mcim_ms) = tokio::join!(
        probe_head_ms(client, official_url),
        probe_head_ms(client, mcim_url),
    );

    let fastest = match (mcim_ms, official_ms) {
        (Some(m), Some(o)) if m <= o => FastestModSource::McimMirror,
        (Some(_), None) => FastestModSource::McimMirror,
        (None, Some(_)) => FastestModSource::OfficialModrinth,
        (Some(_), Some(_)) => FastestModSource::OfficialModrinth,
        (None, None) => FastestModSource::OfficialModrinth,
    };

    SpeedProbeResult {
        fastest,
        official_ms,
        mcim_ms,
    }
}

async fn probe_head_ms(client: &Client, url: &str) -> Option<u64> {
    let start = Instant::now();
    let resp = tokio::time::timeout(Duration::from_secs(4), client.head(url).send())
        .await
        .ok()?
        .ok()?;
    let code = resp.status().as_u16();
    if (200..400).contains(&code) {
        Some(start.elapsed().as_millis() as u64)
    } else {
        None
    }
}

/// 将 Modrinth / CurseForge CDN URL 重写为 MCIM 加速镜像地址
pub fn rewrite_mod_url(url: &str, prefer_mcim: bool) -> String {
    if !prefer_mcim {
        return url.to_string();
    }
    let mappings = [
        ("https://cdn.modrinth.com/", "https://mod.mcimirror.top/"),
        (
            "https://api.modrinth.com/",
            "https://mod.mcimirror.top/modrinth/",
        ),
        ("https://edge.forgecdn.net/", "https://mod.mcimirror.top/"),
        (
            "https://mediafilez.forgecdn.net/",
            "https://mod.mcimirror.top/",
        ),
    ];
    for (from, to) in mappings {
        if let Some(rest) = url.strip_prefix(from) {
            return format!("{to}{rest}");
        }
    }
    url.to_string()
}

/// 优先按测速最快源下载 Mod/光影/整合包文件（大文件自动 Range 分片，镜像失败自动回退官方源）
pub async fn download_file_fastest(
    client: &Client,
    item: &DownloadItem,
    prefer_mcim: bool,
    ctrl: Option<&Arc<DownloadControl>>,
) -> Result<()> {
    if let Some(c) = ctrl {
        c.wait_if_paused_or_cancelled().await?;
    }
    if verify_file_async(&item.dest, item.sha1.as_deref(), item.size).await {
        return Ok(());
    }
    if let Some(parent) = item.dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let rewritten = rewrite_mod_url(&item.url, prefer_mcim);
    if rewritten != item.url {
        match download_smart(
            client,
            &rewritten,
            &item.dest,
            item.sha1.as_deref(),
            item.size,
            true,
            ctrl,
        )
        .await
        {
            Ok(()) => return Ok(()),
            Err(e) if is_cancelled_err(&e) => return Err(e),
            Err(_) => {}
        }
    }
    download_smart(
        client,
        &item.url,
        &item.dest,
        item.sha1.as_deref(),
        item.size,
        true,
        ctrl,
    )
    .await
}

/// 并发批量下载文件，支持暂停/取消控制并在每个文件完成后触发进度回调
pub async fn download_batch<F>(
    client: &Client,
    items: Vec<DownloadItem>,
    source: DownloadSource,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    on_progress: F,
) -> Result<()>
where
    F: Fn(usize, usize, String) + Send + Sync + 'static,
{
    let total = items.len();
    if total == 0 {
        return Ok(());
    }

    let concurrency = concurrency.clamp(1, 64);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let completed = Arc::new(AtomicUsize::new(0));
    let callback = Arc::new(on_progress);

    let mut handles = Vec::with_capacity(total);
    for item in items {
        let client = client.clone();
        let sem = semaphore.clone();
        let done = completed.clone();
        let cb = callback.clone();
        let ctrl_cloned = ctrl.clone();

        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await?;
            if let Some(c) = &ctrl_cloned {
                c.wait_if_paused_or_cancelled().await?;
            }
            download_file(&client, &item, source, ctrl_cloned.as_ref()).await?;
            let current = done.fetch_add(1, Ordering::Relaxed) + 1;
            cb(current, total, item.label);
            Ok::<(), anyhow::Error>(())
        }));
    }

    let mut errors = Vec::new();
    for handle in handles {
        match handle.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => errors.push(e.to_string()),
            Err(e) => errors.push(format!("下载任务异常中止: {e}")),
        }
    }

    if ctrl.as_ref().is_some_and(|c| c.is_cancelled())
        || errors.iter().any(|e| e.contains(DOWNLOAD_CANCELLED_MSG))
    {
        bail!(DOWNLOAD_CANCELLED_MSG);
    }

    if !errors.is_empty() {
        let preview = errors.into_iter().take(3).collect::<Vec<_>>().join("；");
        bail!("部分文件下载失败：{preview}");
    }

    Ok(())
}

/// 按测速最快源并发批量下载 Mod / 整合包文件
pub async fn download_batch_fastest<F>(
    client: &Client,
    items: Vec<DownloadItem>,
    prefer_mcim: bool,
    concurrency: usize,
    ctrl: Option<Arc<DownloadControl>>,
    on_progress: F,
) -> Result<()>
where
    F: Fn(usize, usize, String) + Send + Sync + 'static,
{
    let total = items.len();
    if total == 0 {
        return Ok(());
    }

    let concurrency = concurrency.clamp(1, 64);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let completed = Arc::new(AtomicUsize::new(0));
    let callback = Arc::new(on_progress);

    let mut handles = Vec::with_capacity(total);
    for item in items {
        let client = client.clone();
        let sem = semaphore.clone();
        let done = completed.clone();
        let cb = callback.clone();
        let ctrl_cloned = ctrl.clone();

        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await?;
            if let Some(c) = &ctrl_cloned {
                c.wait_if_paused_or_cancelled().await?;
            }
            download_file_fastest(&client, &item, prefer_mcim, ctrl_cloned.as_ref()).await?;
            let current = done.fetch_add(1, Ordering::Relaxed) + 1;
            cb(current, total, item.label);
            Ok::<(), anyhow::Error>(())
        }));
    }

    let mut errors = Vec::new();
    for handle in handles {
        match handle.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => errors.push(e.to_string()),
            Err(e) => errors.push(format!("下载任务异常中止: {e}")),
        }
    }

    if ctrl.as_ref().is_some_and(|c| c.is_cancelled())
        || errors.iter().any(|e| e.contains(DOWNLOAD_CANCELLED_MSG))
    {
        bail!(DOWNLOAD_CANCELLED_MSG);
    }

    if !errors.is_empty() {
        let preview = errors.into_iter().take(3).collect::<Vec<_>>().join("；");
        bail!("部分文件下载失败：{preview}");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rewrite_url() {
        let meta = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
        assert_eq!(rewrite_url(meta, DownloadSource::Official), meta);
        assert_eq!(
            rewrite_url(meta, DownloadSource::Bmclapi),
            "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json"
        );

        let asset = "https://resources.download.minecraft.net/ab/abcdef";
        assert_eq!(
            rewrite_url(asset, DownloadSource::Bmclapi),
            "https://bmclapi2.bangbang93.com/assets/ab/abcdef"
        );

        let lib = "https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar";
        assert_eq!(
            rewrite_url(lib, DownloadSource::Bmclapi),
            "https://bmclapi2.bangbang93.com/maven/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar"
        );

        let fabric = "https://meta.fabricmc.net/v2/versions/loader/1.20.1";
        assert_eq!(
            rewrite_url(fabric, DownloadSource::Bmclapi),
            "https://bmclapi2.bangbang93.com/fabric-meta/v2/versions/loader/1.20.1"
        );
    }

    #[test]
    fn test_rewrite_mod_url() {
        let cdn = "https://cdn.modrinth.com/data/AANobbMI/versions/1/sodium.jar";
        assert_eq!(rewrite_mod_url(cdn, false), cdn);
        assert_eq!(
            rewrite_mod_url(cdn, true),
            "https://mod.mcimirror.top/data/AANobbMI/versions/1/sodium.jar"
        );
        let cf = "https://edge.forgecdn.net/files/123/456/jei.jar";
        assert_eq!(
            rewrite_mod_url(cf, true),
            "https://mod.mcimirror.top/files/123/456/jei.jar"
        );
    }

    #[tokio::test]
    async fn test_download_control_pause_and_cancel() {
        let ctrl = DownloadControl::new();
        assert!(!ctrl.is_paused());
        assert!(!ctrl.is_cancelled());

        assert!(ctrl.toggle_pause());
        assert!(ctrl.is_paused());
        assert!(!ctrl.toggle_pause());
        assert!(!ctrl.is_paused());

        ctrl.add_bytes(2048);
        assert_eq!(ctrl.bytes_downloaded(), 2048);
        assert!(ctrl.wait_if_paused_or_cancelled().await.is_ok());

        ctrl.cancel();
        assert!(ctrl.is_cancelled());
        let err = ctrl.wait_if_paused_or_cancelled().await.unwrap_err();
        assert!(is_cancelled_err(&err));
    }

    #[test]
    fn test_auto_source_resolution_and_rewrite() {
        FASTEST_MC_SOURCE.store(0, Ordering::Relaxed);
        assert_eq!(
            resolve_effective_source(DownloadSource::Auto),
            DownloadSource::Bmclapi
        );
        let meta = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
        assert_eq!(
            rewrite_url(meta, DownloadSource::Auto),
            "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json"
        );
        FASTEST_MC_SOURCE.store(2, Ordering::Relaxed);
        assert_eq!(
            resolve_effective_source(DownloadSource::Auto),
            DownloadSource::Official
        );
        assert_eq!(rewrite_url(meta, DownloadSource::Auto), meta);
        FASTEST_MC_SOURCE.store(0, Ordering::Relaxed);
    }
}

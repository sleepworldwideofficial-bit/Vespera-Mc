use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::core::game_config::strip_json5;

const MANIFEST_FILE_NAME: &str = ".vespera-mods.json";

/// 常见的互相冲突 / 互斥替代模组组（同组内不可共存）
pub const MUTUALLY_EXCLUSIVE_GROUPS: &[&[&str]] = &[
    &["sodium", "embeddium", "rubidium", "optifine"],
    &["iris", "oculus"],
    &["lithium", "radium", "canary"],
];

/// 框架占位符 ID（不作为独立 Mod 冲突依据）
const IGNORED_MOD_IDS: &[&str] = &[
    "minecraft",
    "java",
    "forge",
    "neoforge",
    "fml",
    "fabricloader",
    "fabric-loader",
    "fabric",
    "quilt_loader",
    "quilt",
    "optifabric",
];

/// 从 JAR 包内提取出的 Mod 元数据
#[derive(Debug, Clone, Default)]
pub struct ModJarMetadata {
    pub mod_ids: Vec<String>,
    pub provides: Vec<String>,
    pub display_name: Option<String>,
    pub version: Option<String>,
}

impl ModJarMetadata {
    /// 返回去重后的全部有效标识（主 mod_id + provides）
    pub fn all_canonical_ids(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for id in self.mod_ids.iter().chain(self.provides.iter()) {
            let clean = id.trim().to_lowercase();
            if !clean.is_empty() && !IGNORED_MOD_IDS.contains(&clean.as_str()) && seen.insert(clean.clone()) {
                out.push(clean);
            }
        }
        out
    }
}

/// 判定为重复/冲突的原因
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DuplicateReason {
    SameFileName,
    SameSha1,
    SameProjectId,
    SameModId(String),
    NormalizedName(String),
    MutuallyExclusive { incoming: String, existing: String },
}

/// 重复检测命中信息
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateMatch {
    pub existing_file: String,
    pub existing_disabled: bool,
    pub reason: DuplicateReason,
}

impl DuplicateMatch {
    /// 返回面向用户的简体中文原因说明
    pub fn describe(&self) -> String {
        let state = if self.existing_disabled {
            "（当前已禁用）"
        } else {
            ""
        };
        match &self.reason {
            DuplicateReason::SameFileName => {
                format!("与已安装文件 {} 同名{state}", self.existing_file)
            }
            DuplicateReason::SameSha1 => {
                format!("文件内容与 {} 完全一致 (SHA-1){state}", self.existing_file)
            }
            DuplicateReason::SameProjectId => {
                format!("与已安装的 {} 属于同一项目{state}", self.existing_file)
            }
            DuplicateReason::SameModId(id) => {
                format!("与 {} 包含相同 mod_id `{id}`{state}", self.existing_file)
            }
            DuplicateReason::NormalizedName(stem) => {
                format!("与 {} 归一化名称 `{stem}` 相同{state}", self.existing_file)
            }
            DuplicateReason::MutuallyExclusive { incoming, existing } => {
                format!(
                    "`{incoming}` 与已安装的 `{existing}` ({}) 互斥冲突{state}",
                    self.existing_file
                )
            }
        }
    }
}

/// 下载前用于快速查重的候选 Mod 信息
#[derive(Debug, Clone)]
pub struct ModInstallCandidate<'a> {
    pub file_name: &'a str,
    pub sha1: Option<&'a str>,
    pub platform: Option<&'a str>,
    pub project_id: Option<&'a str>,
    pub slug: Option<&'a str>,
}

/// 持久化在 `mods/.vespera-mods.json` 中的单条安装记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledModRecord {
    pub file_name: String,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub mod_ids: Vec<String>,
}

/// 本地 `mods/` 目录扫描出的重复/冲突组
#[derive(Debug, Clone)]
pub struct LocalDuplicateGroup {
    pub mod_id: String,
    /// `(文件名, 完整路径, 是否已启用)`
    pub files: Vec<(String, PathBuf, bool)>,
    pub is_mutually_exclusive: bool,
}

/// 落盘前校验与提交结果
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum CommitJarResult {
    Installed(PathBuf),
    SkippedDuplicate(DuplicateMatch),
}

/// 针对单个实例 `mods/` 目录的多层 Mod 重复检测索引
#[derive(Debug, Clone)]
pub struct ModDedupIndex {
    mods_dir: PathBuf,
    file_names: HashMap<String, (String, bool)>,
    sha1_map: HashMap<String, (String, bool)>,
    project_keys: HashMap<String, (String, bool)>,
    mod_id_map: HashMap<String, (String, bool)>,
    stem_map: HashMap<String, (String, bool)>,
    manifest: HashMap<String, InstalledModRecord>,
    /// 记录尚未按需计算过 SHA-1 的已有文件路径，避免大整合包每次扫描全量读字节
    pending_sha1_paths: Vec<(PathBuf, String, bool)>,
    sha1_hydrated: bool,
}

impl ModDedupIndex {
    /// 扫描目标 `mods/` 目录与 `.vespera-mods.json`，构建内存去重索引
    pub fn load(mods_dir: &Path) -> Self {
        let mut idx = Self {
            mods_dir: mods_dir.to_path_buf(),
            file_names: HashMap::new(),
            sha1_map: HashMap::new(),
            project_keys: HashMap::new(),
            mod_id_map: HashMap::new(),
            stem_map: HashMap::new(),
            manifest: load_manifest(mods_dir),
            pending_sha1_paths: Vec::new(),
            sha1_hydrated: false,
        };

        let Ok(entries) = std::fs::read_dir(mods_dir) else {
            return idx;
        };

        let mut valid_files = HashSet::new();
        let mut file_paths = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let disabled = if name.ends_with(".jar.disabled") {
                true
            } else if name.ends_with(".jar") {
                false
            } else {
                continue;
            };
            let name_owned = name.to_string();
            valid_files.insert(name_owned.clone());
            file_paths.push((path, name_owned, disabled));
        }

        // 清理已从磁盘移除的 manifest 陈旧记录
        idx.manifest.retain(|fname, _| valid_files.contains(fname));

        for (path, name, disabled) in file_paths {
            let base_key = canonical_file_key(&name);
            idx.file_names
                .entry(base_key)
                .or_insert_with(|| (name.clone(), disabled));

            let stem = normalize_mod_stem(&name);
            if stem.len() >= 3 {
                idx.stem_map
                    .entry(stem)
                    .or_insert_with(|| (name.clone(), disabled));
            }

            let mut had_sha1 = false;
            let mut cached_ids: Option<Vec<String>> = None;
            if let Some(rec) = idx.manifest.get(&name).cloned() {
                if let Some(p) = rec.platform.as_deref() {
                    if let Some(pid) = rec.project_id.as_deref() {
                        idx.project_keys
                            .entry(format!("{}:{pid}", p.to_lowercase()))
                            .or_insert_with(|| (name.clone(), disabled));
                    }
                }
                if let Some(slug) = rec.slug.as_deref().filter(|s| !s.trim().is_empty()) {
                    idx.project_keys
                        .entry(format!("slug:{}", slug.trim().to_lowercase()))
                        .or_insert_with(|| (name.clone(), disabled));
                }
                if let Some(sha1) = rec.sha1.as_deref().filter(|s| !s.is_empty()) {
                    idx.sha1_map
                        .entry(sha1.to_lowercase())
                        .or_insert_with(|| (name.clone(), disabled));
                    had_sha1 = true;
                }
                if !rec.mod_ids.is_empty() {
                    cached_ids = Some(rec.mod_ids);
                }
            }

            let mod_ids = match cached_ids {
                Some(ids) => ids,
                None => extract_jar_metadata(&path).all_canonical_ids(),
            };
            for id in mod_ids {
                idx.mod_id_map
                    .entry(id)
                    .or_insert_with(|| (name.clone(), disabled));
            }

            if !had_sha1 {
                idx.pending_sha1_paths.push((path, name, disabled));
            }
        }

        idx
    }

    /// 延迟计算尚未记录 SHA-1 的已有 JAR（最多 200 个，避免超大目录卡顿）
    fn ensure_sha1_hydrated(&mut self) {
        if self.sha1_hydrated {
            return;
        }
        self.sha1_hydrated = true;
        if self.pending_sha1_paths.len() > 200 {
            return;
        }
        let paths = std::mem::take(&mut self.pending_sha1_paths);
        for (path, name, disabled) in paths {
            if let Ok(hash) = compute_file_sha1(&path) {
                self.sha1_map
                    .entry(hash.to_lowercase())
                    .or_insert_with(|| (name.clone(), disabled));
            }
        }
    }

    /// 下载前快速去重检测（精确文件名、SHA-1、项目 ID/slug、互斥组）
    pub fn check_before_download(&mut self, cand: &ModInstallCandidate<'_>) -> Option<DuplicateMatch> {
        let base_key = canonical_file_key(cand.file_name);
        if let Some((existing_file, existing_disabled)) = self.file_names.get(&base_key) {
            return Some(DuplicateMatch {
                existing_file: existing_file.clone(),
                existing_disabled: *existing_disabled,
                reason: DuplicateReason::SameFileName,
            });
        }

        if let Some(sha1) = cand.sha1.map(str::trim).filter(|s| !s.is_empty()) {
            self.ensure_sha1_hydrated();
            let key = sha1.to_lowercase();
            if let Some((existing_file, existing_disabled)) = self.sha1_map.get(&key) {
                return Some(DuplicateMatch {
                    existing_file: existing_file.clone(),
                    existing_disabled: *existing_disabled,
                    reason: DuplicateReason::SameSha1,
                });
            }
        }

        if let (Some(plat), Some(pid)) = (
            cand.platform.map(str::trim).filter(|s| !s.is_empty()),
            cand.project_id.map(str::trim).filter(|s| !s.is_empty()),
        ) {
            let pk = format!("{}:{pid}", plat.to_lowercase());
            if let Some((existing_file, existing_disabled)) = self.project_keys.get(&pk) {
                return Some(DuplicateMatch {
                    existing_file: existing_file.clone(),
                    existing_disabled: *existing_disabled,
                    reason: DuplicateReason::SameProjectId,
                });
            }
        }

        if let Some(slug) = cand.slug.map(str::trim).filter(|s| !s.is_empty()) {
            let sk = slug.to_lowercase();
            let pk = format!("slug:{sk}");
            if let Some((existing_file, existing_disabled)) = self.project_keys.get(&pk) {
                return Some(DuplicateMatch {
                    existing_file: existing_file.clone(),
                    existing_disabled: *existing_disabled,
                    reason: DuplicateReason::SameProjectId,
                });
            }
            if let Some(dup) = self.check_mutually_exclusive(&sk) {
                return Some(dup);
            }
        }

        let norm = normalize_mod_stem(cand.file_name);
        if norm.len() >= 3 {
            if let Some(dup) = self.check_mutually_exclusive(&norm) {
                return Some(dup);
            }
        }

        None
    }

    /// 落盘前校验临时 `.part` JAR：若发现 SHA-1 / `mod_id` / `provides` / 互斥冲突则删除临时文件并返回跳过；
    /// 否则原子移动至正式文件名、更新索引并持久化 `.vespera-mods.json`
    pub fn verify_and_commit_jar(
        &mut self,
        temp_part_path: &Path,
        final_file_name: &str,
        platform: Option<&str>,
        project_id: Option<&str>,
        slug: Option<&str>,
    ) -> Result<CommitJarResult> {
        let base_key = canonical_file_key(final_file_name);
        if let Some((existing_file, existing_disabled)) = self.file_names.get(&base_key).cloned() {
            let _ = std::fs::remove_file(temp_part_path);
            return Ok(CommitJarResult::SkippedDuplicate(DuplicateMatch {
                existing_file,
                existing_disabled,
                reason: DuplicateReason::SameFileName,
            }));
        }

        let sha1 = compute_file_sha1(temp_part_path).ok();
        if let Some(h) = &sha1 {
            self.ensure_sha1_hydrated();
            if let Some((existing_file, existing_disabled)) =
                self.sha1_map.get(&h.to_lowercase()).cloned()
            {
                let _ = std::fs::remove_file(temp_part_path);
                return Ok(CommitJarResult::SkippedDuplicate(DuplicateMatch {
                    existing_file,
                    existing_disabled,
                    reason: DuplicateReason::SameSha1,
                }));
            }
        }

        let meta = extract_jar_metadata(temp_part_path);
        let canonical_ids = meta.all_canonical_ids();

        for id in &canonical_ids {
            if let Some((existing_file, existing_disabled)) = self.mod_id_map.get(id).cloned() {
                let _ = std::fs::remove_file(temp_part_path);
                return Ok(CommitJarResult::SkippedDuplicate(DuplicateMatch {
                    existing_file,
                    existing_disabled,
                    reason: DuplicateReason::SameModId(id.clone()),
                }));
            }
            if let Some(dup) = self.check_mutually_exclusive(id) {
                let _ = std::fs::remove_file(temp_part_path);
                return Ok(CommitJarResult::SkippedDuplicate(dup));
            }
        }

        // 若 JAR 内无法解析出任何 mod_id，回退使用归一化文件名查重
        if canonical_ids.is_empty() {
            let norm = normalize_mod_stem(final_file_name);
            if norm.len() >= 3 {
                if let Some((existing_file, existing_disabled)) = self.stem_map.get(&norm).cloned() {
                    let _ = std::fs::remove_file(temp_part_path);
                    return Ok(CommitJarResult::SkippedDuplicate(DuplicateMatch {
                        existing_file,
                        existing_disabled,
                        reason: DuplicateReason::NormalizedName(norm),
                    }));
                }
            }
        }

        std::fs::create_dir_all(&self.mods_dir)?;
        let dest_path = self.mods_dir.join(final_file_name);
        if let Err(rename_err) = std::fs::rename(temp_part_path, &dest_path) {
            // 跨设备时回退拷贝后删除临时文件
            std::fs::copy(temp_part_path, &dest_path).with_context(|| {
                format!(
                    "移动已验证 Mod 失败 ({rename_err}): {} -> {}",
                    temp_part_path.display(),
                    dest_path.display()
                )
            })?;
            let _ = std::fs::remove_file(temp_part_path);
        }

        // 更新内存索引与持久化清单
        self.file_names
            .insert(base_key, (final_file_name.to_string(), false));
        let stem = normalize_mod_stem(final_file_name);
        if stem.len() >= 3 {
            self.stem_map
                .entry(stem)
                .or_insert_with(|| (final_file_name.to_string(), false));
        }
        if let Some(h) = &sha1 {
            self.sha1_map
                .insert(h.to_lowercase(), (final_file_name.to_string(), false));
        }
        if let (Some(plat), Some(pid)) = (platform, project_id) {
            self.project_keys.insert(
                format!("{}:{pid}", plat.to_lowercase()),
                (final_file_name.to_string(), false),
            );
        }
        if let Some(s) = slug.filter(|s| !s.trim().is_empty()) {
            self.project_keys.insert(
                format!("slug:{}", s.trim().to_lowercase()),
                (final_file_name.to_string(), false),
            );
        }
        for id in &canonical_ids {
            self.mod_id_map
                .insert(id.clone(), (final_file_name.to_string(), false));
        }

        let record = InstalledModRecord {
            file_name: final_file_name.to_string(),
            platform: platform.map(|s| s.to_string()),
            project_id: project_id.map(|s| s.to_string()),
            slug: slug.map(|s| s.to_string()),
            sha1,
            mod_ids: canonical_ids,
        };
        self.manifest.insert(final_file_name.to_string(), record);
        let _ = save_manifest(&self.mods_dir, &self.manifest);

        Ok(CommitJarResult::Installed(dest_path))
    }

    fn check_mutually_exclusive(&self, incoming_id: &str) -> Option<DuplicateMatch> {
        let inc = incoming_id.trim().to_lowercase();
        if inc.is_empty() {
            return None;
        }
        for group in MUTUALLY_EXCLUSIVE_GROUPS {
            if !group.contains(&inc.as_str()) {
                continue;
            }
            for &other in *group {
                if other == inc {
                    continue;
                }
                if let Some((existing_file, existing_disabled)) = self.mod_id_map.get(other) {
                    return Some(DuplicateMatch {
                        existing_file: existing_file.clone(),
                        existing_disabled: *existing_disabled,
                        reason: DuplicateReason::MutuallyExclusive {
                            incoming: inc,
                            existing: other.to_string(),
                        },
                    });
                }
                let slug_key = format!("slug:{other}");
                if let Some((existing_file, existing_disabled)) = self.project_keys.get(&slug_key) {
                    return Some(DuplicateMatch {
                        existing_file: existing_file.clone(),
                        existing_disabled: *existing_disabled,
                        reason: DuplicateReason::MutuallyExclusive {
                            incoming: inc,
                            existing: other.to_string(),
                        },
                    });
                }
                if let Some((existing_file, existing_disabled)) = self.stem_map.get(other) {
                    return Some(DuplicateMatch {
                        existing_file: existing_file.clone(),
                        existing_disabled: *existing_disabled,
                        reason: DuplicateReason::MutuallyExclusive {
                            incoming: inc,
                            existing: other.to_string(),
                        },
                    });
                }
            }
        }
        None
    }
}

/// 扫描本地 `mods/` 目录中的重复 `mod_id` 及互斥冲突组
pub fn scan_local_duplicates(mods_dir: &Path) -> Vec<LocalDuplicateGroup> {
    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return Vec::new();
    };

    let mut by_mod_id: BTreeMap<String, Vec<(String, PathBuf, bool)>> = BTreeMap::new();
    let mut by_group: BTreeMap<usize, Vec<(String, String, PathBuf, bool)>> = BTreeMap::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let enabled = if name.ends_with(".jar") {
            true
        } else if name.ends_with(".jar.disabled") {
            false
        } else {
            continue;
        };

        let meta = extract_jar_metadata(&path);
        let ids = meta.all_canonical_ids();
        if ids.is_empty() {
            let norm = normalize_mod_stem(name);
            if norm.len() >= 3 {
                by_mod_id
                    .entry(norm.clone())
                    .or_default()
                    .push((name.to_string(), path.clone(), enabled));
                for (gi, group) in MUTUALLY_EXCLUSIVE_GROUPS.iter().enumerate() {
                    if group.contains(&norm.as_str()) {
                        by_group
                            .entry(gi)
                            .or_default()
                            .push((norm.clone(), name.to_string(), path.clone(), enabled));
                    }
                }
            }
            continue;
        }

        // 只用主 ID（或前 2 个 canonical ID）参与本地重复分组展示，避免库模块噪音
        let mut recorded_groups = HashSet::new();
        for id in &ids {
            by_mod_id
                .entry(id.clone())
                .or_default()
                .push((name.to_string(), path.clone(), enabled));
            for (gi, group) in MUTUALLY_EXCLUSIVE_GROUPS.iter().enumerate() {
                if group.contains(&id.as_str()) && recorded_groups.insert(gi) {
                    by_group
                        .entry(gi)
                        .or_default()
                        .push((id.clone(), name.to_string(), path.clone(), enabled));
                }
            }
        }
    }

    let mut out = Vec::new();
    for (mod_id, mut files) in by_mod_id {
        if files.len() < 2 {
            continue;
        }
        // 至少有 2 个文件（包括已禁用的重复版本也提醒，按启用状态优先排序）
        files.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        out.push(LocalDuplicateGroup {
            mod_id,
            files,
            is_mutually_exclusive: false,
        });
    }

    for (gi, items) in by_group {
        let distinct_ids: HashSet<&str> = items.iter().map(|(id, _, _, _)| id.as_str()).collect();
        if distinct_ids.len() < 2 {
            continue;
        }
        let mut seen_paths = HashSet::new();
        let mut files = Vec::new();
        for (_, name, path, enabled) in items {
            if seen_paths.insert(path.clone()) {
                files.push((name, path, enabled));
            }
        }
        let enabled_count = files.iter().filter(|f| f.2).count();
        if files.len() >= 2 && enabled_count >= 2 {
            let group_label = MUTUALLY_EXCLUSIVE_GROUPS[gi].join(" / ");
            out.push(LocalDuplicateGroup {
                mod_id: format!("互斥: {group_label}"),
                files,
                is_mutually_exclusive: true,
            });
        }
    }

    out
}

/// 从 JAR / `.jar.disabled` / `.part` 中提取 Fabric/Quilt/Forge/NeoForge 元数据
pub fn extract_jar_metadata(path: &Path) -> ModJarMetadata {
    let Ok(file) = std::fs::File::open(path) else {
        return ModJarMetadata::default();
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return ModJarMetadata::default();
    };

    // 1. Fabric: fabric.mod.json
    if let Some(raw) = read_zip_text(&mut archive, "fabric.mod.json") {
        let meta = parse_fabric_mod_json(&raw);
        if !meta.mod_ids.is_empty() {
            return meta;
        }
    }

    // 2. Quilt: quilt.mod.json
    if let Some(raw) = read_zip_text(&mut archive, "quilt.mod.json") {
        let meta = parse_quilt_mod_json(&raw);
        if !meta.mod_ids.is_empty() {
            return meta;
        }
    }

    // 3. NeoForge: META-INF/neoforge.mods.toml
    if let Some(raw) = read_zip_text(&mut archive, "META-INF/neoforge.mods.toml") {
        let meta = parse_forge_mods_toml(&raw);
        if !meta.mod_ids.is_empty() {
            return meta;
        }
    }

    // 4. Forge: META-INF/mods.toml
    if let Some(raw) = read_zip_text(&mut archive, "META-INF/mods.toml") {
        let meta = parse_forge_mods_toml(&raw);
        if !meta.mod_ids.is_empty() {
            return meta;
        }
    }

    // 5. 旧版 Forge: mcmod.info
    if let Some(raw) = read_zip_text(&mut archive, "mcmod.info") {
        let meta = parse_mcmod_info(&raw);
        if !meta.mod_ids.is_empty() {
            return meta;
        }
    }

    ModJarMetadata::default()
}

fn read_zip_text(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut buf = String::new();
    // 防止畸形超大元数据文件占用过多内存，上限 512 KB
    entry.by_ref().take(512 * 1024).read_to_string(&mut buf).ok()?;
    Some(buf)
}

fn parse_fabric_mod_json(raw: &str) -> ModJarMetadata {
    let clean = strip_json5(raw);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&clean) else {
        return ModJarMetadata::default();
    };
    let mut meta = ModJarMetadata::default();
    if let Some(id) = val.get("id").and_then(|v| v.as_str()) {
        let lower = id.trim().to_lowercase();
        if !lower.is_empty() {
            meta.mod_ids.push(lower);
        }
    }
    meta.display_name = val.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
    meta.version = val
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    if let Some(arr) = val.get("provides").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(p) = item.as_str() {
                let lower = p.trim().to_lowercase();
                // 忽略 fabric-* 内部细分子模块，保留 fabric-api 与常规兼容别名
                if lower.is_empty()
                    || (lower.starts_with("fabric-")
                        && lower != "fabric-api"
                        && !meta.mod_ids.contains(&lower))
                {
                    continue;
                }
                meta.provides.push(lower);
            }
        }
    }
    meta
}

fn parse_quilt_mod_json(raw: &str) -> ModJarMetadata {
    let clean = strip_json5(raw);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&clean) else {
        return ModJarMetadata::default();
    };
    let Some(ql) = val.get("quilt_loader") else {
        return ModJarMetadata::default();
    };
    let mut meta = ModJarMetadata::default();
    if let Some(id) = ql.get("id").and_then(|v| v.as_str()) {
        let lower = id.trim().to_lowercase();
        if !lower.is_empty() {
            meta.mod_ids.push(lower);
        }
    }
    meta.version = ql
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    meta.display_name = ql
        .get("metadata")
        .and_then(|m| m.get("name"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(arr) = ql.get("provides").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(id) = item
                .get("id")
                .and_then(|v| v.as_str())
                .or_else(|| item.as_str())
            {
                let lower = id.trim().to_lowercase();
                if !lower.is_empty() {
                    meta.provides.push(lower);
                }
            }
        }
    }
    meta
}

fn parse_forge_mods_toml(raw: &str) -> ModJarMetadata {
    let mut meta = ModJarMetadata::default();
    let mut in_mods_section = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            let normalized = trimmed.replace(' ', "").to_lowercase();
            in_mods_section = normalized == "[[mods]]";
            continue;
        }
        if !in_mods_section {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let key = lhs.trim().to_lowercase();
        let val = parse_toml_string_literal(rhs);
        let Some(v) = val else {
            continue;
        };
        match key.as_str() {
            "modid" => {
                let lower = v.trim().to_lowercase();
                if !lower.is_empty() && !meta.mod_ids.contains(&lower) {
                    meta.mod_ids.push(lower);
                }
            }
            "displayname" if meta.display_name.is_none() => {
                meta.display_name = Some(v);
            }
            "version" if meta.version.is_none() => {
                meta.version = Some(v);
            }
            _ => {}
        }
    }

    meta
}

fn parse_toml_string_literal(rhs: &str) -> Option<String> {
    let s = rhs.trim();
    let first = s.chars().next()?;
    if first == '"' || first == '\'' {
        let rest = &s[1..];
        let end = rest.find(first)?;
        return Some(rest[..end].to_string());
    }
    // 极少数未加引号的情况，截断行尾注释
    let bare = s.split('#').next()?.trim();
    if bare.is_empty() {
        None
    } else {
        Some(bare.to_string())
    }
}

fn parse_mcmod_info(raw: &str) -> ModJarMetadata {
    let clean = strip_json5(raw);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&clean) else {
        return ModJarMetadata::default();
    };
    let arr = val
        .as_array()
        .or_else(|| val.get("modList").and_then(|v| v.as_array()));
    let Some(list) = arr else {
        return ModJarMetadata::default();
    };
    let mut meta = ModJarMetadata::default();
    for item in list {
        if let Some(id) = item.get("modid").and_then(|v| v.as_str()) {
            let lower = id.trim().to_lowercase();
            if !lower.is_empty() && !meta.mod_ids.contains(&lower) {
                meta.mod_ids.push(lower);
            }
        }
        if meta.display_name.is_none() {
            meta.display_name = item.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
        }
        if meta.version.is_none() {
            meta.version = item
                .get("version")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }
    }
    meta
}

/// 文件名归一化：剥离后缀、加载器名、MC 版本号与语义版本段
pub fn normalize_mod_stem(file_name: &str) -> String {
    let mut s = file_name.trim().to_lowercase();
    for suffix in [".disabled", ".part", ".jar"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.to_string();
        }
    }

    let unified = s.replace(['_', '+', ' '], "-");
    let mut kept = Vec::new();
    for seg in unified.split('-').filter(|t| !t.is_empty()) {
        if is_version_or_loader_segment(seg) {
            break;
        }
        kept.push(seg);
    }

    if kept.is_empty() {
        unified.trim_matches('-').to_string()
    } else {
        kept.join("-")
    }
}

fn is_version_or_loader_segment(seg: &str) -> bool {
    if matches!(
        seg,
        "fabric" | "forge" | "neoforge" | "quilt" | "mc" | "release" | "beta" | "alpha" | "build"
    ) {
        return true;
    }
    if let Some(first) = seg.chars().next() {
        if first.is_ascii_digit() {
            return true;
        }
        if first == 'v' && seg.len() > 1 && seg.chars().nth(1).is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
        if seg.starts_with("mc")
            && seg.len() > 2
            && seg.chars().nth(2).is_some_and(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

fn canonical_file_key(file_name: &str) -> String {
    let lower = file_name.trim().to_lowercase();
    lower
        .strip_suffix(".disabled")
        .unwrap_or(&lower)
        .to_string()
}

pub fn compute_file_sha1(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn load_manifest(mods_dir: &Path) -> HashMap<String, InstalledModRecord> {
    let path = mods_dir.join(MANIFEST_FILE_NAME);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    serde_json::from_str::<HashMap<String, InstalledModRecord>>(&text).unwrap_or_default()
}

fn save_manifest(mods_dir: &Path, map: &HashMap<String, InstalledModRecord>) -> Result<()> {
    let path = mods_dir.join(MANIFEST_FILE_NAME);
    let json = serde_json::to_string_pretty(map)?;
    std::fs::write(path, json)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_test_jar(path: &Path, entry_name: &str, content: &str) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        writer.start_file(entry_name, opts).unwrap();
        writer.write_all(content.as_bytes()).unwrap();
        writer.finish().unwrap();
    }

    #[test]
    fn test_extract_fabric_forge_neoforge_metadata() {
        let dir = std::env::temp_dir().join(format!("vespera_dedup_meta_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let fabric_jar = dir.join("sodium-fabric-0.5.11+mc1.20.1.jar");
        write_test_jar(
            &fabric_jar,
            "fabric.mod.json",
            r#"{
                // 注释兼容
                "id": "sodium",
                "name": "Sodium",
                "version": "0.5.11",
                "provides": ["indium", "fabric-renderer-api-v1"]
            }"#,
        );
        let meta_f = extract_jar_metadata(&fabric_jar);
        assert_eq!(meta_f.mod_ids, vec!["sodium"]);
        assert_eq!(meta_f.provides, vec!["indium"]);
        assert_eq!(meta_f.all_canonical_ids(), vec!["sodium", "indium"]);

        let forge_jar = dir.join("create-1.20.1-0.5.1.f.jar");
        write_test_jar(
            &forge_jar,
            "META-INF/mods.toml",
            r#"
modLoader="javafml"
[[mods]]
modId="create"
version="0.5.1.f"
displayName="Create"
[[dependencies.create]]
modId="flywheel"
"#,
        );
        let meta_fg = extract_jar_metadata(&forge_jar);
        assert_eq!(meta_fg.mod_ids, vec!["create"]);
        assert_eq!(meta_fg.display_name.as_deref(), Some("Create"));

        let neo_jar = dir.join("jei-1.21.1-neoforge-19.21.jar");
        write_test_jar(
            &neo_jar,
            "META-INF/neoforge.mods.toml",
            r#"
[[mods]]
modId = 'jei'
displayName = 'Just Enough Items'
version = '19.21'
"#,
        );
        let meta_nf = extract_jar_metadata(&neo_jar);
        assert_eq!(meta_nf.mod_ids, vec!["jei"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_dedup_same_mod_id_and_mutually_exclusive() {
        let dir = std::env::temp_dir().join(format!("vespera_dedup_commit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let existing_sodium = dir.join("sodium-fabric-0.5.8+mc1.20.1.jar");
        write_test_jar(
            &existing_sodium,
            "fabric.mod.json",
            r#"{"id":"sodium","version":"0.5.8"}"#,
        );

        let mut idx = ModDedupIndex::load(&dir);

        // 1. 不同版本但同 mod_id 的临时包应被拦截并删除 .part
        let incoming_sodium = dir.join(".vespera_tmp_sodium-0.5.11.part");
        write_test_jar(
            &incoming_sodium,
            "fabric.mod.json",
            r#"{"id":"sodium","version":"0.5.11"}"#,
        );
        match idx
            .verify_and_commit_jar(
                &incoming_sodium,
                "sodium-fabric-0.5.11+mc1.20.1.jar",
                Some("modrinth"),
                Some("AANobbMI"),
                Some("sodium"),
            )
            .unwrap()
        {
            CommitJarResult::SkippedDuplicate(m) => {
                assert_eq!(m.reason, DuplicateReason::SameModId("sodium".to_string()));
                assert!(!incoming_sodium.exists());
            }
            CommitJarResult::Installed(_) => panic!("应拦截同 mod_id 重复 Mod"),
        }

        // 2. 与 sodium 互斥的 embeddium 在下载前即可被拦截
        let emb_dup = idx.check_before_download(&ModInstallCandidate {
            file_name: "embeddium-0.3.31+mc1.20.1.jar",
            sha1: None,
            platform: Some("modrinth"),
            project_id: Some("sk9rgfiA"),
            slug: Some("embeddium"),
        });
        assert!(matches!(
            emb_dup.map(|d| d.reason),
            Some(DuplicateReason::MutuallyExclusive { .. })
        ));

        // 3. 落盘前也拦截互斥 mod_id
        let incoming_emb = dir.join(".vespera_tmp_emb.part");
        write_test_jar(
            &incoming_emb,
            "META-INF/mods.toml",
            "[[mods]]\nmodId=\"embeddium\"\n",
        );
        match idx
            .verify_and_commit_jar(&incoming_emb, "custom-renderer.jar", None, None, None)
            .unwrap()
        {
            CommitJarResult::SkippedDuplicate(m) => {
                assert!(matches!(m.reason, DuplicateReason::MutuallyExclusive { .. }));
                assert!(!incoming_emb.exists());
            }
            CommitJarResult::Installed(_) => panic!("应拦截互斥渲染引擎"),
        }

        // 4. 正常不冲突的新 Mod 可成功提交
        let incoming_lithium = dir.join(".vespera_tmp_lithium.part");
        write_test_jar(
            &incoming_lithium,
            "fabric.mod.json",
            r#"{"id":"lithium","version":"0.11.2"}"#,
        );
        match idx
            .verify_and_commit_jar(
                &incoming_lithium,
                "lithium-fabric-0.11.2.jar",
                Some("modrinth"),
                Some("gvQqBUqZ"),
                Some("lithium"),
            )
            .unwrap()
        {
            CommitJarResult::Installed(p) => assert!(p.is_file()),
            CommitJarResult::SkippedDuplicate(_) => panic!("不冲突 Mod 应成功安装"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_scan_local_duplicates() {
        let dir = std::env::temp_dir().join(format!("vespera_dedup_scan_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        write_test_jar(
            &dir.join("appleskin-1.0.jar"),
            "fabric.mod.json",
            r#"{"id":"appleskin","version":"1.0"}"#,
        );
        write_test_jar(
            &dir.join("appleskin-2.0.jar"),
            "fabric.mod.json",
            r#"{"id":"appleskin","version":"2.0"}"#,
        );
        write_test_jar(
            &dir.join("sodium-1.0.jar"),
            "fabric.mod.json",
            r#"{"id":"sodium","version":"1.0"}"#,
        );
        write_test_jar(
            &dir.join("embeddium-1.0.jar"),
            "META-INF/mods.toml",
            "[[mods]]\nmodId=\"embeddium\"\n",
        );

        let groups = scan_local_duplicates(&dir);
        assert!(groups.iter().any(|g| g.mod_id == "appleskin" && g.files.len() == 2));
        assert!(groups.iter().any(|g| g.is_mutually_exclusive && g.files.len() == 2));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_normalize_mod_stem() {
        assert_eq!(
            normalize_mod_stem("sodium-fabric-0.5.11+mc1.20.1.jar"),
            "sodium"
        );
        assert_eq!(
            normalize_mod_stem("farmers-delight-1.20.1-1.2.4.jar.disabled"),
            "farmers-delight"
        );
        assert_eq!(
            normalize_mod_stem("ImmediatelyFast-Fabric-1.2.18+1.20.4.jar"),
            "immediatelyfast"
        );
    }
}

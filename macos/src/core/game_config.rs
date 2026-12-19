use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::Config;

/// 配置文件格式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    OptionsTxt,
    Properties,
    Toml,
    Json,
}

impl ConfigFormat {
    pub fn display_tag(self) -> &'static str {
        match self {
            ConfigFormat::OptionsTxt => "options",
            ConfigFormat::Properties => "prop/cfg",
            ConfigFormat::Toml => "TOML",
            ConfigFormat::Json => "JSON",
        }
    }
}

/// 配置文件元信息
#[derive(Debug, Clone)]
pub struct ConfigFileInfo {
    pub path: PathBuf,
    pub rel_path: String,
    pub file_name: String,
    pub file_stem: String,
    pub is_vanilla: bool,
    pub format: ConfigFormat,
}

/// 解析后的强类型配置值
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

impl ConfigValue {
    pub fn to_plain_string(&self) -> String {
        match self {
            ConfigValue::Bool(b) => b.to_string(),
            ConfigValue::Int(i) => i.to_string(),
            ConfigValue::Float(f) => {
                let s = format!("{f:.4}");
                let trimmed = s.trim_end_matches('0').trim_end_matches('.');
                if trimmed.contains('.') {
                    trimmed.to_string()
                } else {
                    format!("{trimmed}.0")
                }
            }
            ConfigValue::Text(s) => s.clone(),
        }
    }
}

/// 单条配置项
#[derive(Debug, Clone)]
pub struct ConfigEntry {
    pub section: String,
    pub key: String,
    pub full_key: String,
    pub value: ConfigValue,
    pub comment: Option<String>,
    pub line_index: Option<usize>,
    pub quoted: bool,
}

/// 已加载的配置文件状态
#[derive(Debug, Clone)]
pub struct ParsedConfig {
    pub info: ConfigFileInfo,
    pub raw_lines: Vec<String>,
    pub raw_json: Option<serde_json::Value>,
    pub entries: Vec<ConfigEntry>,
    pub dirty: bool,
}

/// 控件渲染提示
#[derive(Debug, Clone, Copy)]
pub enum SchemaWidget {
    Default,
    IntSlider(i64, i64),
    FloatSlider(f64, f64),
    Enum(&'static [(&'static str, &'static str)]),
}

/// 内置常用配置项中文词典条目
#[derive(Debug, Clone, Copy)]
pub struct SchemaHint {
    pub group: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    pub widget: SchemaWidget,
}

/// DeepSeek AI 翻译结果
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConfigTranslation {
    pub label: String,
    pub desc: String,
}

/// 配置项翻译磁盘缓存
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConfigTranslateCache {
    pub map: HashMap<String, ConfigTranslation>,
}

impl ConfigTranslateCache {
    pub fn make_key(file_stem: &str, full_key: &str) -> String {
        format!("{}:{full_key}", file_stem.to_lowercase())
    }

    pub fn load() -> Self {
        let path = Config::config_translate_cache_path();
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(cache) = serde_json::from_str::<Self>(&content) {
                return cache;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Config::config_translate_cache_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn clear_disk() {
        let path = Config::config_translate_cache_path();
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// 扫描当前实例运行目录下的 `options.txt` 与 `config/`（深度 <= 2）
pub fn scan_instance_configs(run_dir: &Path) -> Vec<ConfigFileInfo> {
    let mut out = Vec::new();
    let options_path = run_dir.join("options.txt");
    if options_path.is_file() {
        out.push(ConfigFileInfo {
            path: options_path,
            rel_path: "options.txt".to_string(),
            file_name: "options.txt".to_string(),
            file_stem: "options".to_string(),
            is_vanilla: true,
            format: ConfigFormat::OptionsTxt,
        });
    }

    let config_dir = run_dir.join("config");
    if config_dir.is_dir() {
        let mut mod_files = Vec::new();
        scan_config_dir_recursive(&config_dir, &config_dir, 0, &mut mod_files);
        mod_files.sort_by_key(|a| a.rel_path.to_lowercase());
        out.extend(mod_files);
    }

    out
}

fn scan_config_dir_recursive(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<ConfigFileInfo>,
) {
    if depth > 2 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.ends_with(".bak") {
            continue;
        }
        if path.is_dir() {
            scan_config_dir_recursive(root, &path, depth + 1, out);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let Some(format) = (match ext.as_str() {
            "json" | "json5" => Some(ConfigFormat::Json),
            "toml" => Some(ConfigFormat::Toml),
            "properties" | "cfg" => Some(ConfigFormat::Properties),
            _ => None,
        }) else {
            continue;
        };
        let rel = path
            .strip_prefix(root)
            .map(|p| format!("config/{}", p.to_string_lossy()))
            .unwrap_or_else(|_| name.clone());
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&name)
            .to_string();
        out.push(ConfigFileInfo {
            path,
            rel_path: rel,
            file_name: name,
            file_stem: stem,
            is_vanilla: false,
            format,
        });
    }
}

fn infer_scalar_value(raw: &str) -> (ConfigValue, bool) {
    let trimmed = raw.trim();
    let quoted = (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2);
    let inner = if quoted {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };

    if !quoted {
        if inner.eq_ignore_ascii_case("true") {
            return (ConfigValue::Bool(true), false);
        }
        if inner.eq_ignore_ascii_case("false") {
            return (ConfigValue::Bool(false), false);
        }
        if let Ok(i) = inner.parse::<i64>() {
            return (ConfigValue::Int(i), false);
        }
        if inner.contains('.') {
            if let Ok(f) = inner.parse::<f64>() {
                if f.is_finite() {
                    return (ConfigValue::Float(f), false);
                }
            }
        }
    }

    (ConfigValue::Text(inner.to_string()), quoted)
}

/// 加载并解析指定配置文件
pub fn load_config_file(info: &ConfigFileInfo) -> Result<ParsedConfig> {
    let content = std::fs::read_to_string(&info.path)
        .with_context(|| format!("读取配置文件失败: {}", info.path.display()))?;
    let raw_lines: Vec<String> = content.lines().map(ToString::to_string).collect();

    match info.format {
        ConfigFormat::OptionsTxt => {
            let mut entries = Vec::new();
            for (idx, line) in raw_lines.iter().enumerate() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim().to_string();
                    if key.is_empty() {
                        continue;
                    }
                    let (value, quoted) = infer_scalar_value(v);
                    entries.push(ConfigEntry {
                        section: String::new(),
                        key: key.clone(),
                        full_key: key,
                        value,
                        comment: None,
                        line_index: Some(idx),
                        quoted,
                    });
                }
            }
            Ok(ParsedConfig {
                info: info.clone(),
                raw_lines,
                raw_json: None,
                entries,
                dirty: false,
            })
        }
        ConfigFormat::Properties => {
            let mut entries = Vec::new();
            let mut pending_comments: Vec<String> = Vec::new();
            let mut section = String::new();

            for (idx, line) in raw_lines.iter().enumerate() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    pending_comments.clear();
                    continue;
                }
                if let Some(c) = trimmed.strip_prefix('#').or_else(|| trimmed.strip_prefix('!')) {
                    let clean = c.trim();
                    if !clean.is_empty() {
                        pending_comments.push(clean.to_string());
                    }
                    continue;
                }
                // 支持 Forge .cfg 中的 `section {` 分段语法
                if trimmed.ends_with('{') && !trimmed.contains('=') {
                    let sec_name = trimmed.trim_end_matches('{').trim();
                    if !sec_name.is_empty() {
                        section = sec_name.to_string();
                    }
                    pending_comments.clear();
                    continue;
                }
                if trimmed == "}" {
                    section.clear();
                    pending_comments.clear();
                    continue;
                }

                let split = line
                    .split_once('=')
                    .or_else(|| line.split_once(':'));
                if let Some((k, v)) = split {
                    let key = k.trim().to_string();
                    if key.is_empty() {
                        pending_comments.clear();
                        continue;
                    }
                    let full_key = if section.is_empty() {
                        key.clone()
                    } else {
                        format!("{section}.{key}")
                    };
                    let (value, quoted) = infer_scalar_value(v);
                    let comment = if pending_comments.is_empty() {
                        None
                    } else {
                        Some(pending_comments.join(" "))
                    };
                    pending_comments.clear();
                    entries.push(ConfigEntry {
                        section: section.clone(),
                        key,
                        full_key,
                        value,
                        comment,
                        line_index: Some(idx),
                        quoted,
                    });
                } else {
                    pending_comments.clear();
                }
            }

            Ok(ParsedConfig {
                info: info.clone(),
                raw_lines,
                raw_json: None,
                entries,
                dirty: false,
            })
        }
        ConfigFormat::Toml => {
            let mut entries = Vec::new();
            let mut pending_comments: Vec<String> = Vec::new();
            let mut section = String::new();
            let mut bracket_depth: i32 = 0;

            for (idx, line) in raw_lines.iter().enumerate() {
                let trimmed = line.trim();
                if bracket_depth > 0 {
                    bracket_depth += count_unquoted_brackets(trimmed);
                    if bracket_depth < 0 {
                        bracket_depth = 0;
                    }
                    continue;
                }
                if trimmed.is_empty() {
                    pending_comments.clear();
                    continue;
                }
                if let Some(c) = trimmed.strip_prefix('#') {
                    let clean = c.trim();
                    if !clean.is_empty() {
                        pending_comments.push(clean.to_string());
                    }
                    continue;
                }
                if trimmed.starts_with('[') && trimmed.ends_with(']') && !trimmed.starts_with("[[")
                {
                    section = trimmed[1..trimmed.len() - 1].trim().to_string();
                    pending_comments.clear();
                    continue;
                }

                if let Some((k, raw_v)) = line.split_once('=') {
                    let key = k.trim().trim_matches('"').trim_matches('\'').to_string();
                    if key.is_empty() {
                        pending_comments.clear();
                        continue;
                    }
                    let (val_part, inline_comment) = split_toml_inline_comment(raw_v);
                    let delta = count_unquoted_brackets(val_part);
                    if delta > 0 {
                        bracket_depth = delta;
                        pending_comments.clear();
                        continue;
                    }
                    let val_trimmed = val_part.trim();
                    if val_trimmed.starts_with('[') || val_trimmed.starts_with('{') {
                        // 单行数组/内联表保留原格式不展平，避免破坏结构
                        pending_comments.clear();
                        continue;
                    }

                    let (value, quoted) = infer_scalar_value(val_trimmed);
                    let full_key = if section.is_empty() {
                        key.clone()
                    } else {
                        format!("{section}.{key}")
                    };
                    let mut all_comments = pending_comments.clone();
                    if let Some(ic) = inline_comment {
                        if !ic.is_empty() {
                            all_comments.push(ic);
                        }
                    }
                    let comment = if all_comments.is_empty() {
                        None
                    } else {
                        Some(all_comments.join(" "))
                    };
                    pending_comments.clear();

                    entries.push(ConfigEntry {
                        section: section.clone(),
                        key,
                        full_key,
                        value,
                        comment,
                        line_index: Some(idx),
                        quoted,
                    });
                } else {
                    pending_comments.clear();
                }
            }

            Ok(ParsedConfig {
                info: info.clone(),
                raw_lines,
                raw_json: None,
                entries,
                dirty: false,
            })
        }
        ConfigFormat::Json => {
            let cleaned = strip_json5(&content);
            let root: serde_json::Value = serde_json::from_str(&cleaned)
                .with_context(|| format!("解析 JSON 配置文件失败: {}", info.file_name))?;
            let mut entries = Vec::new();
            flatten_json_entries("", "", &root, &mut entries);
            Ok(ParsedConfig {
                info: info.clone(),
                raw_lines,
                raw_json: Some(root),
                entries,
                dirty: false,
            })
        }
    }
}

fn flatten_json_entries(
    section: &str,
    prefix: &str,
    val: &serde_json::Value,
    out: &mut Vec<ConfigEntry>,
) {
    if let serde_json::Value::Object(map) = val {
        for (k, v) in map {
            let full_key = if prefix.is_empty() {
                k.clone()
            } else {
                format!("{prefix}.{k}")
            };
            match v {
                serde_json::Value::Object(_) => {
                    flatten_json_entries(&full_key, &full_key, v, out);
                }
                serde_json::Value::Bool(b) => {
                    out.push(ConfigEntry {
                        section: section.to_string(),
                        key: k.clone(),
                        full_key,
                        value: ConfigValue::Bool(*b),
                        comment: None,
                        line_index: None,
                        quoted: false,
                    });
                }
                serde_json::Value::Number(n) => {
                    let cv = if let Some(i) = n.as_i64() {
                        ConfigValue::Int(i)
                    } else if let Some(f) = n.as_f64() {
                        ConfigValue::Float(f)
                    } else {
                        ConfigValue::Text(n.to_string())
                    };
                    out.push(ConfigEntry {
                        section: section.to_string(),
                        key: k.clone(),
                        full_key,
                        value: cv,
                        comment: None,
                        line_index: None,
                        quoted: false,
                    });
                }
                serde_json::Value::String(s) => {
                    out.push(ConfigEntry {
                        section: section.to_string(),
                        key: k.clone(),
                        full_key,
                        value: ConfigValue::Text(s.clone()),
                        comment: None,
                        line_index: None,
                        quoted: true,
                    });
                }
                _ => {}
            }
        }
    }
}

fn split_toml_inline_comment(s: &str) -> (&str, Option<String>) {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => {
                let before = &s[..idx];
                let comment = s[idx + 1..].trim().to_string();
                return (before, Some(comment));
            }
            _ => {}
        }
    }
    (s, None)
}

fn count_unquoted_brackets(s: &str) -> i32 {
    let (code, _) = split_toml_inline_comment(s);
    let mut depth = 0i32;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in code.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '"' => in_double = true,
            '\'' => in_single = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// 剥离 JSON5 的 `//`、`/* */` 注释与尾逗号，确保标准 `serde_json` 可解析
pub fn strip_json5(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut no_comments = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;

    while i < chars.len() {
        let c = chars[i];
        if in_str {
            no_comments.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            no_comments.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                if chars[i] == '\n' {
                    no_comments.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        no_comments.push(c);
        i += 1;
    }

    // 移除对象/数组闭合前的尾逗号
    let chars2: Vec<char> = no_comments.chars().collect();
    let mut out = String::with_capacity(no_comments.len());
    let mut in_str2 = false;
    let mut esc2 = false;
    for idx in 0..chars2.len() {
        let c = chars2[idx];
        if in_str2 {
            out.push(c);
            if esc2 {
                esc2 = false;
            } else if c == '\\' {
                esc2 = true;
            } else if c == '"' {
                in_str2 = false;
            }
            continue;
        }
        if c == '"' {
            in_str2 = true;
            out.push(c);
            continue;
        }
        if c == ',' {
            let mut look = idx + 1;
            while look < chars2.len() && chars2[look].is_whitespace() {
                look += 1;
            }
            if look < chars2.len() && (chars2[look] == '}' || chars2[look] == ']') {
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn backup_path_for(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.bak", path.display()))
}

pub fn has_config_backup(path: &Path) -> bool {
    backup_path_for(path).is_file()
}

pub fn restore_config_backup(path: &Path) -> Result<()> {
    let bak = backup_path_for(path);
    if !bak.is_file() {
        bail!("未找到备份文件 (.bak)");
    }
    std::fs::copy(&bak, path).with_context(|| format!("还原配置失败: {}", path.display()))?;
    Ok(())
}

/// 将修改后的配置写回磁盘（首次写入自动创建 `.bak` 备份，保留原有注释与未编辑结构）
pub fn save_config_file(cfg: &ParsedConfig) -> Result<()> {
    let path = &cfg.info.path;
    let bak = backup_path_for(path);
    if !bak.exists() && path.is_file() {
        std::fs::copy(path, &bak)?;
    }

    match cfg.info.format {
        ConfigFormat::Json => {
            let mut root = cfg
                .raw_json
                .clone()
                .ok_or_else(|| anyhow::anyhow!("缺少 JSON 根结构"))?;
            for entry in &cfg.entries {
                update_json_by_path(&mut root, &entry.full_key, &entry.value);
            }
            let text = serde_json::to_string_pretty(&root)?;
            std::fs::write(path, format!("{text}\n"))?;
        }
        ConfigFormat::OptionsTxt | ConfigFormat::Properties | ConfigFormat::Toml => {
            let mut lines = cfg.raw_lines.clone();
            for entry in &cfg.entries {
                let Some(idx) = entry.line_index else {
                    continue;
                };
                if idx >= lines.len() {
                    continue;
                }
                let old_line = &lines[idx];
                lines[idx] = match cfg.info.format {
                    ConfigFormat::OptionsTxt => {
                        format!("{}:{}", entry.key, entry.value.to_plain_string())
                    }
                    ConfigFormat::Properties => {
                        let sep = if old_line.contains('=') { '=' } else { ':' };
                        if let Some((lhs, _)) = old_line.split_once(sep) {
                            format!("{lhs}{sep}{}", entry.value.to_plain_string())
                        } else {
                            format!("{}{sep}{}", entry.key, entry.value.to_plain_string())
                        }
                    }
                    ConfigFormat::Toml => {
                        if let Some((lhs, rhs)) = old_line.split_once('=') {
                            let (_, inline_comment) = split_toml_inline_comment(rhs);
                            let formatted_val = match &entry.value {
                                ConfigValue::Text(s) => {
                                    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
                                    format!("\"{escaped}\"")
                                }
                                other => {
                                    if entry.quoted {
                                        format!("\"{}\"", other.to_plain_string())
                                    } else {
                                        other.to_plain_string()
                                    }
                                }
                            };
                            if let Some(ic) = inline_comment {
                                if ic.is_empty() {
                                    format!("{lhs}= {formatted_val} #")
                                } else {
                                    format!("{lhs}= {formatted_val} # {ic}")
                                }
                            } else {
                                format!("{lhs}= {formatted_val}")
                            }
                        } else {
                            old_line.clone()
                        }
                    }
                    ConfigFormat::Json => unreachable!(),
                };
            }
            let mut out = lines.join("\n");
            if !out.is_empty() {
                out.push('\n');
            }
            std::fs::write(path, out)?;
        }
    }

    Ok(())
}

fn update_json_by_path(root: &mut serde_json::Value, full_key: &str, value: &ConfigValue) {
    let parts: Vec<&str> = full_key.split('.').collect();
    let mut cur = root;
    for (idx, part) in parts.iter().enumerate() {
        if idx + 1 == parts.len() {
            if let serde_json::Value::Object(map) = cur {
                let json_val = match value {
                    ConfigValue::Bool(b) => serde_json::Value::Bool(*b),
                    ConfigValue::Int(i) => serde_json::json!(*i),
                    ConfigValue::Float(f) => serde_json::json!(*f),
                    ConfigValue::Text(s) => serde_json::Value::String(s.clone()),
                };
                map.insert((*part).to_string(), json_val);
            }
            return;
        }
        let Some(next) = cur.as_object_mut().and_then(|m| m.get_mut(*part)) else {
            return;
        };
        cur = next;
    }
}

// ==================== 原版与常用模组内置中文词典 ====================

const GRAPHICS_MODES: &[(&str, &str)] = &[
    ("0", "流畅 (Fast)"),
    ("1", "高品质 (Fancy)"),
    ("2", "极佳! (Fabulous)"),
];

const CLOUDS_MODES: &[(&str, &str)] = &[
    ("false", "关闭"),
    ("\"fast\"", "流畅 (Fast)"),
    ("true", "高品质 (Fancy)"),
];

const PARTICLES_MODES: &[(&str, &str)] = &[
    ("0", "全部粒子"),
    ("1", "少量粒子"),
    ("2", "最少粒子"),
];

const ATTACK_INDICATORS: &[(&str, &str)] = &[
    ("0", "关闭"),
    ("1", "准星下方"),
    ("2", "快捷栏旁"),
];

const CHAT_VISIBILITY: &[(&str, &str)] = &[
    ("0", "显示聊天"),
    ("1", "仅系统指令"),
    ("2", "完全隐藏"),
];

const NARRATOR_MODES: &[(&str, &str)] = &[
    ("0", "关闭"),
    ("1", "朗读全部"),
    ("2", "仅朗读聊天"),
    ("3", "仅朗读系统"),
];

const SODIUM_QUALITY: &[(&str, &str)] = &[
    ("DEFAULT", "遵循原版"),
    ("FAST", "流畅优先"),
    ("FANCY", "高品质"),
];

/// 查询原版 `options.txt` 与常用性能优化/基础模组的中文配置词典
pub fn lookup_schema(file_name: &str, full_key: &str) -> Option<SchemaHint> {
    let fname = file_name.to_lowercase();
    let leaf = full_key.rsplit('.').next().unwrap_or(full_key);

    if fname == "options.txt" {
        return match full_key {
            "renderDistance" => Some(SchemaHint {
                group: "视距与性能",
                label: "渲染距离 (区块)",
                desc: "可视区块半径，数值越小帧率越高（推荐 6~12）",
                widget: SchemaWidget::IntSlider(2, 32),
            }),
            "simulationDistance" => Some(SchemaHint {
                group: "视距与性能",
                label: "模拟距离 (区块)",
                desc: "实体与红石实际演算的区块范围（推荐 5~10）",
                widget: SchemaWidget::IntSlider(5, 32),
            }),
            "maxFps" => Some(SchemaHint {
                group: "视距与性能",
                label: "最大帧率限制",
                desc: "设为 260 即为无限制；锁帧可降低笔记本发热",
                widget: SchemaWidget::IntSlider(10, 260),
            }),
            "entityDistanceScaling" => Some(SchemaHint {
                group: "视距与性能",
                label: "实体渲染距离倍率",
                desc: "生物与掉落物的可见距离缩放（0.5 ~ 5.0）",
                widget: SchemaWidget::FloatSlider(0.5, 5.0),
            }),
            "biomeBlendRadius" => Some(SchemaHint {
                group: "画质与渲染",
                label: "生物群系过渡半径",
                desc: "草地与树叶颜色渐变范围，0 性能最佳",
                widget: SchemaWidget::IntSlider(0, 7),
            }),
            "mipmapLevels" => Some(SchemaHint {
                group: "画质与渲染",
                label: "Mipmap 多级纹理",
                desc: "远景纹理平滑等级，关闭 (0) 可轻微省显存",
                widget: SchemaWidget::IntSlider(0, 4),
            }),
            "graphicsMode" => Some(SchemaHint {
                group: "画质与渲染",
                label: "图像品质",
                desc: "控制透明树叶、天气与高级后处理效果",
                widget: SchemaWidget::Enum(GRAPHICS_MODES),
            }),
            "renderClouds" => Some(SchemaHint {
                group: "画质与渲染",
                label: "云层渲染",
                desc: "控制天空云朵的绘制方式或完全关闭",
                widget: SchemaWidget::Enum(CLOUDS_MODES),
            }),
            "particles" => Some(SchemaHint {
                group: "画质与渲染",
                label: "粒子效果密度",
                desc: "火把、水花与药水粒子显示量",
                widget: SchemaWidget::Enum(PARTICLES_MODES),
            }),
            "ao" => Some(SchemaHint {
                group: "画质与渲染",
                label: "平滑光照 (环境光遮蔽)",
                desc: "方块角落阴影过渡，开启更立体",
                widget: SchemaWidget::Default,
            }),
            "enableVsync" => Some(SchemaHint {
                group: "视距与性能",
                label: "垂直同步 (VSync)",
                desc: "锁定帧率与屏幕刷新率一致，关闭可减少输入延迟",
                widget: SchemaWidget::Default,
            }),
            "fullscreen" => Some(SchemaHint {
                group: "画质与渲染",
                label: "全屏模式",
                desc: "启动后是否默认全屏显示",
                widget: SchemaWidget::Default,
            }),
            "entityShadows" => Some(SchemaHint {
                group: "画质与渲染",
                label: "实体脚底阴影",
                desc: "关闭可略微提升生物密集场景帧率",
                widget: SchemaWidget::Default,
            }),
            "fov" => Some(SchemaHint {
                group: "画质与渲染",
                label: "视场角 (FOV)",
                desc: "0.0 对应 70 度默认视角，1.0 对应 Quake Pro 广角",
                widget: SchemaWidget::FloatSlider(-0.5, 1.5),
            }),
            "gamma" => Some(SchemaHint {
                group: "画质与渲染",
                label: "画面亮度 (Gamma)",
                desc: "暗处细节亮度，标准范围 0.0（昏暗）~ 1.0（明亮）",
                widget: SchemaWidget::FloatSlider(0.0, 2.0),
            }),
            "guiScale" => Some(SchemaHint {
                group: "界面与聊天",
                label: "界面尺寸 (GUI Scale)",
                desc: "0 为自动适配；1~4 为固定缩放倍率",
                widget: SchemaWidget::IntSlider(0, 6),
            }),
            "viewBobbing" | "bobView" => Some(SchemaHint {
                group: "操控与辅助",
                label: "行走视角摇晃",
                desc: "移动时手部与镜头轻微起伏",
                widget: SchemaWidget::Default,
            }),
            "autoJump" => Some(SchemaHint {
                group: "操控与辅助",
                label: "自动跳跃",
                desc: "靠近 1 格高方块时自动跳上（推荐关闭）",
                widget: SchemaWidget::Default,
            }),
            "rawMouseInput" => Some(SchemaHint {
                group: "操控与辅助",
                label: "原始鼠标输入",
                desc: "绕过系统加速直接读取鼠标位移",
                widget: SchemaWidget::Default,
            }),
            "mouseSensitivity" => Some(SchemaHint {
                group: "操控与辅助",
                label: "鼠标灵敏度",
                desc: "0.5 为原版默认 100% 灵敏度",
                widget: SchemaWidget::FloatSlider(0.0, 1.5),
            }),
            "invertYMouse" => Some(SchemaHint {
                group: "操控与辅助",
                label: "反转鼠标 Y 轴",
                desc: "开启后上下视角移动方向反转",
                widget: SchemaWidget::Default,
            }),
            "toggleCrouch" => Some(SchemaHint {
                group: "操控与辅助",
                label: "潜行键切换模式",
                desc: "开启后按一次 Shift 保持潜行，无需长按",
                widget: SchemaWidget::Default,
            }),
            "toggleSprint" => Some(SchemaHint {
                group: "操控与辅助",
                label: "疾跑键切换模式",
                desc: "开启后按一次疾跑键持续冲刺",
                widget: SchemaWidget::Default,
            }),
            "attackIndicator" => Some(SchemaHint {
                group: "界面与聊天",
                label: "攻击冷却指示器",
                desc: "显示 1.9+ 武器攻击蓄力条的位置",
                widget: SchemaWidget::Enum(ATTACK_INDICATORS),
            }),
            "showSubtitles" => Some(SchemaHint {
                group: "音频与字幕",
                label: "显示声音字幕",
                desc: "在右下角显示附近生物和环境音效方向提示",
                widget: SchemaWidget::Default,
            }),
            "darkMojangStudiosBackground" => Some(SchemaHint {
                group: "界面与聊天",
                label: "深色启动加载背景",
                desc: "将进入游戏时的红底白字换成护眼纯黑底色",
                widget: SchemaWidget::Default,
            }),
            "chatVisibility" => Some(SchemaHint {
                group: "界面与聊天",
                label: "聊天框显示状态",
                desc: "控制多人或单人游戏内的聊天消息显示",
                widget: SchemaWidget::Enum(CHAT_VISIBILITY),
            }),
            "chatOpacity" => Some(SchemaHint {
                group: "界面与聊天",
                label: "聊天文本透明度",
                desc: "1.0 为完全不透明",
                widget: SchemaWidget::FloatSlider(0.1, 1.0),
            }),
            "chatScale" => Some(SchemaHint {
                group: "界面与聊天",
                label: "聊天字体缩放",
                desc: "调整左下角聊天区域文字大小",
                widget: SchemaWidget::FloatSlider(0.2, 1.0),
            }),
            "narrator" => Some(SchemaHint {
                group: "界面与聊天",
                label: "系统旁白播报",
                desc: "是否开启屏幕文字语音朗读",
                widget: SchemaWidget::Enum(NARRATOR_MODES),
            }),
            "lang" => Some(SchemaHint {
                group: "界面与聊天",
                label: "游戏语言代码",
                desc: "简体中文为 zh_cn，繁体为 zh_tw，英文为 en_us",
                widget: SchemaWidget::Default,
            }),
            "soundCategory_master" => Some(SchemaHint {
                group: "音频与字幕",
                label: "主音量",
                desc: "全局总音量倍率 (0.0 ~ 1.0)",
                widget: SchemaWidget::FloatSlider(0.0, 1.0),
            }),
            "soundCategory_music" => Some(SchemaHint {
                group: "音频与字幕",
                label: "背景音乐音量",
                desc: "游戏背景钢琴与环境配乐音量",
                widget: SchemaWidget::FloatSlider(0.0, 1.0),
            }),
            "soundCategory_hostile" => Some(SchemaHint {
                group: "音频与字幕",
                label: "敌对生物音量",
                desc: "僵尸、苦力怕与骷髅等怪物音效音量",
                widget: SchemaWidget::FloatSlider(0.0, 1.0),
            }),
            "soundCategory_player" => Some(SchemaHint {
                group: "音频与字幕",
                label: "玩家音效音量",
                desc: "脚步、挖掘与受击等玩家动作音效",
                widget: SchemaWidget::FloatSlider(0.0, 1.0),
            }),
            "soundCategory_block" => Some(SchemaHint {
                group: "音频与字幕",
                label: "方块音效音量",
                desc: "活塞、箱子与流水等方块声音",
                widget: SchemaWidget::FloatSlider(0.0, 1.0),
            }),
            "soundCategory_weather" => Some(SchemaHint {
                group: "音频与字幕",
                label: "天气音量",
                desc: "下雨与雷暴环境声",
                widget: SchemaWidget::FloatSlider(0.0, 1.0),
            }),
            "soundCategory_ambient" => Some(SchemaHint {
                group: "音频与字幕",
                label: "环境氛围音量",
                desc: "洞穴与下界环境声效",
                widget: SchemaWidget::FloatSlider(0.0, 1.0),
            }),
            _ => None,
        };
    }

    // Sodium / Embeddium 常用配置
    if fname.contains("sodium") || fname.contains("embeddium") {
        return match leaf {
            "cloud_quality" => Some(SchemaHint {
                group: "画质设定",
                label: "云层渲染品质",
                desc: "Sodium/Embeddium 独立云层渲染画质选项",
                widget: SchemaWidget::Enum(SODIUM_QUALITY),
            }),
            "weather_quality" => Some(SchemaHint {
                group: "画质设定",
                label: "雨雪天气品质",
                desc: "控制雨雪粒子渲染细节与距离",
                widget: SchemaWidget::Enum(SODIUM_QUALITY),
            }),
            "leaves_quality" => Some(SchemaHint {
                group: "画质设定",
                label: "树叶透光品质",
                desc: "设为流畅可显著加快森林群系渲染",
                widget: SchemaWidget::Enum(SODIUM_QUALITY),
            }),
            "enable_vignette" => Some(SchemaHint {
                group: "画质设定",
                label: "屏幕边缘暗角",
                desc: "关闭后画面边缘更通透清晰",
                widget: SchemaWidget::Default,
            }),
            "use_fog_occlusion" => Some(SchemaHint {
                group: "渲染优化",
                label: "启用迷雾遮挡剔除",
                desc: "跳过被远景迷雾完全遮住的区块以提升帧率",
                widget: SchemaWidget::Default,
            }),
            "use_block_face_culling" => Some(SchemaHint {
                group: "渲染优化",
                label: "启用方块背面剔除",
                desc: "只绘制朝向玩家可见的方块表面（极大幅提升帧率）",
                widget: SchemaWidget::Default,
            }),
            "use_entity_culling" => Some(SchemaHint {
                group: "渲染优化",
                label: "启用实体视锥剔除",
                desc: "不渲染视野盲区与墙后不可见的生物",
                widget: SchemaWidget::Default,
            }),
            "chunk_builder_threads" => Some(SchemaHint {
                group: "渲染优化",
                label: "区块网格构建线程数",
                desc: "0 表示由 Sodium 自动匹配 CPU 核心数",
                widget: SchemaWidget::IntSlider(0, 16),
            }),
            "always_defer_chunk_updates" => Some(SchemaHint {
                group: "渲染优化",
                label: "异步延迟区块更新",
                desc: "防止放置或破坏方块时出现瞬间掉帧卡顿",
                widget: SchemaWidget::Default,
            }),
            "use_compact_vertex_format" => Some(SchemaHint {
                group: "渲染优化",
                label: "紧凑顶点显存格式",
                desc: "大幅降低显存占用并提升 Intel 核显渲染吞吐",
                widget: SchemaWidget::Default,
            }),
            _ => None,
        };
    }

    // Iris 光影设置
    if fname.starts_with("iris") {
        return match leaf {
            "shaderPack" => Some(SchemaHint {
                group: "光影核心",
                label: "当前光影包文件名",
                desc: "填写 shaderpacks 目录下的光影包完整文件名",
                widget: SchemaWidget::Default,
            }),
            "enableShaders" => Some(SchemaHint {
                group: "光影核心",
                label: "启用光影渲染",
                desc: "总开关，关闭则快速切回高性能无光影状态",
                widget: SchemaWidget::Default,
            }),
            "maxShadowRenderDistance" => Some(SchemaHint {
                group: "光影核心",
                label: "最大阴影渲染距离",
                desc: "限制阴影计算范围，可明显缓解光影掉帧",
                widget: SchemaWidget::IntSlider(4, 32),
            }),
            "allowUnknownShaders" => Some(SchemaHint {
                group: "光影核心",
                label: "允许加载未验证光影",
                desc: "兼容旧版或实验性光影包",
                widget: SchemaWidget::Default,
            }),
            "disableUpdateMessage" => Some(SchemaHint {
                group: "其他",
                label: "屏蔽更新提示",
                desc: "关闭进入游戏时的 Iris 更新横幅通知",
                widget: SchemaWidget::Default,
            }),
            _ => None,
        };
    }

    // ImmediatelyFast
    if fname.contains("immediatelyfast") {
        return match leaf {
            "font_atlas_resizing" => Some(SchemaHint {
                group: "图集与字体",
                label: "动态字体图集优化",
                desc: "加速中文等海量字形渲染并减少纹理切换",
                widget: SchemaWidget::Default,
            }),
            "map_atlas_generation" => Some(SchemaHint {
                group: "图集与字体",
                label: "地图纹理合批",
                desc: "展示框内有大量地图时大幅提升帧率",
                widget: SchemaWidget::Default,
            }),
            "hud_batching" => Some(SchemaHint {
                group: "渲染合批",
                label: "HUD 界面合批绘制",
                desc: "合并血条、经验条与物品栏的 DrawCall",
                widget: SchemaWidget::Default,
            }),
            "fast_text_lookup" => Some(SchemaHint {
                group: "图集与字体",
                label: "快速文本查表缓存",
                desc: "降低高频渲染文字 UI 时的 CPU 开销",
                widget: SchemaWidget::Default,
            }),
            "fast_buffer_upload" => Some(SchemaHint {
                group: "渲染合批",
                label: "快速 GPU 缓冲上传",
                desc: "优化 OpenGL 顶点上传路径",
                widget: SchemaWidget::Default,
            }),
            "experimental_screen_batching" => Some(SchemaHint {
                group: "实验性优化",
                label: "实验性屏幕菜单合批",
                desc: "减少背包与模组界面绘制延迟（极少数界面异常时可关闭）",
                widget: SchemaWidget::Default,
            }),
            "experimental_disable_error_checking" => Some(SchemaHint {
                group: "实验性优化",
                label: "跳过 GL 错误检查",
                desc: "减少驱动开销，提升部分老显卡帧率",
                widget: SchemaWidget::Default,
            }),
            _ => None,
        };
    }

    // EntityCulling
    if fname.contains("entityculling") {
        return match leaf {
            "tracingDistance" => Some(SchemaHint {
                group: "剔除策略",
                label: "实体光线追踪距离",
                desc: "检测生物是否被墙遮挡的最大半径（方块数）",
                widget: SchemaWidget::IntSlider(16, 256),
            }),
            "sleepDelay" => Some(SchemaHint {
                group: "剔除策略",
                label: "异步追踪线程休眠 (ms)",
                desc: "异步可见性检测线程的周期间隔",
                widget: SchemaWidget::IntSlider(1, 50),
            }),
            "hitboxLimit" => Some(SchemaHint {
                group: "剔除策略",
                label: "跳过剔除的碰撞箱上限",
                desc: "超大 Boss（如末影龙）超过此尺寸不参与遮挡剔除",
                widget: SchemaWidget::IntSlider(10, 200),
            }),
            "skipEntityCulling" => Some(SchemaHint {
                group: "剔除策略",
                label: "禁用普通实体遮挡剔除",
                desc: "开启后不再隐藏墙后生物",
                widget: SchemaWidget::Default,
            }),
            "skipBlockEntityCulling" => Some(SchemaHint {
                group: "剔除策略",
                label: "禁用方块实体剔除",
                desc: "开启后不再隐藏墙后箱子、告示牌与漏斗",
                widget: SchemaWidget::Default,
            }),
            "tickCulling" => Some(SchemaHint {
                group: "剔除策略",
                label: "剔除不可见实体的渲染 Tick",
                desc: "同时跳过墙后不可见生物的动画计算",
                widget: SchemaWidget::Default,
            }),
            _ => None,
        };
    }

    // ModMenu
    if fname.contains("modmenu") {
        return match leaf {
            "show_libraries" => Some(SchemaHint {
                group: "列表显示",
                label: "显示前置支撑库",
                desc: "在 Mod 列表中显示 API 与前置库条目",
                widget: SchemaWidget::Default,
            }),
            "count_libraries" => Some(SchemaHint {
                group: "列表显示",
                label: "统计包含前置库数量",
                desc: "标题界面左下角显示的模组总数是否计入前置库",
                widget: SchemaWidget::Default,
            }),
            "count_children" => Some(SchemaHint {
                group: "列表显示",
                label: "统计内嵌子模组",
                desc: "是否把模组内嵌的模块计入总计数",
                widget: SchemaWidget::Default,
            }),
            "hide_badges" => Some(SchemaHint {
                group: "列表显示",
                label: "隐藏模组类型标签",
                desc: "隐藏列表中「客户端」「支持库」等徽章",
                widget: SchemaWidget::Default,
            }),
            "compact_list" => Some(SchemaHint {
                group: "列表显示",
                label: "紧凑列表视图",
                desc: "单屏显示更多已安装 Mod",
                widget: SchemaWidget::Default,
            }),
            _ => None,
        };
    }

    None
}

// ==================== DeepSeek AI 翻译未收录配置项 ====================

/// 调用 DeepSeek Chat API 批量翻译配置项为中文名称与说明（单次最多 40 项）
pub async fn translate_config_keys_deepseek(
    client: &Client,
    api_key: &str,
    file_name: &str,
    items: &[(String, String, Option<String>)],
) -> Result<Vec<(String, ConfigTranslation)>> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("请先在「外观与全局设置」填入你的 DeepSeek API Key");
    }
    if items.is_empty() {
        return Ok(Vec::new());
    }

    let slice = &items[..items.len().min(40)];
    let payload_items: Vec<serde_json::Value> = slice
        .iter()
        .map(|(fk, val_preview, comment)| {
            serde_json::json!({
                "key": fk,
                "sample": val_preview,
                "comment": comment.as_deref().unwrap_or("")
            })
        })
        .collect();

    let user_prompt = format!(
        "请为 Minecraft 配置文件 `{file_name}` 的以下配置项生成简洁准确的简体中文名(label，不超过16字)和通俗说明(desc，不超过45字)。\n\
         严格返回 JSON 对象：{{\"items\":{{\"<原key>\":{{\"label\":\"...\",\"desc\":\"...\"}}}}}}，不要输出任何额外解释。\n\n配置项列表：\n{}",
        serde_json::to_string(&payload_items)?
    );

    let req_body = serde_json::json!({
        "model": "deepseek-chat",
        "temperature": 0.2,
        "response_format": { "type": "json_object" },
        "messages": [
            {
                "role": "system",
                "content": "你是精通 Minecraft 模组与原版机制的技术翻译助手。只输出合法 JSON。"
            },
            {
                "role": "user",
                "content": user_prompt
            }
        ]
    });

    let resp = client
        .post("https://api.deepseek.com/chat/completions")
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .timeout(Duration::from_secs(45))
        .json(&req_body)
        .send()
        .await
        .context("连接 DeepSeek 接口失败")?;

    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        bail!("DeepSeek API Key 无效或无权访问 (HTTP {status})");
    }
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let preview: String = body.chars().take(180).collect();
        bail!("DeepSeek 返回 HTTP {status}: {preview}");
    }

    #[derive(Deserialize)]
    struct ChatResp {
        choices: Vec<Choice>,
    }
    #[derive(Deserialize)]
    struct Choice {
        message: Msg,
    }
    #[derive(Deserialize)]
    struct Msg {
        content: String,
    }

    let parsed: ChatResp = resp.json().await.context("解析 DeepSeek 响应失败")?;
    let content = parsed
        .choices
        .into_iter()
        .next()
        .map(|c| c.message.content)
        .unwrap_or_default();

    parse_deepseek_translation_json(&content)
}

/// 解析 DeepSeek 返回的 JSON 翻译文本（兼容外层包裹 `items` 或直接映射表）
pub fn parse_deepseek_translation_json(raw: &str) -> Result<Vec<(String, ConfigTranslation)>> {
    let trimmed = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();

    let val: serde_json::Value = serde_json::from_str(trimmed)
        .context("DeepSeek 返回的内容不是合法 JSON")?;

    let map_obj = val
        .get("items")
        .and_then(|v| v.as_object())
        .or_else(|| val.as_object())
        .ok_or_else(|| anyhow::anyhow!("DeepSeek JSON 缺少配置映射对象"))?;

    let mut out = Vec::new();
    for (k, v) in map_obj {
        let Some(obj) = v.as_object() else {
            continue;
        };
        let label = obj
            .get("label")
            .and_then(|s| s.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let desc = obj
            .get("desc")
            .and_then(|s| s.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if !label.is_empty() {
            out.push((k.clone(), ConfigTranslation { label, desc }));
        }
    }
    Ok(out)
}

// ==================== 批量安全写入补丁与 AI 配置快照 ====================

/// 单条配置文件修改补丁（供 AI 整合包预配置与平衡性调参复用）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigPatch {
    pub rel_path: String,
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub reason: String,
}

/// 批量应用配置补丁后的统计结果
#[derive(Debug, Clone, Default)]
pub struct ApplyPatchSummary {
    pub applied: usize,
    pub skipped: usize,
    pub details: Vec<String>,
}

/// 校验 AI 返回的配置相对路径，仅允许 `options.txt` 或 `config/` 下的安全配置文件
fn validate_patch_rel_path(raw: &str) -> Option<(String, ConfigFormat)> {
    let norm = raw.trim().replace('\\', "/");
    let norm = norm.strip_prefix("./").unwrap_or(&norm);
    if norm.is_empty() || norm.starts_with('/') || norm.contains("..") {
        return None;
    }
    if norm == "options.txt" {
        return Some(("options.txt".to_string(), ConfigFormat::OptionsTxt));
    }
    if !norm.starts_with("config/") {
        return None;
    }
    let lower = norm.to_lowercase();
    let fmt = if lower.ends_with(".json") || lower.ends_with(".json5") {
        ConfigFormat::Json
    } else if lower.ends_with(".toml") {
        ConfigFormat::Toml
    } else if lower.ends_with(".properties") || lower.ends_with(".cfg") {
        ConfigFormat::Properties
    } else {
        return None;
    };
    Some((norm.to_string(), fmt))
}

fn parse_config_value_for_hint(raw: &str, hint: Option<&ConfigValue>) -> ConfigValue {
    let trimmed = raw.trim();
    match hint {
        Some(ConfigValue::Bool(_)) => {
            if trimmed.eq_ignore_ascii_case("true") {
                ConfigValue::Bool(true)
            } else if trimmed.eq_ignore_ascii_case("false") {
                ConfigValue::Bool(false)
            } else {
                ConfigValue::Text(trimmed.to_string())
            }
        }
        Some(ConfigValue::Int(_)) => trimmed
            .parse::<i64>()
            .map(ConfigValue::Int)
            .or_else(|_| trimmed.parse::<f64>().map(|f| ConfigValue::Int(f.round() as i64)))
            .unwrap_or_else(|_| ConfigValue::Text(trimmed.to_string())),
        Some(ConfigValue::Float(_)) => trimmed
            .parse::<f64>()
            .map(ConfigValue::Float)
            .unwrap_or_else(|_| ConfigValue::Text(trimmed.to_string())),
        _ => infer_config_value(trimmed),
    }
}

fn infer_config_value(trimmed: &str) -> ConfigValue {
    if trimmed.eq_ignore_ascii_case("true") {
        ConfigValue::Bool(true)
    } else if trimmed.eq_ignore_ascii_case("false") {
        ConfigValue::Bool(false)
    } else if let Ok(i) = trimmed.parse::<i64>() {
        ConfigValue::Int(i)
    } else if let Ok(f) = trimmed.parse::<f64>() {
        ConfigValue::Float(f)
    } else {
        ConfigValue::Text(trimmed.to_string())
    }
}

fn insert_json_by_path(root: &mut serde_json::Value, full_key: &str, value: &ConfigValue) {
    let parts: Vec<&str> = full_key.split('.').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return;
    }
    let mut cur = root;
    for (idx, part) in parts.iter().enumerate() {
        if idx + 1 == parts.len() {
            if let serde_json::Value::Object(map) = cur {
                let json_val = match value {
                    ConfigValue::Bool(b) => serde_json::Value::Bool(*b),
                    ConfigValue::Int(i) => serde_json::json!(*i),
                    ConfigValue::Float(f) => serde_json::json!(*f),
                    ConfigValue::Text(s) => serde_json::Value::String(s.clone()),
                };
                map.insert((*part).to_string(), json_val);
            }
            return;
        }
        if !cur.is_object() {
            return;
        }
        let map = cur.as_object_mut().unwrap();
        cur = map
            .entry((*part).to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    }
}

/// 批量应用配置补丁（已有文件保留注释并自动创建 `.bak` 备份；可选择是否新建缺失文件）
pub fn apply_config_patches(
    run_dir: &Path,
    patches: &[ConfigPatch],
    create_missing: bool,
) -> ApplyPatchSummary {
    let mut summary = ApplyPatchSummary::default();
    if patches.is_empty() {
        return summary;
    }

    // 按目标文件分组，减少重复读取与写盘次数
    let mut grouped: std::collections::BTreeMap<String, (ConfigFormat, Vec<&ConfigPatch>)> =
        std::collections::BTreeMap::new();
    for patch in patches {
        let Some((safe_rel, fmt)) = validate_patch_rel_path(&patch.rel_path) else {
            summary.skipped += 1;
            summary
                .details
                .push(format!("跳过不安全或不支持的路径: {}", patch.rel_path));
            continue;
        };
        if patch.key.trim().is_empty() {
            summary.skipped += 1;
            continue;
        }
        grouped
            .entry(safe_rel)
            .or_insert_with(|| (fmt, Vec::new()))
            .1
            .push(patch);
    }

    for (rel_path, (fmt, items)) in grouped {
        let full_path = run_dir.join(&rel_path);
        let file_name = full_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&rel_path)
            .to_string();
        let file_stem = full_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&file_name)
            .to_string();

        if full_path.is_file() {
            let info = ConfigFileInfo {
                path: full_path.clone(),
                rel_path: rel_path.clone(),
                file_name,
                file_stem,
                is_vanilla: rel_path == "options.txt",
                format: fmt,
            };
            let Ok(mut cfg) = load_config_file(&info) else {
                summary.skipped += items.len();
                summary.details.push(format!("无法解析配置文件: {rel_path}"));
                continue;
            };

            let mut changed_file = false;
            let mut appended_options: Vec<(String, String)> = Vec::new();
            let mut added_json: Vec<(String, ConfigValue)> = Vec::new();

            for patch in items {
                let target_key = patch.key.trim();
                let pos = cfg
                    .entries
                    .iter()
                    .position(|e| e.full_key == target_key)
                    .or_else(|| {
                        cfg.entries
                            .iter()
                            .position(|e| e.full_key.eq_ignore_ascii_case(target_key))
                    });

                if let Some(i) = pos {
                    let old_val = cfg.entries[i].value.clone();
                    let new_val = parse_config_value_for_hint(&patch.value, Some(&old_val));
                    cfg.entries[i].value = new_val.clone();
                    changed_file = true;
                    summary.applied += 1;
                    let note = if patch.reason.trim().is_empty() {
                        format!("{rel_path} · {}: {} → {}", target_key, old_val.to_plain_string(), new_val.to_plain_string())
                    } else {
                        format!(
                            "{rel_path} · {}: {} → {}（{}）",
                            target_key,
                            old_val.to_plain_string(),
                            new_val.to_plain_string(),
                            patch.reason.trim()
                        )
                    };
                    summary.details.push(note);
                } else if fmt == ConfigFormat::OptionsTxt && create_missing {
                    let clean_val = patch.value.trim().to_string();
                    appended_options.push((target_key.to_string(), clean_val.clone()));
                    changed_file = true;
                    summary.applied += 1;
                    summary.details.push(format!(
                        "{rel_path} · 新增 {target_key}:{clean_val}"
                    ));
                } else if fmt == ConfigFormat::Json && create_missing {
                    let v = infer_config_value(&patch.value);
                    added_json.push((target_key.to_string(), v.clone()));
                    changed_file = true;
                    summary.applied += 1;
                    summary.details.push(format!(
                        "{rel_path} · 新增 {target_key} = {}",
                        v.to_plain_string()
                    ));
                } else {
                    summary.skipped += 1;
                }
            }

            if changed_file {
                if let Some(root) = cfg.raw_json.as_mut() {
                    for (k, v) in added_json {
                        insert_json_by_path(root, &k, &v);
                    }
                }
                if fmt == ConfigFormat::OptionsTxt {
                    for (k, v) in appended_options {
                        cfg.raw_lines.push(format!("{k}:{v}"));
                    }
                }
                if let Err(e) = save_config_file(&cfg) {
                    summary.details.push(format!("写入 {rel_path} 失败: {e}"));
                }
            }
        } else if create_missing {
            if let Some(parent) = full_path.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    summary.skipped += items.len();
                    summary.details.push(format!("创建目录失败 ({rel_path}): {e}"));
                    continue;
                }
            }
            let write_res = match fmt {
                ConfigFormat::OptionsTxt => {
                    let mut lines = Vec::new();
                    for p in &items {
                        lines.push(format!("{}:{}", p.key.trim(), p.value.trim()));
                        summary.applied += 1;
                        summary
                            .details
                            .push(format!("{rel_path} · 新建 {}:{}", p.key.trim(), p.value.trim()));
                    }
                    std::fs::write(&full_path, format!("{}\n", lines.join("\n")))
                }
                ConfigFormat::Properties => {
                    let mut lines = Vec::new();
                    for p in &items {
                        lines.push(format!("{}={}", p.key.trim(), p.value.trim()));
                        summary.applied += 1;
                        summary
                            .details
                            .push(format!("{rel_path} · 新建 {}={}", p.key.trim(), p.value.trim()));
                    }
                    std::fs::write(&full_path, format!("{}\n", lines.join("\n")))
                }
                ConfigFormat::Json => {
                    let mut root = serde_json::Value::Object(serde_json::Map::new());
                    for p in &items {
                        let v = infer_config_value(&p.value);
                        insert_json_by_path(&mut root, p.key.trim(), &v);
                        summary.applied += 1;
                        summary.details.push(format!(
                            "{rel_path} · 新建 {} = {}",
                            p.key.trim(),
                            v.to_plain_string()
                        ));
                    }
                    let text = serde_json::to_string_pretty(&root).unwrap_or_else(|_| "{}".to_string());
                    std::fs::write(&full_path, format!("{text}\n"))
                }
                ConfigFormat::Toml => {
                    let mut sections: std::collections::BTreeMap<String, Vec<String>> =
                        std::collections::BTreeMap::new();
                    for p in &items {
                        let key_full = p.key.trim();
                        let (sec, leaf) = match key_full.rsplit_once('.') {
                            Some((s, l)) => (s.to_string(), l.to_string()),
                            None => (String::new(), key_full.to_string()),
                        };
                        let v = infer_config_value(&p.value);
                        let formatted = match v {
                            ConfigValue::Text(s) => {
                                format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
                            }
                            other => other.to_plain_string(),
                        };
                        sections
                            .entry(sec)
                            .or_default()
                            .push(format!("{leaf} = {formatted}"));
                        summary.applied += 1;
                        summary
                            .details
                            .push(format!("{rel_path} · 新建 {key_full} = {formatted}"));
                    }
                    let mut out = Vec::new();
                    if let Some(root_lines) = sections.remove("") {
                        out.extend(root_lines);
                        out.push(String::new());
                    }
                    for (sec, lines) in sections {
                        out.push(format!("[{sec}]"));
                        out.extend(lines);
                        out.push(String::new());
                    }
                    std::fs::write(&full_path, out.join("\n"))
                }
            };
            if let Err(e) = write_res {
                summary.details.push(format!("新建 {rel_path} 失败: {e}"));
            }
        } else {
            summary.skipped += items.len();
        }
    }

    summary
}

/// 采集实例内真实存在的 `options.txt` 与 `config/` 配置快照，供 DeepSeek 进行二次平衡性调参
pub fn collect_config_snapshot_for_ai(
    run_dir: &Path,
    max_files: usize,
    max_entries_per_file: usize,
) -> Vec<serde_json::Value> {
    let infos = scan_instance_configs(run_dir);
    let mut snapshots = Vec::new();
    for info in infos.into_iter().take(max_files) {
        let Ok(parsed) = load_config_file(&info) else {
            continue;
        };
        if parsed.entries.is_empty() {
            continue;
        }
        let entries_json: Vec<serde_json::Value> = parsed
            .entries
            .into_iter()
            .take(max_entries_per_file)
            .map(|e| {
                serde_json::json!({
                    "key": e.full_key,
                    "value": e.value.to_plain_string(),
                    "comment": e.comment.unwrap_or_default()
                })
            })
            .collect();
        snapshots.push(serde_json::json!({
            "rel_path": info.rel_path,
            "entries": entries_json
        }));
    }
    snapshots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_options_and_toml_preserve_comments_roundtrip() {
        let base = std::env::temp_dir().join(format!("vespera_cfg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("config")).unwrap();

        let opts_path = base.join("options.txt");
        std::fs::write(
            &opts_path,
            "renderDistance:12\nenableVsync:true\nmaxFps:60\n",
        )
        .unwrap();

        let toml_path = base.join("config").join("custom.toml");
        std::fs::write(
            &toml_path,
            "# 顶层注释\n[render]\n# 视距设置\ndistance = 8 # 行尾注释\nflag = true\nignoredList = [\"a\", \"b\"]\n",
        )
        .unwrap();

        let scanned = scan_instance_configs(&base);
        assert_eq!(scanned.len(), 2);
        assert!(scanned[0].is_vanilla);

        let mut opt_cfg = load_config_file(&scanned[0]).unwrap();
        opt_cfg.entries[0].value = ConfigValue::Int(16);
        save_config_file(&opt_cfg).unwrap();
        assert!(has_config_backup(&opts_path));
        let saved_opt = std::fs::read_to_string(&opts_path).unwrap();
        assert!(saved_opt.contains("renderDistance:16"));
        assert!(saved_opt.contains("enableVsync:true"));

        let mut toml_cfg = load_config_file(&scanned[1]).unwrap();
        assert_eq!(toml_cfg.entries.len(), 2);
        assert_eq!(toml_cfg.entries[0].full_key, "render.distance");
        assert_eq!(
            toml_cfg.entries[0].comment.as_deref(),
            Some("视距设置 行尾注释")
        );
        toml_cfg.entries[0].value = ConfigValue::Int(14);
        save_config_file(&toml_cfg).unwrap();
        let saved_toml = std::fs::read_to_string(&toml_path).unwrap();
        assert!(saved_toml.contains("# 顶层注释"));
        assert!(saved_toml.contains("distance = 14 # 行尾注释"));
        assert!(saved_toml.contains("ignoredList = [\"a\", \"b\"]"));

        restore_config_backup(&opts_path).unwrap();
        let restored = std::fs::read_to_string(&opts_path).unwrap();
        assert!(restored.contains("renderDistance:12"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_json5_strip_and_roundtrip() {
        let base = std::env::temp_dir().join(format!("vespera_json5_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let path = base.join("entityculling.json");
        let raw = r#"{
            // 行注释包含 "https://example.com"
            "tracingDistance": 64,
            /* 多行块注释 */
            "nested": {
                "tickCulling": true,
            },
        }"#;
        std::fs::write(&path, raw).unwrap();

        let info = ConfigFileInfo {
            path: path.clone(),
            rel_path: "config/entityculling.json".to_string(),
            file_name: "entityculling.json".to_string(),
            file_stem: "entityculling".to_string(),
            is_vanilla: false,
            format: ConfigFormat::Json,
        };
        let mut parsed = load_config_file(&info).unwrap();
        assert_eq!(parsed.entries.len(), 2);
        parsed
            .entries
            .iter_mut()
            .find(|e| e.full_key == "tracingDistance")
            .unwrap()
            .value = ConfigValue::Int(96);
        save_config_file(&parsed).unwrap();

        let reloaded = load_config_file(&info).unwrap();
        assert_eq!(
            reloaded
                .entries
                .iter()
                .find(|e| e.full_key == "tracingDistance")
                .unwrap()
                .value,
            ConfigValue::Int(96)
        );
        assert_eq!(
            reloaded
                .entries
                .iter()
                .find(|e| e.full_key == "nested.tickCulling")
                .unwrap()
                .value,
            ConfigValue::Bool(true)
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_parse_deepseek_translation_json() {
        let raw = r#"```json
        {
          "items": {
            "customSpeed": {
              "label": "自定义移动速度",
              "desc": "调整实体基础移动速度倍率"
            }
          }
        }
        ```"#;
        let res = parse_deepseek_translation_json(raw).unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].0, "customSpeed");
        assert_eq!(res[0].1.label, "自定义移动速度");
        assert_eq!(res[0].1.desc, "调整实体基础移动速度倍率");
    }
}

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::core::hardware::HardwareOptMode;
use crate::core::perf::PerformancePreset;
use crate::model::account::Account;
use crate::ui::i18n::{self, Language};
use crate::ui::theme::{AccentTheme, SurfaceStyle};

/// 下载源配置
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DownloadSource {
    /// 自动测速择优（BMCLAPI 与官方源自动选最快，失败自动回退）
    #[default]
    Auto,
    Official,
    Bmclapi,
}

impl DownloadSource {
    #[allow(dead_code)]
    pub fn display_name(self) -> &'static str {
        match self {
            DownloadSource::Auto => i18n::tr(
                "自动测速择优（推荐，失败自动回退）",
                "Auto Fastest (Recommended, auto fallback)",
            ),
            DownloadSource::Official => i18n::tr(
                "官方源 (Mojang / Fabric / Forge)",
                "Official (Mojang / Fabric / Forge)",
            ),
            DownloadSource::Bmclapi => i18n::tr(
                "BMCLAPI 国内镜像源（失败自动回退官方源）",
                "BMCLAPI Mirror (fallback to Official)",
            ),
        }
    }
}

/// 启动器持久化配置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub game_dir: PathBuf,
    pub isolate_versions: bool,
    pub accounts: Vec<Account>,
    pub selected_account_id: Option<String>,
    pub selected_version: Option<String>,
    pub java_auto: bool,
    pub java_path: String,
    pub min_memory_mb: u32,
    pub max_memory_mb: u32,
    pub extra_jvm_args: String,
    pub window_width: u32,
    pub window_height: u32,
    pub download_source: DownloadSource,
    pub max_concurrent_downloads: usize,
    pub curseforge_api_key: String,
    pub perf_preset: PerformancePreset,
    pub lock_heap_memory: bool,
    pub always_pre_touch: bool,
    pub aggressive_jit: bool,
    pub prevent_sleep_throttle: bool,
    pub accent_theme: AccentTheme,
    pub custom_accent_rgb: [u8; 3],
    pub surface_style: SurfaceStyle,
    pub enable_animations: bool,
    pub auto_translate_desc: bool,
    pub fastest_mod_source_auto: bool,
    pub deepseek_api_key: String,
    pub language: Language,
    pub disclaimer_accepted: bool,
    pub ms_client_id: String,
    pub last_tagline_index: Option<usize>,
    pub hw_opt_mode: HardwareOptMode,
    pub win_high_priority: bool,
    pub intel_hybrid_opt: bool,
    pub amd_opengl_opt: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            game_dir: default_game_dir(),
            isolate_versions: true,
            accounts: Vec::new(),
            selected_account_id: None,
            selected_version: None,
            java_auto: true,
            java_path: String::new(),
            min_memory_mb: 512,
            max_memory_mb: 2048,
            extra_jvm_args: String::new(),
            window_width: 854,
            window_height: 480,
            download_source: DownloadSource::Auto,
            max_concurrent_downloads: 32,
            curseforge_api_key: String::new(),
            perf_preset: PerformancePreset::BalancedG1,
            lock_heap_memory: false,
            always_pre_touch: false,
            aggressive_jit: false,
            prevent_sleep_throttle: true,
            accent_theme: AccentTheme::Emerald,
            custom_accent_rgb: [16, 185, 129],
            surface_style: SurfaceStyle::Obsidian,
            enable_animations: true,
            auto_translate_desc: false,
            fastest_mod_source_auto: true,
            deepseek_api_key: String::new(),
            language: Language::ZhCn,
            disclaimer_accepted: false,
            ms_client_id: String::new(),
            last_tagline_index: None,
            hw_opt_mode: HardwareOptMode::Auto,
            win_high_priority: true,
            intel_hybrid_opt: true,
            amd_opengl_opt: true,
        }
    }
}

impl Config {
    /// 获取新版 Vespera 配置文件路径（macOS 下为 ~/Library/Application Support/vespera/config.json）
    pub fn config_file_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("vespera")
            .join("config.json")
    }

    /// 兼容旧版配置文件路径（用于平滑迁移）
    fn legacy_config_file_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("rust-mc-launcher")
            .join("config.json")
    }

    /// 从磁盘加载配置（若新路径不存在则自动从旧路径迁移读取）
    pub fn load() -> Self {
        let path = Self::config_file_path();
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<Self>(&content) {
                return cfg;
            }
        }
        let legacy = Self::legacy_config_file_path();
        if let Ok(content) = std::fs::read_to_string(&legacy) {
            if let Ok(cfg) = serde_json::from_str::<Self>(&content) {
                return cfg;
            }
        }
        Self::default()
    }

    /// 将配置保存到磁盘
    pub fn save(&self) -> Result<()> {
        let path = Self::config_file_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    /// 获取当前选中的账号
    pub fn active_account(&self) -> Option<&Account> {
        if let Some(id) = &self.selected_account_id {
            if let Some(acc) = self.accounts.iter().find(|a| &a.id == id) {
                return Some(acc);
            }
        }
        self.accounts.first()
    }

    /// 根据是否开启版本隔离，返回对应版本的 mods 目录
    pub fn mods_dir_for(&self, version_id: Option<&str>) -> PathBuf {
        if self.isolate_versions {
            if let Some(vid) = version_id {
                return self.version_mods_dir(vid);
            }
        }
        self.global_mods_dir()
    }

    /// 显式返回指定版本的专属 mods 目录
    pub fn version_mods_dir(&self, version_id: &str) -> PathBuf {
        self.game_dir.join("versions").join(version_id).join("mods")
    }

    /// 返回游戏根目录下的全局共享 mods 目录
    pub fn global_mods_dir(&self) -> PathBuf {
        self.game_dir.join("mods")
    }

    /// 返回对应版本的 shaderpacks 目录（若开启隔离则返回版本专属目录）
    pub fn shaderpacks_dir_for(&self, version_id: Option<&str>) -> PathBuf {
        if self.isolate_versions {
            if let Some(vid) = version_id {
                return self.version_shaderpacks_dir(vid);
            }
        }
        self.game_dir.join("shaderpacks")
    }

    /// 显式返回指定版本的专属 shaderpacks 目录
    pub fn version_shaderpacks_dir(&self, version_id: &str) -> PathBuf {
        self.game_dir
            .join("versions")
            .join(version_id)
            .join("shaderpacks")
    }

    /// 返回对应版本的世界存档目录 `saves/`
    pub fn saves_dir_for(&self, version_id: Option<&str>) -> PathBuf {
        if self.isolate_versions {
            if let Some(vid) = version_id {
                return self.game_dir.join("versions").join(vid).join("saves");
            }
        }
        self.game_dir.join("saves")
    }

    /// 返回对应版本的 `resourcepacks/` 资源包目录
    pub fn resourcepacks_dir_for(&self, version_id: Option<&str>) -> PathBuf {
        if self.isolate_versions {
            if let Some(vid) = version_id {
                return self.version_resourcepacks_dir(vid);
            }
        }
        self.game_dir.join("resourcepacks")
    }

    /// 显式返回指定版本的专属 `resourcepacks/` 目录
    pub fn version_resourcepacks_dir(&self, version_id: &str) -> PathBuf {
        self.game_dir
            .join("versions")
            .join(version_id)
            .join("resourcepacks")
    }

    /// 返回对应版本的 Litematica 投影目录 `schematics/`
    pub fn schematics_dir_for(&self, version_id: Option<&str>) -> PathBuf {
        if self.isolate_versions {
            if let Some(vid) = version_id {
                return self.version_schematics_dir(vid);
            }
        }
        self.game_dir.join("schematics")
    }

    /// 显式返回指定版本的专属 `schematics/` 目录
    pub fn version_schematics_dir(&self, version_id: &str) -> PathBuf {
        self.game_dir
            .join("versions")
            .join(version_id)
            .join("schematics")
    }

    /// 返回第三方外置登录代理 `authlib-injector.jar` 的本地缓存路径
    pub fn authlib_injector_jar_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("vespera")
            .join("authlib-injector.jar")
    }

    /// 返回整合包缓存与导出默认目录 `modpacks/`
    pub fn modpacks_dir(&self) -> PathBuf {
        self.game_dir.join("modpacks")
    }

    /// 返回内容图标磁盘缩略图缓存目录（vespera/icon_cache）
    pub fn icon_cache_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("vespera")
            .join("icon_cache")
    }

    /// 返回离线皮肤图片存储目录（vespera/skins）
    pub fn skins_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("vespera")
            .join("skins")
    }

    /// 返回游戏配置文件 AI 中文翻译缓存路径（vespera/config_translate_cache.json）
    pub fn config_translate_cache_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("vespera")
            .join("config_translate_cache.json")
    }

    /// 根据是否开启版本隔离，返回对应版本的运行目录
    pub fn run_dir_for(&self, version_id: &str) -> PathBuf {
        if self.isolate_versions {
            self.game_dir.join("versions").join(version_id)
        } else {
            self.game_dir.clone()
        }
    }
}

/// 默认 Minecraft 数据目录（Windows: `%APPDATA%\.minecraft`；macOS: `~/Library/Application Support/minecraft`）
pub fn default_game_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".minecraft")
    }
    #[cfg(not(target_os = "windows"))]
    {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("minecraft")
    }
}

/// 从版本提示或目录名中提取基础 MC 版本号
pub fn extract_mc_version_hint(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("fabric-loader-") {
        if let Some((_, mc)) = rest.rsplit_once('-') {
            if !mc.is_empty() {
                return mc.to_string();
            }
        }
    }
    for sep in [
        "-Forge",
        "-forge",
        "-Fabric",
        "-fabric",
        "-NeoForge",
        "-neoforge",
        "-OptiFine",
    ] {
        if let Some((head, _)) = trimmed.split_once(sep) {
            if !head.is_empty() {
                return head.to_string();
            }
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version_mods_dirs_and_hint() {
        let cfg = Config {
            game_dir: PathBuf::from("/tmp/mc"),
            isolate_versions: false,
            ..Default::default()
        };
        assert_eq!(
            cfg.version_mods_dir("1.20.1-Fabric"),
            PathBuf::from("/tmp/mc/versions/1.20.1-Fabric/mods")
        );
        assert_eq!(cfg.global_mods_dir(), PathBuf::from("/tmp/mc/mods"));
        assert_eq!(
            cfg.mods_dir_for(Some("1.20.1-Fabric")),
            PathBuf::from("/tmp/mc/mods")
        );
        assert_eq!(
            cfg.version_shaderpacks_dir("1.20.1-Fabric"),
            PathBuf::from("/tmp/mc/versions/1.20.1-Fabric/shaderpacks")
        );

        assert_eq!(extract_mc_version_hint("1.20.1-Fabric"), "1.20.1");
        assert_eq!(extract_mc_version_hint("1.12.2-Forge-OptiFine"), "1.12.2");
        assert_eq!(extract_mc_version_hint("fabric-loader-0.20.1-26.4.1"), "26.4.1");
        assert_eq!(extract_mc_version_hint("1.21.1"), "1.21.1");
    }
}

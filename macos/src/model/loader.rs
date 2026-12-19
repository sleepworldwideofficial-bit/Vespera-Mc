use serde::{Deserialize, Serialize};

/// 模组加载器类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LoaderKind {
    Vanilla,
    Fabric,
    Forge,
    NeoForge,
}

impl LoaderKind {
    pub fn display_name(self) -> &'static str {
        match self {
            LoaderKind::Vanilla => "原版 (Vanilla)",
            LoaderKind::Fabric => "Fabric",
            LoaderKind::Forge => "Forge",
            LoaderKind::NeoForge => "NeoForge",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            LoaderKind::Vanilla => "vanilla",
            LoaderKind::Fabric => "fabric",
            LoaderKind::Forge => "forge",
            LoaderKind::NeoForge => "neoforge",
        }
    }
}

/// Fabric Meta 返回的加载器版本条目
#[derive(Debug, Clone, Deserialize)]
pub struct FabricLoaderEntry {
    pub loader: FabricLoaderDetail,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FabricLoaderDetail {
    pub version: String,
    #[serde(default)]
    pub stable: bool,
}

/// Forge 版本条目
#[derive(Debug, Clone)]
pub struct ForgeVersionEntry {
    /// 完整版本字符串，例如 `1.20.1-47.3.0`
    pub full_version: String,
    /// Forge 自身版本号，例如 `47.3.0`
    pub forge_version: String,
}

/// NeoForge 版本条目
#[derive(Debug, Clone)]
pub struct NeoForgeVersionEntry {
    /// NeoForge 完整版本号，例如 `21.1.72`
    pub version: String,
}

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::ui::i18n;

/// 内容平台
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModPlatform {
    Modrinth,
    CurseForge,
}

impl ModPlatform {
    pub fn display_name(self) -> &'static str {
        match self {
            ModPlatform::Modrinth => "Modrinth",
            ModPlatform::CurseForge => "CurseForge",
        }
    }
}

/// 下载中心内容类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ContentKind {
    #[default]
    Mod,
    Shader,
    ResourcePack,
    Modpack,
    World,
    Schematic,
}

impl ContentKind {
    pub fn display_name(self) -> &'static str {
        match self {
            ContentKind::Mod => i18n::tr("Mod 模组", "Mods"),
            ContentKind::Shader => i18n::tr("光影包", "Shaders"),
            ContentKind::ResourcePack => i18n::tr("材质/资源包", "Resource Packs"),
            ContentKind::Modpack => i18n::tr("整合包", "Modpacks"),
            ContentKind::World => i18n::tr("世界地图", "Worlds"),
            ContentKind::Schematic => i18n::tr("投影原理图", "Schematics"),
        }
    }

    pub fn modrinth_project_type(self) -> &'static str {
        match self {
            ContentKind::Mod => "mod",
            ContentKind::Shader => "shader",
            ContentKind::ResourcePack => "resourcepack",
            ContentKind::Modpack => "modpack",
            ContentKind::World => "world",
            ContentKind::Schematic => "schematic",
        }
    }

    pub fn curseforge_class_id(self) -> u32 {
        match self {
            ContentKind::Mod => 6,
            ContentKind::Shader => 6552,
            ContentKind::ResourcePack => 12,
            ContentKind::Modpack => 4471,
            ContentKind::World => 17,
            ContentKind::Schematic => 17,
        }
    }
}

/// 内容细分主题分类（按 Modrinth slug 与 CurseForge categoryId 映射）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentCategory {
    pub id: &'static str,
    pub label: &'static str,
    pub label_en: &'static str,
    pub modrinth_slug: Option<&'static str>,
    pub curseforge_id: Option<u32>,
}

impl ContentCategory {
    pub fn display_label(&self) -> &'static str {
        i18n::tr(self.label, self.label_en)
    }
}

const MOD_CATEGORIES: &[ContentCategory] = &[
    ContentCategory { id: "technology", label: "科技", label_en: "Technology", modrinth_slug: Some("technology"), curseforge_id: Some(412) },
    ContentCategory { id: "magic", label: "魔法", label_en: "Magic", modrinth_slug: Some("magic"), curseforge_id: Some(419) },
    ContentCategory { id: "optimization", label: "优化", label_en: "Optimization", modrinth_slug: Some("optimization"), curseforge_id: Some(6814) },
    ContentCategory { id: "adventure", label: "冒险", label_en: "Adventure", modrinth_slug: Some("adventure"), curseforge_id: Some(422) },
    ContentCategory { id: "utility", label: "实用", label_en: "Utility", modrinth_slug: Some("utility"), curseforge_id: Some(5191) },
    ContentCategory { id: "worldgen", label: "世界生成", label_en: "World Gen", modrinth_slug: Some("worldgen"), curseforge_id: Some(406) },
    ContentCategory { id: "decoration", label: "装饰", label_en: "Decoration", modrinth_slug: Some("decoration"), curseforge_id: Some(424) },
    ContentCategory { id: "equipment", label: "装备工具", label_en: "Equipment", modrinth_slug: Some("equipment"), curseforge_id: Some(434) },
    ContentCategory { id: "food", label: "食物农业", label_en: "Food & Farming", modrinth_slug: Some("food"), curseforge_id: Some(436) },
    ContentCategory { id: "storage", label: "储存", label_en: "Storage", modrinth_slug: Some("storage"), curseforge_id: Some(420) },
    ContentCategory { id: "library", label: "前置库", label_en: "Library", modrinth_slug: Some("library"), curseforge_id: Some(421) },
    ContentCategory { id: "mobs", label: "生物", label_en: "Mobs", modrinth_slug: Some("mobs"), curseforge_id: None },
    ContentCategory { id: "transportation", label: "交通", label_en: "Transportation", modrinth_slug: Some("transportation"), curseforge_id: None },
    ContentCategory { id: "redstone", label: "红石", label_en: "Redstone", modrinth_slug: None, curseforge_id: Some(4558) },
    ContentCategory { id: "bugfixes", label: "漏洞修复", label_en: "Bug Fixes", modrinth_slug: None, curseforge_id: Some(6821) },
    ContentCategory { id: "horror", label: "恐怖", label_en: "Horror", modrinth_slug: None, curseforge_id: Some(10775) },
];

const SHADER_CATEGORIES: &[ContentCategory] = &[
    ContentCategory { id: "realistic", label: "写实", label_en: "Realistic", modrinth_slug: Some("realistic"), curseforge_id: Some(6553) },
    ContentCategory { id: "fantasy", label: "幻想", label_en: "Fantasy", modrinth_slug: Some("fantasy"), curseforge_id: Some(6554) },
    ContentCategory { id: "vanilla-like", label: "拟原版", label_en: "Vanilla-like", modrinth_slug: Some("vanilla-like"), curseforge_id: Some(6555) },
    ContentCategory { id: "semi-realistic", label: "半写实", label_en: "Semi-Realistic", modrinth_slug: Some("semi-realistic"), curseforge_id: None },
    ContentCategory { id: "cartoon", label: "卡通", label_en: "Cartoon", modrinth_slug: Some("cartoon"), curseforge_id: None },
    ContentCategory { id: "path-tracing", label: "路径追踪", label_en: "Path Tracing", modrinth_slug: Some("path-tracing"), curseforge_id: None },
    ContentCategory { id: "atmosphere", label: "氛围", label_en: "Atmosphere", modrinth_slug: Some("atmosphere"), curseforge_id: None },
    ContentCategory { id: "pbr", label: "PBR", label_en: "PBR", modrinth_slug: Some("pbr"), curseforge_id: None },
    ContentCategory { id: "high", label: "高配", label_en: "High", modrinth_slug: Some("high"), curseforge_id: None },
    ContentCategory { id: "medium", label: "中配", label_en: "Medium", modrinth_slug: Some("medium"), curseforge_id: None },
    ContentCategory { id: "low", label: "低配", label_en: "Low", modrinth_slug: Some("low"), curseforge_id: None },
    ContentCategory { id: "potato", label: "土豆配", label_en: "Potato", modrinth_slug: Some("potato"), curseforge_id: None },
];

const RESOURCEPACK_CATEGORIES: &[ContentCategory] = &[
    ContentCategory { id: "realistic", label: "写实", label_en: "Realistic", modrinth_slug: Some("realistic"), curseforge_id: Some(400) },
    ContentCategory { id: "vanilla-like", label: "拟原版", label_en: "Vanilla-like", modrinth_slug: Some("vanilla-like"), curseforge_id: Some(403) },
    ContentCategory { id: "simplistic", label: "简约", label_en: "Simplistic", modrinth_slug: Some("simplistic"), curseforge_id: None },
    ContentCategory { id: "themed", label: "主题风格", label_en: "Themed", modrinth_slug: Some("themed"), curseforge_id: None },
    ContentCategory { id: "medieval", label: "中世纪", label_en: "Medieval", modrinth_slug: None, curseforge_id: Some(402) },
    ContentCategory { id: "modern", label: "现代", label_en: "Modern", modrinth_slug: None, curseforge_id: Some(401) },
    ContentCategory { id: "steampunk", label: "蒸汽朋克", label_en: "Steampunk", modrinth_slug: None, curseforge_id: Some(399) },
    ContentCategory { id: "animated", label: "动态材质", label_en: "Animated", modrinth_slug: None, curseforge_id: Some(404) },
    ContentCategory { id: "combat", label: "PVP 战斗", label_en: "Combat / PvP", modrinth_slug: Some("combat"), curseforge_id: None },
    ContentCategory { id: "gui", label: "界面 GUI", label_en: "GUI", modrinth_slug: Some("gui"), curseforge_id: None },
    ContentCategory { id: "blocks", label: "方块材质", label_en: "Blocks", modrinth_slug: Some("blocks"), curseforge_id: None },
    ContentCategory { id: "items", label: "物品材质", label_en: "Items", modrinth_slug: Some("items"), curseforge_id: None },
    ContentCategory { id: "entities", label: "生物模型", label_en: "Entities", modrinth_slug: Some("entities"), curseforge_id: None },
    ContentCategory { id: "environment", label: "环境天空", label_en: "Environment", modrinth_slug: Some("environment"), curseforge_id: None },
    ContentCategory { id: "audio", label: "音效音乐", label_en: "Audio", modrinth_slug: Some("audio"), curseforge_id: None },
    ContentCategory { id: "fonts", label: "字体包", label_en: "Fonts", modrinth_slug: Some("fonts"), curseforge_id: Some(5244) },
    ContentCategory { id: "models", label: "3D 模型", label_en: "3D Models", modrinth_slug: Some("models"), curseforge_id: None },
    ContentCategory { id: "tweaks", label: "微调优化", label_en: "Tweaks", modrinth_slug: Some("tweaks"), curseforge_id: None },
    ContentCategory { id: "modded", label: "模组兼容", label_en: "Mod Support", modrinth_slug: Some("modded"), curseforge_id: Some(4465) },
    ContentCategory { id: "16x", label: "16x", label_en: "16x", modrinth_slug: Some("16x"), curseforge_id: Some(393) },
    ContentCategory { id: "32x", label: "32x", label_en: "32x", modrinth_slug: Some("32x"), curseforge_id: Some(394) },
    ContentCategory { id: "64x", label: "64x", label_en: "64x", modrinth_slug: Some("64x"), curseforge_id: Some(395) },
    ContentCategory { id: "128x", label: "128x", label_en: "128x", modrinth_slug: Some("128x"), curseforge_id: Some(396) },
    ContentCategory { id: "256x", label: "256x", label_en: "256x", modrinth_slug: Some("256x"), curseforge_id: Some(397) },
    ContentCategory { id: "512x", label: "512x+", label_en: "512x+", modrinth_slug: Some("512x+"), curseforge_id: Some(398) },
];

const MODPACK_CATEGORIES: &[ContentCategory] = &[
    ContentCategory { id: "technology", label: "科技", label_en: "Technology", modrinth_slug: Some("technology"), curseforge_id: Some(4472) },
    ContentCategory { id: "magic", label: "魔法", label_en: "Magic", modrinth_slug: Some("magic"), curseforge_id: Some(4473) },
    ContentCategory { id: "adventure", label: "冒险", label_en: "Adventure", modrinth_slug: Some("adventure"), curseforge_id: Some(4475) },
    ContentCategory { id: "quests", label: "任务", label_en: "Quests", modrinth_slug: Some("quests"), curseforge_id: Some(4478) },
    ContentCategory { id: "multiplayer", label: "多人", label_en: "Multiplayer", modrinth_slug: Some("multiplayer"), curseforge_id: Some(4484) },
    ContentCategory { id: "combat", label: "战斗", label_en: "Combat", modrinth_slug: Some("combat"), curseforge_id: Some(4483) },
    ContentCategory { id: "lightweight", label: "轻量", label_en: "Lightweight", modrinth_slug: Some("lightweight"), curseforge_id: Some(4481) },
    ContentCategory { id: "challenging", label: "硬核挑战", label_en: "Hardcore", modrinth_slug: Some("challenging"), curseforge_id: Some(4479) },
    ContentCategory { id: "optimization", label: "优化", label_en: "Optimization", modrinth_slug: Some("optimization"), curseforge_id: None },
    ContentCategory { id: "kitchen-sink", label: "大型杂烩", label_en: "Kitchen Sink", modrinth_slug: Some("kitchen-sink"), curseforge_id: None },
    ContentCategory { id: "skyblock", label: "空岛", label_en: "Skyblock", modrinth_slug: None, curseforge_id: Some(4736) },
    ContentCategory { id: "expert", label: "专家", label_en: "Expert", modrinth_slug: None, curseforge_id: Some(9243) },
    ContentCategory { id: "sci-fi", label: "科幻", label_en: "Sci-Fi", modrinth_slug: Some("sci-fi"), curseforge_id: Some(4474) },
    ContentCategory { id: "vanilla", label: "拟原版", label_en: "Vanilla+", modrinth_slug: None, curseforge_id: Some(5128) },
    ContentCategory { id: "horror", label: "恐怖", label_en: "Horror", modrinth_slug: None, curseforge_id: Some(7418) },
];

const WORLD_CATEGORIES: &[ContentCategory] = &[
    ContentCategory { id: "adventure", label: "冒险", label_en: "Adventure", modrinth_slug: None, curseforge_id: Some(248) },
    ContentCategory { id: "survival", label: "生存", label_en: "Survival", modrinth_slug: None, curseforge_id: Some(253) },
    ContentCategory { id: "creation", label: "建筑创作", label_en: "Creation", modrinth_slug: None, curseforge_id: Some(249) },
    ContentCategory { id: "parkour", label: "跑酷", label_en: "Parkour", modrinth_slug: None, curseforge_id: Some(251) },
    ContentCategory { id: "puzzle", label: "解谜", label_en: "Puzzle", modrinth_slug: None, curseforge_id: Some(252) },
    ContentCategory { id: "game-map", label: "小游戏", label_en: "Minigame", modrinth_slug: None, curseforge_id: Some(250) },
    ContentCategory { id: "modded-world", label: "模组世界", label_en: "Modded", modrinth_slug: None, curseforge_id: Some(4464) },
];

/// MineMev 常用投影标签（id 字段直接对应 MineMev API 的 tags 参数值）
pub const SCHEMATIC_CATEGORIES: &[(&str, &str, &str)] = &[
    ("Iron Golem", "刷铁机", "Iron Farm"),
    ("Raid Farm", "袭击塔", "Raid Farm"),
    ("Gold", "刷金塔", "Gold Farm"),
    ("Auto Crafting", "自动合成", "Auto Crafting"),
    ("Furnace Array", "熔炉阵列", "Furnace Array"),
    ("Storage Peripherals", "仓库外设", "Storage"),
    ("Tree Farm", "树场", "Tree Farm"),
    ("Witch", "女巫塔", "Witch Farm"),
    ("Early Game", "前期", "Early Game"),
    ("Mid Game", "中期", "Mid Game"),
    ("Late Game", "后期", "Late Game"),
];

fn all_categories_for(kind: ContentKind) -> &'static [ContentCategory] {
    match kind {
        ContentKind::Mod => MOD_CATEGORIES,
        ContentKind::Shader => SHADER_CATEGORIES,
        ContentKind::ResourcePack => RESOURCEPACK_CATEGORIES,
        ContentKind::Modpack => MODPACK_CATEGORIES,
        ContentKind::World => WORLD_CATEGORIES,
        ContentKind::Schematic => &[],
    }
}

/// 返回指定内容类型与平台支持的分类列表
pub fn categories_for(kind: ContentKind, platform: ModPlatform) -> Vec<&'static ContentCategory> {
    all_categories_for(kind)
        .iter()
        .filter(|c| match platform {
            ModPlatform::Modrinth => c.modrinth_slug.is_some(),
            ModPlatform::CurseForge => c.curseforge_id.is_some(),
        })
        .collect()
}

/// 按分类 ID 查找内容分类定义
pub fn find_category(kind: ContentKind, id: &str) -> Option<&'static ContentCategory> {
    all_categories_for(kind).iter().find(|c| c.id == id)
}

/// 内容搜索默认单页数量
pub const CONTENT_PAGE_SIZE: usize = 50;

/// 统一的内容搜索结果（Mod / Shader / Modpack / World）
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ModSearchResult {
    pub platform: ModPlatform,
    pub id: String,
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub downloads: u64,
    pub website_url: String,
    pub icon_url: Option<String>,
    pub categories: Vec<String>,
}

/// 分页搜索结果响应
#[derive(Debug, Clone)]
pub struct ModSearchPage {
    pub results: Vec<ModSearchResult>,
    pub total_count: usize,
    pub page: usize,
    pub page_size: usize,
    pub notice: Option<String>,
}

/// 统一计算分页总页数（至少 1 页）
pub fn calc_total_pages(total_count: usize, page_size: usize) -> usize {
    if total_count == 0 {
        1
    } else {
        total_count.div_ceil(page_size.max(1))
    }
}

impl ModSearchPage {
    /// 计算总页数（至少 1 页）
    #[allow(dead_code)]
    pub fn total_pages(&self) -> usize {
        calc_total_pages(self.total_count, self.page_size)
    }
}

/// 模组依赖类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModDependencyType {
    Required,
    Optional,
    Incompatible,
    Embedded,
}

/// 模组前置/依赖项
#[derive(Debug, Clone)]
pub struct ModDependency {
    pub project_id: String,
    pub version_id: Option<String>,
    pub dependency_type: ModDependencyType,
}

/// 统一的文件版本条目
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ModFileVersion {
    pub platform: ModPlatform,
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub file_name: String,
    pub download_url: Option<String>,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub dependencies: Vec<ModDependency>,
    pub website_url: String,
}

/// 本地 mods/ 目录中的文件条目
#[derive(Debug, Clone)]
pub struct LocalModFile {
    pub file_name: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub size_bytes: u64,
}

/// 本地 shaderpacks/ 目录中的光影包条目
#[derive(Debug, Clone)]
pub struct LocalShaderFile {
    pub file_name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub enabled: bool,
    pub size_bytes: u64,
}

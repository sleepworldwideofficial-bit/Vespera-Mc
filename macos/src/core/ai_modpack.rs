use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::DownloadSource;
use crate::core::download::{is_cancelled_err, DownloadControl};
use crate::core::game_config::{
    apply_config_patches, collect_config_snapshot_for_ai, ApplyPatchSummary, ConfigPatch,
};
use crate::core::java::JavaInstallation;
use crate::core::mod_dedup::ModDedupIndex;
use crate::core::modpacks::install_base_for_pack;
use crate::core::mods::{
    download_curseforge_with_deps_indexed, download_modrinth_with_deps_indexed,
    fetch_curseforge_files, fetch_modrinth_versions, search_curseforge, search_modrinth,
};
use crate::model::loader::LoaderKind;
use crate::model::mods::ContentKind;
use crate::model::task::{AppEvent, LogLine};
use crate::ui::i18n;

/// 整合包模组规模预设
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PackScale {
    Light,
    #[default]
    Balanced,
    Rich,
}

impl PackScale {
    pub fn display_name(self) -> &'static str {
        match self {
            PackScale::Light => i18n::tr("轻量 (10~15 个)", "Light (10-15)"),
            PackScale::Balanced => i18n::tr("均衡 (18~28 个)", "Balanced (18-28)"),
            PackScale::Rich => i18n::tr("丰富 (30~42 个)", "Rich (30-42)"),
        }
    }

    fn count_hint(self) -> &'static str {
        match self {
            PackScale::Light => "10 到 15 个精选核心 Mod",
            PackScale::Balanced => "18 到 28 个均衡互补 Mod",
            PackScale::Rich => "30 到 42 个内容丰富的 Mod",
        }
    }
}

/// 平衡性与难度倾向
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BalanceStyle {
    Casual,
    #[default]
    Standard,
    Hardcore,
}

impl BalanceStyle {
    pub fn display_name(self) -> &'static str {
        match self {
            BalanceStyle::Casual => i18n::tr("休闲养老", "Casual"),
            BalanceStyle::Standard => i18n::tr("标准均衡", "Balanced"),
            BalanceStyle::Hardcore => i18n::tr("硬核挑战", "Hardcore"),
        }
    }
}

/// 玩家输入的 AI 制作整合包需求
#[derive(Debug, Clone)]
pub struct AiModpackRequest {
    pub prompt: String,
    /// 为空表示交由 DeepSeek 自动决定
    pub mc_version_pref: String,
    /// 为 None 表示交由 DeepSeek 自动决定
    pub loader_pref: Option<LoaderKind>,
    pub scale: PackScale,
    pub balance_style: BalanceStyle,
    pub include_perf_mods: bool,
    pub auto_apply_configs: bool,
}

impl Default for AiModpackRequest {
    fn default() -> Self {
        Self {
            prompt: String::new(),
            mc_version_pref: String::new(),
            loader_pref: None,
            scale: PackScale::Balanced,
            balance_style: BalanceStyle::Standard,
            include_perf_mods: true,
            auto_apply_configs: true,
        }
    }
}

/// 蓝图中的单个 Mod 规划项
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiModSpec {
    pub name: String,
    pub modrinth_query: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default = "default_true")]
    pub required: bool,
    /// UI 预览勾选状态（默认选中）
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// 推荐的游戏规则（gamerule）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiGameruleSpec {
    pub rule: String,
    pub value: String,
    #[serde(default)]
    pub reason: String,
}

/// 预配置与平衡性调整项
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfigTweakSpec {
    #[serde(default)]
    pub rel_path: String,
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub reason: String,
}

/// DeepSeek 生成的完整整合包蓝图
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiModpackPlan {
    pub pack_name: String,
    pub summary: String,
    pub mc_version: String,
    pub loader: LoaderKind,
    pub recommended_ram_mb: u32,
    pub mods: Vec<AiModSpec>,
    pub options_tweaks: Vec<AiConfigTweakSpec>,
    pub config_tweaks: Vec<AiConfigTweakSpec>,
    pub gamerules: Vec<AiGameruleSpec>,
    pub balance_notes: String,
}

/// AI 整合包自动构建完成报告
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiBuildReport {
    pub instance_id: String,
    pub pack_name: String,
    pub mc_version: String,
    pub loader: LoaderKind,
    pub installed_mods: Vec<String>,
    pub extra_deps_count: usize,
    pub skipped_duplicates: Vec<String>,
    pub unavailable_mods: Vec<String>,
    pub config_applied: usize,
    pub config_details: Vec<String>,
    pub balance_notes: String,
    pub gamerules: Vec<AiGameruleSpec>,
    pub recommended_ram_mb: u32,
}

#[derive(Debug, Deserialize)]
struct ChatResp {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    content: String,
}

/// 阶段 A：调用 DeepSeek API 根据玩家需求生成结构化整合包蓝图
pub async fn generate_modpack_plan(
    client: &Client,
    api_key: &str,
    req: &AiModpackRequest,
    available_javas: &[JavaInstallation],
    system_ram_mb: u32,
) -> Result<AiModpackPlan> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("请先在「外观与设置」填入你的 DeepSeek API Key");
    }
    let demand = req.prompt.trim();
    if demand.is_empty() {
        bail!("请先输入你想游玩的整合包需求描述");
    }

    let mut java_majors: Vec<u32> = available_javas.iter().map(|j| j.major).collect();
    java_majors.sort_unstable();
    java_majors.dedup();
    let java_hint = if java_majors.is_empty() {
        "未知（请优先推荐 1.20.1 或 1.21.1）".to_string()
    } else {
        format!("{java_majors:?}")
    };

    let mc_pref = if req.mc_version_pref.trim().is_empty() {
        "由你根据需求与 Mod 生态最佳适配自动决定（优先 1.20.1 或 1.21.1）".to_string()
    } else {
        format!("必须使用 {}", req.mc_version_pref.trim())
    };

    let loader_pref = match req.loader_pref {
        Some(LoaderKind::Fabric) => "必须使用 fabric",
        Some(LoaderKind::Forge) => "必须使用 forge",
        Some(LoaderKind::NeoForge) => "必须使用 neoforge",
        _ => "由你根据需求与 Mod 生态自动选择 fabric / forge / neoforge（避免 vanilla）",
    };

    let perf_note = if req.include_perf_mods {
        "请包含该加载器对应的核心优化模组（Fabric/NeoForge 用 sodium + lithium + ferrite-core + entityculling + immediatelyfast + modernfix；Forge 用 embeddium + ferrite-core + entityculling + immediatelyfast + modernfix）。"
    } else {
        "无需强行塞入大量性能优化模组，聚焦玩法内容本身。"
    };

    let user_prompt = format!(
        "请作为资深 Minecraft 整合包制作人，根据玩家需求设计一套完整、稳定、平衡且尽量都能在 Modrinth 找到的整合包方案。\n\n\
         【玩家需求】\n{demand}\n\n\
         【环境与约束】\n\
         - 本机物理内存：{system_ram_mb} MB（recommended_ram_mb 不要超过 {} MB）\n\
         - 本机已安装 Java 主版本：{java_hint}\n\
         - Minecraft 版本要求：{mc_pref}\n\
         - 加载器要求：{loader_pref}\n\
         - 模组规模：{} \n\
         - 难度与平衡倾向：{}\n\
         - 性能要求：{perf_note}\n\
         - 严禁同时列入互相冲突的渲染引擎（例如 sodium 与 embeddium/rubidium/optifine，iris 与 oculus，lithium 与 radium/canary）。\n\
         - modrinth_query 必须填写准确的 Modrinth 项目 slug 或常见英文名（如 create、farmers-delight、jei、appleskin、waystones、jade、xaeros-minimap、sodium、lithium 等）。\n\
         - options_tweaks 只写原版 options.txt 的合法键名（如 renderDistance、simulationDistance、maxFps、entityShadows、particles、ao、enableVsync、fov）。\n\
         - config_tweaks 可提供 3~8 条关键 Mod 配置建议（rel_path 必须以 `config/` 开头，后缀为 `.json`/`.toml`/`.properties`）。\n\
         - 请给出 3~6 条平衡性 gamerules（如 keepInventory、doMobSpawning、mobGriefing、playersSleepingPercentage 等）。\n\n\
         严格返回合法 JSON 对象，字段结构如下：\n\
         {{\n\
           \"pack_name\": \"简洁有诗意的整合包名称（中英文均可，不超过24字）\",\n\
           \"summary\": \"一句话特色简介\",\n\
           \"mc_version\": \"1.20.1\",\n\
           \"loader\": \"fabric\",\n\
           \"recommended_ram_mb\": 4096,\n\
           \"mods\": [\n\
             {{\"name\":\"中文或英文名\",\"modrinth_query\":\"slug\",\"category\":\"核心/优化/科技/魔法/冒险/生活/工具\",\"reason\":\"简短选入理由\",\"required\":false}}\n\
           ],\n\
           \"options_tweaks\": [\n\
             {{\"rel_path\":\"options.txt\",\"key\":\"renderDistance\",\"value\":\"10\",\"reason\":\"原因\"}}\n\
           ],\n\
           \"config_tweaks\": [\n\
             {{\"rel_path\":\"config/example.json\",\"key\":\"someKey\",\"value\":\"true\",\"reason\":\"原因\"}}\n\
           ],\n\
           \"gamerules\": [\n\
             {{\"rule\":\"keepInventory\",\"value\":\"true\",\"reason\":\"原因\"}}\n\
           ],\n\
           \"balance_notes\": \"整合包游玩路线与平衡性调优说明（150字内）\"\n\
         }}",
        ((system_ram_mb as f32 * 0.65) as u32).clamp(2048, 8192),
        req.scale.count_hint(),
        req.balance_style.display_name(),
    );

    let req_body = serde_json::json!({
        "model": "deepseek-chat",
        "temperature": 0.35,
        "response_format": { "type": "json_object" },
        "messages": [
            {
                "role": "system",
                "content": "你是精通 Minecraft 1.19~1.21 模组生态、加载器兼容性与数值平衡的整合包设计师。只输出合法 JSON，不输出任何 Markdown 或多余解释。"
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
        .timeout(Duration::from_secs(75))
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
        let preview: String = body.chars().take(200).collect();
        bail!("DeepSeek 接口返回 HTTP {status}: {preview}");
    }

    let parsed: ChatResp = resp.json().await.context("解析 DeepSeek 响应失败")?;
    let content = parsed
        .choices
        .into_iter()
        .next()
        .map(|c| c.message.content)
        .unwrap_or_default();

    let mut plan = parse_ai_modpack_plan_json(&content)?;
    // 若用户显式指定了版本/加载器，强制覆盖避免 AI 偶发忽略约束
    if !req.mc_version_pref.trim().is_empty() {
        plan.mc_version = req.mc_version_pref.trim().to_string();
    }
    if let Some(ld) = req.loader_pref.filter(|l| *l != LoaderKind::Vanilla) {
        plan.loader = ld;
    }
    Ok(plan)
}

fn strip_code_fences(raw: &str) -> &str {
    raw.trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim()
}

/// 解析并校验 DeepSeek 返回的整合包蓝图 JSON（自动去重相同 query）
pub fn parse_ai_modpack_plan_json(raw: &str) -> Result<AiModpackPlan> {
    let clean = strip_code_fences(raw);
    let val: serde_json::Value =
        serde_json::from_str(clean).context("DeepSeek 返回的整合包方案不是合法 JSON")?;

    let pack_name = val
        .get("pack_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Vespera AI 整合包")
        .to_string();

    let summary = val
        .get("summary")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("由 DeepSeek 根据玩家需求自动定制")
        .to_string();

    let mc_version = val
        .get("mc_version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1.20.1")
        .to_string();

    let loader_str = val
        .get("loader")
        .and_then(|v| v.as_str())
        .unwrap_or("fabric")
        .trim()
        .to_lowercase();
    let loader = match loader_str.as_str() {
        s if s.contains("neoforge") => LoaderKind::NeoForge,
        s if s.contains("forge") => LoaderKind::Forge,
        _ => LoaderKind::Fabric,
    };

    let recommended_ram_mb = val
        .get("recommended_ram_mb")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(2048, 12288) as u32)
        .unwrap_or(4096);

    let mut seen_queries = HashSet::new();
    let mut mods = Vec::new();
    if let Some(arr) = val.get("mods").and_then(|v| v.as_array()) {
        for item in arr {
            let query = item
                .get("modrinth_query")
                .or_else(|| item.get("slug"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&query)
                .to_string();
            if query.is_empty() {
                continue;
            }
            let norm_q = query.to_lowercase();
            if !seen_queries.insert(norm_q) {
                continue;
            }
            let category = item
                .get("category")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("玩法")
                .to_string();
            let reason = item
                .get("reason")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let required = item
                .get("required")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            mods.push(AiModSpec {
                name,
                modrinth_query: query,
                category,
                reason,
                required,
                enabled: true,
            });
        }
    }

    let options_tweaks = parse_tweaks_array(val.get("options_tweaks"), Some("options.txt"));
    let config_tweaks = parse_tweaks_array(val.get("config_tweaks"), None);

    let mut gamerules = Vec::new();
    if let Some(arr) = val.get("gamerules").and_then(|v| v.as_array()) {
        for item in arr {
            let rule = item
                .get("rule")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let value = json_scalar_to_string(item.get("value"));
            if rule.is_empty() || value.is_empty() {
                continue;
            }
            let reason = item
                .get("reason")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            gamerules.push(AiGameruleSpec {
                rule,
                value,
                reason,
            });
        }
    }

    let balance_notes = val
        .get("balance_notes")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();

    Ok(AiModpackPlan {
        pack_name,
        summary,
        mc_version,
        loader,
        recommended_ram_mb,
        mods,
        options_tweaks,
        config_tweaks,
        gamerules,
        balance_notes,
    })
}

fn parse_tweaks_array(
    arr_val: Option<&serde_json::Value>,
    force_rel_path: Option<&str>,
) -> Vec<AiConfigTweakSpec> {
    let mut out = Vec::new();
    let Some(arr) = arr_val.and_then(|v| v.as_array()) else {
        return out;
    };
    for item in arr {
        let key = item
            .get("key")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let value = json_scalar_to_string(item.get("value"));
        if key.is_empty() || value.is_empty() {
            continue;
        }
        let rel_path = match force_rel_path {
            Some(fp) => fp.to_string(),
            None => item
                .get("rel_path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string(),
        };
        if rel_path.is_empty() {
            continue;
        }
        let reason = item
            .get("reason")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        out.push(AiConfigTweakSpec {
            rel_path,
            key,
            value,
            reason,
        });
    }
    out
}

fn json_scalar_to_string(v: Option<&serde_json::Value>) -> String {
    match v {
        Some(serde_json::Value::String(s)) => s.trim().to_string(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// 阶段 B：端到端自动构建整合包（安装 MC+加载器 → 搜索/安装去重 Mod → 写入配置 → 生成档案）
#[allow(clippy::too_many_arguments)]
pub async fn build_ai_modpack(
    client: &Client,
    game_dir: &Path,
    plan: &AiModpackPlan,
    auto_apply_configs: bool,
    javas: &[JavaInstallation],
    source: DownloadSource,
    prefer_mcim: bool,
    concurrency: usize,
    cf_api_key: &str,
    ctrl: Option<Arc<DownloadControl>>,
    tx: &UnboundedSender<AppEvent>,
) -> Result<AiBuildReport> {
    let selected_mods: Vec<&AiModSpec> = plan.mods.iter().filter(|m| m.enabled).collect();
    let total_steps = selected_mods.len() + 2;

    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!(
            "正在安装底包 MC {} + {}（自动创建独立实例）...",
            plan.mc_version,
            plan.loader.display_name()
        ),
        completed: 0,
        total: total_steps,
    });
    let _ = tx.send(AppEvent::GameLog(LogLine::from_text(format!(
        "[AI 整合包] 开始构建「{}」(MC {} · {}，共 {} 个拟装 Mod)",
        plan.pack_name,
        plan.mc_version,
        plan.loader.display_name(),
        selected_mods.len()
    ))));

    // 1. 安装 MC 原版 + 最新稳定加载器（Fabric 自动补齐去重后的 Fabric API）
    let instance_id = install_base_for_pack(
        client,
        game_dir,
        &plan.pack_name,
        &plan.mc_version,
        plan.loader,
        None,
        plan.loader == LoaderKind::Fabric,
        javas,
        source,
        concurrency,
        ctrl.clone(),
        tx,
    )
    .await?;

    let instance_dir = game_dir.join("versions").join(&instance_id);
    let mods_dir = instance_dir.join("mods");
    tokio::fs::create_dir_all(&mods_dir).await?;

    // 2. 并发解析全部拟装 Mod 的下载地址（4 并发），再通过共享 dedup 索引安全去重安装
    let mut dedup = ModDedupIndex::load(&mods_dir);
    let loader_slug = plan.loader.slug();
    let mut installed_mods = Vec::new();
    let mut extra_deps_count = 0usize;
    let mut skipped_duplicates = Vec::new();
    let mut unavailable_mods = Vec::new();

    enum ResolvedAiMod {
        Modrinth(crate::model::mods::ModFileVersion, Option<String>),
        CurseForge(crate::model::mods::ModFileVersion, String),
        None,
    }

    let resolve_sem = Arc::new(tokio::sync::Semaphore::new(4));
    let mut resolve_handles = Vec::with_capacity(selected_mods.len());
    for spec in &selected_mods {
        let sem = resolve_sem.clone();
        let cli = client.clone();
        let spec_owned = (*spec).clone();
        let mc_ver = plan.mc_version.clone();
        let loader = plan.loader;
        let ld_slug = loader_slug.to_string();
        let cf_key = cf_api_key.to_string();
        let ctrl_c = ctrl.clone();

        resolve_handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.ok();
            if ctrl_c.as_ref().is_some_and(|c| c.is_cancelled()) {
                return (spec_owned, ResolvedAiMod::None);
            }
            let query_slug = spec_owned.modrinth_query.trim().to_lowercase();

            // 2.1 直接按 slug/project_id 查询 Modrinth
            if let Ok(vers) = fetch_modrinth_versions(
                &cli,
                &query_slug,
                Some(&mc_ver),
                Some(&ld_slug),
                prefer_mcim,
            )
            .await
            {
                if let Some(first) = vers.into_iter().next() {
                    return (
                        spec_owned,
                        ResolvedAiMod::Modrinth(first, Some(query_slug)),
                    );
                }
            }

            // 2.2 关键词回退搜索 Modrinth
            if let Ok(page) = search_modrinth(
                &cli,
                ContentKind::Mod,
                &spec_owned.modrinth_query,
                Some(&mc_ver),
                Some(&ld_slug),
                None,
                0,
                5,
                prefer_mcim,
            )
            .await
            {
                if let Some(best) = page.results.into_iter().next() {
                    if let Ok(vers) = fetch_modrinth_versions(
                        &cli,
                        &best.id,
                        Some(&mc_ver),
                        Some(&ld_slug),
                        prefer_mcim,
                    )
                    .await
                    {
                        if let Some(first) = vers.into_iter().next() {
                            return (
                                spec_owned,
                                ResolvedAiMod::Modrinth(first, Some(best.slug)),
                            );
                        }
                    }
                }
            }

            // 2.3 Modrinth 无适配且配了 Key 时回退 CurseForge
            if !cf_key.trim().is_empty() {
                if let Ok(page) = search_curseforge(
                    &cli,
                    &cf_key,
                    ContentKind::Mod,
                    &spec_owned.modrinth_query,
                    Some(&mc_ver),
                    Some(loader),
                    None,
                    0,
                    5,
                )
                .await
                {
                    if let Some(best) = page.results.into_iter().next() {
                        if let Ok(files) = fetch_curseforge_files(
                            &cli,
                            &cf_key,
                            &best.id,
                            Some(&mc_ver),
                            Some(loader),
                        )
                        .await
                        {
                            if let Some(first) =
                                files.into_iter().find(|f| f.download_url.is_some())
                            {
                                return (spec_owned, ResolvedAiMod::CurseForge(first, best.slug));
                            }
                        }
                    }
                }
            }

            (spec_owned, ResolvedAiMod::None)
        }));
    }

    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: format!(
            "正在并发匹配 {} 个 Mod 的适配版本...",
            selected_mods.len()
        ),
        completed: 1,
        total: total_steps,
    });

    let mut resolved_list = Vec::with_capacity(selected_mods.len());
    for h in resolve_handles {
        if let Ok(item) = h.await {
            resolved_list.push(item);
        }
    }

    for (idx, (spec, resolved)) in resolved_list.into_iter().enumerate() {
        if ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
            bail!(crate::core::download::DOWNLOAD_CANCELLED_MSG);
        }
        let _ = tx.send(AppEvent::TaskProgress {
            task_id: 0,
            message: format!(
                "正在安装并查重 Mod ({}/{}): {} [{}]",
                idx + 1,
                selected_mods.len(),
                spec.name,
                spec.modrinth_query
            ),
            completed: idx + 1,
            total: total_steps,
        });

        match resolved {
            ResolvedAiMod::Modrinth(ver, slug_opt) => {
                match download_modrinth_with_deps_indexed(
                    client,
                    &ver,
                    slug_opt.as_deref(),
                    &mods_dir,
                    Some(&plan.mc_version),
                    Some(loader_slug),
                    prefer_mcim,
                    ctrl.as_ref(),
                    &mut dedup,
                    tx,
                )
                .await
                {
                    Ok(outcome) => {
                        extra_deps_count += outcome.extra_deps_installed;
                        skipped_duplicates.extend(outcome.skipped_duplicates);
                        if outcome.installed_main {
                            installed_mods.push(format!("{} ({})", spec.name, ver.file_name));
                        }
                    }
                    Err(e) if is_cancelled_err(&e) => return Err(e),
                    Err(e) => {
                        unavailable_mods.push(format!("{}（下载失败: {e}）", spec.name));
                    }
                }
            }
            ResolvedAiMod::CurseForge(cf_file, slug) => {
                match download_curseforge_with_deps_indexed(
                    client,
                    cf_api_key,
                    &cf_file,
                    Some(&slug),
                    &mods_dir,
                    Some(&plan.mc_version),
                    Some(plan.loader),
                    prefer_mcim,
                    ctrl.as_ref(),
                    &mut dedup,
                    tx,
                )
                .await
                {
                    Ok(outcome) => {
                        extra_deps_count += outcome.extra_deps_installed;
                        skipped_duplicates.extend(outcome.skipped_duplicates);
                        if outcome.installed_main {
                            installed_mods.push(format!("{} ({})", spec.name, cf_file.file_name));
                        }
                    }
                    Err(e) if is_cancelled_err(&e) => return Err(e),
                    Err(e) => {
                        unavailable_mods.push(format!("{}（CF 下载失败: {e}）", spec.name));
                    }
                }
            }
            ResolvedAiMod::None => {
                unavailable_mods.push(format!(
                    "{}（未找到 MC {} {} 适配）",
                    spec.name,
                    plan.mc_version,
                    plan.loader.display_name()
                ));
            }
        }
    }

    // 3. 自动应用游戏配置与平衡性预调优（保留 .bak 备份）
    let mut config_applied = 0usize;
    let mut config_details = Vec::new();
    if auto_apply_configs {
        let _ = tx.send(AppEvent::TaskProgress {
            task_id: 0,
            message: "正在应用游戏配置与平衡性预设...".to_string(),
            completed: total_steps - 1,
            total: total_steps,
        });
        let mut patches = Vec::new();
        for t in &plan.options_tweaks {
            patches.push(ConfigPatch {
                rel_path: "options.txt".to_string(),
                key: t.key.clone(),
                value: t.value.clone(),
                reason: t.reason.clone(),
            });
        }
        for t in &plan.config_tweaks {
            patches.push(ConfigPatch {
                rel_path: t.rel_path.clone(),
                key: t.key.clone(),
                value: t.value.clone(),
                reason: t.reason.clone(),
            });
        }
        let summary = apply_config_patches(&instance_dir, &patches, true);
        config_applied = summary.applied;
        config_details = summary.details;
    }

    let report = AiBuildReport {
        instance_id: instance_id.clone(),
        pack_name: plan.pack_name.clone(),
        mc_version: plan.mc_version.clone(),
        loader: plan.loader,
        installed_mods,
        extra_deps_count,
        skipped_duplicates,
        unavailable_mods,
        config_applied,
        config_details,
        balance_notes: plan.balance_notes.clone(),
        gamerules: plan.gamerules.clone(),
        recommended_ram_mb: plan.recommended_ram_mb,
    };

    // 4. 保存整合包档案 `vespera-modpack.json`
    let manifest_path = instance_dir.join("vespera-modpack.json");
    if let Ok(json) = serde_json::to_string_pretty(&report) {
        let _ = tokio::fs::write(&manifest_path, json).await;
    }

    let _ = tx.send(AppEvent::TaskProgress {
        task_id: 0,
        message: "AI 整合包构建完成".to_string(),
        completed: total_steps,
        total: total_steps,
    });

    Ok(report)
}

/// 阶段 C：读取实例真实存在的 `options.txt` 与 `config/`，交由 DeepSeek 进行针对性平衡性调参
pub async fn tune_instance_configs_with_deepseek(
    client: &Client,
    api_key: &str,
    run_dir: &Path,
    goal_prompt: &str,
) -> Result<ApplyPatchSummary> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("请先在「外观与设置」填入你的 DeepSeek API Key");
    }

    let snapshots = collect_config_snapshot_for_ai(run_dir, 14, 30);
    if snapshots.is_empty() {
        bail!("该实例暂无可调优的配置文件，请先启动一次游戏让模组生成 config/ 后再试。");
    }

    let goal = if goal_prompt.trim().is_empty() {
        "综合提升游戏流畅度与原版/模组数值平衡性，减少卡顿并优化新手生存体验"
    } else {
        goal_prompt.trim()
    };

    let user_prompt = format!(
        "以下是某 Minecraft 实例真实存在的配置文件快照。请根据玩家的调优目标，仅针对快照中【真实存在】的 `rel_path` 与 `key` 生成安全合理的修改建议。\n\n\
         【调优目标】\n{goal}\n\n\
         【注意事项】\n\
         - 只输出确实需要调整的项（一般 3~15 条），不要杜撰快照中不存在的文件或 key。\n\
         - value 必须符合原值类型（布尔用 true/false，数字用纯数字）。\n\
         - 严格返回合法 JSON：{{\"patches\":[{{\"rel_path\":\"...\",\"key\":\"...\",\"value\":\"...\",\"reason\":\"简短中文理由\"}}]}}\n\n\
         【当前配置快照】\n{}",
        serde_json::to_string(&snapshots)?
    );

    let req_body = serde_json::json!({
        "model": "deepseek-chat",
        "temperature": 0.25,
        "response_format": { "type": "json_object" },
        "messages": [
            {
                "role": "system",
                "content": "你是精通 Minecraft 性能调优与模组平衡性的配置工程师。只输出合法 JSON。"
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
        .timeout(Duration::from_secs(60))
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

    let parsed: ChatResp = resp.json().await.context("解析 DeepSeek 响应失败")?;
    let content = parsed
        .choices
        .into_iter()
        .next()
        .map(|c| c.message.content)
        .unwrap_or_default();

    let patches = parse_tune_patches_json(&content)?;
    if patches.is_empty() {
        bail!("DeepSeek 未返回需要调整的配置项");
    }

    // 仅更新真实存在的配置文件并自动创建 .bak 备份
    Ok(apply_config_patches(run_dir, &patches, false))
}

fn parse_tune_patches_json(raw: &str) -> Result<Vec<ConfigPatch>> {
    let clean = strip_code_fences(raw);
    let val: serde_json::Value =
        serde_json::from_str(clean).context("DeepSeek 返回的调优建议不是合法 JSON")?;
    let Some(arr) = val.get("patches").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in arr {
        let rel_path = item
            .get("rel_path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let key = item
            .get("key")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let value = json_scalar_to_string(item.get("value"));
        if rel_path.is_empty() || key.is_empty() || value.is_empty() {
            continue;
        }
        let reason = item
            .get("reason")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        out.push(ConfigPatch {
            rel_path,
            key,
            value,
            reason,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::game_config::has_config_backup;

    #[test]
    fn test_parse_ai_modpack_plan_dedup_and_fences() {
        let raw = r#"```json
        {
          "pack_name": "暮星科技田园",
          "summary": "轻松科技与农夫乐事",
          "mc_version": "1.20.1",
          "loader": "Fabric",
          "recommended_ram_mb": 4096,
          "mods": [
            {"name":"Sodium","modrinth_query":"sodium","category":"优化","reason":"提升帧率"},
            {"name":"Sodium Duplicate","modrinth_query":"SODIUM","category":"优化","reason":"重复项"},
            {"name":"Farmer's Delight","modrinth_query":"farmers-delight-refabricated","category":"生活","reason":"种田烹饪"}
          ],
          "options_tweaks": [
            {"key":"renderDistance","value":10,"reason":"均衡视距"}
          ],
          "config_tweaks": [
            {"rel_path":"config/custom.json","key":"mobScale","value":0.8,"reason":"降低难度"}
          ],
          "gamerules": [
            {"rule":"keepInventory","value":true,"reason":"防掉落"}
          ],
          "balance_notes": "适合轻松生存"
        }
        ```"#;

        let plan = parse_ai_modpack_plan_json(raw).unwrap();
        assert_eq!(plan.pack_name, "暮星科技田园");
        assert_eq!(plan.mc_version, "1.20.1");
        assert_eq!(plan.loader, LoaderKind::Fabric);
        assert_eq!(plan.mods.len(), 2, "重复的 SODIUM 应自动去重");
        assert_eq!(plan.options_tweaks[0].rel_path, "options.txt");
        assert_eq!(plan.options_tweaks[0].value, "10");
        assert_eq!(plan.config_tweaks[0].value, "0.8");
        assert_eq!(plan.gamerules[0].value, "true");
    }

    #[test]
    fn test_apply_config_patches_create_and_backup() {
        let dir = std::env::temp_dir().join(format!("vespera_ai_patch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config")).unwrap();

        // 1. 预先存在的 JSON 文件修改应保留 .bak 备份
        let existing_json = dir.join("config").join("balance.json");
        std::fs::write(&existing_json, "{\n  \"difficulty\": 2,\n  \"keepLoot\": false\n}\n")
            .unwrap();

        let patches = vec![
            ConfigPatch {
                rel_path: "options.txt".to_string(),
                key: "renderDistance".to_string(),
                value: "8".to_string(),
                reason: "提升帧率".to_string(),
            },
            ConfigPatch {
                rel_path: "config/balance.json".to_string(),
                key: "difficulty".to_string(),
                value: "1".to_string(),
                reason: "更友好".to_string(),
            },
            ConfigPatch {
                rel_path: "config/new_mod.toml".to_string(),
                key: "combat.damageMultiplier".to_string(),
                value: "0.85".to_string(),
                reason: "平滑战斗".to_string(),
            },
            ConfigPatch {
                rel_path: "../evil.txt".to_string(),
                key: "a".to_string(),
                value: "b".to_string(),
                reason: "非法路径应拦截".to_string(),
            },
        ];

        let summary = apply_config_patches(&dir, &patches, true);
        assert_eq!(summary.applied, 3);
        assert_eq!(summary.skipped, 1);
        assert!(has_config_backup(&existing_json));

        let opts = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(opts.contains("renderDistance:8"));
        let bal = std::fs::read_to_string(&existing_json).unwrap();
        assert!(bal.contains("\"difficulty\": 1"));
        let toml_text = std::fs::read_to_string(dir.join("config/new_mod.toml")).unwrap();
        assert!(toml_text.contains("[combat]") && toml_text.contains("damageMultiplier = 0.85"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

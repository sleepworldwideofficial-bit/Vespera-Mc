use eframe::egui;
use reqwest::Client;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::sync::Semaphore;

use crate::config::{extract_mc_version_hint, Config, DownloadSource};
use crate::core::ai_modpack::{
    build_ai_modpack, generate_modpack_plan, tune_instance_configs_with_deepseek, AiBuildReport,
    AiModpackPlan, AiModpackRequest,
};
use crate::core::auth::{
    authenticate_yggdrasil, ensure_authlib_injector_jar, login_microsoft_with_code,
    poll_ms_device_code, refresh_microsoft_account, refresh_yggdrasil_account,
    start_ms_device_code, MsDeviceCodeInfo, YggdrasilAuthResult,
};
use crate::core::download::{
    build_http_client, download_file_fastest, is_cancelled_err, probe_mc_download_source,
    probe_mod_download_speed, DownloadControl, DownloadItem, FastestModSource, SpeedProbeResult,
    DOWNLOAD_CANCELLED_MSG,
};
use crate::core::fabric::{fetch_fabric_loaders, install_fabric};
use crate::core::forge::{fetch_forge_versions, install_forge};
use crate::core::game_config::{
    load_config_file, lookup_schema, scan_instance_configs, translate_config_keys_deepseek,
    ApplyPatchSummary, ConfigFileInfo, ConfigTranslateCache, ConfigTranslation, ParsedConfig,
};
use crate::core::hardware::{detect_hardware, HardwareInfo};
use crate::core::icons::{fetch_and_decode_icon, icon_cache_key};
use crate::core::java::{scan_java, select_best_java, JavaInstallation};
use crate::core::launcher::{build_launch_command, launch_game};
use crate::core::minecraft::{
    fetch_manifest, infer_java_major_from_mc, install_vanilla, load_merged_version,
    scan_installed_versions,
};
use crate::core::mod_dedup::{scan_local_duplicates, LocalDuplicateGroup, ModDedupIndex};
use crate::core::modpacks::{
    export_mrpack, import_modpack, pick_modpack_file_macos, ModpackExportOptions,
};
use crate::core::mods::{
    download_content_file, download_curseforge_with_deps, download_modrinth_with_deps,
    download_modrinth_with_deps_indexed, fetch_curseforge_files, fetch_modrinth_versions,
    list_local_mods, list_local_resourcepacks, list_local_shaders, search_curseforge,
    search_modrinth, CfKeyStatus,
};
use crate::core::neoforge::{fetch_neoforge_versions, install_neoforge};
use crate::core::perf::{detect_system_memory_mb, OptionsPerfLevel};
use crate::core::platform;
use crate::core::schematics::{
    download_schematic_file, fetch_minemev_files, import_schematic_file,
    pick_schematic_file_macos, scan_local_schematics, search_minemev_schematics,
    LocalSchematicInfo, SchematicFileEntry, SchematicSearchResult,
};
use crate::core::skins::{
    import_skin_for_account, pick_skin_png_macos, render_skin_head_rgba, sync_skin_resource_pack,
};
use crate::core::translate::{
    is_mostly_chinese, make_cache_key, translate_batch, TranslationCache,
};
use crate::core::worlds::{
    import_world_zip, pick_zip_file_macos, scan_worlds, WorldEditPatch, WorldInfo,
};
use crate::model::account::{Account, AccountType};
use crate::model::loader::{
    FabricLoaderEntry, ForgeVersionEntry, LoaderKind, NeoForgeVersionEntry,
};
use crate::model::minecraft::{InstalledVersion, VersionSummary};
use crate::model::mods::{
    find_category, ContentKind, LocalModFile, LocalShaderFile, ModFileVersion, ModPlatform,
    ModSearchResult, CONTENT_PAGE_SIZE,
};
use crate::model::task::{AppEvent, DownloadTask, LogLine, TaskStatus};
use crate::ui;
use crate::ui::theme::{AccentTheme, SurfaceStyle};

const MAX_LOG_LINES: usize = 1200;
const MAX_ICON_TEXTURES: usize = 200;
const MAX_ICON_FAILED: usize = 300;
const MAX_HISTORY_TASKS: usize = 20;
const MAX_ICON_UPLOADS_PER_FRAME: usize = 4;

/// 侧边栏页面路由
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Accounts,
    Versions,
    DownloadMc,
    DownloadMods,
    AiModpack,
    Performance,
    Logs,
    Settings,
}

/// 实例管理右侧子标签页
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceTab {
    Mods,
    Worlds,
    Shaders,
    ResourcePacks,
    Schematics,
    Configs,
    Tools,
}

/// Vespera 启动器主应用状态
pub struct LauncherApp {
    pub rt: Runtime,
    pub ctx: egui::Context,
    pub http: Client,
    pub tx: UnboundedSender<AppEvent>,
    pub rx: UnboundedReceiver<AppEvent>,

    pub config: Config,
    pub page: Page,
    pub page_switch_time: f64,
    last_theme_key: (AccentTheme, [u8; 3], SurfaceStyle),

    pub system_memory_mb: u32,
    pub hardware: HardwareInfo,
    pub javas: Vec<JavaInstallation>,
    pub installed_versions: Vec<InstalledVersion>,
    pub manifest: Vec<VersionSummary>,
    pub manifest_loading: bool,

    // 多任务并发下载队列
    pub tasks: Vec<DownloadTask>,
    next_task_id: u64,
    pub show_download_queue: bool,

    // Mod 下载最速线路测速
    pub speed_probe: Option<SpeedProbeResult>,
    pub speed_probing: bool,

    // 自动翻译缓存
    pub translated_descs: HashMap<String, String>,

    pub game_running: bool,
    pub running_version: Option<String>,
    pub logs: VecDeque<LogLine>,
    pub logs_auto_scroll: bool,
    pub toast: Option<(bool, String, Instant)>,

    // 账号页（微软正版 / 第三方外置 / 离线）
    pub account_tab: AccountType,
    pub new_account_name: String,
    pub skin_textures: HashMap<String, egui::TextureHandle>,
    pub ms_code_input: String,
    pub ms_logging_in: bool,
    pub ms_device_code: Option<MsDeviceCodeInfo>,
    pub ms_client_id_input: String,
    pub authlib_server_input: String,
    pub authlib_user_input: String,
    pub authlib_pass_input: String,
    pub authlib_logging_in: bool,
    pub authlib_pending_profiles: Option<YggdrasilAuthResult>,
    pub account_refreshing_id: Option<String>,
    pub launching_preparing: bool,

    // 实例与本地 Mod / 世界 / 光影 / 投影 / 配置编辑 / 整合包导出
    pub instance_tab: InstanceTab,
    pub confirm_delete_version: Option<String>,
    pub local_mods: Vec<LocalModFile>,
    pub local_mod_duplicates: Vec<LocalDuplicateGroup>,
    pub confirm_delete_mod: Option<PathBuf>,
    pub local_shaders: Vec<LocalShaderFile>,
    pub confirm_delete_shader: Option<PathBuf>,
    pub local_resourcepacks: Vec<LocalShaderFile>,
    pub confirm_delete_rp: Option<PathBuf>,
    pub local_schematics: Vec<LocalSchematicInfo>,
    pub confirm_delete_schematic: Option<PathBuf>,
    pub renaming_schematic: Option<(PathBuf, String)>,
    pub worlds: Vec<WorldInfo>,
    pub editing_world: Option<(PathBuf, WorldEditPatch)>,
    pub confirm_delete_world: Option<PathBuf>,
    pub config_files: Vec<ConfigFileInfo>,
    pub active_config: Option<ParsedConfig>,
    pub config_search: String,
    pub config_only_untranslated: bool,
    pub config_translating: bool,
    pub config_translations: HashMap<String, ConfigTranslation>,
    pub world_search_query: String,
    pub world_searching: bool,
    pub world_search_results: Vec<ModSearchResult>,
    pub world_search_notice: Option<String>,
    pub selected_online_world: Option<ModSearchResult>,
    pub online_world_files: Vec<ModFileVersion>,
    pub world_url_input: String,
    pub clone_name_input: String,
    pub rename_name_input: String,
    pub show_export_pack: bool,
    pub export_pack_opts: ModpackExportOptions,

    // 下载 MC 页
    pub mc_search: String,
    pub show_snapshots: bool,
    pub show_old: bool,
    pub selected_mc_for_install: Option<String>,
    pub selected_loader: LoaderKind,
    pub install_fabric_api: bool,
    pub loader_loading: bool,
    pub fabric_loaders: Vec<FabricLoaderEntry>,
    pub selected_fabric_loader: Option<String>,
    pub forge_versions: Vec<ForgeVersionEntry>,
    pub selected_forge_version: Option<String>,
    pub neoforge_versions: Vec<NeoForgeVersionEntry>,
    pub selected_neoforge_version: Option<String>,

    // 内容下载中心（Mod / 光影包 / 整合包 / 世界地图）
    pub content_kind: ContentKind,
    pub mod_target_version: Option<String>,
    pub mod_platform: ModPlatform,
    pub mod_query: String,
    pub mod_mc_filter: String,
    pub mod_loader_filter: Option<LoaderKind>,
    pub shader_loader_filter: Option<String>,
    pub mod_category_filter: Option<String>,
    pub mod_results: Vec<ModSearchResult>,
    pub mod_page: usize,
    pub mod_total_hits: usize,
    pub mod_page_size: usize,
    pub mod_searching: bool,
    pub mod_notice: Option<String>,
    pub selected_mod: Option<ModSearchResult>,
    pub selected_mod_versions: Vec<ModFileVersion>,
    pub mod_versions_loading: bool,
    pub content_url_input: String,

    // 在线投影下载（MineMev）
    pub schematic_results: Vec<SchematicSearchResult>,
    pub schematic_page: usize,
    pub schematic_total_pages: usize,
    pub schematic_total_items: usize,
    pub schematic_searching: bool,
    pub selected_schematic: Option<SchematicSearchResult>,
    pub selected_schematic_files: Vec<SchematicFileEntry>,
    pub schematic_files_loading: bool,

    // 关于 / 免责声明弹窗与每次启动随机文艺简介
    pub show_disclaimer_modal: bool,
    pub mc_source_probed: Option<DownloadSource>,
    pub tagline_index: usize,

    // 内容图标缓存（LRU 上限控制显存与常驻内存，并分帧上传避免微卡顿）
    icon_sem: Arc<Semaphore>,
    icon_textures: HashMap<String, egui::TextureHandle>,
    icon_lru: VecDeque<String>,
    icon_pending: HashSet<String>,
    icon_failed: HashSet<String>,
    pending_icon_uploads: VecDeque<(String, usize, usize, Vec<u8>)>,

    // 性能优化页
    pub options_perf_level: OptionsPerfLevel,

    // DeepSeek AI 整合包工坊
    pub ai_req: AiModpackRequest,
    pub ai_plan: Option<AiModpackPlan>,
    pub ai_plan_generating: bool,
    pub ai_building: bool,
    pub ai_build_task_id: Option<u64>,
    pub ai_build_report: Option<AiBuildReport>,
    pub ai_tune_target_version: Option<String>,
    pub ai_tune_prompt: String,
    pub ai_config_tuning: bool,
    pub ai_last_tune_summary: Option<ApplyPatchSummary>,

    // CurseForge Key 诊断状态
    pub cf_key_status: Option<CfKeyStatus>,
    pub cf_key_testing: bool,
    pub cf_search_restricted: bool,

    // 设置页编辑缓冲
    pub game_dir_input: String,
    pub java_path_input: String,
    pub extra_jvm_input: String,
    pub cf_key_input: String,
    pub deepseek_key_input: String,
}

impl LauncherApp {
    pub fn new(rt: Runtime, ctx: egui::Context) -> Self {
        let mut config = Config::load();
        let tagline_index = ui::i18n::pick_next_tagline_index(config.last_tagline_index);
        config.last_tagline_index = Some(tagline_index);
        let _ = config.save();
        let (tx, rx) = mpsc::unbounded_channel();
        let http = build_http_client();
        let translated_descs = TranslationCache::load().map;
        let config_translations = ConfigTranslateCache::load().map;

        let game_dir_input = config.game_dir.to_string_lossy().into_owned();
        let java_path_input = config.java_path.clone();
        let extra_jvm_input = config.extra_jvm_args.clone();
        let cf_key_input = config.curseforge_api_key.clone();
        let deepseek_key_input = config.deepseek_api_key.clone();
        let ms_client_id_input = config.ms_client_id.clone();
        let show_disclaimer_modal = !config.disclaimer_accepted;
        let mod_target_version = config.selected_version.clone();
        let last_theme_key = (
            config.accent_theme,
            config.custom_accent_rgb,
            config.surface_style,
        );

        let mut app = Self {
            rt,
            ctx,
            http,
            tx,
            rx,
            config,
            page: Page::Home,
            page_switch_time: 0.0,
            last_theme_key,
            system_memory_mb: 8192,
            hardware: HardwareInfo::default(),
            javas: Vec::new(),
            installed_versions: Vec::new(),
            manifest: Vec::new(),
            manifest_loading: false,
            tasks: Vec::new(),
            next_task_id: 1,
            show_download_queue: false,
            speed_probe: None,
            speed_probing: false,
            translated_descs,
            game_running: false,
            running_version: None,
            logs: VecDeque::new(),
            logs_auto_scroll: true,
            toast: None,
            account_tab: AccountType::Microsoft,
            new_account_name: String::new(),
            skin_textures: HashMap::new(),
            ms_code_input: String::new(),
            ms_logging_in: false,
            ms_device_code: None,
            ms_client_id_input,
            authlib_server_input: "https://littleskin.cn/api/yggdrasil".to_string(),
            authlib_user_input: String::new(),
            authlib_pass_input: String::new(),
            authlib_logging_in: false,
            authlib_pending_profiles: None,
            account_refreshing_id: None,
            launching_preparing: false,
            instance_tab: InstanceTab::Mods,
            confirm_delete_version: None,
            local_mods: Vec::new(),
            local_mod_duplicates: Vec::new(),
            confirm_delete_mod: None,
            local_shaders: Vec::new(),
            confirm_delete_shader: None,
            local_resourcepacks: Vec::new(),
            confirm_delete_rp: None,
            local_schematics: Vec::new(),
            confirm_delete_schematic: None,
            renaming_schematic: None,
            worlds: Vec::new(),
            editing_world: None,
            confirm_delete_world: None,
            config_files: Vec::new(),
            active_config: None,
            config_search: String::new(),
            config_only_untranslated: false,
            config_translating: false,
            config_translations,
            world_search_query: String::new(),
            world_searching: false,
            world_search_results: Vec::new(),
            world_search_notice: None,
            selected_online_world: None,
            online_world_files: Vec::new(),
            world_url_input: String::new(),
            clone_name_input: String::new(),
            rename_name_input: String::new(),
            show_export_pack: false,
            export_pack_opts: ModpackExportOptions::default(),
            mc_search: String::new(),
            show_snapshots: false,
            show_old: false,
            selected_mc_for_install: None,
            selected_loader: LoaderKind::Vanilla,
            install_fabric_api: true,
            loader_loading: false,
            fabric_loaders: Vec::new(),
            selected_fabric_loader: None,
            forge_versions: Vec::new(),
            selected_forge_version: None,
            neoforge_versions: Vec::new(),
            selected_neoforge_version: None,
            content_kind: ContentKind::Mod,
            mod_target_version,
            mod_platform: ModPlatform::Modrinth,
            mod_query: String::new(),
            mod_mc_filter: String::new(),
            mod_loader_filter: None,
            shader_loader_filter: None,
            mod_category_filter: None,
            mod_results: Vec::new(),
            mod_page: 0,
            mod_total_hits: 0,
            mod_page_size: CONTENT_PAGE_SIZE,
            mod_searching: false,
            mod_notice: None,
            selected_mod: None,
            selected_mod_versions: Vec::new(),
            mod_versions_loading: false,
            content_url_input: String::new(),
            schematic_results: Vec::new(),
            schematic_page: 0,
            schematic_total_pages: 1,
            schematic_total_items: 0,
            schematic_searching: false,
            selected_schematic: None,
            selected_schematic_files: Vec::new(),
            schematic_files_loading: false,
            show_disclaimer_modal,
            mc_source_probed: None,
            tagline_index,
            icon_sem: Arc::new(Semaphore::new(4)),
            icon_textures: HashMap::new(),
            icon_lru: VecDeque::new(),
            icon_pending: HashSet::new(),
            icon_failed: HashSet::new(),
            pending_icon_uploads: VecDeque::new(),
            options_perf_level: OptionsPerfLevel::HighFps,
            ai_req: AiModpackRequest::default(),
            ai_plan: None,
            ai_plan_generating: false,
            ai_building: false,
            ai_build_task_id: None,
            ai_build_report: None,
            ai_tune_target_version: None,
            ai_tune_prompt: String::new(),
            ai_config_tuning: false,
            ai_last_tune_summary: None,
            cf_key_status: None,
            cf_key_testing: false,
            cf_search_restricted: false,
            game_dir_input,
            java_path_input,
            extra_jvm_input,
            cf_key_input,
            deepseek_key_input,
        };

        app.trigger_detect_hardware();
        app.trigger_scan_java();
        app.trigger_scan_versions();
        app.trigger_probe_speed();
        app.trigger_probe_mc_source();
        app
    }

    pub fn save_config(&mut self) {
        if let Err(e) = self.config.save() {
            self.show_toast(true, format!("保存配置失败: {e}"));
        }
    }

    pub fn show_toast(&mut self, is_error: bool, message: impl Into<String>) {
        self.toast = Some((is_error, message.into(), Instant::now()));
    }

    pub fn has_running_tasks(&self) -> bool {
        self.tasks.iter().any(|t| t.status == TaskStatus::Running)
    }

    /// 判断当前 Mod / 光影 / 整合包下载是否优先使用 MCIM 镜像
    pub fn prefer_mcim(&self) -> bool {
        if !self.config.fastest_mod_source_auto {
            return self.config.download_source == DownloadSource::Bmclapi;
        }
        match self.speed_probe {
            Some(p) => p.fastest == FastestModSource::McimMirror,
            None => true,
        }
    }

    /// 创建一个可独立暂停/取消/测速的多任务队列条目，返回 `(task_id, ctrl, 作用域 tx)`
    pub fn create_task(
        &mut self,
        title: impl Into<String>,
        total: usize,
    ) -> (u64, Arc<DownloadControl>, UnboundedSender<AppEvent>) {
        let task_id = self.next_task_id;
        self.next_task_id += 1;
        let title_str = title.into();
        let ctrl = DownloadControl::new();
        self.tasks.push(DownloadTask::new(
            task_id,
            title_str,
            total.max(1),
            ctrl.clone(),
        ));
        if self.tasks.len() > 14 {
            if let Some(pos) = self.tasks.iter().position(|t| t.status != TaskStatus::Running) {
                self.tasks.remove(pos);
            }
        }

        let (sub_tx, mut sub_rx) = mpsc::unbounded_channel();
        let main_tx = self.tx.clone();
        self.rt.spawn(async move {
            while let Some(ev) = sub_rx.recv().await {
                let mapped = match ev {
                    AppEvent::TaskStarted { title, total, .. } => AppEvent::TaskProgress {
                        task_id,
                        message: title,
                        completed: 0,
                        total,
                    },
                    AppEvent::TaskProgress {
                        message,
                        completed,
                        total,
                        ..
                    } => AppEvent::TaskProgress {
                        task_id,
                        message,
                        completed,
                        total,
                    },
                    AppEvent::TaskFinished {
                        title,
                        message,
                        refresh_versions,
                        auto_select_version,
                        ..
                    } => AppEvent::TaskFinished {
                        task_id,
                        title,
                        message,
                        refresh_versions,
                        auto_select_version,
                    },
                    AppEvent::TaskFailed { title, error, .. } => AppEvent::TaskFailed {
                        task_id,
                        title,
                        error,
                    },
                    other => other,
                };
                if main_tx.send(mapped).is_err() {
                    break;
                }
            }
        });

        (task_id, ctrl, sub_tx)
    }

    pub fn switch_page(&mut self, ctx: &egui::Context, next: Page) {
        if self.page != next {
            self.page = next;
            self.page_switch_time = ctx.input(|i| i.time);
        }
        if next == Page::DownloadMc && self.manifest.is_empty() && !self.manifest_loading {
            self.trigger_fetch_manifest();
        }
        if next == Page::Versions {
            self.trigger_refresh_local_mods();
            self.trigger_refresh_worlds();
            self.trigger_refresh_local_shaders();
            self.trigger_refresh_local_resourcepacks();
            self.trigger_refresh_local_schematics();
            self.refresh_instance_configs();
        }
    }

    fn sync_theme(&mut self, ctx: &egui::Context) {
        let key = (
            self.config.accent_theme,
            self.config.custom_accent_rgb,
            self.config.surface_style,
        );
        if key != self.last_theme_key {
            self.last_theme_key = key;
            let palette = ui::theme::compute_palette(key.0, key.1, key.2);
            ui::theme::set_current(palette);
            ui::theme::apply_theme(ctx, &palette);
        }
    }

    pub fn effective_cf_api_key(&self) -> String {
        let input = self.cf_key_input.trim();
        if !input.is_empty() {
            input.to_string()
        } else {
            self.config.curseforge_api_key.trim().to_string()
        }
    }

    pub fn effective_deepseek_api_key(&self) -> String {
        let input = self.deepseek_key_input.trim();
        if !input.is_empty() {
            input.to_string()
        } else {
            self.config.deepseek_api_key.trim().to_string()
        }
    }

    pub fn refresh_instance_configs(&mut self) {
        let Some(vid) = self.config.selected_version.as_deref() else {
            self.config_files.clear();
            self.active_config = None;
            return;
        };
        let run_dir = self.config.run_dir_for(vid);
        self.config_files = scan_instance_configs(&run_dir);
        let still_valid = self.active_config.as_ref().is_some_and(|c| {
            self.config_files
                .iter()
                .any(|f| f.path == c.info.path)
        });
        if !still_valid {
            self.active_config = None;
        }
    }

    pub fn open_instance_config(&mut self, info: &ConfigFileInfo) {
        match load_config_file(info) {
            Ok(parsed) => self.active_config = Some(parsed),
            Err(e) => self.show_toast(true, format!("加载配置文件失败: {e}")),
        }
    }

    pub fn trigger_translate_active_config(&mut self) {
        if self.config_translating {
            return;
        }
        let key = self.effective_deepseek_api_key();
        if key.is_empty() {
            self.show_toast(true, "请先在「外观与全局设置」填入你的 DeepSeek API Key");
            return;
        }
        let Some(cfg) = &self.active_config else {
            self.show_toast(true, "请先在左侧选择一个配置文件");
            return;
        };

        let file_name = cfg.info.file_name.clone();
        let file_stem = cfg.info.file_stem.clone();
        let mut batch = Vec::new();
        for e in &cfg.entries {
            if lookup_schema(&file_name, &e.full_key).is_some() {
                continue;
            }
            let cache_k = ConfigTranslateCache::make_key(&file_stem, &e.full_key);
            if self.config_translations.contains_key(&cache_k) {
                continue;
            }
            batch.push((
                e.full_key.clone(),
                e.value.to_plain_string(),
                e.comment.clone(),
            ));
            if batch.len() >= 40 {
                break;
            }
        }

        if batch.is_empty() {
            self.show_toast(false, "当前配置文件的条目均已有中文词典或译文缓存");
            return;
        }

        self.config_translating = true;
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            match translate_config_keys_deepseek(&client, &key, &file_name, &batch).await {
                Ok(entries) => {
                    let converted = entries
                        .into_iter()
                        .map(|(fk, t)| (fk, t.label, t.desc))
                        .collect();
                    let _ = tx.send(AppEvent::ConfigKeysTranslated {
                        file_stem,
                        entries: converted,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::ConfigTranslateFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn trigger_pick_skin(&self, account_id: String) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn_blocking(move || {
            if let Some(path) = pick_skin_png_macos() {
                let _ = tx.send(AppEvent::SkinFilePicked { account_id, path });
                ctx.request_repaint();
            }
        });
    }

    pub fn get_skin_head_texture(&mut self, account: &Account) -> Option<egui::TextureId> {
        let path = account.skin_path.as_ref()?.as_path();
        if !path.is_file() {
            return None;
        }
        if let Some(handle) = self.skin_textures.get(&account.id) {
            return Some(handle.id());
        }
        if let Ok((w, h, rgba)) = render_skin_head_rgba(path) {
            let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            let handle = self.ctx.load_texture(
                format!("skin_head_{}", account.id),
                image,
                egui::TextureOptions::NEAREST,
            );
            let id = handle.id();
            self.skin_textures.insert(account.id.clone(), handle);
            return Some(id);
        }
        None
    }

    pub fn current_content_target_dir(&self) -> PathBuf {
        match self.content_kind {
            ContentKind::Shader => {
                if let Some(vid) = &self.mod_target_version {
                    self.config.version_shaderpacks_dir(vid)
                } else {
                    self.config.game_dir.join("shaderpacks")
                }
            }
            ContentKind::ResourcePack => self
                .config
                .resourcepacks_dir_for(self.mod_target_version.as_deref()),
            ContentKind::World => self.config.saves_dir_for(self.mod_target_version.as_deref()),
            ContentKind::Schematic => self
                .config
                .schematics_dir_for(self.mod_target_version.as_deref()),
            ContentKind::Modpack => self.config.modpacks_dir(),
            ContentKind::Mod => {
                if let Some(vid) = &self.mod_target_version {
                    self.config.version_mods_dir(vid)
                } else {
                    self.config.global_mods_dir()
                }
            }
        }
    }

    pub fn current_mod_target_label(&self) -> String {
        match self.content_kind {
            ContentKind::Modpack => "自动创建独立实例".to_string(),
            _ => self
                .mod_target_version
                .clone()
                .unwrap_or_else(|| "全局共享目录".to_string()),
        }
    }

    pub fn sync_mod_filters_from_version(&mut self, version_id: &str) {
        if let Some(ver) = self.installed_versions.iter().find(|v| v.id == version_id) {
            self.mod_mc_filter = extract_mc_version_hint(&ver.mc_version_hint);
            self.mod_loader_filter = match ver.loader_kind {
                LoaderKind::Vanilla => None,
                other => Some(other),
            };
        }
    }

    pub fn jump_to_content_for_version(
        &mut self,
        ctx: &egui::Context,
        version_id: &str,
        kind: ContentKind,
    ) {
        self.mod_target_version = Some(version_id.to_string());
        self.sync_mod_filters_from_version(version_id);
        if self.content_kind != kind {
            self.content_kind = kind;
            self.mod_category_filter = None;
            self.mod_results.clear();
            self.mod_page = 0;
            self.mod_total_hits = 0;
            self.selected_mod = None;
            self.selected_mod_versions.clear();
            self.mod_notice = None;
        }
        self.switch_page(ctx, Page::DownloadMods);
    }

    /// 获取条目简介（开启自动翻译时优先返回中文译文，并指示是否已翻译）
    pub fn get_display_summary(&self, item: &ModSearchResult) -> (String, bool) {
        if self.config.auto_translate_desc {
            let key = make_cache_key(item.platform, &item.id);
            if let Some(zh) = self.translated_descs.get(&key) {
                return (zh.clone(), true);
            }
        }
        (item.summary.clone(), false)
    }

    pub fn trigger_translate_results(&self, results: &[ModSearchResult]) {
        if !self.config.auto_translate_desc {
            return;
        }
        let mut to_translate = Vec::new();
        for r in results {
            let key = make_cache_key(r.platform, &r.id);
            if !self.translated_descs.contains_key(&key)
                && !r.summary.trim().is_empty()
                && !is_mostly_chinese(&r.summary)
            {
                to_translate.push((key, r.platform, r.id.clone(), r.summary.clone()));
            }
        }
        if !to_translate.is_empty() {
            let client = self.http.clone();
            let tx = self.tx.clone();
            let ctx = self.ctx.clone();
            self.rt.spawn(async move {
                translate_batch(client, to_translate, tx).await;
                ctx.request_repaint();
            });
        }
    }

    /// 获取或异步请求内容缩略图纹理（LRU 上限控制显存）
    pub fn get_or_request_icon(&mut self, url: &str) -> Option<egui::TextureId> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(handle) = self.icon_textures.get(trimmed) {
            let id = handle.id();
            if let Some(pos) = self.icon_lru.iter().position(|u| u == trimmed) {
                if pos + 1 < self.icon_lru.len() {
                    if let Some(key) = self.icon_lru.remove(pos) {
                        self.icon_lru.push_back(key);
                    }
                }
            }
            return Some(id);
        }

        if self.icon_pending.contains(trimmed) || self.icon_failed.contains(trimmed) {
            return None;
        }

        let url_owned = trimmed.to_string();
        self.icon_pending.insert(url_owned.clone());
        let client = self.http.clone();
        let prefer_mcim = self.prefer_mcim();
        let sem = self.icon_sem.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();

        self.rt.spawn(async move {
            match fetch_and_decode_icon(&client, &url_owned, prefer_mcim, &sem).await {
                Ok(icon) => {
                    let _ = tx.send(AppEvent::IconLoaded {
                        url: url_owned,
                        width: icon.width,
                        height: icon.height,
                        rgba: icon.rgba,
                    });
                }
                Err(_) => {
                    let _ = tx.send(AppEvent::IconFailed(url_owned));
                }
            }
            ctx.request_repaint();
        });

        None
    }

    fn prune_history_tasks(&mut self) {
        let mut finished = self
            .tasks
            .iter()
            .filter(|t| t.status != TaskStatus::Running)
            .count();
        while finished > MAX_HISTORY_TASKS {
            if let Some(pos) = self
                .tasks
                .iter()
                .position(|t| t.status != TaskStatus::Running)
            {
                self.tasks.remove(pos);
                finished -= 1;
            } else {
                break;
            }
        }
    }

    pub fn trigger_probe_mc_source(&self) {
        let client = self.http.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let fastest = probe_mc_download_source(&client).await;
            let _ = tx.send(AppEvent::McSourceProbed(fastest));
        });
    }

    /// 打开默认浏览器进入意见反馈邮件草稿
    pub fn open_mailto_feedback(&self) {
        platform::open_mailto(ui::i18n::FEEDBACK_EMAIL, "Vespera v1.0.0 Feedback");
    }

    /// 打开系统默认浏览器访问指定 URL
    pub fn open_url(&self, url: &str) {
        platform::open_url(url);
    }

    /// 使用 Live 授权回调 URL / code 完成微软正版登录
    pub fn trigger_ms_login_with_code(&mut self) {
        let input = self.ms_code_input.trim().to_string();
        if input.is_empty() {
            self.show_toast(
                true,
                ui::i18n::tr(
                    "请先粘贴微软登录跳转后的完整链接或授权码",
                    "Please paste the redirected URL or auth code",
                ),
            );
            return;
        }
        if self.ms_logging_in {
            return;
        }
        self.ms_logging_in = true;
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            match login_microsoft_with_code(&client, &input).await {
                Ok(acc) => {
                    let _ = tx.send(AppEvent::MsLoginSucceeded(acc));
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::MsLoginFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    /// 发起微软设备码登录（使用用户自定义 Azure Client ID）
    pub fn trigger_ms_device_code_login(&mut self) {
        let cid = self.ms_client_id_input.trim().to_string();
        if cid.is_empty() {
            self.show_toast(
                true,
                ui::i18n::tr(
                    "请先填入自定义 Azure Client ID",
                    "Please enter a custom Azure Client ID first",
                ),
            );
            return;
        }
        if self.ms_logging_in {
            return;
        }
        self.config.ms_client_id = cid.clone();
        self.save_config();
        self.ms_logging_in = true;
        self.ms_device_code = None;
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            match start_ms_device_code(&client, &cid).await {
                Ok(info) => {
                    let _ = tx.send(AppEvent::MsDeviceCodeReady(info.clone()));
                    ctx.request_repaint();
                    match poll_ms_device_code(&client, &cid, &info).await {
                        Ok(acc) => {
                            let _ = tx.send(AppEvent::MsLoginSucceeded(acc));
                        }
                        Err(e) => {
                            let _ = tx.send(AppEvent::MsLoginFailed(e.to_string()));
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::MsLoginFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    /// 第三方外置登录（Yggdrasil / authlib-injector）
    pub fn trigger_yggdrasil_login(&mut self) {
        let server = self.authlib_server_input.trim().to_string();
        let user = self.authlib_user_input.trim().to_string();
        let pass = self.authlib_pass_input.clone();
        if server.is_empty() || user.is_empty() || pass.is_empty() {
            self.show_toast(
                true,
                ui::i18n::tr(
                    "请填写服务器地址、账号与密码",
                    "Please enter server URL, account, and password",
                ),
            );
            return;
        }
        if self.authlib_logging_in {
            return;
        }
        self.authlib_logging_in = true;
        self.authlib_pending_profiles = None;
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            match authenticate_yggdrasil(&client, &server, &user, &pass).await {
                Ok(res) => {
                    let _ = tx.send(AppEvent::YggdrasilAuthReady(res));
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::YggdrasilAuthFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    /// 手动刷新正版或第三方账号令牌
    pub fn trigger_refresh_account(&mut self, account_id: String) {
        let Some(acc) = self.config.accounts.iter().find(|a| a.id == account_id).cloned() else {
            return;
        };
        if acc.account_type == AccountType::Offline {
            return;
        }
        self.account_refreshing_id = Some(account_id);
        let client = self.http.clone();
        let custom_cid = self.config.ms_client_id.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            let res = match acc.account_type {
                AccountType::Microsoft => {
                    refresh_microsoft_account(&client, &acc, &custom_cid).await
                }
                AccountType::AuthlibInjector => refresh_yggdrasil_account(&client, &acc).await,
                AccountType::Offline => Ok(acc),
            };
            match res {
                Ok(updated) => {
                    let _ = tx.send(AppEvent::AccountRefreshed(updated));
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::AccountRefreshFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    /// 刷新当前实例本地 `schematics/` 列表
    pub fn trigger_refresh_local_schematics(&self) {
        let tx = self.tx.clone();
        let dir = self
            .config
            .schematics_dir_for(self.config.selected_version.as_deref());
        self.rt.spawn_blocking(move || {
            let list = scan_local_schematics(&dir);
            let _ = tx.send(AppEvent::LocalSchematicsLoaded(list));
        });
    }

    /// 打开文件选择器导入本地投影文件
    pub fn trigger_pick_schematic_file(&self) {
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            if let Some(p) = pick_schematic_file_macos() {
                let _ = tx.send(AppEvent::SchematicFilePicked(p));
            }
        });
    }

    /// 在 MineMev 搜索投影原理图（支持版本、标签与分页）
    pub fn trigger_search_schematics_page(&mut self, page: usize) {
        self.schematic_searching = true;
        self.schematic_page = page;
        self.schematic_results.clear();
        self.selected_schematic = None;
        self.selected_schematic_files.clear();

        let query = self.mod_query.clone();
        let mc_opt = if self.mod_mc_filter.trim().is_empty() {
            None
        } else {
            Some(self.mod_mc_filter.trim().to_string())
        };
        let tag_opt = self.mod_category_filter.clone();
        let page_size = self.mod_page_size.clamp(10, 50);
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();

        self.rt.spawn(async move {
            match search_minemev_schematics(
                &client,
                &query,
                mc_opt.as_deref(),
                tag_opt.as_deref(),
                page,
                page_size,
            )
            .await
            {
                Ok(pg) => {
                    let _ = tx.send(AppEvent::SchematicsSearched(pg));
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::SchematicsFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    /// 查询选中 MineMev 投影项的可下载文件直链
    pub fn trigger_fetch_schematic_files(&mut self, item: SchematicSearchResult) {
        self.schematic_files_loading = true;
        self.selected_schematic_files.clear();
        let vendor = item.vendor.clone();
        let uuid = item.uuid.clone();
        self.selected_schematic = Some(item);
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            match fetch_minemev_files(&client, &vendor, &uuid).await {
                Ok(files) => {
                    let _ = tx.send(AppEvent::SchematicFilesLoaded { uuid, files });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::SchematicsFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    /// 下载在线投影文件到目标实例 `schematics/` 目录
    pub fn trigger_download_schematic(&mut self, file: SchematicFileEntry) {
        let target_ver = self
            .mod_target_version
            .clone()
            .or_else(|| self.config.selected_version.clone());
        let dest_dir = self.config.schematics_dir_for(target_ver.as_deref());
        let target_label = target_ver
            .unwrap_or_else(|| ui::i18n::tr("全局 schematics", "Global schematics").to_string());
        let title = format!("下载投影 {}", file.file_name);
        let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), 1);
        let client = self.http.clone();
        let url = file.download_url.clone();
        let fname = file.file_name.clone();

        self.rt.spawn(async move {
            match download_schematic_file(&client, &url, &fname, &dest_dir, Some(&ctrl), &sub_tx)
                .await
            {
                Ok(_) => {
                    let _ = sub_tx.send(AppEvent::TaskFinished {
                        task_id,
                        title,
                        message: format!("投影 {fname} 已安装到「{target_label}」"),
                        refresh_versions: false,
                        auto_select_version: None,
                    });
                    let _ = sub_tx.send(AppEvent::SchematicDownloaded(fname));
                }
                Err(e) => {
                    let _ = sub_tx.send(AppEvent::TaskFailed {
                        task_id,
                        title,
                        error: e.to_string(),
                    });
                }
            }
        });
    }

    /// 通过粘贴的直链 URL 下载投影文件
    pub fn trigger_download_schematic_url(&mut self) {
        let url = self.content_url_input.trim().to_string();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            self.show_toast(
                true,
                ui::i18n::tr(
                    "请输入以 http:// 或 https:// 开头的有效投影直链",
                    "Please enter a valid http(s):// schematic URL",
                ),
            );
            return;
        }
        let raw_name = url
            .split('?')
            .next()
            .unwrap_or(&url)
            .rsplit('/')
            .next()
            .unwrap_or("schematic.litematic");
        let file_name = if raw_name.contains('.') {
            raw_name.to_string()
        } else {
            "schematic.litematic".to_string()
        };
        self.trigger_download_schematic(SchematicFileEntry {
            id: 0,
            file_name,
            download_url: url,
            file_size: None,
            versions: Vec::new(),
            downloads: 0,
            file_type: "litematic".to_string(),
            is_verified: false,
        });
    }

    /// 为当前目标实例一键安装 Litematica / Forgematica + MaLiLib（走重复检测）
    pub fn trigger_install_litematica_mods(&mut self) {
        let target_ver_id = self
            .mod_target_version
            .clone()
            .or_else(|| self.config.selected_version.clone());
        let Some(vid) = target_ver_id else {
            self.show_toast(
                true,
                ui::i18n::tr("请先选择一个目标实例", "Please select a target instance first"),
            );
            return;
        };
        let Some(info) = self.installed_versions.iter().find(|v| v.id == vid) else {
            return;
        };
        let slugs = match info.loader_kind {
            LoaderKind::Fabric => vec!["malilib".to_string(), "litematica".to_string()],
            LoaderKind::Forge | LoaderKind::NeoForge => {
                vec!["malilib".to_string(), "forgematica".to_string()]
            }
            LoaderKind::Vanilla => {
                self.show_toast(
                    true,
                    ui::i18n::tr(
                        "原版实例无法加载投影 Mod，请先安装 Fabric / Forge / NeoForge 实例",
                        "Vanilla cannot load schematic mods; use Fabric / Forge / NeoForge",
                    ),
                );
                return;
            }
        };
        self.trigger_install_perf_mods(slugs);
    }

    pub fn trigger_probe_speed(&mut self) {
        if self.speed_probing {
            return;
        }
        self.speed_probing = true;
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            let res = probe_mod_download_speed(&client).await;
            let _ = tx.send(AppEvent::SpeedProbed(res));
            ctx.request_repaint();
        });
    }

    pub fn open_directory(&mut self, path: &Path) {
        platform::open_directory(path);
    }

    pub fn open_file_in_os(&mut self, path: &Path) {
        if !path.exists() {
            self.show_toast(
                true,
                format!(
                    "{}: {}",
                    ui::i18n::tr("文件不存在", "File not found"),
                    path.display()
                ),
            );
            return;
        }
        platform::open_file_in_os(path);
    }

    pub fn trigger_detect_hardware(&self) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn_blocking(move || {
            let info = detect_hardware();
            let _ = tx.send(AppEvent::HardwareDetected(info));
            ctx.request_repaint();
        });
    }

    #[allow(dead_code)]
    pub fn trigger_detect_memory(&self) {
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let mb = detect_system_memory_mb();
            let _ = tx.send(AppEvent::SystemMemoryDetected(mb));
        });
    }

    pub fn trigger_scan_java(&self) {
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            let found = scan_java();
            let _ = tx.send(AppEvent::JavaScanned(found));
        });
    }

    pub fn trigger_scan_versions(&self) {
        let tx = self.tx.clone();
        let game_dir = self.config.game_dir.clone();
        self.rt.spawn_blocking(move || {
            let list = scan_installed_versions(&game_dir);
            let _ = tx.send(AppEvent::InstalledVersionsScanned(list));
        });
    }

    pub fn trigger_refresh_local_mods(&self) {
        let tx = self.tx.clone();
        let mods_dir = self
            .config
            .mods_dir_for(self.config.selected_version.as_deref());
        self.rt.spawn_blocking(move || {
            let list = list_local_mods(&mods_dir);
            let _ = tx.send(AppEvent::LocalModsLoaded(list));
            let dups = scan_local_duplicates(&mods_dir);
            let _ = tx.send(AppEvent::LocalModDuplicatesScanned(dups));
        });
    }

    /// 主动扫描当前实例 `mods/` 中的重复 Mod 与互斥冲突
    pub fn trigger_scan_local_mod_duplicates(&self) {
        let tx = self.tx.clone();
        let mods_dir = self
            .config
            .mods_dir_for(self.config.selected_version.as_deref());
        self.rt.spawn_blocking(move || {
            let dups = scan_local_duplicates(&mods_dir);
            let _ = tx.send(AppEvent::LocalModDuplicatesScanned(dups));
        });
    }

    /// 调用 DeepSeek 根据需求生成整合包蓝图（`auto_build = true` 时生成后立即自动构建）
    pub fn trigger_generate_ai_modpack_plan(&mut self, auto_build: bool) {
        let key = self.effective_deepseek_api_key();
        if key.is_empty() {
            self.show_toast(true, "请先在「外观与设置」填入你的 DeepSeek API Key");
            return;
        }
        if self.ai_req.prompt.trim().is_empty() {
            self.show_toast(true, "请先输入你想游玩的整合包需求描述");
            return;
        }
        if self.ai_plan_generating {
            return;
        }

        self.ai_plan_generating = true;
        let client = self.http.clone();
        let req = self.ai_req.clone();
        let javas = self.javas.clone();
        let ram = self.system_memory_mb;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();

        self.rt.spawn(async move {
            match generate_modpack_plan(&client, &key, &req, &javas, ram).await {
                Ok(plan) => {
                    let _ = tx.send(AppEvent::AiModpackPlanReady { plan, auto_build });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::AiModpackPlanFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    /// 基于当前 `ai_plan` 自动下载 MC + 加载器、匹配并安装去重 Mod、写入配置预设
    pub fn trigger_build_ai_modpack(&mut self) {
        if self.ai_building {
            return;
        }
        let Some(plan) = self.ai_plan.clone() else {
            self.show_toast(true, "请先生成整合包方案");
            return;
        };
        let enabled_count = plan.mods.iter().filter(|m| m.enabled).count();
        let title = format!("AI 构建整合包: {}", plan.pack_name);
        let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), enabled_count + 2);
        self.ai_building = true;
        self.ai_build_task_id = Some(task_id);
        self.show_download_queue = true;

        let client = self.http.clone();
        let game_dir = self.config.game_dir.clone();
        let auto_apply = self.ai_req.auto_apply_configs;
        let javas = self.javas.clone();
        let source = self.config.download_source;
        let prefer_mcim = self.prefer_mcim();
        let concurrency = self.config.max_concurrent_downloads.max(4);
        let cf_key = self.effective_cf_api_key();

        self.rt.spawn(async move {
            match build_ai_modpack(
                &client,
                &game_dir,
                &plan,
                auto_apply,
                &javas,
                source,
                prefer_mcim,
                concurrency,
                &cf_key,
                Some(ctrl),
                &sub_tx,
            )
            .await
            {
                Ok(report) => {
                    let msg = format!(
                        "AI 整合包「{}」构建完成：已装 {} 个 Mod（前置 +{}），跳过重复 {} 个，未适配 {} 个，应用配置 {} 项",
                        report.instance_id,
                        report.installed_mods.len(),
                        report.extra_deps_count,
                        report.skipped_duplicates.len(),
                        report.unavailable_mods.len(),
                        report.config_applied
                    );
                    let id = report.instance_id.clone();
                    let _ = sub_tx.send(AppEvent::TaskFinished {
                        task_id,
                        title,
                        message: msg,
                        refresh_versions: true,
                        auto_select_version: Some(id),
                    });
                    let _ = sub_tx.send(AppEvent::AiModpackBuilt(report));
                }
                Err(e) => {
                    let _ = sub_tx.send(AppEvent::TaskFailed {
                        task_id,
                        title,
                        error: e.to_string(),
                    });
                }
            }
        });
    }

    /// 读取指定实例的真实配置文件并交由 DeepSeek 进行平衡性/性能调参
    pub fn trigger_ai_tune_instance_configs(&mut self, instance_id: String, goal_prompt: String) {
        let key = self.effective_deepseek_api_key();
        if key.is_empty() {
            self.show_toast(true, "请先在「外观与设置」填入你的 DeepSeek API Key");
            return;
        }
        if self.ai_config_tuning {
            return;
        }
        self.ai_config_tuning = true;
        let run_dir = self.config.run_dir_for(&instance_id);
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();

        self.rt.spawn(async move {
            match tune_instance_configs_with_deepseek(&client, &key, &run_dir, &goal_prompt).await {
                Ok(summary) => {
                    let _ = tx.send(AppEvent::AiConfigTuneFinished {
                        instance_id,
                        summary,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::AiConfigTuneFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn trigger_refresh_local_shaders(&self) {
        let tx = self.tx.clone();
        let shader_dir = self
            .config
            .shaderpacks_dir_for(self.config.selected_version.as_deref());
        self.rt.spawn_blocking(move || {
            let list = list_local_shaders(&shader_dir);
            let _ = tx.send(AppEvent::LocalShadersLoaded(list));
        });
    }

    pub fn trigger_refresh_local_resourcepacks(&self) {
        let tx = self.tx.clone();
        let rp_dir = self
            .config
            .resourcepacks_dir_for(self.config.selected_version.as_deref());
        self.rt.spawn_blocking(move || {
            let list = list_local_resourcepacks(&rp_dir);
            let _ = tx.send(AppEvent::LocalResourcePacksLoaded(list));
        });
    }

    pub fn trigger_refresh_worlds(&self) {
        let tx = self.tx.clone();
        let saves_dir = self
            .config
            .saves_dir_for(self.config.selected_version.as_deref());
        self.rt.spawn_blocking(move || {
            let list = scan_worlds(&saves_dir);
            let _ = tx.send(AppEvent::WorldsScanned(list));
        });
    }

    pub fn trigger_pick_and_import_world(&self) {
        let tx = self.tx.clone();
        let saves_dir = self
            .config
            .saves_dir_for(self.config.selected_version.as_deref());
        self.rt.spawn_blocking(move || {
            if let Some(zip_path) = pick_zip_file_macos() {
                match import_world_zip(&zip_path, &saves_dir) {
                    Ok(name) => {
                        let _ = tx.send(AppEvent::WorldImported(name));
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::WorldActionFailed(e.to_string()));
                    }
                }
            }
        });
    }

    pub fn trigger_pick_modpack_file(&self) {
        let tx = self.tx.clone();
        self.rt.spawn_blocking(move || {
            if let Some(path) = pick_modpack_file_macos() {
                let _ = tx.send(AppEvent::ModpackFilePicked(path));
            }
        });
    }

    pub fn trigger_import_modpack_from_path(&mut self, pack_path: PathBuf) {
        let name = pack_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("整合包")
            .to_string();
        let title = format!("导入整合包 {name}");
        let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), 1);
        let client = self.http.clone();
        let game_dir = self.config.game_dir.clone();
        let javas = self.javas.clone();
        let source = self.config.download_source;
        let cf_key = self.effective_cf_api_key();
        let concurrency = self.config.max_concurrent_downloads;
        let prefer_mcim = self.prefer_mcim();

        self.rt.spawn(async move {
            match import_modpack(
                &client,
                &game_dir,
                &pack_path,
                &javas,
                source,
                &cf_key,
                concurrency,
                prefer_mcim,
                Some(ctrl),
                &sub_tx,
            )
            .await
            {
                Ok((instance_id, notice)) => {
                    let msg = match notice {
                        Some(n) => format!("整合包已导入为实例「{instance_id}」！{n}"),
                        None => format!("整合包已导入为独立实例「{instance_id}」！"),
                    };
                    let _ = sub_tx.send(AppEvent::ModpackImported(instance_id.clone()));
                    let _ = sub_tx.send(AppEvent::TaskFinished {
                        task_id,
                        title,
                        message: msg,
                        refresh_versions: true,
                        auto_select_version: Some(instance_id),
                    });
                }
                Err(e) => {
                    let _ = sub_tx.send(AppEvent::TaskFailed {
                        task_id,
                        title,
                        error: e.to_string(),
                    });
                }
            }
        });
    }

    pub fn trigger_export_modpack(&mut self, version_id: String) {
        let opts = self.export_pack_opts.clone();
        let clean_name: String = if opts.name.trim().is_empty() {
            version_id.clone()
        } else {
            opts.name
                .trim()
                .chars()
                .map(|c| if c == '/' || c == '\\' || c == ':' { '_' } else { c })
                .collect()
        };
        let clean_ver = if opts.version.trim().is_empty() {
            "1.0.0"
        } else {
            opts.version.trim()
        };
        let out_dir = self.config.modpacks_dir();
        let dest = out_dir.join(format!("{clean_name}-{clean_ver}.mrpack"));

        match export_mrpack(&self.config.game_dir, &version_id, &opts, &dest) {
            Ok(()) => {
                self.show_export_pack = false;
                self.open_directory(&out_dir);
                self.show_toast(false, format!("已按通用 .mrpack 格式导出整合包到 {}", dest.display()));
            }
            Err(e) => self.show_toast(true, format!("导出整合包失败: {e}")),
        }
    }

    pub fn trigger_fetch_manifest(&mut self) {
        self.manifest_loading = true;
        let client = self.http.clone();
        let source = self.config.download_source;
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            match fetch_manifest(&client, source).await {
                Ok(m) => {
                    let _ = tx.send(AppEvent::ManifestLoaded(m.versions));
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::ManifestFailed(e.to_string()));
                }
            }
        });
    }

    pub fn trigger_fetch_loaders(&mut self, mc_version: String, loader: LoaderKind) {
        self.loader_loading = true;
        self.fabric_loaders.clear();
        self.selected_fabric_loader = None;
        self.forge_versions.clear();
        self.selected_forge_version = None;
        self.neoforge_versions.clear();
        self.selected_neoforge_version = None;

        let client = self.http.clone();
        let source = self.config.download_source;
        let tx = self.tx.clone();

        self.rt.spawn(async move {
            match loader {
                LoaderKind::Vanilla => {}
                LoaderKind::Fabric => match fetch_fabric_loaders(&client, source, &mc_version).await {
                    Ok(loaders) => {
                        let _ = tx.send(AppEvent::FabricLoadersLoaded {
                            mc_version,
                            loaders,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::LoaderListFailed {
                            loader,
                            error: e.to_string(),
                        });
                    }
                },
                LoaderKind::Forge => match fetch_forge_versions(&client, source, &mc_version).await {
                    Ok(versions) => {
                        let _ = tx.send(AppEvent::ForgeVersionsLoaded {
                            mc_version,
                            versions,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::LoaderListFailed {
                            loader,
                            error: e.to_string(),
                        });
                    }
                },
                LoaderKind::NeoForge => {
                    match fetch_neoforge_versions(&client, source, &mc_version).await {
                        Ok(versions) => {
                            let _ = tx.send(AppEvent::NeoForgeVersionsLoaded {
                                mc_version,
                                versions,
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(AppEvent::LoaderListFailed {
                                loader,
                                error: e.to_string(),
                            });
                        }
                    }
                }
            }
        });
    }

    pub fn trigger_install_mc(&mut self) {
        let Some(mc_version) = self.selected_mc_for_install.clone() else {
            return;
        };
        let loader = self.selected_loader;
        let client = self.http.clone();
        let game_dir = self.config.game_dir.clone();
        let source = self.config.download_source;
        let concurrency = self.config.max_concurrent_downloads;
        let install_fapi = self.install_fabric_api;

        match loader {
            LoaderKind::Vanilla => {
                let title = format!("安装 Minecraft {mc_version}");
                let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), 1);
                self.rt.spawn(async move {
                    match install_vanilla(
                        &client,
                        &game_dir,
                        &mc_version,
                        None,
                        source,
                        concurrency,
                        Some(ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok(()) => {
                            let _ = sub_tx.send(AppEvent::TaskFinished {
                                task_id,
                                title,
                                message: format!("Minecraft {mc_version} 安装完成！"),
                                refresh_versions: true,
                                auto_select_version: Some(mc_version),
                            });
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
            LoaderKind::Fabric => {
                let Some(loader_ver) = self.selected_fabric_loader.clone() else {
                    self.show_toast(true, "请先选择 Fabric 加载器版本");
                    return;
                };
                let title = format!("安装 Fabric {loader_ver} ({mc_version})");
                let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), 1);
                self.rt.spawn(async move {
                    match install_fabric(
                        &client,
                        &game_dir,
                        &mc_version,
                        &loader_ver,
                        install_fapi,
                        source,
                        concurrency,
                        Some(ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok((new_id, notice)) => {
                            let msg = match notice {
                                Some(n) => format!("Fabric 版本 {new_id} 安装完成！{n}"),
                                None => format!("Fabric 版本 {new_id} 安装完成！"),
                            };
                            let _ = sub_tx.send(AppEvent::TaskFinished {
                                task_id,
                                title,
                                message: msg,
                                refresh_versions: true,
                                auto_select_version: Some(new_id),
                            });
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
            LoaderKind::Forge => {
                let Some(forge_full) = self.selected_forge_version.clone() else {
                    self.show_toast(true, "请先选择 Forge 版本");
                    return;
                };
                let Some(java_path) = self.pick_java_for_mc(&mc_version) else {
                    self.show_toast(true, "未找到可用的 Java 来运行 Forge 安装器，请在设置中指定 Java 路径");
                    return;
                };
                let title = format!("安装 Forge {forge_full}");
                let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), 3);
                self.rt.spawn(async move {
                    match install_forge(
                        &client,
                        &game_dir,
                        &mc_version,
                        &forge_full,
                        &java_path,
                        source,
                        concurrency,
                        Some(ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok(new_id) => {
                            let _ = sub_tx.send(AppEvent::TaskFinished {
                                task_id,
                                title,
                                message: format!("Forge 版本 {new_id} 安装完成！"),
                                refresh_versions: true,
                                auto_select_version: Some(new_id),
                            });
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
            LoaderKind::NeoForge => {
                let Some(nf_ver) = self.selected_neoforge_version.clone() else {
                    self.show_toast(true, "请先选择 NeoForge 版本");
                    return;
                };
                let Some(java_path) = self.pick_java_for_mc(&mc_version) else {
                    self.show_toast(true, "未找到可用的 Java 来运行 NeoForge 安装器，请在设置中指定 Java 路径");
                    return;
                };
                let title = format!("安装 NeoForge {nf_ver}");
                let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), 3);
                self.rt.spawn(async move {
                    match install_neoforge(
                        &client,
                        &game_dir,
                        &mc_version,
                        &nf_ver,
                        &java_path,
                        source,
                        concurrency,
                        Some(ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok(new_id) => {
                            let _ = sub_tx.send(AppEvent::TaskFinished {
                                task_id,
                                title,
                                message: format!("NeoForge 版本 {new_id} 安装完成！"),
                                refresh_versions: true,
                                auto_select_version: Some(new_id),
                            });
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
        }
    }

    fn pick_java_for_mc(&self, mc_version: &str) -> Option<PathBuf> {
        if !self.config.java_auto && !self.config.java_path.trim().is_empty() {
            return Some(PathBuf::from(self.config.java_path.trim()));
        }
        let req = infer_java_major_from_mc(mc_version);
        select_best_java(&self.javas, req).map(|j| j.path.clone())
    }

    pub fn trigger_launch_game(&mut self) {
        if self.launching_preparing || self.game_running {
            return;
        }
        let Some(account) = self.config.active_account().cloned() else {
            self.show_toast(
                true,
                ui::i18n::tr(
                    "请先在账号管理中登录或创建账号",
                    "Please sign in or create an account first",
                ),
            );
            return;
        };
        let Some(version_id) = self.config.selected_version.clone() else {
            self.show_toast(
                true,
                ui::i18n::tr(
                    "请先选择一个已安装的 Minecraft 版本",
                    "Please select an installed Minecraft version first",
                ),
            );
            return;
        };

        let resolved = match load_merged_version(&self.config.game_dir, &version_id) {
            Ok(r) => r,
            Err(e) => {
                self.show_toast(true, format!("加载版本信息失败: {e}"));
                return;
            }
        };

        // 仅离线账号注入本地皮肤资源包，避免干扰正版和第三方皮肤站皮肤
        if account.account_type == AccountType::Offline {
            let run_dir = self.config.run_dir_for(&version_id);
            if let Err(e) = sync_skin_resource_pack(&run_dir, &account) {
                self.show_toast(true, format!("同步离线皮肤资源包警告: {e}"));
            }
        }

        // 离线账号同步构建启动；正版/外置账号异步刷新令牌与准备 authlib-injector.jar
        if account.account_type == AccountType::Offline {
            let spec = match build_launch_command(
                &self.config,
                &account,
                &resolved,
                &self.javas,
                &self.hardware,
                None,
            ) {
                Ok(s) => s,
                Err(e) => {
                    self.show_toast(true, format!("准备启动命令失败: {e}"));
                    return;
                }
            };
            let tx = self.tx.clone();
            self.logs.clear();
            self.rt.spawn(async move {
                if let Err(e) = launch_game(spec, tx.clone()).await {
                    let _ = tx.send(AppEvent::Toast {
                        is_error: true,
                        message: format!("启动游戏失败: {e}"),
                    });
                    let _ = tx.send(AppEvent::GameExited(Some(-1)));
                }
            });
            return;
        }

        self.launching_preparing = true;
        self.logs.clear();
        let cfg = self.config.clone();
        let javas = self.javas.clone();
        let hw = self.hardware.clone();
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();

        self.rt.spawn(async move {
            let (final_acc, authlib_jar) = match account.account_type {
                AccountType::Microsoft => {
                    if account.is_token_expired() {
                        match refresh_microsoft_account(&client, &account, &cfg.ms_client_id).await {
                            Ok(refreshed) => (refreshed, None),
                            Err(e) => {
                                let _ = tx.send(AppEvent::LaunchPrepareFailed(e.to_string()));
                                ctx.request_repaint();
                                return;
                            }
                        }
                    } else {
                        (account, None)
                    }
                }
                AccountType::AuthlibInjector => {
                    let refreshed = match refresh_yggdrasil_account(&client, &account).await {
                        Ok(r) => r,
                        Err(e) => {
                            let _ = tx.send(AppEvent::LaunchPrepareFailed(e.to_string()));
                            ctx.request_repaint();
                            return;
                        }
                    };
                    let jar = match ensure_authlib_injector_jar(&client, cfg.download_source).await {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = tx.send(AppEvent::LaunchPrepareFailed(format!(
                                "准备 authlib-injector.jar 失败: {e}"
                            )));
                            ctx.request_repaint();
                            return;
                        }
                    };
                    (refreshed, Some(jar))
                }
                AccountType::Offline => (account, None),
            };

            match build_launch_command(
                &cfg,
                &final_acc,
                &resolved,
                &javas,
                &hw,
                authlib_jar.as_deref(),
            ) {
                Ok(spec) => {
                    let _ = tx.send(AppEvent::LaunchPrepared {
                        spec,
                        updated_account: Some(final_acc),
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::LaunchPrepareFailed(format!(
                        "准备启动命令失败: {e}"
                    )));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn trigger_test_cf_key(&mut self) {
        let key = self.effective_cf_api_key();
        if key.is_empty() {
            self.show_toast(true, "请先输入 CurseForge API Key");
            return;
        }
        self.config.curseforge_api_key = key.clone();
        self.cf_key_input = key.clone();
        self.save_config();

        self.cf_key_testing = true;
        let client = self.http.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let status = crate::core::mods::test_curseforge_key(&client, &key).await;
            let _ = tx.send(AppEvent::CurseForgeKeyTested(status));
        });
    }

    pub fn trigger_search_mods(&mut self) {
        self.trigger_search_mods_page(0);
    }

    pub fn trigger_search_mods_page(&mut self, page: usize) {
        self.mod_searching = true;
        self.mod_page = page;
        self.mod_results.clear();
        self.mod_notice = None;
        self.selected_mod = None;
        self.selected_mod_versions.clear();

        let platform = self.mod_platform;
        let kind = self.content_kind;
        let query = self.mod_query.clone();
        let mc_filter = self.mod_mc_filter.clone();
        let mod_loader_filter = self.mod_loader_filter;
        let shader_loader_filter = self.shader_loader_filter.clone();
        let cat_def = self
            .mod_category_filter
            .as_deref()
            .and_then(|id| find_category(kind, id));
        let cat_slug: Option<&'static str> = cat_def.and_then(|c| c.modrinth_slug);
        let cat_cf_id: Option<u32> = cat_def.and_then(|c| c.curseforge_id);
        let api_key = self.effective_cf_api_key();
        let prefer_mcim = self.prefer_mcim();
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let page_size = match platform {
            ModPlatform::Modrinth => self.mod_page_size.clamp(1, 100),
            ModPlatform::CurseForge => self.mod_page_size.clamp(1, 50),
        };
        let offset = page.saturating_mul(page_size);

        self.rt.spawn(async move {
            let mc_opt = if mc_filter.trim().is_empty() {
                None
            } else {
                Some(mc_filter.as_str())
            };
            match platform {
                ModPlatform::Modrinth => {
                    let ld_slug: Option<&str> = match kind {
                        ContentKind::Shader => shader_loader_filter.as_deref(),
                        ContentKind::Mod | ContentKind::Modpack => mod_loader_filter
                            .filter(|l| *l != LoaderKind::Vanilla)
                            .map(|l| l.slug()),
                        ContentKind::World | ContentKind::Schematic | ContentKind::ResourcePack => None,
                    };
                    match search_modrinth(
                        &client,
                        kind,
                        &query,
                        mc_opt,
                        ld_slug,
                        cat_slug,
                        offset,
                        page_size,
                        prefer_mcim,
                    )
                    .await
                    {
                        Ok(p) => {
                            let _ = tx.send(AppEvent::ModsSearched {
                                platform,
                                results: p.results,
                                page: p.page,
                                total_count: p.total_count,
                                page_size: p.page_size,
                                notice: p.notice,
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(AppEvent::ModsFailed(e.to_string()));
                        }
                    }
                }
                ModPlatform::CurseForge => {
                    match search_curseforge(
                        &client,
                        &api_key,
                        kind,
                        &query,
                        mc_opt,
                        mod_loader_filter,
                        cat_cf_id,
                        offset,
                        page_size,
                    )
                    .await
                    {
                        Ok(p) => {
                            let _ = tx.send(AppEvent::ModsSearched {
                                platform,
                                results: p.results,
                                page: p.page,
                                total_count: p.total_count,
                                page_size: p.page_size,
                                notice: p.notice,
                            });
                        }
                        Err(e) => {
                            let _ = tx.send(AppEvent::ModsFailed(e.to_string()));
                        }
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn trigger_fetch_mod_versions(&mut self, platform: ModPlatform, project_id: String) {
        self.mod_versions_loading = true;
        self.selected_mod_versions.clear();

        let kind = self.content_kind;
        let mc_filter = self.mod_mc_filter.clone();
        let mod_loader_filter = self.mod_loader_filter;
        let shader_loader_filter = self.shader_loader_filter.clone();
        let api_key = self.effective_cf_api_key();
        let prefer_mcim = self.prefer_mcim();
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();

        self.rt.spawn(async move {
            let mc_opt = if mc_filter.trim().is_empty() {
                None
            } else {
                Some(mc_filter.as_str())
            };
            let res = match platform {
                ModPlatform::Modrinth => {
                    let ld_slug: Option<&str> = match kind {
                        ContentKind::Shader => shader_loader_filter.as_deref(),
                        ContentKind::Mod | ContentKind::Modpack => mod_loader_filter
                            .filter(|l| *l != LoaderKind::Vanilla)
                            .map(|l| l.slug()),
                        ContentKind::World | ContentKind::Schematic | ContentKind::ResourcePack => None,
                    };
                    fetch_modrinth_versions(&client, &project_id, mc_opt, ld_slug, prefer_mcim)
                        .await
                }
                ModPlatform::CurseForge => {
                    fetch_curseforge_files(
                        &client,
                        &api_key,
                        &project_id,
                        mc_opt,
                        if kind == ContentKind::Mod {
                            mod_loader_filter
                        } else {
                            None
                        },
                    )
                    .await
                }
            };
            match res {
                Ok(versions) => {
                    let _ = tx.send(AppEvent::ModVersionsLoaded {
                        platform,
                        project_id,
                        versions,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::ModsFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn trigger_download_mod(&mut self, version: ModFileVersion) {
        let kind = self.content_kind;
        let dest_dir = self.current_content_target_dir();
        let target_label = self.current_mod_target_label();
        let mc_filter = self.mod_mc_filter.clone();
        let loader_filter = self.mod_loader_filter;
        let api_key = self.effective_cf_api_key();
        let prefer_mcim = self.prefer_mcim();
        let client = self.http.clone();

        let title = format!("下载{} {}", kind.display_name(), version.file_name);
        let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), 1);

        match kind {
            ContentKind::Shader => {
                self.rt.spawn(async move {
                    match download_content_file(
                        &client,
                        &version,
                        &dest_dir,
                        prefer_mcim,
                        Some(&ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok(_) => {
                            let _ = sub_tx.send(AppEvent::TaskFinished {
                                task_id,
                                title,
                                message: format!(
                                    "光影包 {} 已安装到「{}」({})",
                                    version.file_name,
                                    target_label,
                                    dest_dir.display()
                                ),
                                refresh_versions: false,
                                auto_select_version: None,
                            });
                            let _ = sub_tx.send(AppEvent::ModDownloaded {
                                file_name: version.file_name,
                                extra_count: 0,
                                skipped_dup_count: 0,
                            });
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
            ContentKind::ResourcePack => {
                self.rt.spawn(async move {
                    match download_content_file(
                        &client,
                        &version,
                        &dest_dir,
                        prefer_mcim,
                        Some(&ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok(_) => {
                            let _ = sub_tx.send(AppEvent::TaskFinished {
                                task_id,
                                title,
                                message: format!(
                                    "{} {} -> 「{}」",
                                    ui::i18n::tr("资源包已安装：", "Resource pack installed:"),
                                    version.file_name,
                                    target_label
                                ),
                                refresh_versions: false,
                                auto_select_version: None,
                            });
                            let _ = sub_tx.send(AppEvent::ModDownloaded {
                                file_name: version.file_name,
                                extra_count: 0,
                                skipped_dup_count: 0,
                            });
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
            ContentKind::Schematic => {
                self.rt.spawn(async move {
                    match download_content_file(
                        &client,
                        &version,
                        &dest_dir,
                        prefer_mcim,
                        Some(&ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok(_) => {
                            let _ = sub_tx.send(AppEvent::TaskFinished {
                                task_id,
                                title,
                                message: format!(
                                    "投影 {} 已安装到「{}」",
                                    version.file_name, target_label
                                ),
                                refresh_versions: false,
                                auto_select_version: None,
                            });
                            let _ = sub_tx.send(AppEvent::SchematicDownloaded(version.file_name));
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
            ContentKind::World => {
                let cache_dir = self.config.game_dir.join("cache").join("worlds");
                self.rt.spawn(async move {
                    match download_content_file(
                        &client,
                        &version,
                        &cache_dir,
                        prefer_mcim,
                        Some(&ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok(zip_path) => {
                            let _ = sub_tx.send(AppEvent::TaskProgress {
                                task_id,
                                message: "正在解压校验 level.dat 并导入 saves/...".to_string(),
                                completed: 1,
                                total: 1,
                            });
                            let saves_clone = dest_dir.clone();
                            let zip_clone = zip_path.clone();
                            let res = tokio::task::spawn_blocking(move || {
                                let r = import_world_zip(&zip_clone, &saves_clone);
                                let _ = std::fs::remove_file(&zip_clone);
                                r
                            })
                            .await;
                            match res {
                                Ok(Ok(wname)) => {
                                    let _ = sub_tx.send(AppEvent::WorldImported(wname.clone()));
                                    let _ = sub_tx.send(AppEvent::TaskFinished {
                                        task_id,
                                        title,
                                        message: format!("地图世界「{wname}」已下载并导入「{target_label}」"),
                                        refresh_versions: false,
                                        auto_select_version: None,
                                    });
                                }
                                Ok(Err(e)) => {
                                    let _ = sub_tx.send(AppEvent::TaskFailed {
                                        task_id,
                                        title,
                                        error: e.to_string(),
                                    });
                                }
                                Err(e) => {
                                    let _ = sub_tx.send(AppEvent::TaskFailed {
                                        task_id,
                                        title,
                                        error: format!("解压失败: {e}"),
                                    });
                                }
                            }
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
            ContentKind::Modpack => {
                let cache_dir = self.config.modpacks_dir();
                let game_dir = self.config.game_dir.clone();
                let javas = self.javas.clone();
                let source = self.config.download_source;
                let concurrency = self.config.max_concurrent_downloads;
                self.rt.spawn(async move {
                    match download_content_file(
                        &client,
                        &version,
                        &cache_dir,
                        prefer_mcim,
                        Some(&ctrl),
                        &sub_tx,
                    )
                    .await
                    {
                        Ok(pack_path) => {
                            match import_modpack(
                                &client,
                                &game_dir,
                                &pack_path,
                                &javas,
                                source,
                                &api_key,
                                concurrency,
                                prefer_mcim,
                                Some(ctrl),
                                &sub_tx,
                            )
                            .await
                            {
                                Ok((instance_id, notice)) => {
                                    let msg = match notice {
                                        Some(n) => {
                                            format!("整合包已安装为新实例「{instance_id}」！{n}")
                                        }
                                        None => {
                                            format!("整合包已安装为独立实例「{instance_id}」！")
                                        }
                                    };
                                    let _ = sub_tx
                                        .send(AppEvent::ModpackImported(instance_id.clone()));
                                    let _ = sub_tx.send(AppEvent::TaskFinished {
                                        task_id,
                                        title,
                                        message: msg,
                                        refresh_versions: true,
                                        auto_select_version: Some(instance_id),
                                    });
                                }
                                Err(e) => {
                                    let _ = sub_tx.send(AppEvent::TaskFailed {
                                        task_id,
                                        title,
                                        error: e.to_string(),
                                    });
                                }
                            }
                        }
                        Err(e) => {
                            let _ = sub_tx.send(AppEvent::TaskFailed {
                                task_id,
                                title,
                                error: e.to_string(),
                            });
                        }
                    }
                });
            }
            ContentKind::Mod => {
                self.rt.spawn(async move {
                    let mc_opt = if mc_filter.trim().is_empty() {
                        None
                    } else {
                        Some(mc_filter.as_str())
                    };
                    match version.platform {
                        ModPlatform::Modrinth => {
                            let ld_slug = loader_filter
                                .filter(|l| *l != LoaderKind::Vanilla)
                                .map(|l| l.slug());
                            match download_modrinth_with_deps(
                                &client,
                                &version,
                                &dest_dir,
                                mc_opt,
                                ld_slug,
                                prefer_mcim,
                                Some(&ctrl),
                                &sub_tx,
                            )
                            .await
                            {
                                Ok(outcome) => {
                                    let dup_n = outcome.skipped_duplicates.len();
                                    let msg = if !outcome.installed_main && dup_n > 0 {
                                        format!(
                                            "已跳过重复 Mod：{}",
                                            outcome.skipped_duplicates.join("；")
                                        )
                                    } else if dup_n > 0 {
                                        format!(
                                            "已安装 {} 到「{}」（含 {} 个前置依赖，自动跳过 {dup_n} 个重复 Mod）",
                                            version.file_name,
                                            target_label,
                                            outcome.extra_deps_installed
                                        )
                                    } else {
                                        format!(
                                            "已安装 {} 到「{}」({}，含 {} 个前置依赖)",
                                            version.file_name,
                                            target_label,
                                            dest_dir.display(),
                                            outcome.extra_deps_installed
                                        )
                                    };
                                    let _ = sub_tx.send(AppEvent::TaskFinished {
                                        task_id,
                                        title,
                                        message: msg,
                                        refresh_versions: false,
                                        auto_select_version: None,
                                    });
                                    let _ = sub_tx.send(AppEvent::ModDownloaded {
                                        file_name: version.file_name,
                                        extra_count: outcome.extra_deps_installed,
                                        skipped_dup_count: dup_n,
                                    });
                                }
                                Err(e) => {
                                    let _ = sub_tx.send(AppEvent::TaskFailed {
                                        task_id,
                                        title,
                                        error: e.to_string(),
                                    });
                                }
                            }
                        }
                        ModPlatform::CurseForge => {
                            match download_curseforge_with_deps(
                                &client,
                                &api_key,
                                &version,
                                &dest_dir,
                                mc_opt,
                                loader_filter,
                                prefer_mcim,
                                Some(&ctrl),
                                &sub_tx,
                            )
                            .await
                            {
                                Ok(outcome) => {
                                    let dup_n = outcome.skipped_duplicates.len();
                                    let msg = if !outcome.installed_main && dup_n > 0 {
                                        format!(
                                            "已跳过重复 Mod：{}",
                                            outcome.skipped_duplicates.join("；")
                                        )
                                    } else if outcome.restricted_deps.is_empty() {
                                        if dup_n > 0 {
                                            format!(
                                                "已安装 {} 到「{}」（含 {} 个前置依赖，自动跳过 {dup_n} 个重复 Mod）",
                                                version.file_name,
                                                target_label,
                                                outcome.extra_deps_installed
                                            )
                                        } else {
                                            format!(
                                                "已安装 {} 到「{}」({}，含 {} 个前置依赖)",
                                                version.file_name,
                                                target_label,
                                                dest_dir.display(),
                                                outcome.extra_deps_installed
                                            )
                                        }
                                    } else {
                                        format!(
                                            "已安装 {} 到「{}」，部分前置依赖需手动下载：{}",
                                            version.file_name,
                                            target_label,
                                            outcome.restricted_deps.join(", ")
                                        )
                                    };
                                    let _ = sub_tx.send(AppEvent::TaskFinished {
                                        task_id,
                                        title,
                                        message: msg,
                                        refresh_versions: false,
                                        auto_select_version: None,
                                    });
                                    let _ = sub_tx.send(AppEvent::ModDownloaded {
                                        file_name: version.file_name,
                                        extra_count: outcome.extra_deps_installed,
                                        skipped_dup_count: dup_n,
                                    });
                                }
                                Err(e) => {
                                    let _ = sub_tx.send(AppEvent::TaskFailed {
                                        task_id,
                                        title,
                                        error: e.to_string(),
                                    });
                                }
                            }
                        }
                    }
                });
            }
        }
    }

    /// 从 Modrinth 按最快镜像源批量安装优化/光影加载器 Mod（支持多任务并发）
    pub fn trigger_install_perf_mods(&mut self, slugs: Vec<String>) {
        if slugs.is_empty() {
            return;
        }
        let target_ver_id = self
            .mod_target_version
            .clone()
            .or_else(|| self.config.selected_version.clone());

        let Some(ver_id) = target_ver_id else {
            self.show_toast(true, "请先下载或选择一个游戏版本");
            return;
        };

        let Some(ver_info) = self.installed_versions.iter().find(|v| v.id == ver_id).cloned() else {
            self.show_toast(true, format!("找不到已安装版本: {ver_id}"));
            return;
        };

        if ver_info.loader_kind == LoaderKind::Vanilla {
            self.show_toast(
                true,
                "原版 Minecraft 无法加载 Mod，请先安装 Fabric / Forge / NeoForge 版本",
            );
            return;
        }

        let mc_hint = extract_mc_version_hint(&ver_info.mc_version_hint);
        let loader_slug = ver_info.loader_kind.slug().to_string();
        let mods_dir = self.config.version_mods_dir(&ver_info.id);
        let prefer_mcim = self.prefer_mcim();
        let client = self.http.clone();
        let total = slugs.len();
        let title = format!("安装优化模组 ({})", ver_info.id);
        let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), total);

        self.rt.spawn(async move {
            let _ = tokio::fs::create_dir_all(&mods_dir).await;
            let mut dedup = ModDedupIndex::load(&mods_dir);
            let mut installed = Vec::new();
            let mut skipped_dups = 0usize;
            let mut skipped = Vec::new();

            // 并发查询全部优化 Mod 的版本元数据（4 并发显著缩短批量安装等待）
            let sem = Arc::new(Semaphore::new(4));
            let mut handles = Vec::with_capacity(slugs.len());
            for slug in slugs {
                let sem_c = sem.clone();
                let cli = client.clone();
                let mc = mc_hint.clone();
                let ld = loader_slug.clone();
                handles.push(tokio::spawn(async move {
                    let _permit = sem_c.acquire().await.ok();
                    let res = fetch_modrinth_versions(&cli, &slug, Some(&mc), Some(&ld), prefer_mcim).await;
                    (slug, res)
                }));
            }
            let _ = sub_tx.send(AppEvent::TaskProgress {
                task_id,
                message: format!("正在并发解析 {total} 个模组版本 ({mc_hint})..."),
                completed: 0,
                total,
            });
            let mut resolved = Vec::with_capacity(total);
            for h in handles {
                if let Ok(item) = h.await {
                    resolved.push(item);
                }
            }

            for (idx, (slug, res)) in resolved.into_iter().enumerate() {
                if ctrl.is_cancelled() {
                    let _ = sub_tx.send(AppEvent::TaskFailed {
                        task_id,
                        title,
                        error: DOWNLOAD_CANCELLED_MSG.to_string(),
                    });
                    return;
                }
                let _ = sub_tx.send(AppEvent::TaskProgress {
                    task_id,
                    message: format!("正在安装并查重模组 {slug} ({mc_hint})..."),
                    completed: idx,
                    total,
                });

                match res {
                    Ok(versions) => {
                        if let Some(first) = versions.into_iter().next() {
                            match download_modrinth_with_deps_indexed(
                                &client,
                                &first,
                                Some(slug.as_str()),
                                &mods_dir,
                                Some(&mc_hint),
                                Some(&loader_slug),
                                prefer_mcim,
                                Some(&ctrl),
                                &mut dedup,
                                &sub_tx,
                            )
                            .await
                            {
                                Ok(outcome) => {
                                    skipped_dups += outcome.skipped_duplicates.len();
                                    if outcome.installed_main {
                                        installed.push(slug.clone());
                                    } else if !outcome.skipped_duplicates.is_empty() {
                                        skipped.push(format!("{slug}(已存在/互斥)"));
                                    }
                                }
                                Err(e) if is_cancelled_err(&e) => {
                                    let _ = sub_tx.send(AppEvent::TaskFailed {
                                        task_id,
                                        title,
                                        error: e.to_string(),
                                    });
                                    return;
                                }
                                Err(e) => skipped.push(format!("{slug}(下载失败: {e})")),
                            }
                        } else {
                            skipped.push(format!("{slug}(暂无 {mc_hint} 适配)"));
                        }
                    }
                    Err(e) => skipped.push(format!("{slug}(查询失败: {e})")),
                }
            }

            let summary = if skipped.is_empty() && skipped_dups == 0 {
                format!(
                    "已为 {} 成功安装 {} 个模组（{}）",
                    ver_info.id,
                    installed.len(),
                    mods_dir.display()
                )
            } else {
                format!(
                    "已安装 {} 个，跳过重复 {} 项，未安装 {} 项：{}",
                    installed.len(),
                    skipped_dups,
                    skipped.len(),
                    skipped.join("；")
                )
            };

            let _ = sub_tx.send(AppEvent::TaskFinished {
                task_id,
                title,
                message: summary,
                refresh_versions: false,
                auto_select_version: None,
            });
            let _ = sub_tx.send(AppEvent::ModDownloaded {
                file_name: installed.join(","),
                extra_count: 0,
                skipped_dup_count: skipped_dups,
            });
        });
    }

    pub fn trigger_search_online_worlds(&mut self) {
        let key = self.effective_cf_api_key();
        if key.is_empty() {
            self.show_toast(true, "在线搜索 CurseForge 世界需要 API Key，请先在「外观与设置」填写（也可直接输入 .zip 链接）");
            return;
        }
        self.world_searching = true;
        self.world_search_results.clear();
        self.world_search_notice = None;
        self.selected_online_world = None;
        self.online_world_files.clear();

        let query = self.world_search_query.clone();
        let client = self.http.clone();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            match search_curseforge(
                &client,
                &key,
                ContentKind::World,
                &query,
                None,
                None,
                None,
                0,
                CONTENT_PAGE_SIZE,
            )
            .await
            {
                Ok(p) => {
                    let _ = tx.send(AppEvent::WorldSearchResults {
                        results: p.results,
                        notice: p.notice,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::WorldActionFailed(e.to_string()));
                }
            }
            ctx.request_repaint();
        });
    }

    pub fn trigger_fetch_online_world_files(&mut self, mod_id: String) {
        let key = self.effective_cf_api_key();
        let client = self.http.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            match fetch_curseforge_files(&client, &key, &mod_id, None, None).await {
                Ok(files) => {
                    let _ = tx.send(AppEvent::WorldFilesLoaded(files));
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::WorldActionFailed(e.to_string()));
                }
            }
        });
    }

    pub fn trigger_download_and_import_world(&mut self, file: ModFileVersion) {
        let Some(url) = file.download_url else {
            self.show_toast(
                true,
                format!("作者禁止第三方直接下载，请手动下载：{}", file.website_url),
            );
            return;
        };
        self.trigger_download_world_from_url(url, file.file_name);
    }

    pub fn trigger_download_world_from_url(&mut self, url: String, filename_hint: String) {
        let clean_url = url.trim().to_string();
        if clean_url.is_empty() {
            self.show_toast(true, "请输入有效的世界 .zip 下载地址");
            return;
        }
        let saves_dir = self
            .config
            .saves_dir_for(self.config.selected_version.as_deref());
        let cache_dir = self.config.game_dir.join("cache").join("worlds");
        let file_name = if filename_hint.trim().is_empty() {
            "downloaded_world.zip".to_string()
        } else {
            filename_hint
        };

        let prefer_mcim = self.prefer_mcim();
        let client = self.http.clone();
        let title = format!("下载并导入世界 {file_name}");
        let (task_id, ctrl, sub_tx) = self.create_task(title.clone(), 2);

        self.rt.spawn(async move {
            let dest = cache_dir.join(&file_name);
            let item = DownloadItem {
                url: clean_url,
                dest: dest.clone(),
                sha1: None,
                size: None,
                label: file_name.clone(),
            };
            let _ = sub_tx.send(AppEvent::TaskProgress {
                task_id,
                message: format!("正在下载世界压缩包 {file_name}..."),
                completed: 0,
                total: 2,
            });
            if let Err(e) =
                download_file_fastest(&client, &item, prefer_mcim, Some(&ctrl)).await
            {
                let _ = sub_tx.send(AppEvent::TaskFailed {
                    task_id,
                    title,
                    error: e.to_string(),
                });
                return;
            }
            let _ = sub_tx.send(AppEvent::TaskProgress {
                task_id,
                message: "正在解压校验 level.dat 并导入 saves/...".to_string(),
                completed: 1,
                total: 2,
            });
            let res = tokio::task::spawn_blocking(move || {
                let r = import_world_zip(&dest, &saves_dir);
                let _ = std::fs::remove_file(&dest);
                r
            })
            .await;

            match res {
                Ok(Ok(world_name)) => {
                    let _ = sub_tx.send(AppEvent::WorldImported(world_name.clone()));
                    let _ = sub_tx.send(AppEvent::TaskFinished {
                        task_id,
                        title,
                        message: format!("已成功下载并导入世界「{world_name}」"),
                        refresh_versions: false,
                        auto_select_version: None,
                    });
                }
                Ok(Err(e)) => {
                    let _ = sub_tx.send(AppEvent::TaskFailed {
                        task_id,
                        title,
                        error: e.to_string(),
                    });
                }
                Err(e) => {
                    let _ = sub_tx.send(AppEvent::TaskFailed {
                        task_id,
                        title,
                        error: format!("导入线程异常: {e}"),
                    });
                }
            }
        });
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppEvent::HardwareDetected(info) => {
                    let mb = info.total_memory_mb;
                    self.hardware = info;
                    self.system_memory_mb = mb;
                    let (rec_min, rec_max) = crate::core::perf::recommended_memory_mb(mb);
                    if self.config.max_memory_mb < rec_min {
                        self.config.min_memory_mb = rec_min;
                        self.config.max_memory_mb = rec_max;
                    }
                }
                AppEvent::SystemMemoryDetected(mb) => {
                    self.system_memory_mb = mb;
                }
                AppEvent::SpeedProbed(res) => {
                    self.speed_probing = false;
                    self.speed_probe = Some(res);
                }
                AppEvent::DescriptionsTranslated(pairs) => {
                    for (k, v) in pairs {
                        self.translated_descs.insert(k, v);
                    }
                }
                AppEvent::ManifestLoaded(list) => {
                    self.manifest = list;
                    self.manifest_loading = false;
                }
                AppEvent::ManifestFailed(err) => {
                    self.manifest_loading = false;
                    self.show_toast(true, format!("获取 MC 版本清单失败: {err}"));
                }
                AppEvent::JavaScanned(javas) => {
                    self.javas = javas;
                }
                AppEvent::InstalledVersionsScanned(list) => {
                    self.installed_versions = list;
                    let valid = self
                        .config
                        .selected_version
                        .as_ref()
                        .is_some_and(|sel| self.installed_versions.iter().any(|v| &v.id == sel));
                    if !valid {
                        self.config.selected_version =
                            self.installed_versions.first().map(|v| v.id.clone());
                        self.save_config();
                    }
                    let mod_target_valid = self
                        .mod_target_version
                        .as_ref()
                        .is_some_and(|sel| self.installed_versions.iter().any(|v| &v.id == sel));
                    if !mod_target_valid {
                        self.mod_target_version = self.config.selected_version.clone();
                        if let Some(tid) = self.mod_target_version.clone() {
                            self.sync_mod_filters_from_version(&tid);
                        }
                    } else if self.mod_mc_filter.is_empty() {
                        if let Some(tid) = self.mod_target_version.clone() {
                            self.sync_mod_filters_from_version(&tid);
                        }
                    }
                    self.trigger_refresh_local_mods();
                    self.trigger_refresh_local_shaders();
                    self.trigger_refresh_worlds();
                    self.refresh_instance_configs();
                }
                AppEvent::FabricLoadersLoaded { loaders, .. } => {
                    self.loader_loading = false;
                    self.selected_fabric_loader = loaders
                        .iter()
                        .find(|l| l.loader.stable)
                        .or_else(|| loaders.first())
                        .map(|l| l.loader.version.clone());
                    self.fabric_loaders = loaders;
                }
                AppEvent::ForgeVersionsLoaded { versions, .. } => {
                    self.loader_loading = false;
                    self.selected_forge_version =
                        versions.first().map(|v| v.full_version.clone());
                    self.forge_versions = versions;
                }
                AppEvent::NeoForgeVersionsLoaded { versions, .. } => {
                    self.loader_loading = false;
                    self.selected_neoforge_version =
                        versions.first().map(|v| v.version.clone());
                    self.neoforge_versions = versions;
                }
                AppEvent::LoaderListFailed { loader, error } => {
                    self.loader_loading = false;
                    self.show_toast(
                        true,
                        format!("获取 {} 列表失败: {error}", loader.display_name()),
                    );
                }
                AppEvent::TaskStarted {
                    task_id,
                    title,
                    total,
                } => {
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                        t.title = title;
                        t.total = total.max(1);
                    }
                }
                AppEvent::TaskProgress {
                    task_id,
                    message,
                    completed,
                    total,
                } => {
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                        t.message = message;
                        t.completed = completed;
                        t.total = total.max(1);
                    }
                }
                AppEvent::TaskFinished {
                    task_id,
                    message,
                    refresh_versions,
                    auto_select_version,
                    ..
                } => {
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                        t.status = TaskStatus::Done;
                        t.completed = t.total;
                        t.animated_progress = 1.0;
                        t.speed_bps = 0.0;
                        t.message = message.clone();
                    }
                    if let Some(vid) = auto_select_version {
                        self.config.selected_version = Some(vid.clone());
                        self.mod_target_version = Some(vid);
                        self.save_config();
                    }
                    if self.ai_build_task_id == Some(task_id) {
                        self.ai_building = false;
                        self.ai_build_task_id = None;
                    }
                    if refresh_versions {
                        self.trigger_scan_versions();
                    }
                    self.prune_history_tasks();
                    self.show_toast(false, message);
                }
                AppEvent::TaskFailed {
                    task_id,
                    title,
                    error,
                } => {
                    if self.ai_build_task_id == Some(task_id) {
                        self.ai_building = false;
                        self.ai_build_task_id = None;
                    }
                    let is_cancel = error.contains(DOWNLOAD_CANCELLED_MSG);
                    if let Some(t) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                        t.status = if is_cancel {
                            TaskStatus::Cancelled
                        } else {
                            TaskStatus::Failed
                        };
                        t.speed_bps = 0.0;
                        t.message = error.clone();
                    }
                    self.prune_history_tasks();
                    if is_cancel {
                        self.show_toast(false, format!("{title} 已取消"));
                    } else {
                        self.show_toast(true, format!("{title} 失败: {error}"));
                    }
                }
                AppEvent::ModsSearched {
                    platform,
                    results,
                    page,
                    total_count,
                    page_size,
                    notice,
                } => {
                    self.mod_searching = false;
                    self.trigger_translate_results(&results);
                    self.mod_results = results;
                    self.mod_page = page;
                    self.mod_total_hits = total_count;
                    self.mod_page_size = page_size.max(1);
                    self.mod_notice = notice.clone();
                    if platform == ModPlatform::CurseForge
                        && notice
                            .as_deref()
                            .is_some_and(|n| n.contains("受服务端限制"))
                    {
                        self.cf_search_restricted = true;
                    }
                }
                AppEvent::ModVersionsLoaded { versions, .. } => {
                    self.mod_versions_loading = false;
                    self.selected_mod_versions = versions;
                }
                AppEvent::ModsFailed(err) => {
                    self.mod_searching = false;
                    self.mod_versions_loading = false;
                    if err.contains("/v1/mods/search") || err.contains("受服务端限制") {
                        self.cf_search_restricted = true;
                    }
                    self.show_toast(true, err);
                }
                AppEvent::ModDownloaded { .. } => {
                    self.trigger_refresh_local_mods();
                    self.trigger_refresh_local_shaders();
                    self.trigger_refresh_local_resourcepacks();
                }
                AppEvent::LocalModsLoaded(list) => {
                    self.local_mods = list;
                }
                AppEvent::LocalModDuplicatesScanned(groups) => {
                    self.local_mod_duplicates = groups;
                }
                AppEvent::AiModpackPlanReady { plan, auto_build } => {
                    self.ai_plan_generating = false;
                    let name = plan.pack_name.clone();
                    let mod_n = plan.mods.len();
                    self.ai_plan = Some(plan);
                    if auto_build {
                        self.show_toast(false, format!("已生成方案「{name}」({mod_n} 个 Mod)，开始自动构建..."));
                        self.trigger_build_ai_modpack();
                    } else {
                        self.show_toast(false, format!("已生成整合包方案「{name}」({mod_n} 个 Mod)，可微调后点击构建"));
                    }
                }
                AppEvent::AiModpackPlanFailed(err) => {
                    self.ai_plan_generating = false;
                    self.show_toast(true, format!("生成 AI 整合包方案失败: {err}"));
                }
                AppEvent::AiModpackBuilt(report) => {
                    self.ai_building = false;
                    self.ai_build_task_id = None;
                    self.ai_tune_target_version = Some(report.instance_id.clone());
                    self.ai_build_report = Some(report);
                    self.trigger_refresh_local_mods();
                    self.refresh_instance_configs();
                }
                AppEvent::AiConfigTuneFinished {
                    instance_id,
                    summary,
                } => {
                    self.ai_config_tuning = false;
                    let applied = summary.applied;
                    let skipped = summary.skipped;
                    self.ai_last_tune_summary = Some(summary);
                    if self.config.selected_version.as_deref() == Some(instance_id.as_str()) {
                        self.refresh_instance_configs();
                    }
                    self.show_toast(
                        false,
                        format!("DeepSeek 已为「{instance_id}」调优 {applied} 项配置（跳过 {skipped} 项，已自动备份 .bak）"),
                    );
                }
                AppEvent::AiConfigTuneFailed(err) => {
                    self.ai_config_tuning = false;
                    self.show_toast(true, format!("AI 平衡性调参失败: {err}"));
                }
                AppEvent::LocalShadersLoaded(list) => {
                    self.local_shaders = list;
                }
                AppEvent::LocalResourcePacksLoaded(list) => {
                    self.local_resourcepacks = list;
                }
                AppEvent::WorldsScanned(list) => {
                    self.worlds = list;
                }
                AppEvent::WorldSearchResults { results, notice } => {
                    self.world_searching = false;
                    self.trigger_translate_results(&results);
                    self.world_search_results = results;
                    self.world_search_notice = notice;
                }
                AppEvent::WorldFilesLoaded(files) => {
                    self.online_world_files = files;
                }
                AppEvent::WorldImported(name) => {
                    self.trigger_refresh_worlds();
                    self.show_toast(false, format!("已导入世界「{name}」"));
                }
                AppEvent::WorldActionFailed(err) => {
                    self.world_searching = false;
                    self.show_toast(true, err);
                }
                AppEvent::WorldZipPicked(path) => {
                    let saves_dir = self
                        .config
                        .saves_dir_for(self.config.selected_version.as_deref());
                    match import_world_zip(&path, &saves_dir) {
                        Ok(name) => {
                            self.trigger_refresh_worlds();
                            self.show_toast(false, format!("已导入世界「{name}」"));
                        }
                        Err(e) => self.show_toast(true, format!("导入失败: {e}")),
                    }
                }
                AppEvent::ModpackFilePicked(path) => {
                    self.trigger_import_modpack_from_path(path);
                }
                AppEvent::ModpackImported(instance_id) => {
                    self.trigger_scan_versions();
                    self.show_toast(false, format!("已生成整合包实例「{instance_id}」"));
                }
                AppEvent::CurseForgeKeyTested(status) => {
                    self.cf_key_testing = false;
                    self.cf_search_restricted = matches!(status, CfKeyStatus::SearchRestricted);
                    match &status {
                        CfKeyStatus::FullAccess => {
                            self.show_toast(false, "CurseForge API Key 验证通过，全部搜索与下载接口可用！");
                        }
                        CfKeyStatus::SearchRestricted => {
                            self.show_toast(
                                true,
                                "Key 本身有效，但 CurseForge 服务端限制了该 Key 的关键词搜索权限（可用数字 ID 查询、留空看热门或切 Modrinth）。",
                            );
                        }
                        CfKeyStatus::Invalid(msg) => {
                            self.show_toast(true, format!("CurseForge API Key 无效：{msg}"));
                        }
                        CfKeyStatus::NetworkError(msg) => {
                            self.show_toast(true, format!("CurseForge 连接异常：{msg}"));
                        }
                    }
                    self.cf_key_status = Some(status);
                }
                AppEvent::GameStarted { version_id } => {
                    self.game_running = true;
                    self.running_version = Some(version_id);
                    self.page = Page::Logs;
                }
                AppEvent::GameLog(line) => {
                    self.logs.push_back(line);
                    while self.logs.len() > MAX_LOG_LINES {
                        self.logs.pop_front();
                    }
                }
                AppEvent::GameExited(code) => {
                    self.game_running = false;
                    self.running_version = None;
                    let msg = format!("游戏进程已退出，退出码：{code:?}");
                    self.logs.push_back(LogLine::from_text(&msg));
                    while self.logs.len() > MAX_LOG_LINES {
                        self.logs.pop_front();
                    }
                    if code != Some(0) {
                        self.show_toast(true, format!("游戏异常退出 ({code:?})，请检查运行日志"));
                    }
                }
                AppEvent::IconLoaded {
                    url,
                    width,
                    height,
                    rgba,
                } => {
                    self.icon_pending.remove(&url);
                    if rgba.len() == width.saturating_mul(height).saturating_mul(4) {
                        self.pending_icon_uploads
                            .push_back((url, width, height, rgba));
                    }
                }
                AppEvent::IconFailed(url) => {
                    self.icon_pending.remove(&url);
                    if self.icon_failed.len() >= MAX_ICON_FAILED {
                        self.icon_failed.clear();
                    }
                    self.icon_failed.insert(url);
                }
                AppEvent::SkinFilePicked { account_id, path } => {
                    match import_skin_for_account(&account_id, &path) {
                        Ok(saved) => {
                            if let Some(acc) =
                                self.config.accounts.iter_mut().find(|a| a.id == account_id)
                            {
                                acc.skin_path = Some(saved);
                            }
                            self.skin_textures.remove(&account_id);
                            self.save_config();
                            self.show_toast(
                                false,
                                "已导入离线皮肤（单人游戏启动时将自动注入本地资源包）",
                            );
                        }
                        Err(e) => self.show_toast(true, format!("导入皮肤失败: {e}")),
                    }
                }
                AppEvent::ConfigKeysTranslated { file_stem, entries } => {
                    self.config_translating = false;
                    let count = entries.len();
                    for (fk, label, desc) in entries {
                        let cache_k = ConfigTranslateCache::make_key(&file_stem, &fk);
                        self.config_translations
                            .insert(cache_k, ConfigTranslation { label, desc });
                    }
                    let cache = ConfigTranslateCache {
                        map: self.config_translations.clone(),
                    };
                    let _ = cache.save();
                    self.show_toast(false, format!("DeepSeek 已翻译并缓存 {count} 个配置项"));
                }
                AppEvent::ConfigTranslateFailed(err) => {
                    self.config_translating = false;
                    self.show_toast(true, format!("DeepSeek 翻译失败: {err}"));
                }
                AppEvent::McSourceProbed(fastest) => {
                    self.mc_source_probed = Some(fastest);
                }
                AppEvent::MsLoginSucceeded(acc) => {
                    self.ms_logging_in = false;
                    self.ms_device_code = None;
                    self.ms_code_input.clear();
                    let name = acc.username.clone();
                    let id = acc.id.clone();
                    if let Some(existing) = self.config.accounts.iter_mut().find(|a| a.id == id) {
                        *existing = acc;
                    } else {
                        self.config.accounts.push(acc);
                    }
                    self.config.selected_account_id = Some(id);
                    self.save_config();
                    self.show_toast(
                        false,
                        format!(
                            "{}：{name}",
                            ui::i18n::tr("微软正版登录成功", "Microsoft sign-in succeeded")
                        ),
                    );
                }
                AppEvent::MsLoginFailed(err) => {
                    self.ms_logging_in = false;
                    self.ms_device_code = None;
                    self.show_toast(true, err);
                }
                AppEvent::MsDeviceCodeReady(info) => {
                    self.ms_device_code = Some(info);
                }
                AppEvent::YggdrasilAuthReady(res) => {
                    self.authlib_logging_in = false;
                    // 立即清空内存中的明文密码
                    self.authlib_pass_input.clear();
                    if res.profiles.len() == 1 || res.selected.is_some() && res.profiles.len() <= 1 {
                        if let Some(prof) = res.selected.clone().or_else(|| res.profiles.first().cloned()) {
                            let acc = Account::new_authlib(
                                prof.name.clone(),
                                crate::core::auth::format_uuid_hyphenated(&prof.id),
                                res.access_token,
                                res.client_token,
                                res.api_root,
                                res.server_name.clone(),
                                res.prefetched_base64,
                            );
                            let id = acc.id.clone();
                            if let Some(existing) = self.config.accounts.iter_mut().find(|a| a.id == id) {
                                *existing = acc;
                            } else {
                                self.config.accounts.push(acc);
                            }
                            self.config.selected_account_id = Some(id);
                            self.save_config();
                            self.show_toast(
                                false,
                                format!("第三方外置登录成功：{} ({})", prof.name, res.server_name),
                            );
                        }
                    } else {
                        self.authlib_pending_profiles = Some(res);
                        self.show_toast(
                            false,
                            ui::i18n::tr(
                                "认证成功，请在下方选择要添加的游戏角色",
                                "Authenticated! Please pick a profile below",
                            ),
                        );
                    }
                }
                AppEvent::YggdrasilAuthFailed(err) => {
                    self.authlib_logging_in = false;
                    self.authlib_pass_input.clear();
                    self.show_toast(true, err);
                }
                AppEvent::AccountRefreshed(updated) => {
                    self.account_refreshing_id = None;
                    let name = updated.username.clone();
                    if let Some(existing) = self.config.accounts.iter_mut().find(|a| a.id == updated.id) {
                        *existing = updated;
                    }
                    self.save_config();
                    self.show_toast(
                        false,
                        format!(
                            "{}：{name}",
                            ui::i18n::tr("账号凭据已刷新", "Account session refreshed")
                        ),
                    );
                }
                AppEvent::AccountRefreshFailed(err) => {
                    self.account_refreshing_id = None;
                    self.show_toast(true, err);
                }
                AppEvent::LaunchPrepared {
                    spec,
                    updated_account,
                } => {
                    self.launching_preparing = false;
                    if let Some(acc) = updated_account {
                        if let Some(existing) = self.config.accounts.iter_mut().find(|a| a.id == acc.id) {
                            *existing = acc;
                        }
                        self.save_config();
                    }
                    let tx = self.tx.clone();
                    self.rt.spawn(async move {
                        if let Err(e) = launch_game(spec, tx.clone()).await {
                            let _ = tx.send(AppEvent::Toast {
                                is_error: true,
                                message: format!("启动游戏失败: {e}"),
                            });
                            let _ = tx.send(AppEvent::GameExited(Some(-1)));
                        }
                    });
                }
                AppEvent::LaunchPrepareFailed(err) => {
                    self.launching_preparing = false;
                    self.show_toast(true, err);
                }
                AppEvent::SchematicsSearched(pg) => {
                    self.schematic_searching = false;
                    self.schematic_page = pg.page;
                    self.schematic_total_pages = pg.total_pages;
                    self.schematic_total_items = pg.total_items;
                    self.schematic_results = pg.results;
                }
                AppEvent::SchematicFilesLoaded { uuid, files } => {
                    if self.selected_schematic.as_ref().is_some_and(|s| s.uuid == uuid) {
                        self.schematic_files_loading = false;
                        self.selected_schematic_files = files;
                    }
                }
                AppEvent::SchematicsFailed(err) => {
                    self.schematic_searching = false;
                    self.schematic_files_loading = false;
                    self.show_toast(true, format!("投影操作失败: {err}"));
                }
                AppEvent::LocalSchematicsLoaded(list) => {
                    self.local_schematics = list;
                }
                AppEvent::SchematicFilePicked(path) => {
                    let dir = self
                        .config
                        .schematics_dir_for(self.config.selected_version.as_deref());
                    match import_schematic_file(&path, &dir) {
                        Ok(dest) => {
                            self.trigger_refresh_local_schematics();
                            self.show_toast(
                                false,
                                format!(
                                    "已导入投影：{}",
                                    dest.file_name().and_then(|s| s.to_str()).unwrap_or("")
                                ),
                            );
                        }
                        Err(e) => self.show_toast(true, format!("导入投影失败: {e}")),
                    }
                }
                AppEvent::SchematicDownloaded(_) => {
                    self.trigger_refresh_local_schematics();
                }
                AppEvent::Toast { is_error, message } => {
                    self.show_toast(is_error, message);
                }
            }
        }

        // 每帧分批上传最多 4 张图标纹理，防止翻页瞬间 GPU 上传卡顿
        for _ in 0..MAX_ICON_UPLOADS_PER_FRAME {
            let Some((url, width, height, rgba)) = self.pending_icon_uploads.pop_front() else {
                break;
            };
            let image = egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba);
            let handle = self.ctx.load_texture(
                format!("icon_{}", icon_cache_key(&url)),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.icon_textures.insert(url.clone(), handle);
            self.icon_lru.retain(|u| u != &url);
            self.icon_lru.push_back(url);
            while self.icon_lru.len() > MAX_ICON_TEXTURES {
                if let Some(evict) = self.icon_lru.pop_front() {
                    self.icon_textures.remove(&evict);
                }
            }
        }
    }
}

impl eframe::App for LauncherApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ui::i18n::set_current(self.config.language);
        self.drain_events();
        self.sync_theme(ctx);
        let p = ui::theme::current();
        let now_sec = ctx.input(|i| i.time);
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.1);
        let smooth = 1.0 - (-12.0 * dt).exp();

        // 为每个运行中的任务采样实时速度并基于真实帧时间平滑进度动画
        for t in &mut self.tasks {
            if t.status != TaskStatus::Running {
                continue;
            }
            let elapsed = t.last_sample.elapsed().as_secs_f64();
            if elapsed >= 0.3 {
                let bytes = t.ctrl.bytes_downloaded();
                let delta = bytes.saturating_sub(t.last_bytes);
                t.speed_bps = delta as f64 / elapsed;
                t.last_bytes = bytes;
                t.last_sample = Instant::now();
            }
            let target = if t.total > 0 {
                (t.completed as f32 / t.total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            t.animated_progress += (target - t.animated_progress) * smooth;
        }

        let has_running = self.has_running_tasks();
        let focused = ctx.input(|i| i.focused);
        let in_transition = (now_sec - self.page_switch_time) < 0.28;
        let has_loading = self.manifest_loading
            || self.loader_loading
            || self.mod_searching
            || self.mod_versions_loading
            || self.cf_key_testing
            || self.world_searching
            || self.speed_probing
            || self.ai_plan_generating
            || self.ai_config_tuning
            || self.ms_logging_in
            || self.authlib_logging_in
            || self.launching_preparing
            || self.schematic_searching
            || self.schematic_files_loading;

        // 窗口聚焦且游戏未运行时保持 60fps 丝滑动画；失焦或运行游戏时降频以节省 CPU/GPU
        if !focused {
            if has_running || self.game_running || has_loading {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        } else if self.game_running {
            let interval = if self.page == Page::Logs {
                120
            } else if has_running {
                100
            } else {
                500
            };
            ctx.request_repaint_after(Duration::from_millis(interval));
        } else if in_transition || !self.pending_icon_uploads.is_empty() {
            ctx.request_repaint();
        } else if has_running
            || has_loading
            || (self.config.enable_animations && self.page == Page::Home)
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        if let Some((is_err, _, created)) = &self.toast {
            let ttl = if *is_err { 14 } else { 8 };
            let ttl_dur = Duration::from_secs(ttl);
            let elapsed = created.elapsed();
            if elapsed >= ttl_dur {
                self.toast = None;
            } else {
                ctx.request_repaint_after(ttl_dur - elapsed + Duration::from_millis(50));
            }
        }

        // 左侧导航栏
        egui::SidePanel::left("vespera_sidebar")
            .resizable(false)
            .exact_width(232.0)
            .frame(
                egui::Frame::none()
                    .fill(p.sidebar_bg)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                ui::sidebar::render_sidebar(self, ui);
            });

        // 底部多任务下载控制条 + 展开队列 + Toast 栏
        if !self.tasks.is_empty() || self.toast.is_some() {
            egui::TopBottomPanel::bottom("bottom_status_bar")
                .frame(
                    egui::Frame::none()
                        .fill(p.surface)
                        .stroke(egui::Stroke::new(1.0_f32, p.border))
                        .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
                )
                .show(ctx, |ui| {
                    let running_count = self
                        .tasks
                        .iter()
                        .filter(|t| t.status == TaskStatus::Running)
                        .count();

                    if running_count > 0 || self.show_download_queue {
                        let total_speed: f64 = self
                            .tasks
                            .iter()
                            .filter(|t| t.status == TaskStatus::Running && !t.ctrl.is_paused())
                            .map(|t| t.speed_bps)
                            .sum();
                        let total_bytes: u64 = self
                            .tasks
                            .iter()
                            .filter(|t| t.status == TaskStatus::Running)
                            .map(|t| t.ctrl.bytes_downloaded())
                            .sum();
                        let primary_opt = self
                            .tasks
                            .iter()
                            .rev()
                            .find(|t| t.status == TaskStatus::Running)
                            .or_else(|| self.tasks.last())
                            .cloned();

                        ui::row_right_first(
                            ui,
                            |ui| {
                                if running_count > 0 {
                                    if ui
                                        .small_button(
                                            egui::RichText::new(ui::i18n::tr(
                                                "全部取消",
                                                "Cancel All",
                                            ))
                                            .color(p.danger),
                                        )
                                        .clicked()
                                    {
                                        for t in &self.tasks {
                                            if t.status == TaskStatus::Running {
                                                t.ctrl.cancel();
                                            }
                                        }
                                    }
                                    let all_paused = self
                                        .tasks
                                        .iter()
                                        .filter(|t| t.status == TaskStatus::Running)
                                        .all(|t| t.ctrl.is_paused());
                                    if ui
                                        .small_button(if all_paused {
                                            ui::i18n::tr("▶ 全部继续", "▶ Resume All")
                                        } else {
                                            ui::i18n::tr("⏸ 全部暂停", "⏸ Pause All")
                                        })
                                        .clicked()
                                    {
                                        for t in &self.tasks {
                                            if t.status == TaskStatus::Running {
                                                if all_paused {
                                                    t.ctrl.resume();
                                                } else {
                                                    t.ctrl.pause();
                                                }
                                            }
                                        }
                                    }
                                } else if ui
                                    .small_button(ui::i18n::tr("清空已完成", "Clear Done"))
                                    .clicked()
                                {
                                    self.tasks.clear();
                                    self.show_download_queue = false;
                                }

                                let toggle_lbl = if self.show_download_queue {
                                    format!(
                                        "{} ({})",
                                        ui::i18n::tr("收起队列", "Hide Queue"),
                                        self.tasks.len()
                                    )
                                } else {
                                    format!(
                                        "{} ({})",
                                        ui::i18n::tr("下载队列", "Queue"),
                                        self.tasks.len()
                                    )
                                };
                                if ui.small_button(toggle_lbl).clicked() {
                                    self.show_download_queue = !self.show_download_queue;
                                }

                                if running_count > 0 {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} · {} {}",
                                            ui::format_speed(total_speed),
                                            ui::i18n::tr("已下", "DL"),
                                            ui::format_bytes(total_bytes)
                                        ))
                                        .monospace()
                                        .size(ui::theme::FONT_CAPTION)
                                        .color(p.accent),
                                    );
                                }
                            },
                            |ui| {
                                if running_count > 0 {
                                    ui.spinner();
                                }
                                if let Some(primary) = &primary_opt {
                                    let summary = if running_count > 1 {
                                        format!(
                                            "{} {} · {}: {}",
                                            ui::i18n::tr("并发下载", "Active tasks"),
                                            running_count,
                                            primary.title,
                                            primary.message
                                        )
                                    } else {
                                        format!("{} — {}", primary.title, primary.message)
                                    };
                                    ui::truncated_label(
                                        ui,
                                        &summary,
                                        ui::theme::FONT_BODY,
                                        p.text_primary,
                                        true,
                                    );
                                }
                            },
                        );

                        if let Some(primary) = primary_opt {
                            if primary.status == TaskStatus::Running {
                                ui.add_space(4.0);
                                ui::shimmer_progress_bar(
                                    ui,
                                    primary.animated_progress,
                                    primary.ctrl.is_paused(),
                                    self.config.enable_animations,
                                    now_sec,
                                );
                            }
                        }

                        if self.show_download_queue && !self.tasks.is_empty() {
                            ui.add_space(6.0);
                            let mut remove_ids = Vec::new();
                            egui::ScrollArea::vertical()
                                .id_salt("download_queue_scroll")
                                .max_height(145.0)
                                .show(ui, |ui| {
                                    for t in self.tasks.iter().rev() {
                                        let paused = t.ctrl.is_paused();
                                        ui::sub_card_frame(
                                            ui,
                                            t.status == TaskStatus::Running,
                                            |ui| {
                                                ui::row_right_first(
                                                    ui,
                                                    |ui| {
                                                        if t.status == TaskStatus::Running {
                                                            if ui
                                                                .small_button(
                                                                    egui::RichText::new(
                                                                        ui::i18n::tr("取消", "Cancel"),
                                                                    )
                                                                    .color(p.danger),
                                                                )
                                                                .clicked()
                                                            {
                                                                t.ctrl.cancel();
                                                            }
                                                            if ui
                                                                .small_button(if paused {
                                                                    ui::i18n::tr("继续", "Resume")
                                                                } else {
                                                                    ui::i18n::tr("暂停", "Pause")
                                                                })
                                                                .clicked()
                                                            {
                                                                t.ctrl.toggle_pause();
                                                            }
                                                            let spd = if paused {
                                                                ui::i18n::tr("已暂停", "Paused")
                                                                    .to_string()
                                                            } else {
                                                                ui::format_speed(t.speed_bps)
                                                            };
                                                            let pct =
                                                                (t.animated_progress * 100.0).round()
                                                                    as u32;
                                                            ui.label(
                                                                egui::RichText::new(format!(
                                                                    "{spd} · {pct}%"
                                                                ))
                                                                .monospace()
                                                                .size(ui::theme::FONT_CAPTION)
                                                                .color(p.accent),
                                                            );
                                                        } else {
                                                            if ui
                                                                .small_button(ui::i18n::tr(
                                                                    "移除", "Remove",
                                                                ))
                                                                .clicked()
                                                            {
                                                                remove_ids.push(t.id);
                                                            }
                                                            let (st_lbl, st_col) = match t.status {
                                                                TaskStatus::Done => (
                                                                    ui::i18n::tr("已完成", "Done"),
                                                                    p.success,
                                                                ),
                                                                TaskStatus::Failed => (
                                                                    ui::i18n::tr("失败", "Failed"),
                                                                    p.danger,
                                                                ),
                                                                TaskStatus::Cancelled => (
                                                                    ui::i18n::tr(
                                                                        "已取消",
                                                                        "Cancelled",
                                                                    ),
                                                                    p.warning,
                                                                ),
                                                                TaskStatus::Running => (
                                                                    ui::i18n::tr(
                                                                        "进行中",
                                                                        "Running",
                                                                    ),
                                                                    p.accent,
                                                                ),
                                                            };
                                                            ui::pill_badge(
                                                                ui,
                                                                st_lbl,
                                                                st_col,
                                                                ui::theme::mix_color(
                                                                    p.surface, st_col, 0.18,
                                                                ),
                                                            );
                                                        }
                                                    },
                                                    |ui| {
                                                        ui::truncated_label(
                                                            ui,
                                                            &format!("{} — {}", t.title, t.message),
                                                            ui::theme::FONT_CAPTION,
                                                            p.text_primary,
                                                            false,
                                                        );
                                                    },
                                                );
                                                if t.status == TaskStatus::Running {
                                                    ui.add_space(3.0);
                                                    ui::shimmer_progress_bar(
                                                        ui,
                                                        t.animated_progress,
                                                        paused,
                                                        self.config.enable_animations,
                                                        now_sec,
                                                    );
                                                }
                                            },
                                        );
                                        ui.add_space(4.0);
                                    }
                                });
                            if !remove_ids.is_empty() {
                                self.tasks.retain(|t| !remove_ids.contains(&t.id));
                            }
                        }
                    }

                    if let Some((is_err, msg, _)) = self.toast.clone() {
                        ui::row_right_first(
                            ui,
                            |ui| {
                                if ui.small_button(ui::i18n::tr("关闭", "Close")).clicked() {
                                    self.toast = None;
                                }
                                if ui.small_button(ui::i18n::tr("复制", "Copy")).clicked() {
                                    ui.ctx().copy_text(msg.clone());
                                }
                            },
                            |ui| {
                                let color = if is_err { p.danger } else { p.accent };
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&msg)
                                            .size(ui::theme::FONT_BODY)
                                            .color(color),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                    }
                });
        }

        // 中央主内容区
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(p.bg_primary)
                    .inner_margin(egui::Margin::symmetric(18.0, 14.0)),
            )
            .show(ctx, |ui| {
                if self.config.enable_animations {
                    let dt = ((now_sec - self.page_switch_time) / 0.18).clamp(0.0, 1.0) as f32;
                    let ease = 1.0 - (1.0 - dt).powi(3);
                    ui.set_opacity(0.45 + 0.55 * ease);
                    let slide = (1.0 - ease) * 6.0;
                    if slide > 0.2 {
                        ui.add_space(slide);
                    }
                }
                match self.page {
                    Page::Home => ui::home::render_home(self, ui),
                    Page::Accounts => ui::accounts::render_accounts(self, ui),
                    Page::Versions => ui::versions::render_versions(self, ui),
                    Page::DownloadMc => ui::download_mc::render_download_mc(self, ui),
                    Page::DownloadMods => ui::download_mods::render_download_mods(self, ui),
                    Page::AiModpack => ui::ai_modpack::render_ai_modpack(self, ui),
                    Page::Performance => ui::performance::render_performance(self, ui),
                    Page::Logs => ui::logs::render_logs(self, ui),
                    Page::Settings => ui::settings::render_settings(self, ui),
                }
            });

        // 首次启动 / 手动点击打开的免责声明与反馈弹窗（语言选项仅保留在设置页）
        if self.show_disclaimer_modal {
            let mut close_accept = false;
            let mut do_copy_email = false;
            let mut do_mailto = false;
            egui::Window::new(ui::i18n::tr(
                "关于 Vespera · 免责声明与意见反馈",
                "About Vespera · Disclaimer & Feedback",
            ))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .fixed_size(egui::vec2(620.0, 440.0))
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!("Vespera {}", ui::i18n::APP_VERSION_TAG))
                        .size(ui::theme::FONT_SECTION)
                        .strong()
                        .color(p.accent),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(ui::i18n::tagline_by_index(self.tagline_index))
                            .size(ui::theme::FONT_CAPTION)
                            .italics()
                            .color(p.text_muted),
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("disclaimer_modal_scroll")
                    .max_height(280.0)
                    .show(ui, |ui| {
                        for (zh, en) in ui::i18n::disclaimer_paragraphs() {
                            ui::sub_card_frame(ui, false, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(ui::i18n::tr(zh, en))
                                            .size(ui::theme::FONT_CAPTION)
                                            .color(p.text_primary),
                                    )
                                    .wrap(),
                                );
                            });
                            ui.add_space(5.0);
                        }
                    });
                ui.add_space(8.0);
                ui::row_right_first(
                    ui,
                    |ui| {
                        if ui::primary_button(
                            ui,
                            true,
                            ui::i18n::tr("我已阅读并同意", "I Understand"),
                            egui::vec2(128.0, 30.0),
                        )
                        .clicked()
                        {
                            close_accept = true;
                        }
                        if ui::secondary_button(
                            ui,
                            true,
                            ui::i18n::tr("发送反馈邮件", "Email Feedback"),
                        )
                        .clicked()
                        {
                            do_mailto = true;
                        }
                        if ui::secondary_button(
                            ui,
                            true,
                            ui::i18n::tr("复制邮箱", "Copy Email"),
                        )
                        .clicked()
                        {
                            do_copy_email = true;
                        }
                    },
                    |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}: {}",
                                ui::i18n::tr("反馈邮箱", "Feedback"),
                                ui::i18n::FEEDBACK_EMAIL
                            ))
                            .size(ui::theme::FONT_CAPTION)
                            .color(p.accent),
                        );
                    },
                );
            });
            if do_copy_email {
                ctx.copy_text(ui::i18n::FEEDBACK_EMAIL.to_string());
                self.show_toast(
                    false,
                    ui::i18n::tr("已复制反馈邮箱", "Feedback email copied"),
                );
            }
            if do_mailto {
                self.open_mailto_feedback();
            }
            if close_accept {
                self.show_disclaimer_modal = false;
                if !self.config.disclaimer_accepted {
                    self.config.disclaimer_accepted = true;
                    self.save_config();
                }
            }
        }
    }
}

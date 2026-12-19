use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use super::loader::{FabricLoaderEntry, ForgeVersionEntry, LoaderKind, NeoForgeVersionEntry};
use super::minecraft::{InstalledVersion, VersionSummary};
use super::mods::{
    LocalModFile, LocalShaderFile, ModFileVersion, ModPlatform, ModSearchResult,
};
use crate::config::DownloadSource;
use crate::core::ai_modpack::{AiBuildReport, AiModpackPlan};
use crate::core::auth::{MsDeviceCodeInfo, YggdrasilAuthResult};
use crate::core::download::{DownloadControl, SpeedProbeResult};
use crate::core::game_config::ApplyPatchSummary;
use crate::core::hardware::HardwareInfo;
use crate::core::java::JavaInstallation;
use crate::core::launcher::LaunchSpec;
use crate::core::mod_dedup::LocalDuplicateGroup;
use crate::core::mods::CfKeyStatus;
use crate::core::schematics::{LocalSchematicInfo, SchematicFileEntry, SchematicSearchPage};
use crate::core::worlds::WorldInfo;
use crate::model::account::Account;

/// 下载任务状态
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatus {
    Running,
    Done,
    Failed,
    Cancelled,
}

/// 单个可独立暂停/取消/测速的后台下载任务
#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub id: u64,
    pub title: String,
    pub message: String,
    pub completed: usize,
    pub total: usize,
    pub ctrl: Arc<DownloadControl>,
    pub speed_bps: f64,
    pub last_bytes: u64,
    pub last_sample: Instant,
    pub animated_progress: f32,
    pub status: TaskStatus,
}

impl DownloadTask {
    pub fn new(id: u64, title: String, total: usize, ctrl: Arc<DownloadControl>) -> Self {
        Self {
            id,
            title,
            message: "正在准备下载...".to_string(),
            completed: 0,
            total,
            ctrl,
            speed_bps: 0.0,
            last_bytes: 0,
            last_sample: Instant::now(),
            animated_progress: 0.0,
            status: TaskStatus::Running,
        }
    }
}

/// 兼容性保留字段
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct TaskProgress {
    pub active: bool,
    pub title: String,
    pub message: String,
    pub completed: usize,
    pub total: usize,
}

/// 日志级别
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

/// 游戏或安装器输出日志行
#[derive(Debug, Clone)]
pub struct LogLine {
    pub timestamp: String,
    pub level: LogLevel,
    pub text: String,
}

impl LogLine {
    /// 根据文本内容自动推断日志级别
    pub fn from_text(text: impl Into<String>) -> Self {
        let text = text.into();
        let upper = text.to_uppercase();
        let level = if upper.contains("ERROR")
            || upper.contains("FATAL")
            || upper.contains("EXCEPTION")
            || upper.contains("[STDERR]")
        {
            LogLevel::Error
        } else if upper.contains("WARN") {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        let timestamp = chrono::Local::now().format("%H:%M:%S").to_string();
        Self {
            timestamp,
            level,
            text,
        }
    }
}

/// 异步后台任务向 UI 发送的事件
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum AppEvent {
    ManifestLoaded(Vec<VersionSummary>),
    ManifestFailed(String),
    JavaScanned(Vec<JavaInstallation>),
    InstalledVersionsScanned(Vec<InstalledVersion>),
    FabricLoadersLoaded {
        mc_version: String,
        loaders: Vec<FabricLoaderEntry>,
    },
    ForgeVersionsLoaded {
        mc_version: String,
        versions: Vec<ForgeVersionEntry>,
    },
    NeoForgeVersionsLoaded {
        mc_version: String,
        versions: Vec<NeoForgeVersionEntry>,
    },
    LoaderListFailed {
        loader: LoaderKind,
        error: String,
    },
    TaskStarted {
        task_id: u64,
        title: String,
        total: usize,
    },
    TaskProgress {
        task_id: u64,
        message: String,
        completed: usize,
        total: usize,
    },
    TaskFinished {
        task_id: u64,
        title: String,
        message: String,
        refresh_versions: bool,
        auto_select_version: Option<String>,
    },
    TaskFailed {
        task_id: u64,
        title: String,
        error: String,
    },
    ModsSearched {
        platform: ModPlatform,
        results: Vec<ModSearchResult>,
        page: usize,
        total_count: usize,
        page_size: usize,
        notice: Option<String>,
    },
    ModVersionsLoaded {
        platform: ModPlatform,
        project_id: String,
        versions: Vec<ModFileVersion>,
    },
    ModsFailed(String),
    ModDownloaded {
        file_name: String,
        extra_count: usize,
        skipped_dup_count: usize,
    },
    LocalModDuplicatesScanned(Vec<LocalDuplicateGroup>),
    AiModpackPlanReady {
        plan: AiModpackPlan,
        auto_build: bool,
    },
    AiModpackPlanFailed(String),
    AiModpackBuilt(AiBuildReport),
    AiConfigTuneFinished {
        instance_id: String,
        summary: ApplyPatchSummary,
    },
    AiConfigTuneFailed(String),
    LocalModsLoaded(Vec<LocalModFile>),
    LocalShadersLoaded(Vec<LocalShaderFile>),
    LocalResourcePacksLoaded(Vec<LocalShaderFile>),
    WorldsScanned(Vec<WorldInfo>),
    WorldSearchResults {
        results: Vec<ModSearchResult>,
        notice: Option<String>,
    },
    WorldFilesLoaded(Vec<ModFileVersion>),
    WorldImported(String),
    WorldActionFailed(String),
    WorldZipPicked(PathBuf),
    ModpackFilePicked(PathBuf),
    ModpackImported(String),
    SpeedProbed(SpeedProbeResult),
    McSourceProbed(DownloadSource),
    DescriptionsTranslated(Vec<(String, String)>),
    IconLoaded {
        url: String,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
    IconFailed(String),
    SkinFilePicked {
        account_id: String,
        path: PathBuf,
    },
    ConfigKeysTranslated {
        file_stem: String,
        entries: Vec<(String, String, String)>,
    },
    ConfigTranslateFailed(String),
    CurseForgeKeyTested(CfKeyStatus),
    SystemMemoryDetected(u32),
    HardwareDetected(HardwareInfo),
    GameStarted {
        version_id: String,
    },
    GameLog(LogLine),
    GameExited(Option<i32>),
    Toast {
        is_error: bool,
        message: String,
    },
    MsLoginSucceeded(Account),
    MsLoginFailed(String),
    MsDeviceCodeReady(MsDeviceCodeInfo),
    YggdrasilAuthReady(YggdrasilAuthResult),
    YggdrasilAuthFailed(String),
    AccountRefreshed(Account),
    AccountRefreshFailed(String),
    LaunchPrepared {
        spec: LaunchSpec,
        updated_account: Option<Account>,
    },
    LaunchPrepareFailed(String),
    SchematicsSearched(SchematicSearchPage),
    SchematicFilesLoaded {
        uuid: String,
        files: Vec<SchematicFileEntry>,
    },
    SchematicsFailed(String),
    LocalSchematicsLoaded(Vec<LocalSchematicInfo>),
    SchematicFilePicked(PathBuf),
    SchematicDownloaded(String),
}

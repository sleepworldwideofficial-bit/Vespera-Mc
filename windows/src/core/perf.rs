use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

use crate::core::hardware::{CpuVendor, GpuVendor, HardwareInfo, HardwareOptMode};
use crate::model::loader::LoaderKind;
use crate::ui::i18n;

/// JVM 性能预设方案
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PerformancePreset {
    /// 标准模式（仅使用基础内存与启动器默认参数）
    Default,
    /// 帧率均衡 · G1GC（推荐，显著减少卡顿与 GC 停顿）
    #[default]
    BalancedG1,
    /// 极致流畅 · Aikar 深度调优 G1GC（大幅缩短停顿、优化新生代晋升，全 Java 通用）
    UltraG1,
    /// 低延迟 · ZGC（仅 Java 21+ 可用，极低帧时间抖动）
    LowLatencyZgc,
    /// 极限压榨 · 激进 ZGC（Java 21+，关闭主动保守 GC 并预热全部内存页）
    ExtremeZgc,
}

impl PerformancePreset {
    pub fn display_name(self) -> &'static str {
        match self {
            PerformancePreset::Default => i18n::tr("标准模式 (Default)", "Standard (Default)"),
            PerformancePreset::BalancedG1 => i18n::tr("帧率均衡 · G1GC", "Balanced · G1GC"),
            PerformancePreset::UltraG1 => {
                i18n::tr("极致流畅 · Aikar G1GC (推荐)", "Ultra · Aikar G1GC (Recommended)")
            }
            PerformancePreset::LowLatencyZgc => {
                i18n::tr("低延迟 · ZGC (Java 21+)", "Low Latency · ZGC (Java 21+)")
            }
            PerformancePreset::ExtremeZgc => {
                i18n::tr("极限压榨 · 激进 ZGC (Java 21+)", "Extreme · Aggressive ZGC (Java 21+)")
            }
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            PerformancePreset::Default => i18n::tr(
                "不附加额外 GC 调优参数，适合兼容极早期 Mod 或手动精细调参。",
                "No extra GC flags added. Best for legacy mods or manual tuning.",
            ),
            PerformancePreset::BalancedG1 => i18n::tr(
                "使用针对 Minecraft 调优的 G1GC 参数，平衡吞吐与停顿时间，兼容 Java 8/11/17/21+。",
                "Minecraft-tuned G1GC balancing throughput and pause times (Java 8/11/17/21+).",
            ),
            PerformancePreset::UltraG1 => i18n::tr(
                "基于 Aikar 深度调优的 G1GC 策略，大幅削减区块加载与实体密集时的 GC 掉帧，兼容全版本 Java。",
                "Aikar deep-tuned G1GC reducing frame drops during chunk loading and heavy entities.",
            ),
            PerformancePreset::LowLatencyZgc => i18n::tr(
                "使用分代 ZGC 将垃圾回收停顿压至亚毫秒级，仅适用 Java 21+（低版本将自动回退 UltraG1）。",
                "Generational ZGC for sub-millisecond GC pauses (Java 21+; falls back to UltraG1).",
            ),
            PerformancePreset::ExtremeZgc => i18n::tr(
                "激进 ZGC + 强制预分配内存页 + 关闭保守回收，最大化高帧率稳定度（仅 Java 21+，高内存消耗）。",
                "Aggressive ZGC with pre-touched pages for max frame pacing (Java 21+, higher RAM use).",
            ),
        }
    }
}

/// 游戏内 `options.txt` 优化档位
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OptionsPerfLevel {
    /// 均衡画质（视距 10，保留较好观感与较高帧率）
    Balanced,
    /// 高帧率推荐（视距 8，关闭高开销阴影与垂直同步）
    #[default]
    HighFps,
    /// 极致榨干 PotatoUltra（视距 4，关闭一切不必要粒子/云/雾/畸变特效）
    PotatoUltra,
}

impl OptionsPerfLevel {
    pub fn display_name(self) -> &'static str {
        match self {
            OptionsPerfLevel::Balanced => i18n::tr("画质均衡", "Balanced"),
            OptionsPerfLevel::HighFps => i18n::tr("高帧率推荐", "High FPS"),
            OptionsPerfLevel::PotatoUltra => i18n::tr("极致榨干 (PotatoUltra)", "PotatoUltra"),
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            OptionsPerfLevel::Balanced => i18n::tr(
                "视距 10 · 模拟 8 · 关闭垂直同步 · 保留平滑光照",
                "Render 10 · Sim 8 · VSync off · Smooth lighting on",
            ),
            OptionsPerfLevel::HighFps => i18n::tr(
                "视距 8 · 模拟 6 · 流畅画质 · 关闭实体阴影与垂直同步 · 上限 120 FPS",
                "Render 8 · Sim 6 · Fast graphics · Shadows & VSync off · 120 FPS cap",
            ),
            OptionsPerfLevel::PotatoUltra => i18n::tr(
                "视距 4 · 模拟 4 · 粒子最少 · 关闭平滑光照/阴影/云/Mipmap/屏幕抖动 · 上限 260 FPS",
                "Render 4 · Sim 4 · Minimal particles · AO/Shadows/Clouds/Mipmap off · 260 FPS",
            ),
        }
    }
}

/// 推荐的高帧率优化模组条目
#[derive(Debug, Clone)]
pub struct RecommendedPerfMod {
    pub slug: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub loaders: &'static [LoaderKind],
    pub is_aggressive: bool,
}

const ALL_PERF_MODS: &[RecommendedPerfMod] = &[
    // 核心必装
    RecommendedPerfMod {
        slug: "sodium",
        name: "Sodium (钠)",
        description: "重构 Minecraft OpenGL 渲染管线，带来最高幅度的帧率提升",
        loaders: &[LoaderKind::Fabric, LoaderKind::NeoForge],
        is_aggressive: false,
    },
    RecommendedPerfMod {
        slug: "embeddium",
        name: "Embeddium",
        description: "Sodium 的 Forge/NeoForge 移植版，显著提升渲染帧率",
        loaders: &[LoaderKind::Forge, LoaderKind::NeoForge],
        is_aggressive: false,
    },
    RecommendedPerfMod {
        slug: "lithium",
        name: "Lithium (锂)",
        description: "全面优化游戏物理碰撞、实体 AI 与区块逻辑 tick，不改变原版机制",
        loaders: &[LoaderKind::Fabric, LoaderKind::NeoForge],
        is_aggressive: false,
    },
    RecommendedPerfMod {
        slug: "ferrite-core",
        name: "FerriteCore (铁氧体核心)",
        description: "大幅降低方块状态与模型内存占用，减少内存溢出与 GC 卡顿",
        loaders: &[LoaderKind::Fabric, LoaderKind::Forge, LoaderKind::NeoForge],
        is_aggressive: false,
    },
    RecommendedPerfMod {
        slug: "entityculling",
        name: "Entity Culling (实体遮挡剔除)",
        description: "异步跳过被墙体遮挡的不可见实体与方块实体渲染",
        loaders: &[LoaderKind::Fabric, LoaderKind::Forge, LoaderKind::NeoForge],
        is_aggressive: false,
    },
    RecommendedPerfMod {
        slug: "immediatelyfast",
        name: "ImmediatelyFast",
        description: "优化实体、方块实体、HUD 与文字的即时渲染批处理",
        loaders: &[LoaderKind::Fabric, LoaderKind::Forge, LoaderKind::NeoForge],
        is_aggressive: false,
    },
    RecommendedPerfMod {
        slug: "modernfix",
        name: "ModernFix",
        description: "加速游戏与大型整合包启动速度，修复多处原版内存泄漏",
        loaders: &[LoaderKind::Fabric, LoaderKind::Forge, LoaderKind::NeoForge],
        is_aggressive: false,
    },
    // 激进进阶
    RecommendedPerfMod {
        slug: "c2me-fabric",
        name: "C2ME (多线程区块生成与加载)",
        description: "充分利用多核 CPU 并行计算区块生成、I/O 与光照，大幅消除跑图卡顿",
        loaders: &[LoaderKind::Fabric],
        is_aggressive: true,
    },
    RecommendedPerfMod {
        slug: "noisium",
        name: "Noisium",
        description: "加速世界地形噪声采样与区块生成状态机",
        loaders: &[LoaderKind::Fabric, LoaderKind::Forge, LoaderKind::NeoForge],
        is_aggressive: true,
    },
    RecommendedPerfMod {
        slug: "badoptimizations",
        name: "BadOptimizations",
        description: "针对光照贴图更新、天空颜色、调试信息等微瓶颈的激进剔除优化",
        loaders: &[LoaderKind::Fabric, LoaderKind::NeoForge],
        is_aggressive: true,
    },
    RecommendedPerfMod {
        slug: "moreculling",
        name: "More Culling",
        description: "进一步剔除不可见方块面、树叶内表面与物品展示框渲染",
        loaders: &[LoaderKind::Fabric, LoaderKind::NeoForge],
        is_aggressive: true,
    },
    RecommendedPerfMod {
        slug: "threadtweak",
        name: "ThreadTweak",
        description: "重新调优客户端渲染与服务端逻辑线程 CPU 调度优先级",
        loaders: &[LoaderKind::Fabric, LoaderKind::Forge, LoaderKind::NeoForge],
        is_aggressive: true,
    },
    RecommendedPerfMod {
        slug: "krypton",
        name: "Krypton (网络栈优化)",
        description: "使用原生压缩与高效网络管线降低多人联机 CPU 开销",
        loaders: &[LoaderKind::Fabric],
        is_aggressive: true,
    },
];

/// 按加载器筛选推荐的高帧率优化模组
pub fn recommended_perf_mods(loader: Option<LoaderKind>) -> Vec<RecommendedPerfMod> {
    match loader {
        Some(ld) if ld != LoaderKind::Vanilla => ALL_PERF_MODS
            .iter()
            .filter(|m| m.loaders.contains(&ld))
            .cloned()
            .collect(),
        _ => ALL_PERF_MODS.to_vec(),
    }
}

/// 读取本机物理内存总容量（MB，跨平台支持 Windows / macOS）
pub fn detect_system_memory_mb() -> u32 {
    crate::core::hardware::detect_hardware().total_memory_mb
}

/// 硬件专项 JVM 与系统调优配置
#[derive(Debug, Clone)]
pub struct HardwareJvmTuning {
    pub mode: HardwareOptMode,
    pub hardware: HardwareInfo,
    pub intel_hybrid_opt: bool,
    pub amd_opengl_opt: bool,
}

/// 根据 Windows 平台特性与 Intel / AMD 硬件特征生成专属 JVM 参数及环境变量
pub fn build_hardware_jvm_args(
    tuning: &HardwareJvmTuning,
    java_major: u32,
    is_windows_target: bool,
) -> (Vec<String>, Vec<(String, String)>) {
    let mut args = Vec::new();
    let mut envs = Vec::new();

    // 1. Windows 通用 OpenGL / Java2D 防冲突与低开销优化
    if is_windows_target {
        args.push("-Dsun.java2d.noddraw=true".to_string());
        args.push("-Dsun.java2d.d3d=false".to_string());
        args.push("-Dorg.lwjgl.opengl.Display.allowSoftwareOpenGL=false".to_string());
    }

    let eff_vendor = match tuning.mode {
        HardwareOptMode::Auto => tuning.hardware.cpu_vendor,
        HardwareOptMode::Intel => CpuVendor::Intel,
        HardwareOptMode::Amd => CpuVendor::Amd,
        HardwareOptMode::Generic => CpuVendor::Unknown,
    };

    let phys = tuning.hardware.physical_cores.max(2);

    match eff_vendor {
        CpuVendor::Intel => {
            // Intel CPU 通用硬件指令加速（AES/加密压缩/区块序列化）
            args.push("-XX:+UnlockDiagnosticVMOptions".to_string());
            args.push("-XX:+UseAES".to_string());
            args.push("-XX:+UseAESIntrinsics".to_string());
            if java_major >= 17 {
                args.push("-XX:+UseFMA".to_string());
                args.push("-XX:+UseVectorCmov".to_string());
            }
            // Intel 大小核（12~14 代 / Core Ultra）防 GC 掉帧调优：
            // 约束 GC 并行线程在 P-Core 规模内，防止后台 GC 抢占或漂移到 E-Core 造成帧时间毛刺
            if tuning.intel_hybrid_opt && tuning.hardware.is_intel_hybrid {
                let p_threads = (phys / 2).clamp(2, 8);
                let c_threads = (p_threads / 2).clamp(1, 4);
                args.push(format!("-XX:ParallelGCThreads={p_threads}"));
                args.push(format!("-XX:ConcGCThreads={c_threads}"));
            } else if tuning.intel_hybrid_opt {
                let p_threads = phys.clamp(2, 8);
                let c_threads = (p_threads / 4).clamp(1, 3);
                args.push(format!("-XX:ParallelGCThreads={p_threads}"));
                args.push(format!("-XX:ConcGCThreads={c_threads}"));
            }
        }
        CpuVendor::Amd => {
            // AMD Ryzen / X3D 硬件指令加速
            args.push("-XX:+UnlockDiagnosticVMOptions".to_string());
            args.push("-XX:+UseAES".to_string());
            args.push("-XX:+UseAESIntrinsics".to_string());
            args.push("-XX:+UseSHA".to_string());
            // 多 CCD / X3D 架构内存局部性优化：启用 NUMA 并把 GC 线程限制在单 CCD 物理核数 (<= 8)
            if tuning.hardware.is_amd_multi_ccd || tuning.hardware.is_amd_x3d || phys >= 8 {
                args.push("-XX:+UseNUMA".to_string());
            }
            let ccd_threads = phys.clamp(2, 8);
            let conc_threads = (ccd_threads / 4).clamp(1, 3);
            args.push(format!("-XX:ParallelGCThreads={ccd_threads}"));
            args.push(format!("-XX:ConcGCThreads={conc_threads}"));
        }
        _ => {}
    }

    // AMD Radeon Windows OpenGL 专项防卡顿：禁用多余 OpenGL 调试验证开销并提升线程调度兼容性
    if tuning.amd_opengl_opt
        && is_windows_target
        && (tuning.mode == HardwareOptMode::Amd || tuning.hardware.gpu_vendor == GpuVendor::Amd)
    {
        envs.push(("__GL_THREADED_OPTIMIZATIONS".to_string(), "1".to_string()));
        args.push("-Dorg.lwjgl.opengl.Window.undecorated=false".to_string());
        args.push("-Dfml.readTimeout=120".to_string());
    }

    // 去重保持顺序
    let mut seen = HashSet::new();
    args.retain(|a| seen.insert(a.clone()));
    (args, envs)
}

/// 切换 Windows 电源计划（高性能 / 平衡）
pub fn switch_windows_power_plan(high_perf: bool) -> Result<String> {
    #[cfg(target_os = "windows")]
    {
        let guid = if high_perf {
            "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"
        } else {
            "381b4222-f694-41f0-9685-ff5bb260df2e"
        };
        let mut cmd = std::process::Command::new("powercfg");
        cmd.args(["/setactive", guid]);
        crate::core::platform::apply_no_window(&mut cmd);
        let out = cmd.output().context("调用 powercfg 切换电源计划失败")?;
        if !out.status.success() {
            bail!(
                "{}",
                i18n::tr(
                    "切换电源计划失败（部分精简系统可能无此计划）",
                    "Failed to switch power plan (plan may be missing on this Windows edition)"
                )
            );
        }
        Ok(if high_perf {
            i18n::tr("已切换至 Windows 高性能电源计划", "Switched to High Performance plan")
                .to_string()
        } else {
            i18n::tr("已恢复 Windows 平衡电源计划", "Restored Balanced power plan").to_string()
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = high_perf;
        bail!(
            "{}",
            i18n::tr(
                "该功能仅在 Windows 系统下生效",
                "This feature is only available on Windows"
            )
        )
    }
}

/// 根据物理总内存计算推荐的 (最小内存 MB, 最大内存 MB)
pub fn recommended_memory_mb(total_ram_mb: u32) -> (u32, u32) {
    if total_ram_mb <= 4096 {
        (512, 1536)
    } else if total_ram_mb <= 8192 {
        (1024, 3072)
    } else if total_ram_mb <= 16384 {
        (2048, 4096)
    } else {
        (2048, 6144)
    }
}

/// 根据性能预设、Java 主版本号、激进 JIT 与用户自定义参数生成 JVM 优化参数列表
pub fn build_perf_jvm_args(
    preset: PerformancePreset,
    java_major: u32,
    always_pre_touch: bool,
    aggressive_jit: bool,
    user_extra_args: &str,
) -> Vec<String> {
    let user_tokens: Vec<&str> = user_extra_args.split_whitespace().collect();
    let user_selected_gc = user_tokens
        .iter()
        .any(|t| t.starts_with("-XX:+Use") && t.ends_with("GC"));

    let effective_preset = match preset {
        PerformancePreset::LowLatencyZgc | PerformancePreset::ExtremeZgc if java_major < 21 => {
            PerformancePreset::UltraG1
        }
        other => other,
    };

    let mut raw_args: Vec<String> = match effective_preset {
        PerformancePreset::Default => Vec::new(),
        PerformancePreset::BalancedG1 => {
            let mut list = vec!["-XX:+UnlockExperimentalVMOptions".to_string()];
            if !user_selected_gc {
                list.push("-XX:+UseG1GC".to_string());
            }
            list.extend([
                "-XX:G1NewSizePercent=20".to_string(),
                "-XX:G1ReservePercent=20".to_string(),
                "-XX:MaxGCPauseMillis=50".to_string(),
                "-XX:G1HeapRegionSize=32M".to_string(),
                "-XX:+ParallelRefProcEnabled".to_string(),
                "-XX:+DisableExplicitGC".to_string(),
                "-XX:+PerfDisableSharedMem".to_string(),
                "-XX:+UseStringDeduplication".to_string(),
            ]);
            list
        }
        PerformancePreset::UltraG1 => {
            let mut list = vec!["-XX:+UnlockExperimentalVMOptions".to_string()];
            if !user_selected_gc {
                list.push("-XX:+UseG1GC".to_string());
            }
            list.extend([
                "-XX:G1NewSizePercent=30".to_string(),
                "-XX:G1MaxNewSizePercent=40".to_string(),
                "-XX:G1HeapRegionSize=8M".to_string(),
                "-XX:G1ReservePercent=20".to_string(),
                "-XX:G1HeapWastePercent=5".to_string(),
                "-XX:G1MixedGCCountTarget=4".to_string(),
                "-XX:InitiatingHeapOccupancyPercent=15".to_string(),
                "-XX:G1MixedGCLiveThresholdPercent=90".to_string(),
                "-XX:G1RSetUpdatingPauseTimePercent=5".to_string(),
                "-XX:SurvivorRatio=32".to_string(),
                "-XX:+PerfDisableSharedMem".to_string(),
                "-XX:MaxTenuringThreshold=1".to_string(),
                "-XX:+ParallelRefProcEnabled".to_string(),
                "-XX:+DisableExplicitGC".to_string(),
                "-XX:+UseStringDeduplication".to_string(),
                "-XX:+OptimizeStringConcat".to_string(),
                "-XX:+UseCompressedOops".to_string(),
            ]);
            list
        }
        PerformancePreset::LowLatencyZgc => {
            let mut list = Vec::new();
            if !user_selected_gc {
                list.push("-XX:+UseZGC".to_string());
                if (21..=23).contains(&java_major) {
                    list.push("-XX:+ZGenerational".to_string());
                }
            }
            list.push("-XX:+DisableExplicitGC".to_string());
            list
        }
        PerformancePreset::ExtremeZgc => {
            let mut list = Vec::new();
            if !user_selected_gc {
                list.push("-XX:+UseZGC".to_string());
                if (21..=23).contains(&java_major) {
                    list.push("-XX:+ZGenerational".to_string());
                }
            }
            list.extend([
                "-XX:+DisableExplicitGC".to_string(),
                "-XX:+AlwaysPreTouch".to_string(),
                "-XX:+PerfDisableSharedMem".to_string(),
                "-XX:+UseStringDeduplication".to_string(),
                "-XX:+UnlockDiagnosticVMOptions".to_string(),
                "-XX:-ZProactive".to_string(),
            ]);
            list
        }
    };

    if always_pre_touch {
        raw_args.push("-XX:+AlwaysPreTouch".to_string());
    }

    if aggressive_jit {
        raw_args.extend([
            "-XX:+UnlockExperimentalVMOptions".to_string(),
            "-XX:ReservedCodeCacheSize=256M".to_string(),
            "-XX:+TieredCompilation".to_string(),
            "-XX:+UseCodeCacheFlushing".to_string(),
        ]);
    }

    // 过滤掉与用户自定义参数完全重复的项并去重
    let existing: HashSet<&str> = user_tokens.into_iter().collect();
    let mut seen = HashSet::new();
    raw_args.retain(|arg| !existing.contains(arg.as_str()) && seen.insert(arg.clone()));

    raw_args
}

const BALANCED_OPTION_PAIRS: &[(&str, &str)] = &[
    ("renderDistance", "10"),
    ("simulationDistance", "8"),
    ("graphicsMode", "1"),
    ("fancyGraphics", "true"),
    ("particles", "1"),
    ("entityShadows", "true"),
    ("enableVsync", "false"),
    ("maxFps", "120"),
    ("mipmapLevels", "3"),
    ("ao", "1"),
    ("biomeBlendRadius", "2"),
    ("renderClouds", "\"fast\""),
    ("entityDistanceScaling", "1.0"),
];

const HIGH_FPS_OPTION_PAIRS: &[(&str, &str)] = &[
    ("renderDistance", "8"),
    ("simulationDistance", "6"),
    ("graphicsMode", "0"),
    ("fancyGraphics", "false"),
    ("particles", "1"),
    ("entityShadows", "false"),
    ("enableVsync", "false"),
    ("maxFps", "120"),
    ("mipmapLevels", "2"),
    ("ao", "0"),
    ("biomeBlendRadius", "1"),
    ("renderClouds", "\"fast\""),
    ("entityDistanceScaling", "0.75"),
];

const POTATO_ULTRA_OPTION_PAIRS: &[(&str, &str)] = &[
    ("renderDistance", "4"),
    ("simulationDistance", "4"),
    ("graphicsMode", "0"),
    ("fancyGraphics", "false"),
    ("particles", "2"),
    ("entityShadows", "false"),
    ("enableVsync", "false"),
    ("maxFps", "260"),
    ("mipmapLevels", "0"),
    ("ao", "0"),
    ("biomeBlendRadius", "0"),
    ("renderClouds", "\"off\""),
    ("entityDistanceScaling", "0.5"),
    ("glintStrength", "0.0"),
    ("glintSpeed", "0.0"),
    ("distortionEffectScale", "0.0"),
    ("fovEffectScale", "0.0"),
    ("screenEffectScale", "0.0"),
    ("darknessEffectScale", "0.0"),
    ("maxAnisotropyBit", "0"),
    ("prioritizeChunkUpdates", "2"),
];

/// 检查指定运行目录下是否存在 options.txt 备份
pub fn has_options_backup(run_dir: &Path) -> bool {
    run_dir.join("options.txt.bak").is_file()
}

/// 按所选画质档位一键优化 `options.txt`（保留键位、语言等无关项；首次写入前自动备份为 `options.txt.bak`）
pub fn apply_fps_options(run_dir: &Path, level: OptionsPerfLevel) -> Result<bool> {
    std::fs::create_dir_all(run_dir)
        .with_context(|| format!("创建运行目录失败: {}", run_dir.display()))?;
    let options_path = run_dir.join("options.txt");
    let backup_path = run_dir.join("options.txt.bak");

    let pairs = match level {
        OptionsPerfLevel::Balanced => BALANCED_OPTION_PAIRS,
        OptionsPerfLevel::HighFps => HIGH_FPS_OPTION_PAIRS,
        OptionsPerfLevel::PotatoUltra => POTATO_ULTRA_OPTION_PAIRS,
    };

    let mut created_backup = false;
    let existing_content = if options_path.is_file() {
        if !backup_path.exists() {
            std::fs::copy(&options_path, &backup_path).with_context(|| {
                format!("备份原 options.txt 失败: {}", backup_path.display())
            })?;
            created_backup = true;
        }
        std::fs::read_to_string(&options_path)
            .with_context(|| format!("读取 options.txt 失败: {}", options_path.display()))?
    } else {
        String::new()
    };

    let mut updated_keys = HashSet::new();
    let mut output_lines = Vec::new();

    for raw_line in existing_content.lines() {
        if let Some((key, _val)) = raw_line.split_once(':') {
            if let Some((_, target_val)) = pairs.iter().find(|(k, _)| *k == key) {
                output_lines.push(format!("{key}:{target_val}"));
                updated_keys.insert(key.to_string());
                continue;
            }
        }
        output_lines.push(raw_line.to_string());
    }

    for (key, val) in pairs {
        if !updated_keys.contains(*key) {
            output_lines.push(format!("{key}:{val}"));
        }
    }

    let mut serialized = output_lines.join("\n");
    serialized.push('\n');
    std::fs::write(&options_path, serialized)
        .with_context(|| format!("写入优化后 options.txt 失败: {}", options_path.display()))?;

    Ok(created_backup)
}

/// 从 `options.txt.bak` 还原游戏画质设置
pub fn restore_fps_options(run_dir: &Path) -> Result<()> {
    let options_path = run_dir.join("options.txt");
    let backup_path = run_dir.join("options.txt.bak");
    if !backup_path.is_file() {
        bail!("未找到备份文件: {}", backup_path.display());
    }
    std::fs::copy(&backup_path, &options_path)
        .with_context(|| format!("还原 options.txt 失败: {}", options_path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_recommended_memory() {
        assert_eq!(recommended_memory_mb(4096), (512, 1536));
        assert_eq!(recommended_memory_mb(8192), (1024, 3072));
        assert_eq!(recommended_memory_mb(16384), (2048, 4096));
        assert_eq!(recommended_memory_mb(32768), (2048, 6144));
    }

    #[test]
    fn test_build_perf_jvm_args_presets_and_java_compat() {
        let ultra = build_perf_jvm_args(PerformancePreset::UltraG1, 17, false, true, "");
        assert!(ultra.contains(&"-XX:+UseG1GC".to_string()));
        assert!(ultra.contains(&"-XX:G1NewSizePercent=30".to_string()));
        assert!(ultra.contains(&"-XX:ReservedCodeCacheSize=256M".to_string()));

        // Java 21 激进 ZGC 启用分代 ZGC 与 -XX:-ZProactive
        let ez21 = build_perf_jvm_args(PerformancePreset::ExtremeZgc, 21, false, false, "");
        assert!(ez21.contains(&"-XX:+UseZGC".to_string()));
        assert!(ez21.contains(&"-XX:+ZGenerational".to_string()));
        assert!(ez21.contains(&"-XX:-ZProactive".to_string()));

        // Java 26 不再附加 -XX:+ZGenerational
        let zgc26 = build_perf_jvm_args(PerformancePreset::LowLatencyZgc, 26, false, false, "");
        assert!(zgc26.contains(&"-XX:+UseZGC".to_string()));
        assert!(!zgc26.contains(&"-XX:+ZGenerational".to_string()));

        // Java 17 选择 ExtremeZgc 自动回退到 UltraG1
        let zgc17 = build_perf_jvm_args(PerformancePreset::ExtremeZgc, 17, false, false, "");
        assert!(zgc17.contains(&"-XX:+UseG1GC".to_string()));
        assert!(zgc17.contains(&"-XX:G1NewSizePercent=30".to_string()));
    }

    #[test]
    fn test_apply_potato_ultra_and_restore_fps_options() {
        let dir = std::env::temp_dir().join(format!("vespera_perf_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let original = "lang:zh_cn\nkey_key.attack:key.mouse.left\nrenderDistance:16\nfancyGraphics:true\n";
        std::fs::write(dir.join("options.txt"), original).unwrap();

        let backed_up = apply_fps_options(&dir, OptionsPerfLevel::PotatoUltra).unwrap();
        assert!(backed_up);
        assert!(has_options_backup(&dir));

        let optimized = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(optimized.contains("lang:zh_cn"));
        assert!(optimized.contains("renderDistance:4"));
        assert!(optimized.contains("maxFps:260"));
        assert!(optimized.contains("glintStrength:0.0"));

        let backed_up_2 = apply_fps_options(&dir, OptionsPerfLevel::HighFps).unwrap();
        assert!(!backed_up_2);

        restore_fps_options(&dir).unwrap();
        let restored = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert_eq!(restored, original);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_intel_and_amd_windows_hardware_tuning() {
        let intel_hw = HardwareInfo {
            cpu_name: "13th Gen Intel Core i7-13700K".into(),
            cpu_vendor: CpuVendor::Intel,
            physical_cores: 16,
            logical_cores: 24,
            is_intel_hybrid: true,
            is_amd_x3d: false,
            is_amd_multi_ccd: false,
            gpu_name: "Intel Arc A770".into(),
            gpu_vendor: GpuVendor::Intel,
            all_gpus: vec![],
            total_memory_mb: 32768,
        };
        let (intel_args, _) = build_hardware_jvm_args(
            &HardwareJvmTuning {
                mode: HardwareOptMode::Auto,
                hardware: intel_hw,
                intel_hybrid_opt: true,
                amd_opengl_opt: true,
            },
            21,
            true,
        );
        assert!(intel_args.contains(&"-Dsun.java2d.noddraw=true".to_string()));
        assert!(intel_args.contains(&"-XX:+UseFMA".to_string()));
        assert!(intel_args.contains(&"-XX:+UseVectorCmov".to_string()));
        assert!(intel_args.contains(&"-XX:ParallelGCThreads=8".to_string()));
        assert!(!intel_args.contains(&"-XX:+UseNUMA".to_string()));

        let amd_hw = HardwareInfo {
            cpu_name: "AMD Ryzen 9 7950X3D".into(),
            cpu_vendor: CpuVendor::Amd,
            physical_cores: 16,
            logical_cores: 32,
            is_intel_hybrid: false,
            is_amd_x3d: true,
            is_amd_multi_ccd: true,
            gpu_name: "AMD Radeon RX 7900 XTX".into(),
            gpu_vendor: GpuVendor::Amd,
            all_gpus: vec![],
            total_memory_mb: 32768,
        };
        let (amd_args, amd_envs) = build_hardware_jvm_args(
            &HardwareJvmTuning {
                mode: HardwareOptMode::Auto,
                hardware: amd_hw,
                intel_hybrid_opt: true,
                amd_opengl_opt: true,
            },
            21,
            true,
        );
        assert!(amd_args.contains(&"-XX:+UseNUMA".to_string()));
        assert!(amd_args.contains(&"-XX:+UseSHA".to_string()));
        assert!(amd_args.contains(&"-XX:ParallelGCThreads=8".to_string()));
        assert!(amd_envs
            .iter()
            .any(|(k, v)| k == "__GL_THREADED_OPTIMIZATIONS" && v == "1"));
    }
}

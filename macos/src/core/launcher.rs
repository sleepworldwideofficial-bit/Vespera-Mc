use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::Config;
use crate::core::hardware::HardwareInfo;
use crate::core::java::{preferred_gui_java_path, select_best_java, JavaInstallation};
use crate::core::minecraft::{resolve_library_jar_paths, ResolvedVersion};
use crate::core::perf::{build_hardware_jvm_args, build_perf_jvm_args, HardwareJvmTuning};
use crate::core::platform::apply_no_window_tokio;
use crate::core::rules::{current_os_arch, current_os_name, rules_allow};
use crate::model::account::{Account, AccountType};
use crate::model::minecraft::{ArgEntry, ArgValue};
use crate::model::task::{AppEvent, LogLine};

/// 构建完成的可执行启动指令
#[derive(Debug, Clone)]
pub struct LaunchSpec {
    pub version_id: String,
    pub java_path: PathBuf,
    pub work_dir: PathBuf,
    pub args: Vec<String>,
    pub env_vars: Vec<(String, String)>,
    pub prevent_sleep: bool,
    #[allow(dead_code)]
    pub win_high_priority: bool,
}

/// 根据配置、账号、版本、Java 列表、硬件信息与可选 `authlib-injector.jar` 组装 Minecraft 启动命令
pub fn build_launch_command(
    config: &Config,
    account: &Account,
    resolved: &ResolvedVersion,
    javas: &[JavaInstallation],
    hardware: &HardwareInfo,
    authlib_jar: Option<&Path>,
) -> Result<LaunchSpec> {
    let (java_path, java_major) = resolve_java_info(config, resolved.java_major, javas)?;
    if !java_path.is_file() {
        bail!("指定的 Java 不存在或不可用: {}", java_path.display());
    }

    let game_dir = &config.game_dir;
    let work_dir = config.run_dir_for(&resolved.id);
    let natives_dir = game_dir
        .join("versions")
        .join(&resolved.id)
        .join(format!("{}-natives", resolved.id));
    let libraries_dir = game_dir.join("libraries");
    let assets_dir = game_dir.join("assets");

    // 组装 classpath
    let mut cp_paths = resolve_library_jar_paths(game_dir, resolved);
    let skip_parent_jar =
        resolved.main_class.contains("BootstrapLauncher") && resolved.inherits_from.is_some();
    if !skip_parent_jar {
        let client_jar = game_dir
            .join("versions")
            .join(&resolved.client_jar_id)
            .join(format!("{}.jar", resolved.client_jar_id));
        if !cp_paths.contains(&client_jar) {
            cp_paths.push(client_jar);
        }
    }

    let cp_sep = if cfg!(windows) { ";" } else { ":" };
    let classpath = cp_paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(cp_sep);

    let vars = build_placeholder_map(
        config,
        account,
        resolved,
        &work_dir,
        &natives_dir,
        &libraries_dir,
        &assets_dir,
        &classpath,
        cp_sep,
    );

    let os_name = current_os_name();
    let os_arch = current_os_arch();
    let mut features = HashMap::new();
    features.insert("has_custom_resolution".to_string(), true);

    let mut args: Vec<String> = Vec::new();

    // 1. 内存、性能优化预设与额外 JVM 参数
    let mut min_mem = config.min_memory_mb.max(128);
    let max_mem = config.max_memory_mb.max(min_mem);
    if config.lock_heap_memory {
        min_mem = max_mem;
    }
    args.push(format!("-Xms{min_mem}M"));
    args.push(format!("-Xmx{max_mem}M"));

    for perf_arg in build_perf_jvm_args(
        config.perf_preset,
        java_major,
        config.always_pre_touch,
        config.aggressive_jit,
        &config.extra_jvm_args,
    ) {
        args.push(perf_arg);
    }

    // 注入 Intel / AMD 硬件专属及 Windows 通用优化参数
    let (hw_args, env_vars) = build_hardware_jvm_args(
        &HardwareJvmTuning {
            mode: config.hw_opt_mode,
            hardware: hardware.clone(),
            intel_hybrid_opt: config.intel_hybrid_opt,
            amd_opengl_opt: config.amd_opengl_opt,
        },
        java_major,
        cfg!(target_os = "windows"),
    );
    for hw_arg in hw_args {
        if !args.contains(&hw_arg) {
            args.push(hw_arg);
        }
    }

    for extra in config.extra_jvm_args.split_whitespace() {
        args.push(extra.to_string());
    }

    // 1.5 第三方外置登录（Yggdrasil / authlib-injector）参数注入
    if account.account_type == AccountType::AuthlibInjector {
        if let (Some(jar), Some(server)) = (authlib_jar, account.authlib_server.as_deref()) {
            args.push(format!("-javaagent:{}={server}", jar.display()));
            args.push("-Dauthlibinjector.side=client".to_string());
            if let Some(prefetched) = account
                .authlib_prefetched
                .as_deref()
                .filter(|s| !s.is_empty())
            {
                args.push(format!("-Dauthlibinjector.yggdrasil.prefetched={prefetched}"));
            }
        }
    }

    // 2. macOS 必须使用 -XstartOnFirstThread（GLFW/LWJGL 强制要求）
    if cfg!(target_os = "macos") && !args.iter().any(|a| a == "-XstartOnFirstThread") {
        args.push("-XstartOnFirstThread".to_string());
    }

    // 3. Log4j 配置
    if let Some(logging) = &resolved.logging {
        if let Some(client_log) = &logging.client {
            if let Some(file) = &client_log.file {
                let log_cfg_path = assets_dir.join("log_configs").join(&file.id);
                if log_cfg_path.is_file() {
                    let arg = client_log
                        .argument
                        .replace("${path}", &log_cfg_path.to_string_lossy());
                    args.push(arg);
                }
            }
        }
    }

    // 4. 解析版本 JSON 中的 JVM 参数
    if !resolved.jvm_args.is_empty() {
        for entry in &resolved.jvm_args {
            for raw in expand_arg_entry(entry, os_name, os_arch, &features) {
                let replaced = replace_placeholders(&raw, &vars);
                // 避免重复添加 -XstartOnFirstThread
                if replaced == "-XstartOnFirstThread"
                    && args.iter().any(|a| a == "-XstartOnFirstThread")
                {
                    continue;
                }
                args.push(replaced);
            }
        }
    }

    // 确保 -Djava.library.path 与 -cp 存在（兼容旧版 1.12.2 及部分精简版 JSON）
    if !args.iter().any(|a| a.starts_with("-Djava.library.path=")) {
        args.push(format!("-Djava.library.path={}", natives_dir.display()));
    }
    if !args.iter().any(|a| a == "-cp" || a == "-classpath") {
        args.push("-cp".to_string());
        args.push(classpath.clone());
    }

    // 5. MainClass
    args.push(resolved.main_class.clone());

    // 6. 游戏参数（新版 arguments.game 或旧版 minecraftArguments）
    if !resolved.game_args.is_empty() {
        for entry in &resolved.game_args {
            for raw in expand_arg_entry(entry, os_name, os_arch, &features) {
                args.push(replace_placeholders(&raw, &vars));
            }
        }
    } else if let Some(legacy) = &resolved.minecraft_arguments {
        for token in legacy.split_whitespace() {
            args.push(replace_placeholders(token, &vars));
        }
    }

    Ok(LaunchSpec {
        version_id: resolved.id.clone(),
        java_path: preferred_gui_java_path(&java_path),
        work_dir,
        args,
        env_vars,
        prevent_sleep: config.prevent_sleep_throttle,
        win_high_priority: config.win_high_priority,
    })
}

fn resolve_java_info(
    config: &Config,
    required_major: u32,
    javas: &[JavaInstallation],
) -> Result<(PathBuf, u32)> {
    if !config.java_auto && !config.java_path.trim().is_empty() {
        let manual = PathBuf::from(config.java_path.trim());
        let major = javas
            .iter()
            .find(|j| j.path == manual)
            .map(|j| j.major)
            .unwrap_or(required_major);
        return Ok((manual, major));
    }
    let selected = select_best_java(javas, required_major).with_context(|| {
        format!(
            "未检测到可用 Java（版本 {} 需要 Java {required_major}），请在设置中手动指定 Java 路径",
            config.selected_version.as_deref().unwrap_or("当前")
        )
    })?;
    Ok((selected.path.clone(), selected.major))
}

#[allow(clippy::too_many_arguments)]
fn build_placeholder_map(
    config: &Config,
    account: &Account,
    resolved: &ResolvedVersion,
    work_dir: &Path,
    natives_dir: &Path,
    libraries_dir: &Path,
    assets_dir: &Path,
    classpath: &str,
    cp_sep: &str,
) -> HashMap<&'static str, String> {
    let mut map = HashMap::new();
    map.insert(
        "${library_directory}",
        libraries_dir.to_string_lossy().into_owned(),
    );
    map.insert("${classpath_separator}", cp_sep.to_string());
    map.insert(
        "${natives_directory}",
        natives_dir.to_string_lossy().into_owned(),
    );
    map.insert("${launcher_name}", "Vespera".to_string());
    map.insert("${launcher_version}", "0.2.0".to_string());
    map.insert("${classpath}", classpath.to_string());
    map.insert("${auth_player_name}", account.username.clone());
    map.insert("${auth_uuid}", account.uuid_simple());
    let (token, user_type, xuid) = match account.account_type {
        AccountType::Offline => (
            "00000000000000000000000000000000".to_string(),
            "legacy",
            "0".to_string(),
        ),
        AccountType::Microsoft => (
            account
                .access_token
                .clone()
                .unwrap_or_else(|| "00000000000000000000000000000000".to_string()),
            "msa",
            account.xuid.clone().unwrap_or_else(|| "0".to_string()),
        ),
        AccountType::AuthlibInjector => (
            account
                .access_token
                .clone()
                .unwrap_or_else(|| "00000000000000000000000000000000".to_string()),
            "mojang",
            "0".to_string(),
        ),
    };
    map.insert("${auth_access_token}", token.clone());
    map.insert("${auth_session}", token);
    map.insert("${user_type}", user_type.to_string());
    map.insert("${version_name}", resolved.id.clone());
    map.insert("${version_type}", resolved.version_type.clone());
    map.insert(
        "${game_directory}",
        work_dir.to_string_lossy().into_owned(),
    );
    map.insert("${assets_root}", assets_dir.to_string_lossy().into_owned());
    map.insert("${game_assets}", assets_dir.to_string_lossy().into_owned());
    map.insert("${assets_index_name}", resolved.assets_id.clone());
    map.insert("${user_properties}", "{}".to_string());
    map.insert("${clientid}", "0".to_string());
    map.insert("${auth_xuid}", xuid);
    map.insert("${resolution_width}", config.window_width.to_string());
    map.insert("${resolution_height}", config.window_height.to_string());
    map
}

fn expand_arg_entry(
    entry: &ArgEntry,
    os_name: &str,
    os_arch: &str,
    features: &HashMap<String, bool>,
) -> Vec<String> {
    match entry {
        ArgEntry::Simple(s) => vec![s.clone()],
        ArgEntry::Conditional { rules, value } => {
            if !rules_allow(rules, os_name, os_arch, features) {
                return Vec::new();
            }
            match value {
                ArgValue::Single(s) => vec![s.clone()],
                ArgValue::Multiple(list) => list.clone(),
            }
        }
    }
}

fn replace_placeholders(input: &str, vars: &HashMap<&'static str, String>) -> String {
    let mut out = input.to_string();
    for (k, v) in vars {
        if out.contains(k) {
            out = out.replace(k, v);
        }
    }
    out
}

/// 异步启动 Minecraft 游戏进程，并流式回传 stdout/stderr 日志
pub async fn launch_game(spec: LaunchSpec, tx: UnboundedSender<AppEvent>) -> Result<()> {
    tokio::fs::create_dir_all(&spec.work_dir).await?;

    let _ = tx.send(AppEvent::GameStarted {
        version_id: spec.version_id.clone(),
    });
    let _ = tx.send(AppEvent::GameLog(LogLine::from_text(format!(
        "正在启动版本 {} | Java: {} | 运行目录: {}",
        spec.version_id,
        spec.java_path.display(),
        spec.work_dir.display()
    ))));

    let mut cmd = if cfg!(target_os = "macos")
        && spec.prevent_sleep
        && Path::new("/usr/bin/caffeinate").is_file()
    {
        let mut c = Command::new("/usr/bin/caffeinate");
        c.arg("-di").arg(&spec.java_path);
        c
    } else {
        let mut c = Command::new(&spec.java_path);
        apply_no_window_tokio(&mut c);
        c
    };

    for (k, v) in &spec.env_vars {
        cmd.env(k, v);
    }

    let mut child = cmd
        .args(&spec.args)
        .current_dir(&spec.work_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("启动 Java 进程失败: {}", spec.java_path.display()))?;

    // Windows 平台下按配置提升游戏进程调度优先级至 High，减少后台进程抢占卡顿
    #[cfg(target_os = "windows")]
    if spec.win_high_priority {
        if let Some(pid) = child.id() {
            let ps = format!(
                "$p = Get-Process -Id {pid} -ErrorAction SilentlyContinue; if ($p) {{ $p.PriorityClass = 'High' }}"
            );
            let mut pcmd = std::process::Command::new("powershell");
            pcmd.args(["-NoProfile", "-Command", &ps]);
            crate::core::platform::apply_no_window(&mut pcmd);
            let _ = pcmd.spawn();
        }
    }

    let stdout_task = child.stdout.take().map(|out| {
        let tx_out = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(out).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let _ = tx_out.send(AppEvent::GameLog(LogLine::from_text(line)));
            }
        })
    });

    let stderr_task = child.stderr.take().map(|err| {
        let tx_err = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(err).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let _ = tx_err.send(AppEvent::GameLog(LogLine::from_text(format!(
                    "[STDERR] {line}"
                ))));
            }
        })
    });

    let status = child.wait().await?;
    if let Some(t) = stdout_task {
        let _ = t.await;
    }
    if let Some(t) = stderr_task {
        let _ = t.await;
    }

    let _ = tx.send(AppEvent::GameExited(status.code()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::minecraft::Library;

    fn sample_java_17() -> JavaInstallation {
        JavaInstallation {
            path: PathBuf::from("/Library/Java/JavaVirtualMachines/microsoft-17.jdk/Contents/Home/bin/java"),
            home: PathBuf::from("/Library/Java/JavaVirtualMachines/microsoft-17.jdk/Contents/Home"),
            version: "17.0.6".into(),
            major: 17,
            arch: "x86_64".into(),
            vendor: "Microsoft".into(),
        }
    }

    #[test]
    fn test_build_launch_command_macos_and_placeholders() {
        // 仅在构建参数逻辑层面测试（使用真实存在的 /usr/bin/java 或存在的文件作为占位）
        let cfg = Config {
            game_dir: PathBuf::from("/tmp/mc-test-dir"),
            java_auto: false,
            java_path: "/bin/sh".to_string(),
            min_memory_mb: 512,
            max_memory_mb: 4096,
            ..Default::default()
        };

        let account = Account::new_offline("Alex").unwrap();
        let resolved = ResolvedVersion {
            id: "1.20.1".into(),
            inherits_from: None,
            client_jar_id: "1.20.1".into(),
            main_class: "net.minecraft.client.main.Main".into(),
            version_type: "release".into(),
            asset_index: None,
            assets_id: "5".into(),
            downloads: None,
            libraries: vec![Library {
                name: "com.example:lib:1.0".into(),
                downloads: None,
                url: None,
                natives: None,
                extract: None,
                rules: vec![],
            }],
            game_args: vec![
                ArgEntry::Simple("--username".into()),
                ArgEntry::Simple("${auth_player_name}".into()),
                ArgEntry::Simple("--uuid".into()),
                ArgEntry::Simple("${auth_uuid}".into()),
                ArgEntry::Simple("--gameDir".into()),
                ArgEntry::Simple("${game_directory}".into()),
            ],
            jvm_args: vec![
                ArgEntry::Simple("-Djava.library.path=${natives_directory}".into()),
                ArgEntry::Simple("-cp".into()),
                ArgEntry::Simple("${classpath}".into()),
            ],
            minecraft_arguments: None,
            java_major: 17,
            logging: None,
        };

        let spec = build_launch_command(
            &cfg,
            &account,
            &resolved,
            &[sample_java_17()],
            &HardwareInfo::default(),
            None,
        )
        .unwrap();
        assert!(spec.args.contains(&"-Xms512M".to_string()));
        assert!(spec.args.contains(&"-Xmx4096M".to_string()));
        if cfg!(target_os = "macos") {
            assert_eq!(
                spec.args
                    .iter()
                    .filter(|a| a.as_str() == "-XstartOnFirstThread")
                    .count(),
                1
            );
        }
        assert!(spec.args.contains(&"Alex".to_string()));
        assert!(spec.args.contains(&account.uuid_simple()));
        // 确认没有残留未替换占位符
        assert!(!spec.args.iter().any(|a| a.contains("${")));
    }

    #[test]
    fn test_bootstrap_launcher_skips_parent_client_jar_in_cp() {
        let cfg = Config {
            game_dir: PathBuf::from("/tmp/mc-test-dir"),
            java_auto: false,
            java_path: "/bin/sh".to_string(),
            ..Default::default()
        };

        let account = Account::new_offline("Steve").unwrap();
        let resolved = ResolvedVersion {
            id: "1.20.1-forge-47.3.0".into(),
            inherits_from: Some("1.20.1".into()),
            client_jar_id: "1.20.1".into(),
            main_class: "cpw.mods.bootstraplauncher.BootstrapLauncher".into(),
            version_type: "release".into(),
            asset_index: None,
            assets_id: "5".into(),
            downloads: None,
            libraries: vec![],
            game_args: vec![],
            jvm_args: vec![],
            minecraft_arguments: None,
            java_major: 17,
            logging: None,
        };

        let spec = build_launch_command(
            &cfg,
            &account,
            &resolved,
            &[],
            &HardwareInfo::default(),
            None,
        )
        .unwrap();
        let cp_idx = spec.args.iter().position(|a| a == "-cp").unwrap();
        let cp_val = &spec.args[cp_idx + 1];
        assert!(!cp_val.contains("1.20.1.jar"));
    }
}

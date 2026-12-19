use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::platform::apply_no_window;

/// 本机 Java 安装条目
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaInstallation {
    pub path: PathBuf,
    pub home: PathBuf,
    pub version: String,
    pub major: u32,
    pub arch: String,
    pub vendor: String,
}

impl JavaInstallation {
    pub fn display_label(&self) -> String {
        format!(
            "Java {} ({}, {}, {}) - {}",
            self.major,
            self.version,
            self.arch,
            self.vendor,
            self.path.display()
        )
    }
}

/// 解析 Java 主版本号（如 "1.8.0_361" -> 8，"17.0.6" -> 17，"21" -> 21）
pub fn parse_java_major(version: &str) -> u32 {
    let trimmed = version.trim();
    if let Some(rest) = trimmed.strip_prefix("1.") {
        rest.split(['.', '_', '-'])
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(8)
    } else {
        trimmed
            .split(['.', '_', '-', '+'])
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0)
    }
}

/// 解析 macOS `/usr/libexec/java_home -V` 的输出
/// 示例行：
/// `    17.0.6 (x86_64) "Microsoft Build of OpenJDK" - "Microsoft Build of OpenJDK 17" /Library/Java/JavaVirtualMachines/microsoft-17.jdk/Contents/Home`
pub fn parse_java_home_output(output: &str) -> Vec<JavaInstallation> {
    let mut results = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        // 寻找路径起点（通常在最后）
        let Some(home_idx) = line.rfind(" /") else {
            continue;
        };
        let home_str = line[home_idx + 1..].trim();
        let prefix = line[..home_idx].trim();
        let home = PathBuf::from(home_str);
        let java_bin = home.join("bin").join("java");

        // 提取版本号：第一个空格前的部分
        let mut parts = prefix.splitn(2, char::is_whitespace);
        let Some(version_raw) = parts.next() else {
            continue;
        };
        let rest = parts.next().unwrap_or("").trim();
        // 过滤掉非版本行（例如 "Matching Java Virtual Machines (5):"）
        if !version_raw
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
        {
            continue;
        }

        // 提取括号中的架构，如 (x86_64) 或 (arm64)
        let arch = if let (Some(l), Some(r)) = (rest.find('('), rest.find(')')) {
            if r > l {
                rest[l + 1..r].trim().to_string()
            } else {
                "x86_64".to_string()
            }
        } else {
            "x86_64".to_string()
        };

        // 提取第一个双引号中的 vendor
        let vendor = if let Some(q1) = rest.find('"') {
            let after_q1 = &rest[q1 + 1..];
            if let Some(q2) = after_q1.find('"') {
                after_q1[..q2].trim().to_string()
            } else {
                "Unknown".to_string()
            }
        } else {
            "Unknown".to_string()
        };

        let major = parse_java_major(version_raw);
        if major == 0 {
            continue;
        }

        results.push(JavaInstallation {
            path: java_bin,
            home,
            version: version_raw.to_string(),
            major,
            arch,
            vendor,
        });
    }
    results
}

/// 扫描本机所有已安装的 Java
pub fn scan_java() -> Vec<JavaInstallation> {
    let mut found = Vec::new();
    let mut seen_paths = HashSet::new();

    // 1. 首选 macOS 原生工具 `/usr/libexec/java_home -V`（输出主要在 stderr）
    if cfg!(target_os = "macos") {
        if let Ok(output) = Command::new("/usr/libexec/java_home").arg("-V").output() {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&output.stderr),
                String::from_utf8_lossy(&output.stdout)
            );
            for item in parse_java_home_output(&combined) {
                if item.path.exists() && seen_paths.insert(item.path.clone()) {
                    found.push(item);
                }
            }
        }

        // 2. 兜底扫描标准 JVM 目录
        let mut dirs_to_scan = vec![PathBuf::from("/Library/Java/JavaVirtualMachines")];
        if let Some(home) = dirs::home_dir() {
            dirs_to_scan.push(home.join("Library/Java/JavaVirtualMachines"));
        }
        for jvm_dir in dirs_to_scan {
            if let Ok(entries) = std::fs::read_dir(&jvm_dir) {
                for entry in entries.flatten() {
                    let home = entry.path().join("Contents").join("Home");
                    let java_bin = home.join("bin").join("java");
                    if java_bin.exists() && seen_paths.insert(java_bin.clone()) {
                        if let Some(info) = probe_java_binary(&java_bin, &home) {
                            found.push(info);
                        }
                    }
                }
            }
        }
    }

    // 2. Windows 原生全路径扫描（JAVA_HOME / where / 常见 JDK 与官方启动器 runtime）
    #[cfg(target_os = "windows")]
    {
        if let Ok(jh) = std::env::var("JAVA_HOME") {
            let home = PathBuf::from(jh.trim());
            let bin = home.join("bin").join("java.exe");
            if bin.is_file() && seen_paths.insert(bin.clone()) {
                if let Some(info) = probe_java_binary(&bin, &home) {
                    found.push(info);
                }
            }
        }

        let mut where_cmd = Command::new("where");
        where_cmd.arg("java.exe");
        apply_no_window(&mut where_cmd);
        if let Ok(out) = where_cmd.output() {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let bin = PathBuf::from(line.trim());
                    if bin.is_file() && seen_paths.insert(bin.clone()) {
                        let home = bin
                            .parent()
                            .and_then(|p| p.parent())
                            .map(|p| p.to_path_buf())
                            .unwrap_or_else(|| bin.clone());
                        if let Some(info) = probe_java_binary(&bin, &home) {
                            found.push(info);
                        }
                    }
                }
            }
        }

        let mut roots = vec![
            PathBuf::from(r"C:\Program Files\Java"),
            PathBuf::from(r"C:\Program Files\Eclipse Adoptium"),
            PathBuf::from(r"C:\Program Files\Microsoft"),
            PathBuf::from(r"C:\Program Files\Zulu"),
            PathBuf::from(r"C:\Program Files\BellSoft"),
            PathBuf::from(r"C:\Program Files\Amazon Corretto"),
            PathBuf::from(r"C:\Program Files (x86)\Java"),
            PathBuf::from(r"C:\Program Files (x86)\Minecraft Launcher\runtime"),
        ];
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            roots.push(
                PathBuf::from(local_app)
                    .join("Packages")
                    .join("Microsoft.4297127D64EC6_8wekyb3d8bbwe")
                    .join("LocalCache")
                    .join("Local")
                    .join("runtime"),
            );
        }
        for root in roots {
            scan_windows_java_dir(&root, 0, &mut seen_paths, &mut found);
        }
    }

    // 3. 按架构（优先 x86_64）和主版本号降序排列
    found.sort_by(|a, b| {
        let a_x86 = a.arch == "x86_64";
        let b_x86 = b.arch == "x86_64";
        b_x86.cmp(&a_x86).then_with(|| b.major.cmp(&a.major))
    });

    found
}

/// 在 Windows 上游戏启动优先使用同目录 `javaw.exe` 以免出现后台黑框
pub fn preferred_gui_java_path(java_bin: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if java_bin
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("java.exe"))
        {
            let javaw = java_bin.with_file_name("javaw.exe");
            if javaw.is_file() {
                return javaw;
            }
        }
    }
    java_bin.to_path_buf()
}

#[cfg(target_os = "windows")]
fn scan_windows_java_dir(
    dir: &Path,
    depth: usize,
    seen: &mut HashSet<PathBuf>,
    found: &mut Vec<JavaInstallation>,
) {
    if depth > 4 || !dir.is_dir() {
        return;
    }
    let bin = dir.join("bin").join("java.exe");
    if bin.is_file() && seen.insert(bin.clone()) {
        if let Some(info) = probe_java_binary(&bin, dir) {
            found.push(info);
        }
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                scan_windows_java_dir(&path, depth + 1, seen, found);
            }
        }
    }
}

/// 通过 `java -version` 探测兜底路径的 Java 版本与架构
fn probe_java_binary(java_bin: &Path, home: &Path) -> Option<JavaInstallation> {
    let mut cmd = Command::new(java_bin);
    cmd.arg("-version");
    apply_no_window(&mut cmd);
    let out = cmd.output().ok()?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let first_line = text.lines().next().unwrap_or("");
    let version = if let Some(q1) = first_line.find('"') {
        let rest = &first_line[q1 + 1..];
        rest.find('"').map(|q2| rest[..q2].to_string())
    } else {
        None
    }?;
    let major = parse_java_major(&version);
    if major == 0 {
        return None;
    }
    let arch = if text.contains("aarch64") || text.contains("arm64") {
        "arm64".to_string()
    } else {
        "x86_64".to_string()
    };
    Some(JavaInstallation {
        path: java_bin.to_path_buf(),
        home: home.to_path_buf(),
        version,
        major,
        arch,
        vendor: "Local JVM".to_string(),
    })
}

/// 根据目标 MC 所需的 Java 主版本，挑选最合适的本机 Java（Intel Mac 优先 x86_64）
pub fn select_best_java(
    javas: &[JavaInstallation],
    required_major: u32,
) -> Option<&JavaInstallation> {
    if javas.is_empty() {
        return None;
    }

    let prefer_arch = crate::core::rules::current_os_arch();

    // 1. 精确匹配主版本号且架构匹配
    if let Some(j) = javas
        .iter()
        .find(|j| j.major == required_major && j.arch == prefer_arch)
    {
        return Some(j);
    }

    // 2. 精确匹配主版本号（任意架构）
    if let Some(j) = javas.iter().find(|j| j.major == required_major) {
        return Some(j);
    }

    // 3. 大于等于所需版本的最小合适版本（优先架构匹配）
    if let Some(j) = javas
        .iter()
        .filter(|j| j.major >= required_major && j.arch == prefer_arch)
        .min_by_key(|j| j.major)
    {
        return Some(j);
    }

    if let Some(j) = javas
        .iter()
        .filter(|j| j.major >= required_major)
        .min_by_key(|j| j.major)
    {
        return Some(j);
    }

    // 4. 若都不满足，降级选择最高版本
    javas.iter().max_by_key(|j| j.major)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_java_home_output() {
        let sample = r#"Matching Java Virtual Machines (5):
    26.0.2 (x86_64) "Oracle Corporation" - "Java SE 26.0.2" /Library/Java/JavaVirtualMachines/jdk-26.jdk/Contents/Home
    17.0.6 (x86_64) "Microsoft Build of OpenJDK" - "Microsoft Build of OpenJDK 17" /Library/Java/JavaVirtualMachines/microsoft-17.jdk/Contents/Home
    11.0.18 (x86_64) "Oracle Corporation" - "Java SE 11.0.18" /Library/Java/JavaVirtualMachines/jdk-11.jdk/Contents/Home
    1.8.501.08 (x86_64) "Oracle Corporation" - "Java" /Library/Internet Plug-Ins/JavaAppletPlugin.plugin/Contents/Home
    1.8.0_361 (x86_64) "Oracle Corporation" - "Java SE 8" /Library/Java/JavaVirtualMachines/jdk1.8.0_361.jdk/Contents/Home
/Library/Java/JavaVirtualMachines/jdk-26.jdk/Contents/Home
"#;

        let parsed = parse_java_home_output(sample);
        assert_eq!(parsed.len(), 5);
        assert_eq!(parsed[0].major, 26);
        assert_eq!(parsed[0].arch, "x86_64");
        assert_eq!(parsed[0].vendor, "Oracle Corporation");
        assert_eq!(
            parsed[0].path,
            PathBuf::from("/Library/Java/JavaVirtualMachines/jdk-26.jdk/Contents/Home/bin/java")
        );

        assert_eq!(parsed[1].major, 17);
        assert_eq!(parsed[1].vendor, "Microsoft Build of OpenJDK");

        assert_eq!(parsed[4].major, 8);
        assert_eq!(parsed[4].version, "1.8.0_361");

        let best17 = select_best_java(&parsed, 17).unwrap();
        assert_eq!(best17.major, 17);

        let best21 = select_best_java(&parsed, 21).unwrap();
        assert_eq!(best21.major, 26);
    }
}

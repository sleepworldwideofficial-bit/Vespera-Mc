use serde::{Deserialize, Serialize};
use std::process::Command;

use crate::core::platform::apply_no_window;
use crate::ui::i18n;

/// 硬件专项优化模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HardwareOptMode {
    /// 自动识别本机 CPU/GPU 并应用专属调优
    #[default]
    Auto,
    /// 强制启用 Intel 专属优化（大小核防抖动 / AES / FMA / VectorCmov）
    Intel,
    /// 强制启用 AMD 专属优化（Ryzen X3D / 多 CCD NUMA / SHA / Radeon OpenGL）
    Amd,
    /// 仅使用通用跨平台优化，不附加特定厂商指令
    Generic,
}

impl HardwareOptMode {
    pub fn display_name(self) -> &'static str {
        match self {
            HardwareOptMode::Auto => i18n::tr("自动识别 (推荐)", "Auto Detect (Recommended)"),
            HardwareOptMode::Intel => i18n::tr("Intel 专属优化", "Intel Optimized"),
            HardwareOptMode::Amd => i18n::tr("AMD 专属优化", "AMD Optimized"),
            HardwareOptMode::Generic => i18n::tr("通用标准", "Generic"),
        }
    }
}

/// CPU 厂商标识
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CpuVendor {
    Intel,
    Amd,
    Apple,
    #[default]
    Unknown,
}

impl CpuVendor {
    pub fn label(self) -> &'static str {
        match self {
            CpuVendor::Intel => "Intel",
            CpuVendor::Amd => "AMD",
            CpuVendor::Apple => "Apple Silicon",
            CpuVendor::Unknown => i18n::tr("未知", "Unknown"),
        }
    }
}

/// GPU 厂商标识
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    #[default]
    Unknown,
}

impl GpuVendor {
    pub fn label(self) -> &'static str {
        match self {
            GpuVendor::Nvidia => "NVIDIA",
            GpuVendor::Amd => "AMD Radeon",
            GpuVendor::Intel => "Intel Graphics",
            GpuVendor::Apple => "Apple GPU",
            GpuVendor::Unknown => i18n::tr("未知", "Unknown"),
        }
    }
}

/// 本机硬件探测信息
#[derive(Debug, Clone)]
pub struct HardwareInfo {
    pub cpu_name: String,
    pub cpu_vendor: CpuVendor,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub is_intel_hybrid: bool,
    pub is_amd_x3d: bool,
    pub is_amd_multi_ccd: bool,
    pub gpu_name: String,
    pub gpu_vendor: GpuVendor,
    #[allow(dead_code)]
    pub all_gpus: Vec<String>,
    pub total_memory_mb: u32,
}

impl Default for HardwareInfo {
    fn default() -> Self {
        let logical = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        Self {
            cpu_name: "Unknown CPU".to_string(),
            cpu_vendor: CpuVendor::Unknown,
            physical_cores: (logical / 2).max(1),
            logical_cores: logical,
            is_intel_hybrid: false,
            is_amd_x3d: false,
            is_amd_multi_ccd: false,
            gpu_name: "Unknown GPU".to_string(),
            gpu_vendor: GpuVendor::Unknown,
            all_gpus: Vec::new(),
            total_memory_mb: 8192,
        }
    }
}

/// 根据 CPU 名称与物理/逻辑核数识别厂商及混合架构 / X3D / 多 CCD 特征
pub fn classify_cpu(name: &str, physical_cores: usize, logical_cores: usize) -> (CpuVendor, bool, bool, bool) {
    let lower = name.to_lowercase();
    if lower.contains("apple") || lower.contains("m1") || lower.contains("m2") || lower.contains("m3") || lower.contains("m4") {
        return (CpuVendor::Apple, false, false, false);
    }
    if lower.contains("intel") || lower.contains("xeon") || lower.contains("celeron") || lower.contains("pentium") {
        let is_12_to_14_or_ultra = lower.contains("core ultra")
            || lower.contains("i3-12")
            || lower.contains("i5-12")
            || lower.contains("i7-12")
            || lower.contains("i9-12")
            || lower.contains("i3-13")
            || lower.contains("i5-13")
            || lower.contains("i7-13")
            || lower.contains("i9-13")
            || lower.contains("i3-14")
            || lower.contains("i5-14")
            || lower.contains("i7-14")
            || lower.contains("i9-14");
        let asym_threads = physical_cores > 0
            && logical_cores > physical_cores
            && logical_cores != physical_cores * 2;
        return (CpuVendor::Intel, is_12_to_14_or_ultra || asym_threads, false, false);
    }
    if lower.contains("amd") || lower.contains("ryzen") || lower.contains("threadripper") || lower.contains("epyc") {
        let is_x3d = lower.contains("x3d");
        let is_multi_ccd = physical_cores >= 12
            || lower.contains("5900x")
            || lower.contains("5950x")
            || lower.contains("7900")
            || lower.contains("7950")
            || lower.contains("9900")
            || lower.contains("9950")
            || lower.contains("threadripper");
        return (CpuVendor::Amd, false, is_x3d, is_multi_ccd);
    }
    (CpuVendor::Unknown, false, false, false)
}

/// 从 GPU 名称列表中挑选最可能用于游戏渲染的主 GPU（独显优先）
pub fn classify_gpu(gpu_names: &[String]) -> (String, GpuVendor) {
    let clean: Vec<String> = gpu_names
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if clean.is_empty() {
        return ("Unknown GPU".to_string(), GpuVendor::Unknown);
    }

    let score = |name: &str| -> (u8, GpuVendor) {
        let l = name.to_lowercase();
        if l.contains("nvidia") || l.contains("geforce") || l.contains("rtx") || l.contains("gtx") {
            (100, GpuVendor::Nvidia)
        } else if (l.contains("amd") || l.contains("radeon")) && (l.contains("rx ") || l.contains("xt") || l.contains("pro")) {
            (90, GpuVendor::Amd)
        } else if l.contains("intel") && l.contains("arc") {
            (85, GpuVendor::Intel)
        } else if l.contains("apple") {
            (80, GpuVendor::Apple)
        } else if l.contains("amd") || l.contains("radeon") {
            (60, GpuVendor::Amd)
        } else if l.contains("intel") || l.contains("iris") || l.contains("uhd") {
            (50, GpuVendor::Intel)
        } else {
            (10, GpuVendor::Unknown)
        }
    };

    let best = clean
        .iter()
        .max_by_key(|name| score(name).0)
        .cloned()
        .unwrap();
    let vendor = score(&best).1;
    (best, vendor)
}

/// 解析 Windows PowerShell CIM 探测输出的 JSON 字符串
#[allow(dead_code)]
pub fn parse_windows_hardware_json(raw: &str) -> Option<HardwareInfo> {
    let val: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let cpu_name = val
        .get("CpuName")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown CPU")
        .trim()
        .to_string();
    let physical_cores = val
        .get("Cores")
        .and_then(|v| v.as_u64())
        .map(|n| n.max(1) as usize)
        .unwrap_or(4);
    let logical_cores = val
        .get("Logical")
        .and_then(|v| v.as_u64())
        .map(|n| n.max(1) as usize)
        .unwrap_or(physical_cores);
    let ram_bytes = val.get("RamBytes").and_then(|v| v.as_u64()).unwrap_or(0);
    let total_memory_mb = if ram_bytes >= 1024 * 1024 * 1024 {
        (ram_bytes / (1024 * 1024)) as u32
    } else {
        8192
    };

    let mut all_gpus = Vec::new();
    match val.get("Gpus") {
        Some(serde_json::Value::Array(arr)) => {
            for g in arr {
                if let Some(s) = g.as_str() {
                    let t = s.trim();
                    if !t.is_empty() {
                        all_gpus.push(t.to_string());
                    }
                }
            }
        }
        Some(serde_json::Value::String(s)) => {
            let t = s.trim();
            if !t.is_empty() {
                all_gpus.push(t.to_string());
            }
        }
        _ => {}
    }

    let (cpu_vendor, is_intel_hybrid, is_amd_x3d, is_amd_multi_ccd) =
        classify_cpu(&cpu_name, physical_cores, logical_cores);
    let (gpu_name, gpu_vendor) = classify_gpu(&all_gpus);

    Some(HardwareInfo {
        cpu_name,
        cpu_vendor,
        physical_cores,
        logical_cores,
        is_intel_hybrid,
        is_amd_x3d,
        is_amd_multi_ccd,
        gpu_name,
        gpu_vendor,
        all_gpus,
        total_memory_mb,
    })
}

/// 跨平台探测本机 CPU、GPU 与物理内存
pub fn detect_hardware() -> HardwareInfo {
    #[cfg(target_os = "windows")]
    {
        let ps = "$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1; \
                  $cs = Get-CimInstance Win32_ComputerSystem | Select-Object -First 1; \
                  $gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }); \
                  @{ CpuName = $cpu.Name; Cores = $cpu.NumberOfCores; Logical = $cpu.NumberOfLogicalProcessors; RamBytes = $cs.TotalPhysicalMemory; Gpus = $gpus } | ConvertTo-Json -Compress";
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", ps]);
        apply_no_window(&mut cmd);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(info) = parse_windows_hardware_json(&text) {
                    return info;
                }
            }
        }
        HardwareInfo::default()
    }

    #[cfg(target_os = "macos")]
    {
        let cpu_name = sysctl_string("machdep.cpu.brand_string")
            .unwrap_or_else(|| "Unknown CPU".to_string());
        let physical_cores = sysctl_string("hw.physicalcpu")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(4);
        let logical_cores = sysctl_string("hw.logicalcpu")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(physical_cores);
        let total_memory_mb = sysctl_string("hw.memsize")
            .and_then(|s| s.parse::<u64>().ok())
            .map(|bytes| (bytes / (1024 * 1024)) as u32)
            .filter(|&mb| mb >= 1024)
            .unwrap_or(8192);

        let all_gpus = detect_macos_gpus();
        let (cpu_vendor, is_intel_hybrid, is_amd_x3d, is_amd_multi_ccd) =
            classify_cpu(&cpu_name, physical_cores, logical_cores);
        let (gpu_name, gpu_vendor) = classify_gpu(&all_gpus);

        HardwareInfo {
            cpu_name,
            cpu_vendor,
            physical_cores,
            logical_cores,
            is_intel_hybrid,
            is_amd_x3d,
            is_amd_multi_ccd,
            gpu_name,
            gpu_vendor,
            all_gpus,
            total_memory_mb,
        }
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        HardwareInfo::default()
    }
}

#[cfg(target_os = "macos")]
fn sysctl_string(key: &str) -> Option<String> {
    let mut cmd = Command::new("sysctl");
    cmd.args(["-n", key]);
    apply_no_window(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if val.is_empty() {
        None
    } else {
        Some(val)
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_gpus() -> Vec<String> {
    let Ok(out) = Command::new("system_profiler")
        .args(["SPDisplaysDataType"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut gpus = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Chipset Model:") {
            let name = rest.trim();
            if !name.is_empty() {
                gpus.push(name.to_string());
            }
        }
    }
    gpus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_intel_hybrid_and_legacy() {
        let (vendor, hybrid, x3d, ccd) =
            classify_cpu("13th Gen Intel(R) Core(TM) i7-13700K", 16, 24);
        assert_eq!(vendor, CpuVendor::Intel);
        assert!(hybrid);
        assert!(!x3d);
        assert!(!ccd);

        let (vendor2, hybrid2, _, _) = classify_cpu("Intel(R) Core(TM) i7-9750H CPU", 6, 12);
        assert_eq!(vendor2, CpuVendor::Intel);
        assert!(!hybrid2);
    }

    #[test]
    fn test_classify_amd_x3d_and_multi_ccd() {
        let (vendor, hybrid, x3d, ccd) =
            classify_cpu("AMD Ryzen 7 7800X3D 8-Core Processor", 8, 16);
        assert_eq!(vendor, CpuVendor::Amd);
        assert!(!hybrid);
        assert!(x3d);
        assert!(!ccd);

        let (vendor2, _, x3d2, ccd2) =
            classify_cpu("AMD Ryzen 9 7950X3D 16-Core Processor", 16, 32);
        assert_eq!(vendor2, CpuVendor::Amd);
        assert!(x3d2);
        assert!(ccd2);
    }

    #[test]
    fn test_classify_gpu_prefers_discrete() {
        let gpus = vec![
            "Intel(R) UHD Graphics 770".to_string(),
            "NVIDIA GeForce RTX 4070".to_string(),
        ];
        let (name, vendor) = classify_gpu(&gpus);
        assert_eq!(vendor, GpuVendor::Nvidia);
        assert!(name.contains("RTX 4070"));

        let amd_gpus = vec![
            "AMD Radeon(TM) Graphics".to_string(),
            "AMD Radeon RX 7800 XT".to_string(),
        ];
        let (name2, vendor2) = classify_gpu(&amd_gpus);
        assert_eq!(vendor2, GpuVendor::Amd);
        assert!(name2.contains("7800 XT"));
    }

    #[test]
    fn test_parse_windows_hardware_json() {
        let raw = r#"{
            "CpuName": "AMD Ryzen 9 7950X 16-Core Processor",
            "Cores": 16,
            "Logical": 32,
            "RamBytes": 34359738368,
            "Gpus": ["AMD Radeon(TM) Graphics", "AMD Radeon RX 7900 XTX"]
        }"#;
        let info = parse_windows_hardware_json(raw).unwrap();
        assert_eq!(info.cpu_vendor, CpuVendor::Amd);
        assert!(info.is_amd_multi_ccd);
        assert_eq!(info.total_memory_mb, 32768);
        assert_eq!(info.gpu_vendor, GpuVendor::Amd);
        assert!(info.gpu_name.contains("7900 XTX"));
    }
}

use std::collections::HashMap;

use crate::model::minecraft::Rule;

/// 当前操作系统名称（遵循 Mojang version.json 规范）
pub fn current_os_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "osx"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// 当前 CPU 架构名称
pub fn current_os_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        std::env::consts::ARCH
    }
}

/// 判断单条 os 规则是否匹配目标平台
fn os_matches(
    rule_os: &crate::model::minecraft::RuleOs,
    os_name: &str,
    os_arch: &str,
) -> bool {
    if let Some(name) = &rule_os.name {
        if name != os_name {
            return false;
        }
    }
    if let Some(arch) = &rule_os.arch {
        let matched = match arch.as_str() {
            "x86_64" | "amd64" => os_arch == "x86_64",
            "x86" => os_arch == "x86",
            "arm64" | "aarch64" => os_arch == "arm64",
            other => other == os_arch,
        };
        if !matched {
            return false;
        }
    }
    // rule_os.version 为正则（较少影响 macOS 常规启动，忽略或保守视为匹配）
    true
}

/// 评估 Mojang 规则列表是否允许当前环境生效
pub fn rules_allow(
    rules: &[Rule],
    os_name: &str,
    os_arch: &str,
    features: &HashMap<String, bool>,
) -> bool {
    if rules.is_empty() {
        return true;
    }

    let mut allowed = false;
    for rule in rules {
        let mut matched = true;

        if let Some(os) = &rule.os {
            if !os_matches(os, os_name, os_arch) {
                matched = false;
            }
        }

        if matched {
            if let Some(req_features) = &rule.features {
                for (k, expected) in req_features {
                    let actual = features.get(k).copied().unwrap_or(false);
                    if actual != *expected {
                        matched = false;
                        break;
                    }
                }
            }
        }

        if matched {
            allowed = rule.action == "allow";
        }
    }

    allowed
}

/// 解析 natives 映射表（例如 `"osx": "natives-macos"`，将 `${arch}` 替换为 `64`）
pub fn resolve_native_classifier_key(
    natives: &HashMap<String, String>,
    os_name: &str,
) -> Option<String> {
    let raw = natives.get(os_name)?;
    let arch_bits = if cfg!(target_pointer_width = "64") {
        "64"
    } else {
        "32"
    };
    Some(raw.replace("${arch}", arch_bits))
}

/// 将 Maven 坐标 `group:artifact:version[:classifier][@ext]` 转为相对路径
pub fn maven_name_to_path(name: &str) -> Option<String> {
    let (coord, ext) = match name.split_once('@') {
        Some((c, e)) => (c, e),
        None => (name, "jar"),
    };
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group_path = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let file_name = if parts.len() >= 4 && !parts[3].is_empty() {
        format!("{artifact}-{version}-{}.{ext}", parts[3])
    } else {
        format!("{artifact}-{version}.{ext}")
    };
    Some(format!("{group_path}/{artifact}/{version}/{file_name}"))
}

/// 返回用于版本继承合并去重的键 `group:artifact[:classifier]`
pub fn maven_dedup_key(name: &str) -> String {
    let coord = name.split('@').next().unwrap_or(name);
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() >= 4 && !parts[3].is_empty() {
        format!("{}:{}:{}", parts[0], parts[1], parts[3])
    } else if parts.len() >= 2 {
        format!("{}:{}", parts[0], parts[1])
    } else {
        name.to_string()
    }
}

/// 判断一个库坐标是否为当前操作系统的独立 natives 包（MC 1.19+ LWJGL 新格式）
pub fn is_native_library_for_os(name: &str, os_name: &str, os_arch: &str) -> bool {
    let lower = name.to_lowercase();
    let is_mac_native = lower.contains(":natives-macos") || lower.contains(":natives-osx");
    let is_win_native = lower.contains(":natives-windows");
    let is_linux_native = lower.contains(":natives-linux");

    let os_match = match os_name {
        "osx" => is_mac_native,
        "windows" => is_win_native,
        "linux" => is_linux_native,
        _ => false,
    };

    if !os_match {
        return false;
    }

    !is_wrong_arch_native(&lower, os_arch)
}

/// 判断是否为与当前 CPU 架构不匹配的 native 包（例如 Intel Mac 上跳过 arm64 native）
pub fn is_wrong_arch_native(name: &str, os_arch: &str) -> bool {
    let lower = name.to_lowercase();
    if !lower.contains("natives-") {
        return false;
    }
    match os_arch {
        "x86_64" => lower.contains("arm64") || lower.contains("aarch_64") || lower.ends_with("-x86"),
        "arm64" => lower.contains("x86_64") || lower.contains("amd64"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::minecraft::RuleOs;

    #[test]
    fn test_rules_allow_osx_x86_64() {
        let rules = vec![
            Rule {
                action: "allow".into(),
                os: None,
                features: None,
            },
            Rule {
                action: "disallow".into(),
                os: Some(RuleOs {
                    name: Some("osx".into()),
                    arch: None,
                    version: None,
                }),
                features: None,
            },
        ];
        let empty = HashMap::new();
        assert!(!rules_allow(&rules, "osx", "x86_64", &empty));
        assert!(rules_allow(&rules, "linux", "x86_64", &empty));

        // 仅允许 x86 时不得匹配 x86_64
        let x86_only = vec![Rule {
            action: "allow".into(),
            os: Some(RuleOs {
                name: Some("osx".into()),
                arch: Some("x86".into()),
                version: None,
            }),
            features: None,
        }];
        assert!(!rules_allow(&x86_only, "osx", "x86_64", &empty));
        assert!(rules_allow(&x86_only, "osx", "x86", &empty));

        // features 过滤
        let res_rule = vec![Rule {
            action: "allow".into(),
            os: None,
            features: Some(HashMap::from([("has_custom_resolution".into(), true)])),
        }];
        assert!(!rules_allow(&res_rule, "osx", "x86_64", &empty));
        let with_res = HashMap::from([("has_custom_resolution".into(), true)]);
        assert!(rules_allow(&res_rule, "osx", "x86_64", &with_res));
    }

    #[test]
    fn test_maven_path_and_dedup() {
        assert_eq!(
            maven_name_to_path("org.lwjgl:lwjgl:3.3.3:natives-macos"),
            Some("org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-macos.jar".to_string())
        );
        assert_eq!(
            maven_name_to_path("net.fabricmc:tiny-mappings-parser:0.3.0+build.17"),
            Some(
                "net/fabricmc/tiny-mappings-parser/0.3.0+build.17/tiny-mappings-parser-0.3.0+build.17.jar"
                    .to_string()
            )
        );
        assert_eq!(
            maven_name_to_path("de.oceanlabs.mcp:mcp_config:1.20.1-20230612.114412@zip"),
            Some(
                "de/oceanlabs/mcp/mcp_config/1.20.1-20230612.114412/mcp_config-1.20.1-20230612.114412.zip"
                    .to_string()
            )
        );
        assert_eq!(maven_dedup_key("org.ow2.asm:asm:9.6"), "org.ow2.asm:asm");
        assert_eq!(
            maven_dedup_key("org.lwjgl:lwjgl:3.3.3:natives-macos"),
            "org.lwjgl:lwjgl:natives-macos"
        );
    }
}

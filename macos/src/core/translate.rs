use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Semaphore;

use crate::model::mods::ModPlatform;
use crate::model::task::AppEvent;

/// 本地持久化翻译缓存
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TranslationCache {
    pub map: HashMap<String, String>,
}

impl TranslationCache {
    pub fn cache_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("vespera")
            .join("translate_cache.json")
    }

    pub fn load() -> Self {
        let path = Self::cache_path();
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(cache) = serde_json::from_str::<Self>(&raw) {
                return cache;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::cache_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn clear_disk() {
        let path = Self::cache_path();
        let _ = std::fs::remove_file(path);
    }
}

/// 判断文本是否已经主要为中文（CJK 字符占比 >= 25%）
pub fn is_mostly_chinese(text: &str) -> bool {
    let mut total = 0usize;
    let mut cjk = 0usize;
    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        total += 1;
        if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
            cjk += 1;
        }
    }
    if total == 0 {
        return true;
    }
    (cjk as f32 / total as f32) >= 0.25
}

pub fn make_cache_key(platform: ModPlatform, project_id: &str) -> String {
    let p = match platform {
        ModPlatform::Modrinth => "mr",
        ModPlatform::CurseForge => "cf",
    };
    format!("{p}:{project_id}")
}

#[derive(Debug, Deserialize)]
struct McimTranslateResp {
    translated: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MyMemoryResp {
    #[serde(rename = "responseStatus")]
    response_status: Option<u16>,
    #[serde(rename = "responseData")]
    response_data: Option<MyMemoryData>,
}

#[derive(Debug, Deserialize)]
struct MyMemoryData {
    #[serde(rename = "translatedText")]
    translated_text: Option<String>,
}

/// 翻译单条英文简介（优先 MCIM 社区词库，失败回退 MyMemory 免费翻译）
pub async fn translate_summary(
    client: &Client,
    platform: ModPlatform,
    project_id: &str,
    original: &str,
) -> Option<String> {
    let clean = original.trim();
    if clean.is_empty() || is_mostly_chinese(clean) {
        return None;
    }

    // 1. 优先尝试 MCIM 官方项目中文翻译库
    let mcim_url = match platform {
        ModPlatform::Modrinth => format!(
            "https://mod.mcimirror.top/translate/modrinth?project_id={}",
            urlencoding::encode(project_id)
        ),
        ModPlatform::CurseForge => format!(
            "https://mod.mcimirror.top/translate/curseforge?modId={}",
            urlencoding::encode(project_id)
        ),
    };
    if let Ok(Ok(resp)) =
        tokio::time::timeout(Duration::from_secs(4), client.get(&mcim_url).send()).await
    {
        if resp.status().is_success() {
            if let Ok(parsed) = resp.json::<McimTranslateResp>().await {
                if let Some(t) = parsed.translated.map(|s| s.trim().to_string()) {
                    if !t.is_empty() {
                        return Some(t);
                    }
                }
            }
        }
    }

    // 2. 回退 MyMemory 免费机器翻译（限制长度避免 URL 过长）
    let snippet: String = clean.chars().take(450).collect();
    let mm_url = format!(
        "https://api.mymemory.translated.net/get?q={}&langpair=en|zh-CN",
        urlencoding::encode(&snippet)
    );
    if let Ok(Ok(resp)) =
        tokio::time::timeout(Duration::from_secs(5), client.get(&mm_url).send()).await
    {
        if resp.status().is_success() {
            if let Ok(parsed) = resp.json::<MyMemoryResp>().await {
                if parsed.response_status == Some(200) {
                    if let Some(t) = parsed
                        .response_data
                        .and_then(|d| d.translated_text)
                        .map(|s| s.trim().to_string())
                    {
                        if !t.is_empty() && !t.eq_ignore_ascii_case(clean) {
                            return Some(t);
                        }
                    }
                }
            }
        }
    }

    None
}

/// 并发批量翻译简介并持久化磁盘缓存
pub async fn translate_batch(
    client: Client,
    items: Vec<(String, ModPlatform, String, String)>,
    tx: UnboundedSender<AppEvent>,
) {
    if items.is_empty() {
        return;
    }

    let sem = Arc::new(Semaphore::new(4));
    let mut handles = Vec::with_capacity(items.len());

    for (cache_key, platform, project_id, original) in items {
        let client = client.clone();
        let sem = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.ok()?;
            let translated = translate_summary(&client, platform, &project_id, &original).await?;
            Some((cache_key, translated))
        }));
    }

    let mut pairs = Vec::new();
    for h in handles {
        if let Ok(Some(pair)) = h.await {
            pairs.push(pair);
        }
    }

    if !pairs.is_empty() {
        let mut cache = TranslationCache::load();
        for (k, v) in &pairs {
            cache.map.insert(k.clone(), v.clone());
        }
        cache.save();
        let _ = tx.send(AppEvent::DescriptionsTranslated(pairs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_mostly_chinese() {
        assert!(is_mostly_chinese("一个高性能的 Minecraft 渲染引擎"));
        assert!(!is_mostly_chinese(
            "A high-performance rendering engine replacement for Minecraft"
        ));
        assert!(is_mostly_chinese(""));
    }
}

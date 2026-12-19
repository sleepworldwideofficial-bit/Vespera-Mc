use anyhow::{bail, Result};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

use crate::ui::i18n;

/// 账号认证类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AccountType {
    #[default]
    Offline,
    Microsoft,
    AuthlibInjector,
}

impl AccountType {
    pub fn display_name(self) -> &'static str {
        match self {
            AccountType::Offline => i18n::tr("离线账号", "Offline"),
            AccountType::Microsoft => i18n::tr("微软正版", "Microsoft"),
            AccountType::AuthlibInjector => i18n::tr("第三方外置", "Third-Party"),
        }
    }
}

/// 皮肤手臂模型类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SkinModel {
    #[default]
    Classic,
    Slim,
}

impl SkinModel {
    pub fn display_name(self) -> &'static str {
        match self {
            SkinModel::Classic => i18n::tr("经典 (Steve)", "Classic (Steve)"),
            SkinModel::Slim => i18n::tr("纤细 (Alex)", "Slim (Alex)"),
        }
    }
}

/// 账号信息（支持离线、微软官方正版、第三方 Yggdrasil / authlib-injector 外置登录）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub username: String,
    /// 标准带连字符的 UUID 字符串
    pub uuid: String,
    /// 已导入的本地皮肤 PNG 路径（仅离线账号使用）
    #[serde(default)]
    pub skin_path: Option<PathBuf>,
    /// 皮肤手臂模型（经典 / 纤细）
    #[serde(default)]
    pub skin_model: SkinModel,
    /// 账号类型（旧配置缺省为 Offline）
    #[serde(default)]
    pub account_type: AccountType,
    /// 登录访问令牌（仅存本机，绝不打印日志）
    #[serde(default)]
    pub access_token: Option<String>,
    /// 微软 OAuth 刷新令牌（仅存本机，绝不打印日志）
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Xbox User ID（正版登录）
    #[serde(default)]
    pub xuid: Option<String>,
    /// 访问令牌过期 Unix 秒级时间戳
    #[serde(default)]
    pub expires_at: Option<i64>,
    /// 外置认证服务器规范化 API 根地址
    #[serde(default)]
    pub authlib_server: Option<String>,
    /// 外置认证服务器名称（来自 meta.serverName）
    #[serde(default)]
    pub authlib_server_name: Option<String>,
    /// 外置认证 clientToken
    #[serde(default)]
    pub authlib_client_token: Option<String>,
    /// authlib-injector 预取元数据 Base64
    #[serde(default)]
    pub authlib_prefetched: Option<String>,
}

impl Account {
    /// 根据用户名生成 Minecraft 标准离线账号（基于 OfflinePlayer:<username> 的 UUID v3）
    pub fn new_offline(username: &str) -> Result<Self> {
        let trimmed = username.trim();
        if trimmed.is_empty() {
            bail!("{}", i18n::tr("玩家用户名不能为空", "Player username cannot be empty"));
        }
        if trimmed.len() > 32 {
            bail!(
                "{}",
                i18n::tr(
                    "玩家用户名长度不能超过 32 个字符",
                    "Player username cannot exceed 32 characters"
                )
            );
        }

        let uuid = offline_uuid(trimmed);
        let uuid_str = uuid.hyphenated().to_string();

        Ok(Self {
            id: uuid_str.clone(),
            username: trimmed.to_string(),
            uuid: uuid_str,
            skin_path: None,
            skin_model: SkinModel::Classic,
            account_type: AccountType::Offline,
            access_token: None,
            refresh_token: None,
            xuid: None,
            expires_at: None,
            authlib_server: None,
            authlib_server_name: None,
            authlib_client_token: None,
            authlib_prefetched: None,
        })
    }

    /// 构造微软官方正版账号
    pub fn new_microsoft(
        username: String,
        uuid_hyphenated: String,
        access_token: String,
        refresh_token: Option<String>,
        xuid: Option<String>,
        expires_in_secs: i64,
    ) -> Self {
        let now = chrono::Utc::now().timestamp();
        Self {
            id: format!("msa:{uuid_hyphenated}"),
            username,
            uuid: uuid_hyphenated,
            skin_path: None,
            skin_model: SkinModel::Classic,
            account_type: AccountType::Microsoft,
            access_token: Some(access_token),
            refresh_token,
            xuid,
            expires_at: Some(now + expires_in_secs.max(60)),
            authlib_server: None,
            authlib_server_name: None,
            authlib_client_token: None,
            authlib_prefetched: None,
        }
    }

    /// 构造第三方外置登录（Yggdrasil / authlib-injector）账号（绝不保存明文密码）
    #[allow(clippy::too_many_arguments)]
    pub fn new_authlib(
        username: String,
        uuid_hyphenated: String,
        access_token: String,
        client_token: String,
        server_api_root: String,
        server_name: String,
        prefetched_base64: String,
    ) -> Self {
        Self {
            id: format!("ali:{server_api_root}:{uuid_hyphenated}"),
            username,
            uuid: uuid_hyphenated,
            skin_path: None,
            skin_model: SkinModel::Classic,
            account_type: AccountType::AuthlibInjector,
            access_token: Some(access_token),
            refresh_token: None,
            xuid: None,
            expires_at: None,
            authlib_server: Some(server_api_root),
            authlib_server_name: Some(server_name),
            authlib_client_token: Some(client_token),
            authlib_prefetched: Some(prefetched_base64),
        }
    }

    /// 判断正版访问令牌是否已过期或即将过期（预留 120 秒缓冲）
    pub fn is_token_expired(&self) -> bool {
        if self.account_type != AccountType::Microsoft {
            return false;
        }
        let Some(exp) = self.expires_at else {
            return true;
        };
        chrono::Utc::now().timestamp() + 120 >= exp
    }

    /// 返回无连字符的 UUID 字符串，部分老版本启动参数会用到
    pub fn uuid_simple(&self) -> String {
        self.uuid.replace('-', "")
    }

    /// 返回带连字符的 UUID 字符串
    #[allow(dead_code)]
    pub fn uuid_hyphenated(&self) -> String {
        self.uuid.clone()
    }
}

/// 按 Minecraft 规范计算离线玩家 UUID v3
pub fn offline_uuid(username: &str) -> Uuid {
    let input = format!("OfflinePlayer:{username}");
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    let mut bytes: [u8; 16] = hasher.finalize().into();

    // 设置版本号为 3（基于 MD5 的命名空间 UUID）
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    // 设置变体为 RFC 4122 / IETF
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    Uuid::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_offline_uuid_v3_format() {
        let acc = Account::new_offline("Steve").expect("应成功生成离线账号");
        assert_eq!(acc.username, "Steve");
        assert_eq!(acc.uuid.len(), 36);
        assert_eq!(acc.uuid_simple().len(), 32);

        let parsed = Uuid::parse_str(&acc.uuid).expect("UUID 格式应合法");
        assert_eq!(parsed.get_version_num(), 3);
        assert_eq!(parsed.get_variant(), uuid::Variant::RFC4122);

        // 确定性验证：相同用户名生成相同 UUID
        let acc2 = Account::new_offline("Steve").unwrap();
        assert_eq!(acc.uuid, acc2.uuid);
        // OfflinePlayer:Steve 的标准 UUID v3
        assert_eq!(acc.uuid, "5627dd98-e6be-3c21-b8a8-e92344183641");
    }

    #[test]
    fn test_offline_account_empty_rejected() {
        assert!(Account::new_offline("   ").is_err());
    }
}

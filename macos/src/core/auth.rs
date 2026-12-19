use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

use crate::config::{Config, DownloadSource};
use crate::core::download::{download_file, DownloadItem};
use crate::model::account::Account;
use crate::ui::i18n;

/// 官方 Minecraft 桌面端 Live OAuth Client ID
pub const LIVE_CLIENT_ID: &str = "00000000402b5328";
pub const LIVE_REDIRECT_URI: &str = "https://login.live.com/oauth20_desktop.srf";

/// 内置常用第三方 Yggdrasil 外置登录服务器
pub const PRESET_AUTHLIB_SERVERS: &[(&str, &str)] = &[
    ("LittleSkin", "https://littleskin.cn/api/yggdrasil"),
    ("MUA 皮肤站", "https://skin.mualliance.ltd/api/yggdrasil"),
];

/// 标准 RFC 4648 Base64 编码器（避免新增外部 crate）
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 将 32 位无连字符 UUID 规范化为带连字符格式
pub fn format_uuid_hyphenated(raw: &str) -> String {
    let clean: String = raw.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if clean.len() == 32 {
        format!(
            "{}-{}-{}-{}-{}",
            &clean[0..8],
            &clean[8..12],
            &clean[12..16],
            &clean[16..20],
            &clean[20..32]
        )
        .to_lowercase()
    } else {
        raw.trim().to_string()
    }
}

// ==================== 微软官方正版登录 ====================

/// 构造微软桌面授权页 URL（登录完成后将浏览器跳转地址粘贴回启动器即可）
pub fn build_ms_live_authorize_url() -> String {
    format!(
        "https://login.live.com/oauth20_authorize.srf?client_id={}&response_type=code&redirect_uri={}&scope={}&prompt=select_account",
        LIVE_CLIENT_ID,
        urlencoding::encode(LIVE_REDIRECT_URI),
        urlencoding::encode("XboxLive.signin offline_access")
    )
}

/// 从用户粘贴的重定向完整 URL 或纯授权码中提取 `code`
pub fn extract_ms_auth_code(input: &str) -> Result<String> {
    let s = input.trim();
    if s.is_empty() {
        bail!(
            "{}",
            i18n::tr(
                "请先粘贴微软登录跳转后的完整链接或授权码",
                "Please paste the redirected URL or authorization code first"
            )
        );
    }

    if s.contains("code=") {
        let query = s
            .split_once('?')
            .map(|(_, q)| q)
            .or_else(|| s.split_once('#').map(|(_, h)| h))
            .unwrap_or(s);
        let query = query.split('#').next().unwrap_or(query);
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "code" && !v.is_empty() {
                    return Ok(urlencoding::decode(v)
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|_| v.to_string()));
                }
            }
        }
    }

    if s.starts_with("http://") || s.starts_with("https://") {
        if s.contains("error=") {
            bail!(
                "{}",
                i18n::tr(
                    "微软授权被取消或返回错误，请重新登录并复制跳转后的完整地址",
                    "Microsoft authorization was cancelled or returned an error"
                )
            );
        }
        bail!(
            "{}",
            i18n::tr(
                "在粘贴的链接中未找到 code= 参数，请确认复制的是登录成功后的跳转地址",
                "No code= parameter found in the pasted URL"
            )
        );
    }

    Ok(s.to_string())
}

#[derive(Debug, Deserialize)]
struct MsTokenResp {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

/// 使用 Live 授权码完成微软正版登录全链路
pub async fn login_microsoft_with_code(client: &Client, code_or_url: &str) -> Result<Account> {
    let code = extract_ms_auth_code(code_or_url)?;
    let form = [
        ("client_id", LIVE_CLIENT_ID),
        ("code", code.as_str()),
        ("grant_type", "authorization_code"),
        ("redirect_uri", LIVE_REDIRECT_URI),
    ];
    let resp = client
        .post("https://login.live.com/oauth20_token.srf")
        .form(&form)
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .context("请求微软 OAuth Token 失败")?;
    if !resp.status().is_success() {
        let status = resp.status();
        bail!(
            "{}",
            if i18n::is_en() {
                format!("Microsoft token exchange failed (HTTP {status}). Please restart login and copy a fresh redirect URL.")
            } else {
                format!("微软授权码换取令牌失败 (HTTP {status})，可能已过期，请重新打开登录页复制新链接。")
            }
        );
    }
    let tok: MsTokenResp = resp.json().await.context("解析微软 Token 响应失败")?;
    complete_xbox_and_mc_login(client, &tok.access_token, tok.refresh_token, false).await
}

/// 微软设备码登录信息（供自定义 Azure Client ID 用户使用）
#[derive(Debug, Clone)]
pub struct MsDeviceCodeInfo {
    pub user_code: String,
    pub verification_uri: String,
    pub device_code: String,
    pub interval: u64,
    pub expires_in: u64,
}

/// 发起 Azure Device Code 授权
pub async fn start_ms_device_code(client: &Client, client_id: &str) -> Result<MsDeviceCodeInfo> {
    let cid = client_id.trim();
    if cid.is_empty() {
        bail!(
            "{}",
            i18n::tr(
                "使用设备码登录需先在设置或下方填入自定义 Azure Client ID",
                "Device code flow requires a custom Azure Client ID"
            )
        );
    }
    let resp = client
        .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode")
        .form(&[
            ("client_id", cid),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("请求微软设备码失败")?;
    if !resp.status().is_success() {
        bail!("微软设备码接口返回 HTTP {}", resp.status());
    }
    #[derive(Deserialize)]
    struct DcResp {
        user_code: String,
        verification_uri: String,
        device_code: String,
        #[serde(default = "default_interval")]
        interval: u64,
        #[serde(default = "default_expires")]
        expires_in: u64,
    }
    fn default_interval() -> u64 {
        5
    }
    fn default_expires() -> u64 {
        900
    }
    let dc: DcResp = resp.json().await.context("解析设备码响应失败")?;
    Ok(MsDeviceCodeInfo {
        user_code: dc.user_code,
        verification_uri: dc.verification_uri,
        device_code: dc.device_code,
        interval: dc.interval.clamp(3, 15),
        expires_in: dc.expires_in,
    })
}

/// 轮询设备码授权并完成 Xbox + Minecraft 登录
pub async fn poll_ms_device_code(
    client: &Client,
    client_id: &str,
    info: &MsDeviceCodeInfo,
) -> Result<Account> {
    let cid = client_id.trim();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(info.expires_in.min(300));
    let mut interval = Duration::from_secs(info.interval);

    loop {
        if tokio::time::Instant::now() >= deadline {
            bail!(
                "{}",
                i18n::tr("设备码登录已超时，请重试", "Device code sign-in timed out")
            );
        }
        tokio::time::sleep(interval).await;
        let resp = client
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&[
                ("client_id", cid),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", info.device_code.as_str()),
            ])
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .context("轮询微软设备码失败")?;

        if resp.status().is_success() {
            let tok: MsTokenResp = resp.json().await?;
            return complete_xbox_and_mc_login(client, &tok.access_token, tok.refresh_token, true)
                .await;
        }
        let body = resp.text().await.unwrap_or_default();
        if body.contains("authorization_pending") {
            continue;
        }
        if body.contains("slow_down") {
            interval += Duration::from_secs(2);
            continue;
        }
        bail!(
            "{}",
            i18n::tr(
                "设备码授权被拒绝或已过期，请重新获取",
                "Device code authorization was declined or expired"
            )
        );
    }
}

/// 使用 refresh_token 静默续期微软正版账号
pub async fn refresh_microsoft_account(
    client: &Client,
    acc: &Account,
    custom_client_id: &str,
) -> Result<Account> {
    let refresh_tok = acc
        .refresh_token
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                i18n::tr(
                    "该正版账号缺少 refresh_token，请在账号管理页重新登录",
                    "Missing refresh_token; please sign in again"
                )
            )
        })?;

    // 优先尝试 Live 桌面端刷新
    let live_res = client
        .post("https://login.live.com/oauth20_token.srf")
        .form(&[
            ("client_id", LIVE_CLIENT_ID),
            ("refresh_token", refresh_tok),
            ("grant_type", "refresh_token"),
            ("redirect_uri", LIVE_REDIRECT_URI),
        ])
        .timeout(Duration::from_secs(25))
        .send()
        .await;

    if let Ok(resp) = live_res {
        if resp.status().is_success() {
            if let Ok(tok) = resp.json::<MsTokenResp>().await {
                return complete_xbox_and_mc_login(
                    client,
                    &tok.access_token,
                    tok.refresh_token.or_else(|| Some(refresh_tok.to_string())),
                    false,
                )
                .await;
            }
        }
    }

    // 若用户配置了自定义 Azure Client ID，则回退 Entra 刷新端点
    if !custom_client_id.trim().is_empty() {
        let resp = client
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&[
                ("client_id", custom_client_id.trim()),
                ("refresh_token", refresh_tok),
                ("grant_type", "refresh_token"),
                ("scope", "XboxLive.signin offline_access"),
            ])
            .timeout(Duration::from_secs(25))
            .send()
            .await
            .context("刷新微软令牌失败")?;
        if resp.status().is_success() {
            let tok: MsTokenResp = resp.json().await?;
            return complete_xbox_and_mc_login(
                client,
                &tok.access_token,
                tok.refresh_token.or_else(|| Some(refresh_tok.to_string())),
                true,
            )
            .await;
        }
    }

    bail!(
        "{}",
        i18n::tr(
            "微软登录凭据已失效，请前往「账号管理」重新登录",
            "Microsoft session expired; please sign in again in Accounts"
        )
    )
}

async fn complete_xbox_and_mc_login(
    client: &Client,
    ms_access_token: &str,
    ms_refresh_token: Option<String>,
    use_d_prefix: bool,
) -> Result<Account> {
    let rps_ticket = if use_d_prefix {
        format!("d={ms_access_token}")
    } else {
        format!("t={ms_access_token}")
    };

    // 1. Xbox Live 认证
    let xbl_body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": rps_ticket
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let xbl_resp = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .json(&xbl_body)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("Xbox Live 认证连接失败")?;
    if !xbl_resp.status().is_success() {
        bail!("Xbox Live 认证失败 (HTTP {})", xbl_resp.status());
    }
    let xbl_json: serde_json::Value = xbl_resp.json().await?;
    let xbl_token = xbl_json
        .get("Token")
        .and_then(|v| v.as_str())
        .context("Xbox Live 响应缺少 Token")?;
    let uhs = xbl_json
        .pointer("/DisplayClaims/xui/0/uhs")
        .and_then(|v| v.as_str())
        .context("Xbox Live 响应缺少 uhs")?
        .to_string();

    // 2. XSTS 认证
    let xsts_body = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl_token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    let xsts_resp = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&xsts_body)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("XSTS 认证连接失败")?;
    if !xsts_resp.status().is_success() {
        let err_json: serde_json::Value = xsts_resp.json().await.unwrap_or_default();
        let xerr = err_json.get("XErr").and_then(|v| v.as_u64()).unwrap_or(0);
        let msg = match xerr {
            2148916233 => i18n::tr(
                "此微软账号尚未创建 Xbox 档案，请先登录 xbox.com 创建后再试",
                "This Microsoft account does not have an Xbox profile yet (visit xbox.com)",
            ),
            2148916235 => i18n::tr(
                "当前账号所在地区暂不支持 Xbox Live 服务",
                "Xbox Live is unavailable in this account's region",
            ),
            2148916238 => i18n::tr(
                "此账号为未成年人账号，需先由家长在微软家庭组中授权",
                "Child account must be added to a Microsoft Family group",
            ),
            _ => i18n::tr("XSTS 认证失败，请检查账号状态后重试", "XSTS authorization failed"),
        };
        bail!("{msg} (XErr: {xerr})");
    }
    let xsts_json: serde_json::Value = xsts_resp.json().await?;
    let xsts_token = xsts_json
        .get("Token")
        .and_then(|v| v.as_str())
        .context("XSTS 响应缺少 Token")?;
    let xuid = xsts_json
        .pointer("/DisplayClaims/xui/0/xid")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    // 3. Minecraft Services 换取正版 Token
    let mc_auth_body = serde_json::json!({
        "identityToken": format!("XBL3.0 x={uhs};{xsts_token}")
    });
    let mc_auth_resp = client
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&mc_auth_body)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("Minecraft Services 登录失败")?;
    if !mc_auth_resp.status().is_success() {
        bail!(
            "Minecraft Services 登录失败 (HTTP {})",
            mc_auth_resp.status()
        );
    }
    #[derive(Deserialize)]
    struct McAuthResp {
        access_token: String,
        #[serde(default = "default_mc_exp")]
        expires_in: i64,
    }
    fn default_mc_exp() -> i64 {
        86400
    }
    let mc_auth: McAuthResp = mc_auth_resp.json().await?;

    // 4. 拉取玩家档案验证正版拥有权
    let prof_resp = client
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&mc_auth.access_token)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("获取 Minecraft 玩家档案失败")?;
    if prof_resp.status().as_u16() == 404 {
        bail!(
            "{}",
            i18n::tr(
                "该微软账号尚未拥有 Minecraft Java 版（未找到玩家档案）",
                "This Microsoft account does not own Minecraft: Java Edition"
            )
        );
    }
    if !prof_resp.status().is_success() {
        bail!("获取玩家档案失败 (HTTP {})", prof_resp.status());
    }
    #[derive(Deserialize)]
    struct McProfileResp {
        id: String,
        name: String,
    }
    let prof: McProfileResp = prof_resp.json().await?;
    Ok(Account::new_microsoft(
        prof.name,
        format_uuid_hyphenated(&prof.id),
        mc_auth.access_token,
        ms_refresh_token,
        xuid,
        mc_auth.expires_in,
    ))
}

// ==================== 第三方外置登录（Yggdrasil / authlib-injector） ====================

#[derive(Debug, Clone, Deserialize)]
pub struct YggdrasilProfile {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct YggdrasilAuthResult {
    pub api_root: String,
    pub server_name: String,
    pub prefetched_base64: String,
    pub access_token: String,
    pub client_token: String,
    pub profiles: Vec<YggdrasilProfile>,
    pub selected: Option<YggdrasilProfile>,
}

/// 发现并规范化 Yggdrasil API 根地址，返回 `(api_root, server_name, prefetched_base64)`
pub async fn resolve_yggdrasil_api_root(
    client: &Client,
    raw_url: &str,
) -> Result<(String, String, String)> {
    let mut url = raw_url.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        bail!(
            "{}",
            i18n::tr("请输入外置登录服务器地址", "Please enter an auth server URL")
        );
    }
    if !url.starts_with("http://") && !url.starts_with("https://") {
        url = format!("https://{url}");
    }

    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .with_context(|| format!("无法连接外置认证服务器: {url}"))?;

    // 检查 ALI (X-Authlib-Injector-API-Location) 自动发现响应头
    let mut api_root = url.clone();
    if let Some(loc) = resp
        .headers()
        .get("x-authlib-injector-api-location")
        .and_then(|v| v.to_str().ok())
    {
        let loc_trimmed = loc.trim().trim_end_matches('/');
        if loc_trimmed.starts_with("http://") || loc_trimmed.starts_with("https://") {
            api_root = loc_trimmed.to_string();
        } else if let Ok(base) = reqwest::Url::parse(&url) {
            if let Ok(joined) = base.join(loc_trimmed) {
                api_root = joined.as_str().trim_end_matches('/').to_string();
            }
        }
    }

    let meta_text = if api_root == url {
        resp.text().await.unwrap_or_default()
    } else {
        let meta_resp = client
            .get(&api_root)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .with_context(|| format!("读取 Yggdrasil 元数据失败: {api_root}"))?;
        meta_resp.text().await.unwrap_or_default()
    };

    let server_name = serde_json::from_str::<serde_json::Value>(&meta_text)
        .ok()
        .and_then(|v| v.pointer("/meta/serverName").and_then(|s| s.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| api_root.clone());

    let prefetched_base64 = if meta_text.trim().is_empty() {
        String::new()
    } else {
        base64_encode(meta_text.as_bytes())
    };

    Ok((api_root, server_name, prefetched_base64))
}

/// 通过 Yggdrasil `/authserver/authenticate` 执行第三方登录（绝不保存或打印明文密码）
pub async fn authenticate_yggdrasil(
    client: &Client,
    server_url: &str,
    username: &str,
    password: &str,
) -> Result<YggdrasilAuthResult> {
    if username.trim().is_empty() || password.is_empty() {
        bail!(
            "{}",
            i18n::tr("请输入外置登录账号和密码", "Please enter username/email and password")
        );
    }

    let (api_root, server_name, prefetched_base64) =
        resolve_yggdrasil_api_root(client, server_url).await?;
    use md5::{Digest, Md5};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut hasher = Md5::new();
    hasher.update(format!("{}:{}:{nanos}", std::process::id(), username.trim()).as_bytes());
    let client_token = hex::encode(hasher.finalize());

    let payload = serde_json::json!({
        "agent": { "name": "Minecraft", "version": 1 },
        "username": username.trim(),
        "password": password,
        "clientToken": client_token,
        "requestUser": false
    });

    let auth_url = format!("{api_root}/authserver/authenticate");
    let resp = client
        .post(&auth_url)
        .json(&payload)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .with_context(|| format!("连接认证接口失败: {auth_url}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let err_json: serde_json::Value = resp.json().await.unwrap_or_default();
        let detail = err_json
            .get("errorMessage")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        bail!(
            "{}",
            if detail.is_empty() {
                format!("外置登录失败 (HTTP {status})")
            } else {
                format!("外置登录失败: {detail}")
            }
        );
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct AuthResp {
        access_token: String,
        #[serde(default)]
        client_token: Option<String>,
        #[serde(default)]
        available_profiles: Vec<YggdrasilProfile>,
        #[serde(default)]
        selected_profile: Option<YggdrasilProfile>,
    }
    let parsed: AuthResp = resp.json().await.context("解析 Yggdrasil 登录响应失败")?;
    if parsed.available_profiles.is_empty() && parsed.selected_profile.is_none() {
        bail!(
            "{}",
            i18n::tr(
                "该皮肤站账号下暂无游戏角色，请先在网页端创建角色",
                "No game profile found under this account; create one on the skin site first"
            )
        );
    }

    Ok(YggdrasilAuthResult {
        api_root,
        server_name,
        prefetched_base64,
        access_token: parsed.access_token,
        client_token: parsed.client_token.unwrap_or(client_token),
        profiles: parsed.available_profiles,
        selected: parsed.selected_profile,
    })
}

/// 校验并在失效时刷新 Yggdrasil 外置账号 Token
pub async fn refresh_yggdrasil_account(client: &Client, acc: &Account) -> Result<Account> {
    let api_root = acc
        .authlib_server
        .as_deref()
        .context("外置账号缺少服务器地址")?;
    let access_token = acc
        .access_token
        .as_deref()
        .context("外置账号缺少 access_token")?;
    let client_token = acc
        .authlib_client_token
        .as_deref()
        .unwrap_or("vespera-client");

    // 先 validate 检查令牌是否仍有效
    let val_resp = client
        .post(format!("{api_root}/authserver/validate"))
        .json(&serde_json::json!({
            "accessToken": access_token,
            "clientToken": client_token
        }))
        .timeout(Duration::from_secs(12))
        .send()
        .await;

    if let Ok(r) = val_resp {
        if r.status().as_u16() == 204 || r.status().is_success() {
            return Ok(acc.clone());
        }
    }

    // 尝试 refresh
    let ref_resp = client
        .post(format!("{api_root}/authserver/refresh"))
        .json(&serde_json::json!({
            "accessToken": access_token,
            "clientToken": client_token,
            "requestUser": false
        }))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .context("刷新外置登录令牌失败")?;

    if !ref_resp.status().is_success() {
        bail!(
            "{}",
            i18n::tr(
                "第三方登录凭据已失效，请在「账号管理」重新登录",
                "Third-party session expired; please sign in again in Accounts"
            )
        );
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RefResp {
        access_token: String,
        #[serde(default)]
        client_token: Option<String>,
    }
    let parsed: RefResp = ref_resp.json().await?;
    let mut updated = acc.clone();
    updated.access_token = Some(parsed.access_token);
    if let Some(ct) = parsed.client_token {
        updated.authlib_client_token = Some(ct);
    }
    if let Ok((_, name, prefetched)) = resolve_yggdrasil_api_root(client, api_root).await {
        updated.authlib_server_name = Some(name);
        updated.authlib_prefetched = Some(prefetched);
    }
    Ok(updated)
}

/// 确保本地已缓存 `authlib-injector.jar`（优先走 BMCLAPI 镜像，失败回退官方源）
pub async fn ensure_authlib_injector_jar(
    client: &Client,
    source: DownloadSource,
) -> Result<PathBuf> {
    let dest = Config::authlib_injector_jar_path();
    if dest.is_file() && std::fs::metadata(&dest).map(|m| m.len() > 10_000).unwrap_or(false) {
        return Ok(dest);
    }

    #[derive(Deserialize)]
    struct LatestArtifact {
        download_url: String,
    }

    let meta_urls = [
        "https://bmclapi2.bangbang93.com/mirrors/authlib-injector/artifact/latest.json",
        "https://authlib-injector.yushi.moe/artifact/latest.json",
    ];
    let mut dl_url = None;
    for u in meta_urls {
        if let Ok(resp) = client.get(u).timeout(Duration::from_secs(12)).send().await {
            if resp.status().is_success() {
                if let Ok(info) = resp.json::<LatestArtifact>().await {
                    dl_url = Some(info.download_url);
                    break;
                }
            }
        }
    }
    let url = dl_url.context("无法获取 authlib-injector 最新版本信息")?;
    let item = DownloadItem {
        url,
        dest: dest.clone(),
        sha1: None,
        size: None,
        label: "authlib-injector.jar".to_string(),
    };
    download_file(client, &item, source, None).await?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::account::AccountType;

    #[test]
    fn test_base64_encode() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"{\"ok\":true}"), "eyJvayI6dHJ1ZX0=");
    }

    #[test]
    fn test_extract_ms_auth_code() {
        let url = "https://login.live.com/oauth20_desktop.srf?code=M.C501_BAY.2.U.abc-123&lc=2052";
        assert_eq!(extract_ms_auth_code(url).unwrap(), "M.C501_BAY.2.U.abc-123");
        assert_eq!(extract_ms_auth_code("RAW_CODE_123").unwrap(), "RAW_CODE_123");
        assert!(extract_ms_auth_code("https://login.live.com/oauth20_desktop.srf?error=access_denied").is_err());
    }

    #[test]
    fn test_format_uuid_and_legacy_account_compat() {
        assert_eq!(
            format_uuid_hyphenated("5627dd98e6be3c21b8a8e92344183641"),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
        let legacy_json = r#"{"id":"1","username":"OldPlayer","uuid":"5627dd98-e6be-3c21-b8a8-e92344183641"}"#;
        let acc: Account = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(acc.account_type, AccountType::Offline);
        assert!(acc.access_token.is_none());
    }
}

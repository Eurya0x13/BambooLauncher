use std::{
    sync::{
        LazyLock,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use url::{Url, form_urlencoded};
use uuid::Uuid;

const DEVICE: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const SCOPE: &str = "XboxLive.signin offline_access";
const USER_AUTH: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const LOGIN: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const ENTITLEMENTS: &str = "https://api.minecraftservices.com/entitlements/mcstore";
const LICENSE: &str = "https://api.minecraftservices.com/entitlements/license";
pub(super) const PROFILE: &str = "https://api.minecraftservices.com/minecraft/profile";

#[derive(Deserialize, Serialize)]
pub struct Account {
    pub uuid: Uuid,
    pub name: String,
    pub(super) client_id: Uuid,
    pub(super) refresh_token: String,
}

#[derive(Clone)]
pub struct Session {
    pub name: String,
    pub client_id: Uuid,
    pub token: String,
    pub xuid: Option<String>,
    pub expires_at: SystemTime,
}

impl Session {
    pub(super) fn reusable(&self) -> bool {
        self.expires_at
            .duration_since(SystemTime::now())
            .is_ok_and(|remaining| remaining > Duration::from_secs(120))
    }
}

#[derive(Debug)]
pub struct ReauthorizationRequired;

impl std::fmt::Display for ReauthorizationRequired {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(tr!("微软登录已失效，请到账户管理重新登录。"))
    }
}

impl std::error::Error for ReauthorizationRequired {}

#[derive(Clone)]
pub struct Verification {
    pub uri: String,
    pub code: String,
}

pub enum SignInProgress {
    AwaitingAuthorization(Verification),
    CheckingXbox,
    CheckingMinecraft,
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Deserialize)]
struct MicrosoftToken {
    access_token: String,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct XboxToken {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    claims: XboxClaims,
}

#[derive(Deserialize)]
struct XboxClaims {
    xui: Vec<XboxUser>,
}

#[derive(Deserialize)]
struct XboxUser {
    uhs: String,
    xid: Option<String>,
}

#[derive(Deserialize)]
struct MinecraftToken {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

#[derive(Deserialize)]
struct Entitlements {
    items: Vec<Entitlement>,
}

#[derive(Deserialize)]
struct Entitlement {
    name: String,
}

#[derive(Deserialize)]
struct Profile {
    id: Uuid,
    name: String,
}

#[derive(Default, Deserialize)]
struct ServiceError {
    error: Option<String>,
    #[serde(rename = "XErr")]
    xbox: Option<u64>,
}

fn client_id() -> Result<Uuid> {
    let id = option_env!("BAMBOO_MICROSOFT_CLIENT_ID")
        .filter(|id| !id.trim().is_empty())
        .unwrap_or(include_str!(
            "../../../../core/assets/microsoft-client-id.txt"
        ));
    id.trim().parse().context(tr!("微软登录的应用 ID 无效。"))
}

pub(super) struct HttpReply {
    pub(super) status: u16,
    pub(super) body: Vec<u8>,
}

impl HttpReply {
    pub(super) fn status(&self) -> u16 {
        self.status
    }

    pub(super) fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

static CLIENT: LazyLock<Result<reqwest::Client>> =
    LazyLock::new(|| bamboo_download::http_client(true, false, 0, Duration::from_secs(15)));

pub(super) fn client() -> Result<&'static reqwest::Client> {
    CLIENT.as_ref().map_err(|error| anyhow::anyhow!("{error}"))
}

pub(super) fn json_body<T: DeserializeOwned>(response: HttpReply) -> Result<T> {
    serde_json::from_slice(&response.body)
        .map_err(|_| anyhow::anyhow!(tr!("登录服务返回了无效数据。")))
}

pub(super) fn send(request: reqwest::RequestBuilder, stage: &'static str) -> Result<HttpReply> {
    send_limited(request, stage, 1024 * 1024)
}

pub(super) fn send_limited(
    request: reqwest::RequestBuilder,
    stage: &'static str,
    limit: usize,
) -> Result<HttpReply> {
    let request = request
        .build()
        .map_err(|_| anyhow::anyhow!(tr_format!("无法连接{stage}。", stage = stage)))?;
    execute_limited(request, stage, limit)
}

pub(super) fn execute(request: reqwest::Request, stage: &'static str) -> Result<HttpReply> {
    execute_limited(request, stage, 1024 * 1024)
}

pub(super) fn execute_limited(
    request: reqwest::Request,
    stage: &'static str,
    limit: usize,
) -> Result<HttpReply> {
    let client = client()?;
    bamboo_download::run(async move {
        let response = client
            .execute(request)
            .await
            .map_err(|_| anyhow::anyhow!(tr_format!("无法连接{stage}。", stage = stage)))?;
        let status = response.status().as_u16();
        let body = bamboo_download::read_limited(response, limit)
            .await
            .map_err(|_| anyhow::anyhow!(tr!("无法读取登录服务响应。")))?;

        Ok(HttpReply { status, body })
    })
}

pub(super) fn require(response: HttpReply, stage: &'static str) -> Result<HttpReply> {
    if response.is_success() {
        Ok(response)
    } else {
        bail!(tr_format!(
            "{stage}请求失败（HTTP {status}）。",
            stage = stage,
            status = response.status()
        ))
    }
}

fn encode_form(pairs: &[(&str, &str)]) -> String {
    let mut form = form_urlencoded::Serializer::new(String::new());
    form.extend_pairs(pairs.iter().copied());
    form.finish()
}

fn verification_uri(uri: &str) -> Option<Url> {
    let url = Url::parse(uri).ok()?;

    (url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(
            (url.host_str()?, url.path()),
            (
                "www.microsoft.com" | "microsoft.com",
                "/link" | "/devicelogin"
            ) | ("aka.ms", "/devicelogin")
        ))
    .then_some(url)
}

pub fn sign_in(
    cancelled: &Receiver<()>,
    mut progress: impl FnMut(SignInProgress) -> Result<()>,
) -> Result<Account> {
    let id = client_id()?;
    let client_id_text = id.to_string();
    let client = client()?;
    let microsoft = tr!("微软授权");
    let started = Instant::now();
    let response = send(
        client
            .post(DEVICE)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(encode_form(&[
                ("client_id", client_id_text.as_str()),
                ("scope", SCOPE),
            ])),
        microsoft,
    )?;
    let code: DeviceCode = json_body(require(response, microsoft)?)?;
    let uri =
        verification_uri(&code.verification_uri).context(tr!("微软返回了无效的登录地址。"))?;

    ensure!(
        !code.user_code.is_empty()
            && code.user_code.len() <= 32
            && code
                .user_code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !code.device_code.is_empty(),
        tr!("登录服务返回了无效数据。")
    );
    progress(SignInProgress::AwaitingAuthorization(Verification {
        uri: uri.into(),
        code: code.user_code,
    }))?;
    let lifetime = Duration::from_secs(code.expires_in.min(1800));
    let mut interval = Duration::from_secs(code.interval.max(1));
    let tokens = loop {
        let remaining = lifetime.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            bail!(tr!("登录码已过期，请重试。"));
        }

        if cancelled.recv_timeout(interval.min(remaining)) != Err(RecvTimeoutError::Timeout) {
            bail!(tr!("已取消微软登录。"));
        }

        if started.elapsed() >= lifetime {
            bail!(tr!("登录码已过期，请重试。"));
        }

        let response = send(
            client
                .post(TOKEN)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(encode_form(&[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", client_id_text.as_str()),
                    ("device_code", code.device_code.as_str()),
                ])),
            microsoft,
        )?;

        if response.is_success() {
            break json_body::<MicrosoftToken>(response)?;
        }

        let status = response.status();
        let error = json_body::<ServiceError>(response).unwrap_or_default();

        match error.error.as_deref() {
            Some("authorization_pending") => {}
            Some("slow_down") => interval = interval.saturating_add(Duration::from_secs(5)),
            Some("authorization_declined" | "access_denied") => {
                bail!(tr!("微软登录授权已被拒绝。"))
            }
            Some("expired_token" | "bad_verification_code") => bail!(tr!("登录码已过期，请重试。")),
            _ => bail!(tr_format!(
                "{stage}请求失败（HTTP {status}）。",
                stage = microsoft,
                status = status
            )),
        }
    };
    let refresh_token = tokens
        .refresh_token
        .filter(|token| !token.is_empty())
        .context(tr!("微软未返回用于保持登录的令牌。"))?;

    progress(SignInProgress::CheckingXbox)?;
    let (profile, _) = exchange(client, &tokens.access_token, id, || {
        progress(SignInProgress::CheckingMinecraft)
    })?;

    Ok(Account {
        uuid: profile.id,
        name: profile.name,
        refresh_token,
        client_id: id,
    })
}

impl Account {
    pub(crate) fn refresh(&self) -> Result<(Self, Session)> {
        let microsoft = tr!("微软授权");
        let client = client()?;
        let client_id_text = self.client_id.to_string();
        let response = send(
            client
                .post(TOKEN)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(encode_form(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", client_id_text.as_str()),
                    ("refresh_token", self.refresh_token.as_str()),
                    ("scope", SCOPE),
                ])),
            microsoft,
        )?;
        let status = response.status();

        if status == 400 || status == 401 {
            let error = json_body::<ServiceError>(response).unwrap_or_default();
            if matches!(
                error.error.as_deref(),
                Some(
                    "invalid_grant"
                        | "interaction_required"
                        | "login_required"
                        | "consent_required"
                )
            ) {
                return Err(ReauthorizationRequired.into());
            }

            bail!(tr_format!(
                "{stage}请求失败（HTTP {status}）。",
                stage = microsoft,
                status = status
            ));
        }

        let tokens: MicrosoftToken = json_body(require(response, microsoft)?)?;
        let (profile, session) = exchange(client, &tokens.access_token, self.client_id, || Ok(()))?;
        ensure!(
            profile.id == self.uuid,
            tr!("微软登录返回了不同的游戏账户。")
        );
        let updated = Self {
            uuid: self.uuid,
            name: profile.name,
            client_id: self.client_id,
            refresh_token: tokens
                .refresh_token
                .filter(|token| !token.is_empty())
                .unwrap_or_else(|| self.refresh_token.clone()),
        };

        Ok((updated, session))
    }
}

fn post_json(
    client: &reqwest::Client,
    url: &str,
    data: serde_json::Value,
    stage: &'static str,
) -> Result<HttpReply> {
    send(
        client
            .post(url)
            .header("content-type", "application/json")
            .header("accept", "application/json")
            .header("x-xbl-contract-version", "1")
            .body(data.to_string()),
        stage,
    )
}

fn exchange(
    client: &reqwest::Client,
    access: &str,
    client_id: Uuid,
    checking_minecraft: impl FnOnce() -> Result<()>,
) -> Result<(Profile, Session)> {
    let xbox = tr!("Xbox 登录");
    let user: XboxToken = json_body(require(
        post_json(
            client,
            USER_AUTH,
            json!({
                "Properties": {
                    "AuthMethod": "RPS",
                    "SiteName": "user.auth.xboxlive.com",
                    "RpsTicket": format!("d={access}")
                },
                "RelyingParty": "http://auth.xboxlive.com",
                "TokenType": "JWT"
            }),
            xbox,
        )?,
        xbox,
    )?)?;

    let xsts = post_json(
        client,
        XSTS,
        json!({
            "Properties": {"SandboxId": "RETAIL", "UserTokens": [user.token]},
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }),
        xbox,
    )?;

    if xsts.status() == 401 {
        match json_body::<ServiceError>(xsts).unwrap_or_default().xbox {
            Some(2148916233) => bail!(tr!("请先为此微软账户创建 Xbox 档案。")),
            Some(2148916235) => bail!(tr!("此账户所在地区无法使用 Xbox 服务。")),
            Some(2148916236 | 2148916237 | 2148916238) => {
                bail!(tr!("此 Xbox 账户需要完成年龄验证或家庭组设置。"))
            }
            _ => bail!(tr!("Xbox 拒绝了此账户的登录请求。")),
        }
    }

    let xsts: XboxToken = json_body(require(xsts, xbox)?)?;
    let claim = xsts
        .claims
        .xui
        .first()
        .context(tr!("Xbox 未返回账户资料。"))?;
    let user_claim = user
        .claims
        .xui
        .first()
        .context(tr!("Xbox 未返回账户资料。"))?;

    ensure!(
        !claim.uhs.is_empty() && claim.uhs == user_claim.uhs,
        tr!("登录服务返回了无效数据。")
    );
    checking_minecraft()?;
    let minecraft = tr!("Minecraft 登录");
    let response = post_json(
        client,
        LOGIN,
        json!({
            "identityToken": format!("XBL3.0 x={};{}", claim.uhs, xsts.token)
        }),
        minecraft,
    )?;

    if response.status() == 403 {
        bail!(tr!(
            "Minecraft 拒绝了此应用的登录请求，请确认应用 ID 已通过 Minecraft API 审核。"
        ));
    }

    let issued = SystemTime::now();
    let token: MinecraftToken = json_body(require(response, minecraft)?)?;
    let license = tr!("Minecraft Java 版许可查询");
    let get = |url, stage| {
        send(
            client
                .get(url)
                .header("authorization", format!("Bearer {}", token.access_token)),
            stage,
        )
    };

    require(get(ENTITLEMENTS, license)?, license)?;

    // Java players with a current profile can use the game. If the profile is
    // missing, the license endpoint distinguishes missing ownership from setup.
    let profile_stage = tr!("Minecraft 玩家资料");
    let profile = get(PROFILE, profile_stage)?;

    if profile.status() == 404 {
        let entitlements: Entitlements = json_body(require(get(LICENSE, license)?, license)?)?;
        ensure!(
            entitlements
                .items
                .iter()
                .any(|item| matches!(item.name.as_str(), "game_minecraft" | "product_minecraft")),
            tr!("此账户没有 Minecraft Java 版游戏权限。")
        );
        bail!(tr!("请先在 Minecraft 官网创建 Java 版玩家档案。"));
    }

    let profile: Profile = json_body(require(profile, profile_stage)?)?;
    ensure!(
        !profile.name.is_empty() && !profile.id.is_nil(),
        tr!("登录服务返回了无效数据。")
    );
    let session = Session {
        name: profile.name.clone(),
        client_id,
        token: token.access_token,
        xuid: claim.xid.clone().or_else(|| user_claim.xid.clone()),
        expires_at: issued + Duration::from_secs(token.expires_in.min(24 * 60 * 60)),
    };

    Ok((profile, session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_opens_known_microsoft_verification_pages() {
        assert!(verification_uri("https://www.microsoft.com/link").is_some());
        assert!(verification_uri("https://microsoft.com/devicelogin").is_some());

        for invalid in [
            "http://www.microsoft.com/link",
            "https://www.microsoft.com.evil.invalid/link",
            "https://other@www.microsoft.com/link",
            "https://www.microsoft.com/link?redirect=https://evil.invalid",
        ] {
            assert!(verification_uri(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    #[ignore = "contacts the live Microsoft device authorization endpoint"]
    fn approved_id_can_request_and_cancel_device_sign_in() {
        let (cancel, cancelled) = std::sync::mpsc::channel();
        let mut received_code = false;
        let result = sign_in(&cancelled, |progress| {
            let SignInProgress::AwaitingAuthorization(verification) = progress else {
                panic!("verification must be the first event");
            };

            ensure!(!verification.code.is_empty());
            received_code = true;
            cancel.send(())?;

            Ok(())
        });

        assert!(received_code, "{}", result.err().unwrap());
        assert_eq!(result.err().unwrap().to_string(), tr!("已取消微软登录。"));
    }
}

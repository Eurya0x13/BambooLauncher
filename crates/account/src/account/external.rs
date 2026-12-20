//! Yggdrasil API roots and profile selection follow the authlib-injector launcher spec.
//! https://github.com/yushijinhun/authlib-injector/wiki/启动器技术规范
use anyhow::{Context as _, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};
use url::Url;
use uuid::Uuid;

use super::{microsoft, store};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Account {
    pub server: String,
    pub profile: Profile,
    client: String,
    pub(crate) token: String,
}

impl Account {
    pub fn access_token(&self) -> &str {
        &self.token
    }

    // Server-issued UUIDs can collide with offline, Microsoft or other sites' profiles.
    // Use the local id only in launcher storage. Minecraft always receives the real profile id.
    pub fn key(&self) -> Uuid {
        use sha2::{Digest as _, Sha256};
        let mut h = Sha256::new();
        h.update(self.server.as_bytes());
        h.update(self.profile.id.as_bytes());

        uuid::Builder::from_custom_bytes(h.finalize()[..16].try_into().unwrap()).into_uuid()
    }
}

#[derive(Debug)]
pub struct ReauthorizationRequired;
impl std::fmt::Display for ReauthorizationRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr!("外置登录已失效，请到账户管理重新登录。"))
    }
}
impl std::error::Error for ReauthorizationRequired {}

pub enum Login {
    Complete(Account),
    Choose(Choices),
}

pub struct Choices {
    pub profiles: Vec<Profile>,
    server: String,
    token: String,
    client: String,
}

impl Choices {
    pub fn choose(&self, id: Uuid) -> Result<Account> {
        let profile = self
            .profiles
            .iter()
            .find(|p| p.id == id)
            .context(tr!("请选择有效角色。"))?;
        let account = Account {
            server: self.server.clone(),
            profile: profile.clone(),
            client: self.client.clone(),
            token: self.token.clone(),
        };
        refresh(&account, true, post)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    access_token: String,
    client_token: String,
    selected_profile: Option<Profile>,
    #[serde(default)]
    available_profiles: Vec<Profile>,
}

pub(super) fn root(input: &str) -> Result<String> {
    let bad = tr!("请输入不含账户信息、查询参数或片段的 HTTPS 验证服务地址。");
    let mut url = Url::parse(input.trim()).map_err(|_| anyhow::anyhow!(bad))?;
    ensure!(
        url.scheme() == "https"
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "{bad}"
    );

    if !url.path().ends_with('/') {
        url.path_segments_mut().unwrap().push("");
    }

    Ok(url.to_string())
}

fn metadata(server: &str) -> Result<Vec<u8>> {
    let response = microsoft::send(
        microsoft::agent().get(root(server)?).call(),
        tr!("外置验证服务"),
    )?;
    let bytes = microsoft::require(response, tr!("外置验证服务"))?
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_vec()
        .map_err(|_| anyhow::anyhow!(tr!("验证服务元数据无效。")))?;
    let data: Value =
        serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!(tr!("验证服务元数据无效。")))?;

    ensure!(
        data.is_object()
            && (data["meta"].is_object()
                || data["skinDomains"].is_array()
                || data["signaturePublickey"].is_string()),
        tr!("请填写 Yggdrasil API 根地址。")
    );

    Ok(bytes)
}

type Reply = Result<ureq::http::Response<ureq::Body>>;

fn post(server: &str, method: &str, body: &Value) -> Reply {
    let url = format!("{}authserver/{method}", root(server)?);

    microsoft::send(
        microsoft::agent()
            .post(url)
            .header("Content-Type", "application/json")
            .send(serde_json::to_vec(body)?.as_slice()),
        tr!("外置验证服务"),
    )
}

fn parse(server: String, client: &str, reply: Response) -> Result<Login> {
    ensure!(
        reply.client_token == client
            && !client.is_empty()
            && !reply.access_token.is_empty()
            && reply.access_token.len() <= 16384
            && !reply.access_token.chars().any(char::is_control),
        tr!("验证服务返回的令牌无效。")
    );
    let valid = |p: &Profile| !p.id.is_nil() && super::offline_name_error(&p.name).is_none();
    if let Some(profile) = reply.selected_profile {
        ensure!(valid(&profile), tr!("验证服务返回的角色无效。"));
        return Ok(Login::Complete(Account {
            server,
            profile,
            client: client.to_owned(),
            token: reply.access_token,
        }));
    }

    let profiles = reply.available_profiles;
    ensure!(
        !profiles.is_empty(),
        tr!("该账户没有角色，请先在皮肤站创建角色。")
    );
    let mut ids = std::collections::HashSet::new();
    ensure!(
        profiles.len() <= 256 && profiles.iter().all(|p| valid(p) && ids.insert(p.id)),
        tr!("验证服务返回的角色无效。")
    );

    Ok(Login::Choose(Choices {
        profiles,
        server,
        client: client.to_owned(),
        token: reply.access_token,
    }))
}

pub fn login(server: &str, user: &str, password: &str) -> Result<Login> {
    let server = root(server)?;
    ensure!(
        !user.trim().is_empty() && !password.is_empty(),
        tr!("请填写外置账户和密码。")
    );
    metadata(&server)?;
    let client = Uuid::new_v4().simple().to_string();
    let response = post(
        &server,
        "authenticate",
        &json!({"agent":{"name":"Minecraft","version":1},
        "username":user.trim(),"password":password,"clientToken":client,"requestUser":true}),
    )?;

    if response.status().as_u16() == 403 {
        bail!(tr!("外置登录失败，请检查账户和密码。"));
    }

    let response = microsoft::require(response, tr!("外置验证服务"))?;

    parse(server, &client, microsoft::json_body(response)?)
}

fn tokens(account: &Account) -> Value {
    json!({"accessToken":account.token,"clientToken":account.client})
}

fn refresh(
    account: &Account,
    bind: bool,
    send: impl FnOnce(&str, &str, &Value) -> Reply,
) -> Result<Account> {
    let mut data = tokens(account);
    if bind {
        data["selectedProfile"] =
            json!({"id":account.profile.id.simple().to_string(),"name":account.profile.name});
    }

    let response = send(&account.server, "refresh", &data)?;
    if response.status().as_u16() == 403 {
        return Err(ReauthorizationRequired.into());
    }

    let response = microsoft::require(response, tr!("外置验证服务"))?;
    let Login::Complete(next) = parse(
        account.server.clone(),
        &account.client,
        microsoft::json_body(response)?,
    )?
    else {
        return Err(ReauthorizationRequired.into());
    };

    ensure!(
        next.profile.id == account.profile.id,
        tr!("验证服务切换了角色，请重新登录。")
    );

    Ok(next)
}

fn validate(
    account: &Account,
    mut send: impl FnMut(&str, &str, &Value) -> Reply,
) -> Result<Account> {
    let response = send(&account.server, "validate", &tokens(account))?;
    match response.status().as_u16() {
        204 => Ok(account.clone()),
        403 => refresh(account, false, send),
        _ => bail!(tr!("外置登录验证失败，请稍后重试。")),
    }
}

type Slot = Arc<Mutex<()>>;
static SLOTS: LazyLock<Mutex<HashMap<Uuid, Slot>>> = LazyLock::new(Default::default);

pub fn session(key: Uuid) -> Result<Account> {
    let slot = SLOTS.lock().unwrap().entry(key).or_default().clone();
    let _guard = slot.lock().unwrap();
    let old = store::load_accounts()?
        .external
        .into_iter()
        .find(|a| a.key() == key)
        .context(tr!("该账户已被修改或移除"))?;
    let next = validate(&old, post)?;

    if old != next {
        store::update_accounts(|saved| replace(saved, &old, &next))?;
    } else {
        ensure!(
            store::load_accounts()?.external.contains(&old),
            tr!("该账户已被修改或移除")
        );
    }

    Ok(next)
}

fn replace(saved: &mut store::Accounts, old: &Account, next: &Account) -> Result<()> {
    let current = saved
        .external
        .iter_mut()
        .find(|a| *a == old)
        .context(tr!("该账户已被修改或移除"))?;
    ensure!(
        next.key() == old.key(),
        tr!("验证服务切换了角色，请重新登录。")
    );
    *current = next.clone();
    Ok(())
}

pub fn restore(key: Uuid) -> Result<String> {
    Ok(session(key)?.profile.name)
}

pub fn agent(account: &Account) -> Result<super::agent::Agent> {
    let encoded = STANDARD.encode(metadata(&account.server)?);

    Ok(super::agent::Agent {
        jar: super::agent::authlib()?,
        argument: Some(account.server.clone()),
        properties: vec![
            "-Dauthlibinjector.side=client".into(),
            format!("-Dauthlibinjector.yggdrasil.prefetched={encoded}"),
        ],
    })
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/external.rs"]
mod tests;

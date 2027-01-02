//! Offline skins stay in private account storage. Only an explicit online action
//! sends pixels to the fixed Minecraft Services endpoint.
use super::{
    agent,
    microsoft::{self, PROFILE},
    store,
};
use anyhow::{Context as _, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{GenericImageView, ImageFormat};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path};
use uuid::Uuid;

pub mod capes;
mod layers;
pub mod library;
pub mod names;
mod preview;
pub use layers::has_hat;
pub use preview::CapeTexture;

pub(super) const MAX: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    Classic,
    Slim,
}
impl Model {
    fn value(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Slim => "slim",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skin {
    pub(super) png: String,
    pub model: Model,
}

impl Skin {
    // Vanilla Java Edition player textures, in their original arm variants.
    pub fn builtin(model: Model) -> Result<Self> {
        let bytes: &[u8] = match model {
            Model::Classic => include_bytes!("../../../../core/assets/skins/steve.png"),
            Model::Slim => include_bytes!("../../../../core/assets/skins/alex.png"),
        };
        Self::new(bytes, model)
    }

    pub fn load(path: &Path, model: Model) -> Result<Self> {
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX + 1)
            .read_to_end(&mut bytes)?;
        Self::new(&bytes, model)
    }

    pub(super) fn new(bytes: &[u8], model: Model) -> Result<Self> {
        let image = decode(bytes, model)?;

        // Re-encode the pixels to avoid publishing embedded metadata or trailing bytes.
        let mut output = std::io::Cursor::new(Vec::new());
        image.to_rgba8().write_to(&mut output, ImageFormat::Png)?;

        Ok(Self {
            png: STANDARD.encode(output.into_inner()),
            model,
        })
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        ensure!(self.png.len() <= 2 * MAX as usize, tr!("皮肤文件过大。"));
        Ok(STANDARD.decode(&self.png)?)
    }

    pub fn pixels(&self) -> Result<Vec<u8>> {
        let data = self.bytes()?;
        decode(&data, self.model)?;
        Ok(data)
    }

    pub fn rgba(&self) -> Result<image::RgbaImage> {
        Ok(decode(&self.bytes()?, self.model)?.to_rgba8())
    }

    pub fn portrait(&self) -> Result<Vec<u8>> {
        super::head::from_skin(self)
    }
}

fn decode(bytes: &[u8], model: Model) -> Result<image::DynamicImage> {
    ensure!(bytes.len() <= MAX as usize, tr!("皮肤文件过大。"));
    let invalid = tr!("请选择 64×64 或 64×32 的 PNG 皮肤。");
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), ImageFormat::Png);
    let size = reader.into_dimensions().context(invalid)?;

    ensure!(matches!(size, (64, 64) | (64, 32)), "{invalid}");
    ensure!(
        size.1 == 64 || model == Model::Classic,
        tr!("64×32 皮肤仅支持粗手臂。")
    );
    let image = image::load_from_memory_with_format(bytes, ImageFormat::Png).context(invalid)?;
    ensure!(image.dimensions() == size, "{invalid}");

    Ok(image)
}

pub fn offline_profile(uuid: Uuid) -> Result<super::OfflineProfile> {
    store::load_accounts()?
        .profiles
        .into_iter()
        .find(|p| p.uuid == uuid)
        .context(tr!("该离线账户已被修改或移除"))
}

pub fn offline_agent(uuid: Uuid, dir: &Path, assets: &Path) -> Result<Option<agent::Agent>> {
    profile_agent(offline_profile(uuid)?, dir, assets).map(Some)
}

fn profile_agent(
    profile: super::OfflineProfile,
    dir: &Path,
    assets: &Path,
) -> Result<agent::Agent> {
    let uuid = profile.uuid;

    // A missing library file must not prevent an offline launch.
    let cape = profile.cape.and_then(|id| capes::pixels(id).ok());
    let skin = match profile.skin {
        Some(skin) => skin,
        // Modern clients choose from more defaults than the launcher preview.
        None => super::head::default_skin(uuid)?,
    };

    local_agent(uuid, dir, assets, &skin, cape.as_deref())
}

fn seed_texture(assets: &Path, png: &[u8]) -> Result<url::Url> {
    use sha1::{Digest as _, Sha1};
    use std::io::Write;

    let hash = hex::encode(sha2::Sha256::digest(png));

    // Older clients key skins by the URL basename. Newer clients use
    // Guava sha1().hashUnencodedChars(basename), i.e. UTF-16LE.
    let key = hex::encode(Sha1::digest(
        hash.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    ));

    for name in [&hash, &key] {
        let bucket = assets.join("skins").join(&name[..2]);
        fs::create_dir_all(&bucket)?;
        let path = bucket.join(name);
        if fs::read(&path).is_ok_and(|bytes| bytes == png) {
            continue;
        }

        let mut pending = tempfile::NamedTempFile::new_in(&bucket)?;
        pending.write_all(png)?;
        pending.persist(path)?;
    }

    let path = assets.join("skins").join(&hash[..2]).join(hash);

    url::Url::from_file_path(path.canonicalize()?)
        .ok()
        .context(tr!("账户组件路径无效。"))
}

fn local_agent(
    uuid: Uuid,
    dir: &Path,
    assets: &Path,
    skin: &Skin,
    cape: Option<&[u8]>,
) -> Result<agent::Agent> {
    let url = seed_texture(assets, &skin.pixels()?)?;
    let mut properties = vec![
        format!("-Dbamboo.skin.url={url}"),
        format!("-Dbamboo.skin.uuid={uuid}"),
        format!("-Dbamboo.skin.model={}", skin.model.value()),
    ];

    if let Some(cape) = cape {
        properties.push(format!("-Dbamboo.cape.url={}", seed_texture(assets, cape)?));
    }

    let jar = dir.join("bamboo-skin.jar");
    fs::write(
        &jar,
        include_bytes!("../../../../core/assets/bamboo-skin.jar"),
    )?;

    Ok(agent::Agent {
        jar,
        argument: None,
        properties,
    })
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Cape {
    pub id: Uuid,
    pub alias: String,
    #[serde(default)]
    url: String,
    state: String,
}
impl Cape {
    pub fn active(&self) -> bool {
        self.state == "ACTIVE"
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct RemoteSkin {
    #[serde(default)]
    url: String,
    state: String,
    variant: String,
}
#[derive(Clone, Deserialize, Serialize)]
pub struct Wardrobe {
    id: Uuid,
    #[serde(default)]
    pub capes: Vec<Cape>,
    #[serde(default)]
    skins: Vec<RemoteSkin>,
}
impl Wardrobe {
    pub fn active_model(&self) -> Option<Model> {
        self.skins.iter().find(|s| s.state == "ACTIVE").map(|s| {
            if s.variant == "SLIM" {
                Model::Slim
            } else {
                Model::Classic
            }
        })
    }
}

pub enum Change {
    Upload(Skin),
    Reset,
    Wear(Uuid),
    Hide,
}

fn multipart(skin: &Skin, boundary: &str) -> Result<Vec<u8>> {
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\n{}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\n\
         Content-Type: image/png\r\n\r\n",
        skin.model.value()
    )
    .into_bytes();
    body.extend(skin.pixels()?);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    Ok(body)
}

fn checked(uuid: Uuid, result: Result<microsoft::HttpReply>) -> Result<microsoft::HttpReply> {
    let response = result?;
    if response.status() == 401 {
        store::forget_microsoft_session(uuid);
        bail!(tr!("微软登录已过期，请重试或重新登录。"));
    }

    microsoft::require(response, tr!("Minecraft 玩家资料"))
}

fn wardrobe_path(directory: &Path, id: Uuid) -> std::path::PathBuf {
    directory.join("cache/wardrobes").join(format!("{id}.json"))
}

pub(super) fn forget_wardrobe(directory: &Path, id: Uuid) {
    let _ = fs::remove_file(wardrobe_path(directory, id));
}

fn read_cached(directory: &Path, id: Uuid) -> Option<Wardrobe> {
    let file = fs::File::open(wardrobe_path(directory, id)).ok()?;
    let data: Wardrobe = serde_json::from_reader(file.take(MAX)).ok()?;
    (data.id == id).then_some(data)
}

/// Display only. Authorize changes with the live account session.
pub fn cached_wardrobe(id: Uuid) -> Option<Wardrobe> {
    read_cached(&bamboo_platform::private_data_dir().ok()?, id)
}

impl Wardrobe {
    fn persist(&self, directory: &Path) -> Result<()> {
        // Persist only the typed cosmetic fields, never credentials or arbitrary links.
        let mut data = self.clone();
        for url in data
            .skins
            .iter_mut()
            .map(|s| &mut s.url)
            .chain(data.capes.iter_mut().map(|c| &mut c.url))
        {
            *url = super::head::official_url(url)
                .map(String::from)
                .unwrap_or_default();
        }

        let path = wardrobe_path(directory, self.id);
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut file, &data)?;
        file.persist(path)?;

        Ok(())
    }

    pub fn remember(&self) {
        if let Ok(root) = bamboo_platform::private_data_dir() {
            let _ = self.persist(&root);
        }
    }

    pub fn same_cape(&self, previous: &Self, id: Uuid) -> bool {
        self.capes.iter().any(|c| {
            c.id == id
                && previous.capes.iter().any(|old| {
                    old.id == id
                        && super::head::official_url(&old.url) == super::head::official_url(&c.url)
                })
        })
    }
}

pub fn wardrobe(uuid: Uuid) -> Result<Wardrobe> {
    let session = store::minecraft_session(uuid)?;
    let request = microsoft::client()?
        .get(PROFILE)
        .header("Authorization", format!("Bearer {}", session.token));
    let profile: Wardrobe = microsoft::json_body(checked(
        uuid,
        microsoft::send(request, tr!("Minecraft 玩家资料")),
    )?)?;

    ensure!(profile.id == uuid, tr!("玩家资料与当前账户不匹配。"));

    Ok(profile)
}

impl Wardrobe {
    /// This snapshot was already checked against the signed-in account on load.
    pub fn change_cape(&self, choice: Option<Uuid>) -> Result<()> {
        if let Some(id) = choice {
            ensure!(
                self.capes.iter().any(|cape| cape.id == id),
                tr!("此账户没有该披风。")
            );
        }

        send_change(self.id, choice.map_or(Change::Hide, Change::Wear))?;
        let mut updated = self.clone();
        for cape in &mut updated.capes {
            cape.state = if choice == Some(cape.id) {
                "ACTIVE"
            } else {
                "INACTIVE"
            }
            .into();
        }

        updated.remember();

        Ok(())
    }
}

pub fn change(uuid: Uuid, action: Change) -> Result<()> {
    if let Change::Wear(id) = action {
        return wardrobe(uuid)?.change_cape(Some(id));
    }

    send_change(uuid, action)
}

fn send_change(uuid: Uuid, action: Change) -> Result<()> {
    let session = store::minecraft_session(uuid)?;
    let request = change_request(&session.token, action)?;
    let response = microsoft::execute(request, tr!("Minecraft 玩家资料"));

    checked(uuid, response)?;

    Ok(())
}

fn change_request(token: &str, action: Change) -> Result<reqwest::Request> {
    use reqwest::{Method, header};
    let client = microsoft::client()?;
    let mut bearer = header::HeaderValue::from_str(&format!("Bearer {token}"))?;
    bearer.set_sensitive(true);
    let build = |method, url| {
        client
            .request(method, url)
            .header(header::AUTHORIZATION, bearer)
    };

    Ok(match action {
        Change::Reset => build(Method::DELETE, format!("{PROFILE}/skins/active")).build()?,
        Change::Hide => build(Method::DELETE, format!("{PROFILE}/capes/active")).build()?,
        Change::Wear(id) => build(Method::PUT, format!("{PROFILE}/capes/active"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&serde_json::json!({"capeId":id}))?)
            .build()?,
        Change::Upload(skin) => {
            let boundary = Uuid::new_v4().simple().to_string();

            build(Method::POST, format!("{PROFILE}/skins"))
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(multipart(&skin, &boundary)?)
                .build()?
        }
    })
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/skin.rs"]
mod tests;

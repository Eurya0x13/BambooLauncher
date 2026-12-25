//! Orthographic head portrait. Generated once per account skin without a GPU context.
use super::{
    external, microsoft,
    skin::{Model, Skin},
    store,
};
use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageFormat, Pixel as _, RgbaImage};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
};
use url::Url;
use uuid::Uuid;

const MOJANG: &str = "https://sessionserver.mojang.com/";
const EDGE: u32 = 112;
type Point = (f32, f32);

// The visible front, side and top of a cube share edges. Use the inverse
// projection for nearest-neighbour UVs so each texel keeps its square shape.
fn face(
    out: &mut RgbaImage,
    src: &RgbaImage,
    uv: (u32, u32),
    origin: Point,
    u: Point,
    v: Point,
    light: f32,
) {
    let det = u.0 * v.1 - u.1 * v.0;
    let center = out.width() as f32 * 0.5;
    let overlay = uv.0 >= 32;

    for (x, y, pixel) in out.enumerate_pixels_mut() {
        let dx = x as f32 + 0.5 - center - origin.0;
        let dy = y as f32 + 0.5 - center - origin.1;
        let a = (dx * v.1 - dy * v.0) / det;
        let b = (dy * u.0 - dx * u.1) / det;

        if !(0.0..1.0).contains(&a) || !(0.0..1.0).contains(&b) {
            continue;
        }

        let mut color = *src.get_pixel(uv.0 + (a * 8.) as u32, uv.1 + (b * 8.) as u32);
        if !overlay {
            color[3] = 255;
        }

        for c in &mut color.0[..3] {
            *c = (*c as f32 * light).round().min(255.) as u8;
        }

        pixel.blend(&color);
    }
}

fn render(src: &RgbaImage) -> Result<Vec<u8>> {
    // Supersample edges, keeping the texels themselves unfiltered.
    let mut out = RgbaImage::new(EDGE * 2, EDGE * 2);
    let (sy, cy) = 30f32.to_radians().sin_cos();
    let (sp, cp) = 19f32.to_radians().sin_cos();

    // The unused hat area on old fully opaque skins is often solid black.
    let legacy =
        src.height() == 32 && (0..32).all(|y| (32..64).all(|x| src.get_pixel(x, y)[3] >= 128));

    for (offset, width) in [(0, 8.), (32, 9.)] {
        if legacy && offset != 0 {
            break;
        }

        let side = width * EDGE as f32 * 0.15;
        let u = (cy * side, sp * sy * side);
        let v = (-sy * side, sp * cy * side);
        let down = (0., cp * side);
        let front = ((v.0 - u.0) / 2., (v.1 - u.1 - down.1) / 2.);
        let top = (front.0 - v.0, front.1 - v.1);
        let right = (front.0 + u.0, front.1 + u.1);

        face(&mut out, src, (offset + 8, 0), top, u, v, 1.06);
        face(&mut out, src, (offset + 8, 8), front, u, down, 1.);
        face(
            &mut out,
            src,
            (offset + 16, 8),
            right,
            (-v.0, -v.1),
            down,
            0.77,
        );
    }

    let head = image::imageops::resize(&out, EDGE, EDGE, image::imageops::FilterType::Triangle);
    let mut png = std::io::Cursor::new(Vec::new());
    head.write_to(&mut png, ImageFormat::Png)?;

    Ok(png.into_inner())
}

pub(super) fn from_skin(skin: &Skin) -> Result<Vec<u8>> {
    render(&skin.rgba()?)
}

// Use the low bit of Java UUID.hashCode() for the launcher's two default
// portraits. This never changes the game profile or overwrites a saved skin.
pub fn fallback(id: Uuid) -> Result<Vec<u8>> {
    default_skin(id)?.portrait()
}

pub fn default_skin(id: Uuid) -> Result<Skin> {
    let parity = id
        .as_bytes()
        .chunks_exact(4)
        .fold(0, |hash, part| hash ^ part[3])
        & 1;

    let model = if parity == 0 {
        Model::Classic
    } else {
        Model::Slim
    };

    Skin::builtin(model)
}

fn texture_url(server: &str, profile_id: Uuid, profile: &Value) -> Option<Option<Url>> {
    if profile.get("id")?.as_str()?.parse::<Uuid>().ok()? != profile_id {
        return None;
    }

    let encoded = profile["properties"]
        .as_array()?
        .iter()
        .find(|p| p["name"] == "textures")?["value"]
        .as_str()?;
    let textures: Value = serde_json::from_slice(&STANDARD.decode(encoded).ok()?).ok()?;

    if let Some(id) = textures.get("profileId")
        && id.as_str()?.parse::<Uuid>().ok()? != profile_id
    {
        return None;
    }

    let textures = textures["textures"].as_object()?;
    match textures.get("SKIN") {
        None => Some(None),
        Some(skin) => checked_texture_url(server, skin["url"].as_str()?).map(Some),
    }
}

fn checked_texture_url(server: &str, raw: &str) -> Option<Url> {
    let mut url = Url::parse(raw).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return None;
    }

    // Never follow an untrusted texture link off-site. Mojang may still list
    // its CDN as HTTP in the public profile. Only fetch it over HTTPS.
    if url.host_str() == Some("textures.minecraft.net")
        && url.port().is_none()
        && matches!(url.scheme(), "http" | "https")
    {
        let digest = url.path().strip_prefix("/texture/")?;
        if digest.is_empty()
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            || url.query().is_some()
        {
            return None;
        }

        url.set_scheme("https").ok()?;
    } else if url.scheme() != "https"
        || server == MOJANG
        || url.origin() != Url::parse(server).ok()?.origin()
    {
        return None;
    }

    Some(url)
}

// One private, atomically replaced record per launcher account. Texture URLs
// can contain signed parameters, so only retain their digest.
#[derive(serde::Serialize, serde::Deserialize)]
struct Portrait {
    source: [u8; 32],
    png: String,
}

fn path(directory: &Path, key: Uuid) -> PathBuf {
    directory.join("cache/heads").join(format!("{key}.json"))
}

fn read(path: &Path) -> Option<([u8; 32], Vec<u8>)> {
    let file = fs::File::open(path).ok()?;
    let record: Portrait = serde_json::from_reader(file.take(96 * 1024)).ok()?;
    let png = STANDARD.decode(record.png).ok()?;
    let reader = image::ImageReader::with_format(std::io::Cursor::new(&png), ImageFormat::Png);

    if reader.into_dimensions().ok()? != (EDGE, EDGE) {
        return None;
    }

    image::load_from_memory_with_format(&png, ImageFormat::Png).ok()?;

    Some((record.source, png))
}

fn write(path: &Path, source: [u8; 32], png: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(
        &mut file,
        &Portrait {
            source,
            png: STANDARD.encode(png),
        },
    )?;
    file.persist(path)?;

    Ok(())
}

pub fn cached(key: Uuid) -> Option<Vec<u8>> {
    read(&path(&bamboo_platform::private_data_dir().ok()?, key)).map(|(_, png)| png)
}

pub(super) fn forget(directory: &Path, key: Uuid) {
    let _ = fs::remove_file(path(directory, key));
}

fn resolve(
    path: &Path,
    source: [u8; 32],
    render: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    if let Some((previous, png)) = read(path)
        && previous == source
    {
        return Some(png);
    }

    let png = render()?;

    // A full or read-only cache must not prevent the avatar from displaying.
    let _ = write(path, source, &png);

    Some(png)
}

fn local(path: &Path, key: Uuid, skin: Option<&Skin>) -> Option<Vec<u8>> {
    match skin {
        Some(skin) => resolve(path, Sha256::digest(skin.png.as_bytes()).into(), || {
            skin.portrait().ok()
        }),
        None => resolve(path, Sha256::digest(b"default-v1").into(), || {
            fallback(key).ok()
        }),
    }
}

pub fn saved(key: Uuid) -> Option<Vec<u8>> {
    let root = bamboo_platform::private_data_dir().ok()?;
    let path = path(&root, key);
    let saved = store::load_accounts().ok()?;

    if let Some(profile) = saved.profiles.iter().find(|p| p.uuid == key) {
        return local(&path, key, profile.skin.as_ref());
    }

    let (server, id) = if saved.microsoft.iter().any(|a| a.uuid == key) {
        (MOJANG.to_owned(), key)
    } else {
        let a = saved.external.iter().find(|a| a.key() == key)?;
        (external::root(&a.server).ok()?, a.profile.id)
    };

    // Profile lookups use only the public player UUID, never a session token.
    let client = microsoft::client().ok()?;

    let prefix = if server == MOJANG {
        ""
    } else {
        "sessionserver/"
    };

    let response = microsoft::send(
        client.get(format!(
            "{server}{prefix}session/minecraft/profile/{}",
            id.simple()
        )),
        tr!("Minecraft 玩家资料"),
    )
    .ok()?;

    if response.status() != 200 {
        return None;
    }

    let profile: Value = microsoft::json_body(response).ok()?;
    let Some(url) = texture_url(&server, id, &profile)? else {
        return local(&path, key, None);
    };

    remote(&root, &path, url, download_texture)
}

fn remote(
    root: &Path,
    path: &Path,
    url: Url,
    fetch: impl FnOnce(Url) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let portrait = |bytes: &[u8]| Skin::new(bytes, Model::Classic).ok()?.portrait().ok();
    if url.host_str() == Some("textures.minecraft.net") {
        // Mojang texture paths are content-addressed.
        resolve(path, Sha256::digest(url.as_str()).into(), || {
            cached_texture(root, url, fetch, portrait)
        })
    } else {
        // External servers can replace an image without changing its URL.
        let bytes = fetch(url)?;
        resolve(path, Sha256::digest(&bytes).into(), || portrait(&bytes))
    }
}

pub(super) fn official_url(raw: &str) -> Option<Url> {
    checked_texture_url(MOJANG, raw)
}

pub(super) fn local_texture<T>(raw: &str, decode: impl Fn(&[u8]) -> Option<T>) -> Option<T> {
    cached_texture(
        &bamboo_platform::private_data_dir().ok()?,
        official_url(raw)?,
        |_| None,
        decode,
    )
}

pub(super) fn official_texture<T>(raw: &str, decode: impl Fn(&[u8]) -> Option<T>) -> Option<T> {
    let url = checked_texture_url(MOJANG, raw)?;
    let Ok(root) = bamboo_platform::private_data_dir() else {
        return decode(&download_texture(url)?);
    };

    cached_texture(&root, url, download_texture, decode)
}

// Official CDN paths are immutable. Never cache an external provider's URL here.
fn cached_texture<T>(
    root: &Path,
    url: Url,
    fetch: impl FnOnce(Url) -> Option<Vec<u8>>,
    decode: impl Fn(&[u8]) -> Option<T>,
) -> Option<T> {
    use std::io::Write as _;
    let dir = root.join("cache/textures");
    let file = dir.join(format!("{}.png", hex::encode(Sha256::digest(url.as_str()))));

    if let Ok(source) = fs::File::open(&file) {
        let mut bytes = Vec::new();
        if source
            .take(super::skin::MAX + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes.len() as u64 <= super::skin::MAX
            && let Some(value) = decode(&bytes)
        {
            return Some(value);
        }
    }

    let bytes = fetch(url)?;
    let value = decode(&bytes)?;

    // Read-only caches should never prevent a preview.
    let _ = (|| -> Result<()> {
        fs::create_dir_all(&dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(&bytes)?;
        tmp.persist(file)?;

        Ok(())
    })();

    Some(value)
}

fn download_texture(url: Url) -> Option<Vec<u8>> {
    let client = microsoft::client().ok()?;
    let response = microsoft::send_limited(
        client.get(url.as_str()),
        tr!("皮肤纹理"),
        super::skin::MAX as usize,
    )
    .ok()?;
    (response.status() == 200).then_some(response.body)
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/head.rs"]
mod tests;

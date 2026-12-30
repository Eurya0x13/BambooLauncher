//! Shared local copies. Only the equipped id belongs to an offline profile.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Cursor;

#[derive(Serialize, Deserialize)]
struct File {
    alias: String,
    png: String,
}

#[derive(Clone)]
pub struct LocalCape {
    pub id: Uuid,
    pub alias: String,
    pub texture: CapeTexture,
}

// Keep the same pixel identity for the library, re-imports and the launch agent.
// Resolve labels separately so switching language never changes an equipped id.
const ART: [&[u8]; 3] = [
    include_bytes!("../../../../../core/assets/capes/sprout.png"),
    include_bytes!("../../../../../core/assets/capes/moon.png"),
    include_bytes!("../../../../../core/assets/capes/panda.png"),
];

static BUILTINS: std::sync::LazyLock<[LocalCape; 3]> = std::sync::LazyLock::new(|| {
    ART.map(|bytes| decode(String::new(), bytes).expect("valid bundled cape texture"))
});

fn labels() -> [&'static str; 3] {
    [tr!("青竹初生"), tr!("竹林月色"), tr!("抱竹团子")]
}

pub fn is_builtin(id: Uuid) -> bool {
    BUILTINS.iter().any(|c| c.id == id)
}

fn builtin(index: usize) -> LocalCape {
    LocalCape {
        alias: labels()[index].to_owned(),
        ..BUILTINS[index].clone()
    }
}

fn directory() -> Result<std::path::PathBuf> {
    Ok(bamboo_platform::private_data_dir()?.join("capes"))
}

fn decode(alias: String, bytes: &[u8]) -> Result<LocalCape> {
    let invalid = tr!("请选择不超过 1 MiB 的 64×32 PNG 披风。");
    ensure!(bytes.len() <= MAX as usize, "{invalid}");
    let texture = CapeTexture::decode(bytes).context(invalid)?;
    let hash = Sha256::digest(texture.rgba().as_raw());
    let id = Uuid::from_slice(&hash[..16])?;

    Ok(LocalCape { id, alias, texture })
}

fn encode(texture: &CapeTexture) -> Result<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    texture.rgba().write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

pub fn import(path: &Path) -> Result<LocalCape> {
    save(path, &directory()?)
}

fn save(path: &Path, dir: &Path) -> Result<LocalCape> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX + 1)
        .read_to_end(&mut bytes)?;
    let mut cape = decode(String::new(), &bytes)?;

    // A renamed source file is still the same cape across every offline profile.
    if let Ok(existing) = read(dir, cape.id) {
        return Ok(existing);
    }

    cape.alias = names::imported(&dir.join(format!("{}.json", cape.id)), path, &labels())?;
    write(dir, &cape)?;

    Ok(cape)
}

pub fn rename(id: Uuid, alias: &str) -> Result<()> {
    rename_in(&directory()?, id, alias)
}

fn rename_in(dir: &Path, id: Uuid, alias: &str) -> Result<()> {
    ensure!(!is_builtin(id), tr!("内置披风不能修改或移除。"));
    let mut cape = read(dir, id)?;
    cape.alias = names::rename(&dir.join(format!("{id}.json")), alias, &labels())?;
    write(dir, &cape)
}

fn write(dir: &Path, cape: &LocalCape) -> Result<()> {
    let file = File {
        alias: cape.alias.clone(),
        png: STANDARD.encode(encode(&cape.texture)?),
    };
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut temp, &file)?;
    temp.persist(dir.join(format!("{}.json", cape.id)))?;

    Ok(())
}

fn read(dir: &Path, id: Uuid) -> Result<LocalCape> {
    if let Some(index) = BUILTINS.iter().position(|c| c.id == id) {
        return Ok(builtin(index));
    }

    let file: File =
        serde_json::from_reader(fs::File::open(dir.join(format!("{id}.json")))?.take(2 * MAX))?;
    let cape = decode(file.alias, &STANDARD.decode(file.png)?)?;
    ensure!(cape.id == id, tr!("暂时无法预览披风"));

    Ok(cape)
}

pub fn entries() -> Result<Vec<LocalCape>> {
    entries_in(&directory()?)
}

/// Read the list without decoding or re-encoding any user-provided pixels.
/// The texture is verified against its ID when it is requested.
pub fn catalog() -> Result<Vec<(Uuid, String)>> {
    catalog_in(&directory()?)
}

pub fn local_texture(id: Uuid) -> Result<CapeTexture> {
    Ok(read(&directory()?, id)?.texture)
}

fn catalog_in(dir: &Path) -> Result<Vec<(Uuid, String)>> {
    #[derive(Deserialize)]
    struct Label {
        alias: String,
    }

    let mut items = Vec::new();
    if dir.try_exists()? {
        for file in fs::read_dir(dir)? {
            let file = file?;
            let path = file.path();

            if file.file_type()?.is_file()
                && path.extension().is_some_and(|ext| ext == "json")
                && let Some(id) = path.file_stem().and_then(|s| s.to_str()?.parse().ok())
                && !is_builtin(id)
                && let Ok(file) = fs::File::open(path)
                && let Ok(label) =
                    serde_json::from_reader::<_, Label>(std::io::BufReader::new(file.take(2 * MAX)))
            {
                items.push((id, label.alias));
            }
        }
    }

    items.sort_by(|a, b| a.1.cmp(&b.1));
    let builtin = BUILTINS
        .iter()
        .zip(labels())
        .map(|(c, name)| (c.id, name.to_owned()));
    Ok(builtin.chain(items).collect())
}

fn entries_in(dir: &Path) -> Result<Vec<LocalCape>> {
    Ok(catalog_in(dir)?
        .into_iter()
        .filter_map(|(id, _)| read(dir, id).ok())
        .collect())
}

pub(super) fn pixels(id: Uuid) -> Result<Vec<u8>> {
    encode(&read(&directory()?, id)?.texture)
}

pub fn equip(uuid: Uuid, id: Option<Uuid>) -> Result<()> {
    store::update_accounts(|users| {
        if let Some(id) = id {
            read(&directory()?, id)?;
        }

        users.set_cape(uuid, id)
    })?;
    Ok(())
}

pub fn remove(id: Uuid) -> Result<()> {
    ensure!(!is_builtin(id), tr!("内置披风不能修改或移除。"));
    let path = directory()?.join(format!("{id}.json"));
    store::update_accounts(|users| {
        ensure!(
            !users.profiles.iter().any(|p| p.cape == Some(id)),
            tr!("请先在所有离线账户中隐藏这件披风。")
        );
        fs::remove_file(path)?;
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_defers_texture_validation_until_visible() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let id = Uuid::nil();
        let path = dir.path().join(format!("{id}.json"));
        fs::write(&path, r#"{"alias":"Visible","png":"invalid"}"#)?;

        let entries = catalog_in(dir.path())?;
        assert_eq!(entries.last().unwrap(), &(id, "Visible".to_owned()));
        assert!(read(dir.path(), id).is_err());
        assert_eq!(entries_in(dir.path())?.len(), ART.len());
        Ok(())
    }

    #[test]
    fn builtins_load_without_files_and_reimport_by_pixels() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("library");
        let entries = entries_in(&dir)?;

        assert_eq!(entries.len(), ART.len());
        let mut seen = std::collections::HashSet::new();
        for cape in entries {
            assert!(seen.insert(cape.id) && is_builtin(cape.id));
            let path = temp.path().join("copy.png");
            fs::write(&path, encode(&cape.texture)?)?;
            assert_eq!(save(&path, &dir)?.id, cape.id);
            assert_eq!(read(&dir, cape.id)?.alias, cape.alias);
            assert!(rename_in(&dir, cape.id, "x").is_err());
            assert!(remove(cape.id).is_err());

            for y in 1..=16 {
                for x in 0..22 {
                    assert_eq!(cape.texture.rgba().get_pixel(x, y)[3], 255);
                }
            }
        }

        assert!(!dir.exists());

        Ok(())
    }

    #[test]
    fn import_validates_and_deduplicates_pixels() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("library");
        let path = temp.path().join("cape.png");

        fs::write(&path, b"invalid")?;
        assert!(save(&path, &dir).is_err());
        fs::write(&path, Skin::builtin(Model::Slim)?.pixels()?)?;
        assert!(save(&path, &dir).is_err());
        image::RgbaImage::from_pixel(64, 32, image::Rgba([45, 55, 65, 255])).save(&path)?;
        let cape = save(&path, &dir)?;
        assert_eq!(save(&path, &dir)?.id, cape.id);
        let copy = temp.path().join("Copy.png");
        fs::copy(&path, &copy)?;
        assert_eq!(save(&copy, &dir)?.alias, "cape");
        assert_eq!(read(&dir, cape.id)?.alias, "cape");
        fs::write(dir.join(format!("{}.json", cape.id)), b"broken")?;
        assert_eq!(save(&copy, &dir)?.alias, "Copy");
        assert_eq!(fs::read_dir(&dir)?.count(), 1);
        rename_in(&dir, cape.id, "  Bamboo  ")?;
        assert_eq!(save(&path, &dir)?.alias, "Bamboo");
        assert_eq!(read(&dir, cape.id)?.texture.rgba(), cape.texture.rgba());

        Ok(())
    }
}

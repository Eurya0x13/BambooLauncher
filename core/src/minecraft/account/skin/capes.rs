//! Shared local copies. Only the equipped id belongs to an offline profile.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Cursor;

#[derive(Serialize, Deserialize)]
struct File {
    alias: String,
    png: String,
}

pub struct LocalCape {
    pub id: Uuid,
    pub alias: String,
    pub texture: CapeTexture,
}

fn directory() -> Result<std::path::PathBuf> {
    Ok(crate::minecraft::private_data_dir()?.join("capes"))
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
    cape.alias = names::imported(&dir.join(format!("{}.json", cape.id)), path, &[])?;
    write(dir, &cape)?;
    Ok(cape)
}

pub fn rename(id: Uuid, alias: &str) -> Result<()> {
    rename_in(&directory()?, id, alias)
}

fn rename_in(dir: &Path, id: Uuid, alias: &str) -> Result<()> {
    let mut cape = read(dir, id)?;
    cape.alias = names::rename(&dir.join(format!("{id}.json")), alias, &[])?;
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
    let file: File =
        serde_json::from_reader(fs::File::open(dir.join(format!("{id}.json")))?.take(2 * MAX))?;
    let cape = decode(file.alias, &STANDARD.decode(file.png)?)?;
    ensure!(cape.id == id, tr!("暂时无法预览披风"));
    Ok(cape)
}

pub fn entries() -> Result<Vec<LocalCape>> {
    let dir = directory()?;
    let mut items = Vec::new();
    if dir.try_exists()? {
        for file in fs::read_dir(&dir)? {
            let file = file?;
            let path = file.path();
            if file.file_type()?.is_file()
                && path.extension().is_some_and(|ext| ext == "json")
                && let Some(id) = path.file_stem().and_then(|s| s.to_str()?.parse().ok())
                && let Ok(cape) = read(&dir, id)
            {
                items.push(cape);
            }
        }
    }
    items.sort_by(|a, b| a.alias.cmp(&b.alias));
    Ok(items)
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

//! Local copies are shared by this launcher's accounts. Equipping a skin is
//! a separate action, so removing a library entry never changes the profile.
use super::*;
use sha2::{Digest, Sha256};
use std::io::BufReader;

const BUILTINS: &[&str] = &["Steve", "Alex"];

#[derive(Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub skin: Skin,
}

impl Entry {
    fn filename(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(self.skin.model.value());
        hash.update(self.skin.png.as_bytes());
        format!("{}.json", hex::encode(hash.finalize()))
    }

    fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, self)?;
        file.persist(dir.join(self.filename()))?;

        Ok(())
    }

    pub fn import(path: &Path, model: Model) -> Result<Self> {
        Self::import_in(path, model, &directory()?)
    }

    fn import_in(path: &Path, model: Model, dir: &Path) -> Result<Self> {
        let mut entry = Self {
            name: String::new(),
            skin: Skin::load(path, model)?,
        };
        let file = dir.join(entry.filename());

        if let Some(existing) = entry.existing(&file)? {
            return Ok(existing);
        }

        if entry.skin == Skin::builtin(model)? {
            entry.name = match model {
                Model::Classic => "Steve",
                Model::Slim => "Alex",
            }
            .into();
            return Ok(entry);
        }

        entry.name = names::imported(&file, path, BUILTINS)?;
        entry.save(dir)?;

        Ok(entry)
    }

    fn existing(&self, path: &Path) -> Result<Option<Self>> {
        if !path.try_exists()? {
            return Ok(None);
        }

        let reader = BufReader::new(fs::File::open(path)?.take(2 * MAX));

        Ok(serde_json::from_reader::<_, Self>(reader)
            .ok()
            .filter(|item| item.skin == self.skin))
    }

    pub fn rename(&self, name: &str) -> Result<()> {
        self.rename_in(&directory()?, name)
    }

    fn rename_in(&self, dir: &Path, name: &str) -> Result<()> {
        let path = dir.join(self.filename());
        let mut entry = self
            .existing(&path)?
            .context(tr!("该素材已被移除或损坏。"))?;
        entry.name = names::rename(&path, name, BUILTINS)?;
        entry.save(dir)
    }

    /// Keep a recoverable local copy before replacing the official texture.
    /// An existing import retains its name, even after switching back and forth.
    pub fn preserve(&self) -> Result<()> {
        self.preserve_in(&directory()?)
    }

    fn preserve_in(&self, dir: &Path) -> Result<()> {
        let path = dir.join(self.filename());
        if self.existing(&path)?.is_some() {
            return Ok(());
        }

        self.save(dir)
    }

    pub fn remove(&self) -> Result<()> {
        fs::remove_file(directory()?.join(self.filename()))?;
        Ok(())
    }
}

fn directory() -> Result<std::path::PathBuf> {
    Ok(bamboo_platform::private_data_dir()?.join("skins"))
}

/// Inspect the content-addressed entries without inflating every PNG.
/// Callers must validate pixels before using a selected or visible entry.
pub fn catalog() -> Result<Vec<Entry>> {
    catalog_in(&directory()?)
}

fn catalog_in(dir: &Path) -> Result<Vec<Entry>> {
    if !dir.try_exists()? {
        return Ok(Vec::new());
    }

    let mut entries = Vec::new();
    for file in fs::read_dir(dir)? {
        let file = file?;
        if !file.file_type()?.is_file() || file.path().extension().is_none_or(|ext| ext != "json") {
            continue;
        }

        let reader = BufReader::new(fs::File::open(file.path())?.take(2 * MAX));
        if let Ok(entry) = serde_json::from_reader::<_, Entry>(reader)
            && file.file_name() == std::ffi::OsStr::new(&entry.filename())
        {
            entries.push(entry);
        }
    }

    entries.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.skin.model.value().cmp(b.skin.model.value()))
    });

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(dir: &Path) -> Result<Vec<Entry>> {
        Ok(read_decoded(dir)?
            .into_iter()
            .map(|(entry, _)| entry)
            .collect())
    }

    fn read_decoded(dir: &Path) -> Result<Vec<(Entry, image::RgbaImage)>> {
        Ok(catalog_in(dir)?
            .into_iter()
            .filter_map(|entry| entry.skin.rgba().ok().map(|atlas| (entry, atlas)))
            .collect())
    }

    #[test]
    fn repeated_import_keeps_original_skin_name_and_repairs_corrupt_entries() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("skins");
        let original = temp.path().join("Original.png");
        let copy = temp.path().join("Copy.png");

        image::RgbaImage::from_pixel(64, 64, image::Rgba([18, 74, 91, 255])).save(&original)?;
        fs::copy(&original, &copy)?;
        let first = Entry::import_in(&original, Model::Slim, &dir)?;
        assert_eq!(Entry::import_in(&copy, Model::Slim, &dir)?.name, "Original");
        assert_eq!(read(&dir)?[0].name, "Original");
        fs::write(dir.join(first.filename()), b"broken")?;
        assert_eq!(Entry::import_in(&copy, Model::Slim, &dir)?.name, "Copy");
        assert_eq!(read(&dir)?.len(), 1);

        Ok(())
    }

    #[test]
    fn renaming_retains_identity_and_never_recreates_a_removed_skin() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let file = dir.join("Rain.png");

        image::RgbaImage::from_pixel(64, 64, image::Rgba([18, 74, 91, 255])).save(&file)?;
        let slim = Entry::import_in(&file, Model::Slim, dir)?;
        let classic = Entry::import_in(&file, Model::Classic, dir)?;
        assert_eq!(classic.name, "Rain (2)");
        assert!(slim.rename_in(dir, "RAIN (2)").is_err());
        assert!(slim.rename_in(dir, "Alex").is_err());
        slim.rename_in(dir, "  竹雨  ")?;
        let again = Entry::import_in(&file, Model::Slim, dir)?;
        assert_eq!(again.name, "竹雨");
        assert_eq!(again.skin, slim.skin);
        fs::remove_file(dir.join(slim.filename()))?;
        assert!(slim.rename_in(dir, "Rain").is_err());
        assert_eq!(read(dir)?.len(), 1);

        Ok(())
    }

    #[test]
    fn previous_official_skins_survive_switching_and_keep_import_names() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let old = Entry {
            name: "Jade · 01".into(),
            skin: Skin::builtin(Model::Slim)?,
        };
        let mut other = Entry {
            name: "Personal".into(),
            skin: Skin::builtin(Model::Classic)?,
        };

        other.save(dir.path())?;
        old.preserve_in(dir.path())?;
        other.name = "Jade · 02".into();
        other.preserve_in(dir.path())?;
        old.preserve_in(dir.path())?;
        let items = read(dir.path())?;
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|item| item.skin == old.skin));
        assert!(
            items
                .iter()
                .any(|item| item.skin == other.skin && item.name == "Personal")
        );
        fs::write(dir.path().join(old.filename()), b"bad")?;
        old.preserve_in(dir.path())?;
        assert_eq!(read(dir.path())?.len(), 2);
        assert!(old.preserve_in(&dir.path().join(other.filename())).is_err());

        Ok(())
    }

    #[test]
    fn catalog_only_accepts_entries_with_matching_content_names() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let entry = Entry {
            name: "Visible".into(),
            skin: Skin::builtin(Model::Slim)?,
        };
        entry.save(dir.path())?;
        fs::copy(
            dir.path().join(entry.filename()),
            dir.path().join("wrong.json"),
        )?;

        let entries = catalog_in(dir.path())?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].skin, entry.skin);
        assert_eq!(entries[0].skin.rgba()?, entry.skin.rgba()?);
        Ok(())
    }

    #[test]
    fn gallery_keeps_validated_pixels_and_skips_bad_textures() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut entry = Entry {
            name: "Test".into(),
            skin: Skin::builtin(Model::Slim)?,
        };
        entry.save(dir.path())?;
        let expected = entry.skin.rgba()?;
        entry.skin.png = "bad".into();
        entry.save(dir.path())?;
        let items = read_decoded(dir.path())?;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].1, expected);

        Ok(())
    }

    #[test]
    fn local_copies_deduplicate_by_pixels_and_model() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut entry = Entry {
            name: "Jade".into(),
            skin: Skin::builtin(Model::Classic)?,
        };
        entry.save(dir.path())?;
        entry.save(dir.path())?;
        assert_eq!(read(dir.path())?.len(), 1);
        entry.skin.model = Model::Slim;
        entry.save(dir.path())?;
        fs::write(dir.path().join("broken.json"), b"bad")?;
        assert_eq!(read(dir.path())?.len(), 2);
        fs::remove_file(dir.path().join(entry.filename()))?;
        assert_eq!(read(dir.path())?[0].skin.model, Model::Classic);

        Ok(())
    }
}

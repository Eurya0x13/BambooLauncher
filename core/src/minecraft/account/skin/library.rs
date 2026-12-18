//! Local copies are shared by this launcher's accounts. Equipping a skin is
//! a separate action, so removing a library entry never changes the profile.
use super::*;
use sha2::{Digest, Sha256};
use std::io::BufReader;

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
        let entry = Self {
            name: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            skin: Skin::load(path, model)?,
        };
        entry.save(&directory()?)?;
        Ok(entry)
    }

    pub fn remove(&self) -> Result<()> {
        fs::remove_file(directory()?.join(self.filename()))?;
        Ok(())
    }
}

fn directory() -> Result<std::path::PathBuf> {
    Ok(crate::minecraft::private_data_dir()?.join("skins"))
}

pub fn entries() -> Result<Vec<Entry>> {
    read(&directory()?)
}

fn read(dir: &Path) -> Result<Vec<Entry>> {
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
            && entry.skin.rgba().is_ok()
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

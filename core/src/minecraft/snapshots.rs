//! File-level immutable snapshots. A manifest is published only after its objects.
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            tr!("备份不支持重定向路径")
        );
    }
    ensure!(meta.is_dir() || meta.is_file(), tr!("备份不支持重定向路径"));

    Ok(Some(meta))
}

pub fn directory(path: &Path, create: bool) -> Result<bool> {
    if let Some(m) = metadata(path)? {
        ensure!(m.is_dir(), tr!("备份目录无效"));
        Ok(true)
    } else if create {
        fs::create_dir(path)?;
        Ok(true)
    } else {
        Ok(false)
    }
}

pub fn file(path: &Path) -> Result<File> {
    ensure!(
        metadata(path)?.is_some_and(|m| m.is_file()),
        tr!("备份文件无效或缺失")
    );
    Ok(File::open(path)?)
}

pub fn atomic_json(path: &Path, data: &impl Serialize) -> Result<()> {
    let mut output = NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    serde_json::to_writer(&mut output, data)?;
    output.as_file().sync_all()?;
    output.persist(path)?;

    Ok(())
}

pub fn hash(input: &[u8]) -> String {
    hex::encode(Sha256::digest(input))
}

pub fn valid_hash(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct Blob {
    pub size: u64,
    pub hash: String,
}

impl Blob {
    fn stream(input: &Path, mut output: impl Write) -> Result<Self> {
        let mut source = file(input)?;
        let mut hasher = Sha256::new();
        let mut bytes = [0u8; 64 * 1024];
        let mut size = 0;

        loop {
            let n = source.read(&mut bytes)?;
            if n == 0 {
                break;
            }

            hasher.update(&bytes[..n]);
            output.write_all(&bytes[..n])?;
            size += n as u64;
        }

        Ok(Self {
            size,
            hash: hex::encode(hasher.finalize()),
        })
    }

    pub fn inspect(path: &Path) -> Result<Self> {
        Self::stream(path, io::sink())
    }
}

pub struct Objects(PathBuf);
impl Objects {
    pub fn open(root: &Path) -> Result<Self> {
        let dir = root.join("objects");
        directory(&dir, true)?;
        Ok(Self(dir))
    }

    pub fn store(&self, source: &Path) -> Result<Blob> {
        let blob = Blob::inspect(source)?;
        let target = self.0.join(&blob.hash);

        if let Some(m) = metadata(&target)? {
            ensure!(m.is_file(), tr!("备份文件无效或缺失"));

            if m.len() == blob.size && Blob::inspect(&target)? == blob {
                return Ok(blob);
            }
        }

        let mut temp = NamedTempFile::new_in(&self.0)?;
        ensure!(
            Blob::stream(source, &mut temp)? == blob,
            tr!("备份期间文件发生变化，请重试")
        );
        temp.as_file().sync_all()?;
        temp.persist(target)?;

        Ok(blob)
    }

    pub fn copy(&self, blob: &Blob, output: impl Write) -> Result<()> {
        ensure!(valid_hash(&blob.hash), tr!("备份文件无效或缺失"));
        let path = self.0.join(&blob.hash);
        ensure!(
            metadata(&path)?.is_some_and(|m| m.len() == blob.size && m.is_file())
                && Blob::stream(&path, output)? == *blob,
            tr!("备份文件校验失败")
        );
        Ok(())
    }

    // The caller holds the content lock and has read every remaining manifest.
    pub fn prune(&self, retain: &HashSet<&str>) -> Result<()> {
        for item in fs::read_dir(&self.0)? {
            let item = item?;
            if let Ok(name) = item.file_name().into_string()
                && valid_hash(&name)
                && !retain.contains(name.as_str())
                && item.file_type()?.is_file()
            {
                fs::remove_file(item.path())?;
            }
        }

        Ok(())
    }
}

/// A cleanup approval is limited to these exact files, sizes and modification times.
/// The store must reacquire its writer lock and recompute references before applying it.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Unused(std::collections::BTreeMap<String, (u64, std::time::SystemTime)>);

impl Unused {
    pub fn count(&self) -> usize {
        self.0.len()
    }

    pub fn bytes(&self) -> u64 {
        self.0.values().map(|v| v.0).sum()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

impl Objects {
    pub fn unused(&self, referenced: &HashSet<&str>, approval: Option<&Unused>) -> Result<Unused> {
        let mut result = Unused::default();
        for item in fs::read_dir(&self.0)? {
            let item = item?;
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };

            if !valid_hash(&name) || referenced.contains(name.as_str()) {
                continue;
            }

            let Some(meta) = metadata(&item.path())? else {
                continue;
            };

            if !meta.is_file() {
                continue;
            }

            result.0.insert(name, (meta.len(), meta.modified()?));
        }

        if let Some(approved) = approval {
            ensure!(result == *approved, tr!("清理清单已变化，请重新扫描。"));

            for name in result.names() {
                fs::remove_file(self.0.join(name))?;
            }
        }

        Ok(result)
    }
}

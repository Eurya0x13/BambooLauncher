use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufReader, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Registry {
    pub custom: Vec<PathBuf>,
    pub disabled: HashSet<PathBuf>,
}

impl Registry {
    pub fn load(root: &Path) -> Result<Self> {
        match File::open(root.join("registry.json")) {
            Ok(file) => {
                serde_json::from_reader(BufReader::new(file)).context(tr!("读取 Java 运行时配置"))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).context(tr!("打开 Java 运行时配置")),
        }
    }

    pub fn update(root: &Path, change: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        fs::create_dir_all(root).context(tr!("创建 Java 运行时目录"))?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".registry.lock"))?;
        lock.lock().context(tr!("锁定 Java 运行时配置"))?;
        let mut registry = Self::load(root)?;
        change(&mut registry)?;
        let mut staged = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(staged.as_file_mut(), &registry)?;
        staged.flush()?;
        staged
            .persist(root.join("registry.json"))
            .context(tr!("保存 Java 运行时配置"))?;

        Ok(())
    }
}

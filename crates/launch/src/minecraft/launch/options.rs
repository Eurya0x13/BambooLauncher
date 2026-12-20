use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};

#[cfg(any(target_os = "android", test))]
pub fn seed_android_options(game: &Path) -> Result<()> {
    let path = game.join("options.txt");
    if path.try_exists()? {
        return Ok(());
    }

    let mut staged = tempfile::NamedTempFile::new_in(game)?;
    staged.write_all(
        b"renderDistance:4\nsimulationDistance:5\ngraphicsMode:0\nfancyGraphics:false\n",
    )?;
    staged.as_file().sync_all()?;

    match staged.persist_noclobber(&path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => {
            Err(error).with_context(|| format!("保存 Android 游戏默认设置 {}", path.display()))
        }
    }
}

pub(super) struct GameOptionsFile {
    path: PathBuf,
    contents: String,
}

impl GameOptionsFile {
    pub(super) fn open(game: &Path) -> Result<Self> {
        let path = game.join("options.txt");
        let contents = match fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error).with_context(|| format!("Read {}", path.display())),
        };
        Ok(Self { path, contents })
    }

    pub(super) fn value(&self, key: &str) -> Option<&str> {
        self.contents
            .lines()
            .rev()
            .find_map(|line| option_value(line, key))
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn set_default(self, key: &str, value: &str) -> Result<()> {
        if self.value(key).is_some() {
            return Ok(());
        }

        self.set(key, Some(value))
    }

    pub(super) fn set(self, key: &str, value: Option<&str>) -> Result<()> {
        let matches = self
            .contents
            .lines()
            .filter_map(|line| option_value(line, key))
            .collect::<Vec<_>>();

        if matches.as_slice() == value.as_slice() {
            return Ok(());
        }

        let mut result = String::new();
        let mut remaining = value;

        for line in self.contents.split_inclusive('\n') {
            let text = line
                .strip_suffix("\r\n")
                .or_else(|| line.strip_suffix('\n'))
                .unwrap_or(line);

            if option_value(text, key).is_some() {
                if let Some(value) = remaining.take() {
                    result.push_str(&format!("{key}:{value}"));
                    result.push_str(&line[text.len()..]);
                }
            } else {
                result.push_str(line);
            }
        }

        if let Some(value) = remaining {
            let newline = if self.contents.contains("\r\n") {
                "\r\n"
            } else {
                "\n"
            };

            if !result.is_empty() && !result.ends_with('\n') {
                result.push_str(newline);
            }

            result.push_str(&format!("{key}:{value}{newline}"));
        }

        let mut staged =
            tempfile::NamedTempFile::new_in(self.path.parent().context("Missing game directory")?)?;
        staged.write_all(result.as_bytes())?;
        staged.as_file().sync_all()?;
        staged
            .persist(&self.path)
            .with_context(|| format!("Save {}", self.path.display()))?;

        Ok(())
    }
}

fn option_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (name, value) = line.split_once(':')?;
    (name == key).then_some(value)
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/launch/options.rs"]
mod tests;

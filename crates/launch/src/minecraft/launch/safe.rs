//! One launch, one private game directory. Never move, link or toggle the player's files.
use super::{Control, options::GameOptionsFile};
use crate::minecraft::snapshots;
use anyhow::{Result, ensure};
use std::{fs, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exclusions {
    pub mods: bool,
    pub resource_packs: bool,
    pub shaders: bool,
}

impl Default for Exclusions {
    fn default() -> Self {
        Self {
            mods: true,
            resource_packs: true,
            shaders: true,
        }
    }
}

pub struct Session {
    temp: Option<tempfile::TempDir>,
    skip: Exclusions,
}

impl Session {
    pub fn new(instance: &Path, skip: Exclusions) -> Result<Self> {
        ensure!(
            skip.mods || skip.shaders || skip.resource_packs,
            tr!("请选择要临时停用的内容")
        );
        let temp = tempfile::Builder::new()
            .prefix(".safe-")
            .tempdir_in(instance)?;

        Ok(Self {
            temp: Some(temp),
            skip,
        })
    }

    pub fn root(&self) -> &Path {
        self.temp.as_ref().unwrap().path()
    }

    // The caller holds both the instance lock and the content lock.
    pub(super) fn prepare(&self, content: &Path, control: &Control) -> Result<()> {
        let from = content.join("game");
        let to = self.root().join("game");
        fs::create_dir(&to)?;

        if snapshots::directory(&from, false)? {
            for (path, include) in [
                ("options.txt", true),
                ("optionsof.txt", true),
                ("optionsshaders.txt", !self.skip.shaders),
                ("mods", !self.skip.mods),
                ("config", !self.skip.mods),
                ("resourcepacks", !self.skip.resource_packs),
                ("texturepacks", !self.skip.resource_packs),
                ("shaderpacks", !self.skip.shaders),
            ] {
                if include && snapshots::metadata(&from.join(path))?.is_some() {
                    copy_tree(&from.join(path), &to.join(path), control, 0)?;
                }
            }
        }

        if self.skip.resource_packs {
            for (name, value) in [
                ("resourcePacks", "[]"),
                ("incompatibleResourcePacks", "[]"),
                ("skin", "Default"),
            ] {
                GameOptionsFile::open(&to)?.set(name, Some(value))?;
            }
        }

        if self.skip.shaders {
            // Iris and Oculus store the enabled flag outside shaderpacks.
            for file in ["iris.properties", "oculus.properties"] {
                let path = to.join("config").join(file);
                if path.is_file() {
                    fs::write(path, b"enableShaders=false\nshaderPack=\n")?;
                }
            }

            fs::write(to.join("optionsshaders.txt"), b"shaderPack=OFF\n")?;
        }

        Ok(())
    }

    pub fn has_player_data(&self) -> bool {
        ["game/saves", "game/screenshots"].iter().any(|dir| {
            match fs::read_dir(self.root().join(dir)) {
                Ok(mut files) => files.next().is_some(),
                Err(e) => e.kind() != io::ErrorKind::NotFound,
            }
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.has_player_data() {
            // The game may have created new saves in this run. Keep the isolated copy.
            if let Some(temp) = self.temp.take() {
                let _ = temp.keep();
            }
        }
    }
}

fn copy_tree(from: &Path, to: &Path, control: &Control, depth: u32) -> Result<()> {
    control.check_cancelled()?;
    ensure!(depth <= 64, tr!("游戏目录层级过深"));
    let meta =
        snapshots::metadata(from)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;

    if meta.is_file() {
        fs::copy(from, to)?;
    } else {
        fs::create_dir(to)?;

        for child in fs::read_dir(from)? {
            let child = child?;
            copy_tree(
                &child.path(),
                &to.join(child.file_name()),
                control,
                depth + 1,
            )?;
        }
    }

    Ok(())
}

pub(super) fn check_directory(args: &mut Vec<String>, game: &Path) -> Result<()> {
    let path = super::path_text(game)?;
    let mut seen = false;

    for (i, arg) in args.iter().enumerate() {
        if arg == "--gameDir" || arg.starts_with("--gameDir=") {
            let target = arg
                .strip_prefix("--gameDir=")
                .or_else(|| args.get(i + 1).map(String::as_str));
            ensure!(
                !seen && target == Some(path.as_str()),
                tr!("版本参数指定了其他游戏目录，安全启动已取消")
            );
            seen = true;
        }
    }

    if !seen {
        args.extend(["--gameDir".to_string(), path]);
    }

    Ok(())
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/safe_launch.rs"]
mod tests;

//! Inspect dropped files without extracting them. Final importers validate the
//! selected file again and publish without replacing existing content.
use super::LocalPack;
use crate::minecraft::{
    files,
    modrinth::{PackDirectory, valid_mod_filename, valid_zip_name},
    world,
};
use anyhow::{Context as _, Result, bail, ensure};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    time::SystemTime,
};
use zip::ZipArchive;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Kind {
    Mod,
    Content(PackDirectory),
    World(String),
}

#[derive(Debug)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    length: u64,
    modified: Option<SystemTime>,
}

impl Item {
    pub fn verify_source(&self) -> Result<()> {
        let metadata = fs::symlink_metadata(&self.path)?;
        ensure!(
            !metadata.is_symlink()
                && (metadata.is_file() || metadata.is_dir())
                && metadata.len() == self.length
                && metadata.modified().ok() == self.modified,
            tr_format!("文件已变化，请重新选择 - {}", self.name)
        );
        Ok(())
    }
}

pub enum Selection {
    Pack(Box<LocalPack>),
    Items(Vec<Item>),
}

fn world_name(path: &Path) -> String {
    path.file_name()
        .and_then(|s| s.to_str())
        .filter(|s| files::valid_path_component(s))
        .unwrap_or("导入世界")
        .to_owned()
}

pub fn inspect(paths: Vec<PathBuf>) -> Result<Selection> {
    ensure!(
        !paths.is_empty() && paths.len() <= 512,
        tr!("请一次选择 1 至 512 个文件。")
    );
    let single = paths.len() == 1;
    let mut items = Vec::with_capacity(paths.len());

    for path in paths {
        let meta = fs::symlink_metadata(&path)?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| files::valid_path_component(s))
            .context(tr!("文件名无效"))?
            .to_owned();

        let kind = if meta.is_dir() && world::has_level_file(&path) {
            Kind::World(world_name(&path))
        } else {
            ensure!(meta.is_file(), tr_format!("无法识别此文件 - {}", name));
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("mrpack") {
                ensure!(single, tr!("请单独导入整合包或存档。"));
                return LocalPack::open(path.into())
                    .map(Box::new)
                    .map(Selection::Pack);
            }

            let is_mod = valid_mod_filename(&name);
            ensure!(
                is_mod || valid_zip_name(&name),
                tr_format!("无法识别此文件 - {}", name)
            );
            let mut archive = ZipArchive::new(File::open(&path)?)
                .with_context(|| tr_format!("无法打开归档 - {}", name))?;

            if !is_mod
                && (archive.index_for_name("modrinth.index.json").is_some()
                    || archive.index_for_name("manifest.json").is_some())
            {
                ensure!(single, tr!("请单独导入整合包或存档。"));
                drop(archive);
                return LocalPack::open(path.into())
                    .map(Box::new)
                    .map(Selection::Pack);
            }

            classify(&path, &mut archive, is_mod)
                .with_context(|| tr_format!("无法识别此文件 - {}", name))?
        };

        ensure!(
            single || !matches!(kind, Kind::World(_)),
            tr!("请单独导入整合包或存档。")
        );
        ensure!(
            items
                .first()
                .is_none_or(|f: &Item| (f.kind == Kind::Mod) == (kind == Kind::Mod)),
            tr!("模组和资源包请分开导入。")
        );
        items.push(Item {
            path,
            name,
            kind,
            length: meta.len(),
            modified: meta.modified().ok(),
        });
    }

    Ok(Selection::Items(items))
}

fn classify(path: &Path, archive: &mut ZipArchive<File>, jar: bool) -> Result<Kind> {
    let (mut pack, mut data, mut assets, mut shaders) = (false, false, false, false);
    let mut level = None;

    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i)?;
        let name = entry.name()?;

        if name.starts_with("__MACOSX/") {
            continue;
        }

        if jar {
            let code = matches!(
                name.as_ref(),
                "fabric.mod.json"
                    | "quilt.mod.json"
                    | "mcmod.info"
                    | "litemod.json"
                    | "META-INF/mods.toml"
                    | "META-INF/neoforge.mods.toml"
            ) || name.ends_with(".class");

            if code {
                return Ok(Kind::Mod);
            }

            continue;
        }

        let relative = files::archive_path(name.trim_end_matches('/'))?;
        ensure!(!entry.is_symlink(), tr!("归档包含符号链接。"));

        if entry.is_dir() {
            continue;
        }

        if relative.file_name().is_some_and(|s| s == "level.dat") {
            ensure!(level.is_none(), tr!("归档包含多个存档，请分别导入。"));
            let root = relative.parent().unwrap_or(Path::new(""));
            level = Some(if root.as_os_str().is_empty() {
                world_name(&path.with_extension(""))
            } else {
                world_name(root)
            });
        }

        pack |= name == "pack.mcmeta";
        data |= name.starts_with("data/");
        assets |= name.starts_with("assets/");
        shaders |= name.starts_with("shaders/");
    }

    if let Some(level) = level {
        return Ok(Kind::World(level));
    }

    let pack = if shaders {
        PackDirectory::ShaderPacks
    } else if pack && data && !assets {
        PackDirectory::DataPacks
    } else if pack {
        PackDirectory::ResourcePacks
    } else {
        bail!("{}", tr!("未找到模组、整合包、光影、资源包或存档标记。"));
    };

    Ok(Kind::Content(pack))
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/incoming.rs"]
mod tests;

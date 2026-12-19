use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail, ensure};

use crate::minecraft::{
    Control, Loader, Stage,
    modrinth::{ModRecord, StagedMods, valid_filename, valid_mod_filename},
    world::WorldSource,
};

pub(in crate::minecraft) const SAVES: &[&str] = &["saves"];
pub(in crate::minecraft) const LOCAL_CONTENT: &[&str] = &[
    "mods",
    "resourcepacks",
    "texturepacks",
    "shaderpacks",
    "datapacks",
    "config",
    "defaultconfigs",
    "scripts",
    "kubejs",
    "options.txt",
    "optionsof.txt",
    "servers.dat",
];

const REGENERATED: &[&str] = &[
    "saves",
    "logs",
    "crash-reports",
    "assets",
    "libraries",
    "versions",
    "natives",
    ".fabric",
    ".quilt",
    ".mixin.out",
    ".cache",
];

pub(super) fn copy_game(
    source: &Path,
    destination: &Path,
    saves: bool,
    content: bool,
    mut checkpoint: impl FnMut(&Path) -> Result<()>,
) -> Result<()> {
    ensure!(
        fs::symlink_metadata(source)?.is_dir(),
        tr!("找不到实例游戏目录")
    );

    for entry in SAVES
        .iter()
        .filter(|_| saves)
        .chain(LOCAL_CONTENT.iter().filter(|_| content))
    {
        let source = source.join(entry);
        match fs::symlink_metadata(&source) {
            Ok(metadata) => copy_entry(
                &source,
                &destination.join(entry),
                &metadata,
                &mut checkpoint,
            )?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| source.display().to_string()),
        }
    }

    Ok(())
}

pub fn copy_managed_game(
    source: &Path,
    destination: &Path,
    saves: bool,
    content: bool,
) -> Result<()> {
    copy_game(source, destination, saves, false, |_| Ok(()))?;

    if content {
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| REGENERATED.contains(&name))
            {
                continue;
            }

            copy_entry(
                &entry.path(),
                &destination.join(entry.file_name()),
                &fs::symlink_metadata(entry.path())?,
                &mut |_| Ok(()),
            )?;
        }
    }

    Ok(())
}

fn copy_entry(
    source: &Path,
    destination: &Path,
    metadata: &fs::Metadata,
    checkpoint: &mut impl FnMut(&Path) -> Result<()>,
) -> Result<()> {
    checkpoint(source)?;

    if metadata.is_dir() {
        fs::create_dir(destination)?;

        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_entry(
                &entry.path(),
                &destination.join(entry.file_name()),
                &fs::symlink_metadata(entry.path())?,
                checkpoint,
            )?;
        }
    } else if metadata.is_file() {
        let mut file = File::open(source)?;
        let mut target = File::options()
            .write(true)
            .create_new(true)
            .open(destination)?;
        let mut buffer = vec![0; 256 * 1024];

        loop {
            checkpoint(source)?;
            let length = file.read(&mut buffer)?;
            if length == 0 {
                break;
            }

            target.write_all(&buffer[..length])?;
        }
    } else {
        bail!("{} - {}", tr!("无法复制链接或特殊文件"), source.display());
    }

    Ok(())
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct LocalMods {
    pub directory: PathBuf,
    pub files: Vec<WorldSource>,
    pub loader: Loader,
}

pub(in crate::minecraft) fn stage_local_mods(
    request: &LocalMods,
    control: &Control,
) -> Result<StagedMods> {
    let directory = tempfile::tempdir_in(&request.directory)?;
    let mut names = HashSet::new();
    let mut records = Vec::new();

    ensure!(!request.files.is_empty(), tr!("请选择本地模组文件"));
    control.stage(Stage::ModFiles, None);
    control.totals(request.files.len(), 0);

    for source in &request.files {
        let path = source.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| {
                if request.loader == Loader::LiteLoader {
                    valid_mod_filename(name)
                } else {
                    valid_filename(name)
                }
            })
            .context(tr!("模组文件名无效"))?;
        ensure!(
            names.insert(name.to_ascii_lowercase()),
            "{} - {name}",
            tr!("存在同名模组文件")
        );
        let metadata = fs::symlink_metadata(path)?;
        ensure!(metadata.is_file(), "{} - {name}", tr!("请选择本地模组文件"));
        let destination = directory.path().join(name);
        control.begin(0, name);
        copy_entry(path, &destination, &metadata, &mut |_| control.checkpoint())?;
        let archive = zip::ZipArchive::new(File::open(destination)?)
            .with_context(|| format!("{} - {name}", tr!("无法打开模组归档")))?;
        ensure!(!archive.is_empty(), "{} - {name}", tr!("模组归档为空"));
        records.push(ModRecord::local(name));
        control.end(0, Some(0));
    }

    control.stage(Stage::Save, None);

    Ok(StagedMods { directory, records })
}

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};

use crate::minecraft::{
    modrinth::{ContentRecord, valid_content_name},
    world::{StagedWorld, WorldRecord, has_level_file},
};

const NAMES_FILE: &str = "world-names.json";

fn read_names(instance: &Path) -> Result<BTreeMap<String, String>> {
    match File::open(instance.join(NAMES_FILE)) {
        Ok(file) => serde_json::from_reader(BufReader::new(file)).context(tr!("读取存档名称")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error).context(tr!("打开存档名称")),
    }
}

fn saves_directory(instance: &Path) -> Result<PathBuf> {
    let game = instance.join("game");
    super::real_directory(&game)?;
    let saves = game.join("saves");
    super::real_directory(&saves)?;

    Ok(saves)
}

pub(super) fn world_directory(instance: &Path, folder: &str) -> Result<PathBuf> {
    checked_world(&saves_directory(instance)?, folder)
}

pub(super) fn checked_world(saves: &Path, folder: &str) -> Result<PathBuf> {
    ensure!(valid_content_name(folder), tr!("存档文件夹名无效"));
    let path = saves.join(folder);
    ensure!(
        super::real_directory(&path)? && has_level_file(&path),
        tr!("目标存档不存在")
    );
    Ok(path)
}

pub fn installed_worlds(instance: &Path) -> Result<Vec<WorldRecord>> {
    let saves = saves_directory(instance)?;
    let entries = match fs::read_dir(&saves) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| tr_format!("读取 {}", saves.display())),
    };
    let mut names = read_names(instance)?;
    let mut worlds = Vec::new();

    for entry in entries {
        let entry = entry?;
        let Ok(folder) = entry.file_name().into_string() else {
            continue;
        };

        if valid_content_name(&folder)
            && entry.file_type()?.is_dir()
            && has_level_file(&entry.path())
        {
            let name = names
                .remove(&folder)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| folder.clone());
            worlds.push(WorldRecord { folder, name });
        }
    }

    worlds.sort_by(|a, b| a.name.cmp(&b.name).then(a.folder.cmp(&b.folder)));

    Ok(worlds)
}

pub fn install_world(
    instance: &Path,
    staged: StagedWorld,
    save_destination: impl FnOnce(&str) -> Result<()>,
) -> Result<(WorldRecord, Vec<ContentRecord>)> {
    let _lock = super::lock(&instance.join("content.lock"))?;
    let saves = saves_directory(instance)?;
    fs::create_dir_all(&saves).context(tr!("创建实例的 saves 目录"))?;
    ensure!(valid_content_name(&staged.name), tr!("存档文件夹名无效"));
    let mut number = 1;
    let (folder, target) = loop {
        let folder = if number == 1 {
            staged.name.clone()
        } else {
            format!("{} ({number})", staged.name)
        };

        let path = saves.join(&folder);

        match fs::symlink_metadata(&path) {
            Ok(_) => number += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => break (folder, path),
            Err(error) => return Err(error).with_context(|| tr_format!("检查 {}", path.display())),
        }
    };

    let data = super::content::local_datapacks(&staged.world(), &folder)?;

    save_destination(&folder)?;
    fs::rename(staged.world(), target).context(tr!("保存导入的存档"))?;

    Ok((
        WorldRecord {
            name: folder.clone(),
            folder,
        },
        data,
    ))
}

pub fn rename_world(instance: &Path, folder: &str, name: &str) -> Result<()> {
    let _lock = super::lock(&instance.join("content.lock"))?;
    world_directory(instance, folder)?;
    let mut names = read_names(instance)?;
    names.insert(folder.to_owned(), name.to_owned());

    super::write(&instance.join(NAMES_FILE), &names).context(tr!("保存存档显示名称"))
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/store/worlds.rs"]
mod tests;

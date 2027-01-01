use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use tempfile::TempPath;

use crate::minecraft::modrinth::{InstalledMod, ModRecord, StagedMods, valid_mod_filename};

use super::super::model::Instance;

pub use update::{commit_mod_repair, commit_mod_updates};
use update::{pending_update, recover_update};

pub(super) const MANIFEST: &str = "mods.json";

// None marks a manifest entry for which no regular file has been observed.
type ModFiles = HashMap<String, Option<bool>>;

pub(super) fn write_manifest(directory: &Path, records: &[ModRecord]) -> Result<()> {
    super::write(&directory.join(MANIFEST), &records).context(tr!("保存模组记录"))
}

pub(super) fn read_manifest(directory: &Path) -> Result<Vec<ModRecord>> {
    let file = match File::open(directory.join(MANIFEST)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context(tr!("读取模组记录")),
    };
    serde_json::from_reader(BufReader::new(file)).context(tr!("解析模组记录"))
}

pub fn mod_updates_committed(
    request: &crate::minecraft::modrinth::ModUpdateRequest,
) -> Result<bool> {
    let directory = &request.directory;
    let _lock = lock(directory)?;
    recover_update(directory)?;
    request.committed(&read_manifest(directory)?)
}

pub(super) fn lock(directory: &Path) -> Result<super::MetadataLock> {
    super::lock(&directory.join("mods.lock"))
}

pub(super) fn update_pending(directory: &Path) -> Result<bool> {
    super::real_directory(&pending_update(directory))
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn deduplicate(mut directories: Vec<PathBuf>) -> Result<crate::minecraft::dedup::Report> {
    use crate::minecraft::game_directory;

    // Take all locks before touching any data. Another launcher may have started a game.
    directories.sort_unstable();
    directories.dedup();
    let mut locks = Vec::with_capacity(directories.len());
    for directory in &directories {
        let game_lock = game_directory::lock(directory)?;
        let legacy_lock = game_directory::lock_if_present(directory)?;
        #[cfg(not(target_os = "android"))]
        game_directory::check_game_processes(directory)?;
        let mods_lock = lock(directory)?;
        ensure!(!update_pending(directory)?, tr!("请先完成实例的模组更新"));
        locks.push((game_lock, legacy_lock, mods_lock));
    }

    crate::minecraft::dedup::share_mod_data(&directories)
}

fn mod_paths(directory: &Path, record: &ModRecord) -> Result<(PathBuf, PathBuf)> {
    ensure!(valid_mod_filename(&record.filename), tr!("模组文件名无效"));
    let mods = directory.join("game").join("mods");

    Ok((
        mods.join(&record.filename),
        mods.join(format!("{}.disabled", record.filename)),
    ))
}

pub fn installed(directory: &Path) -> Result<Vec<InstalledMod>> {
    if update_pending(directory)? {
        let _lock = lock(directory)?;
        return installed_with_lock_held(directory);
    }

    let (records, files) = scan_records(directory)?;
    collect_installed(directory, records, &files)
}

pub(super) fn installed_with_lock_held(directory: &Path) -> Result<Vec<InstalledMod>> {
    recover_update(directory)?;
    installed_from_records(directory, records_with_local(directory)?)
}

fn records_with_local(directory: &Path) -> Result<Vec<ModRecord>> {
    Ok(scan_records(directory)?.0)
}

// Record the enabled state while enumerating regular files. An active file takes
// precedence over its disabled twin regardless of the directory iteration order.
fn scan_records(directory: &Path) -> Result<(Vec<ModRecord>, ModFiles)> {
    let mut records = read_manifest(directory)?;
    let game = directory.join("game");
    let mods = game.join("mods");

    if !super::real_directory(&game)? || !super::real_directory(&mods)? {
        return Ok((records, HashMap::new()));
    }

    let mut files = records
        .iter()
        .map(|record| (record.filename.clone(), None))
        .collect::<HashMap<_, _>>();
    let mut local = Vec::new();

    for entry in fs::read_dir(&mods)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }

        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };

        let filename = name.strip_suffix(".disabled").unwrap_or(&name);
        if !valid_mod_filename(filename) {
            continue;
        }

        let enabled = filename == name.as_str();
        if let Some(state) = files.get_mut(filename) {
            *state = Some(enabled || *state == Some(true));
        } else {
            local.push(ModRecord::local(filename));
            files.insert(filename.to_owned(), Some(enabled));
        }
    }

    local.sort_unstable_by(|a, b| a.filename.cmp(&b.filename));
    records.extend(local);

    Ok((records, files))
}

fn installed_from_records(directory: &Path, records: Vec<ModRecord>) -> Result<Vec<InstalledMod>> {
    // Mutations still recheck each path before changing files.
    collect_installed(directory, records, &HashMap::new())
}

fn collect_installed(
    directory: &Path,
    records: Vec<ModRecord>,
    files: &ModFiles,
) -> Result<Vec<InstalledMod>> {
    let mut items = Vec::with_capacity(records.len());
    let mods = directory.join("game/mods");
    for record in records {
        let enabled = if let Some(&Some(enabled)) = files.get(&record.filename) {
            // Preserve native lookup for a differently cased or linked active twin.
            enabled || mods.join(&record.filename).is_file()
        } else {
            // Missing manifest entries still need validation and a native lookup
            // for filesystems with case-insensitive names.
            let (active, disabled) = mod_paths(directory, &record)?;
            let enabled = active.is_file();
            if !enabled && !disabled.is_file() {
                continue;
            }

            enabled
        };

        items.push(InstalledMod { record, enabled });
    }

    Ok(items)
}

pub fn install_mods(instance: &Instance, staged: StagedMods) -> Result<Vec<ModRecord>> {
    let directory = instance
        .content_directory()
        .context(tr!("目标实例尚未安装完成"))?;
    let _lock = lock(directory)?;
    recover_update(directory)?;
    let mut records: Vec<_> = installed_from_records(directory, records_with_local(directory)?)?
        .into_iter()
        .map(|mod_| mod_.record)
        .collect();
    let destinations = staged
        .records
        .iter()
        .map(|record| {
            ensure!(
                !records
                    .iter()
                    .any(|existing| existing.project_id == record.project_id),
                tr_format!("「{}」已有安装版本", record.name)
            );
            let (path, disabled) = mod_paths(directory, record)?;
            ensure!(
                !path.try_exists()?
                    && !disabled.try_exists()?
                    && !records
                        .iter()
                        .any(|existing| existing.filename.eq_ignore_ascii_case(&record.filename)),
                tr_format!("目标实例已有文件 {}", record.filename)
            );
            Ok(path)
        })
        .collect::<Result<Vec<_>>>()?;
    super::real_directory(&directory.join("game"))?;
    super::real_directory(&directory.join("game/mods"))?;
    fs::create_dir_all(directory.join("game").join("mods")).context(tr!("创建模组目录"))?;
    let mut published = Vec::new();
    let result = (|| {
        for (record, path) in staged.records.iter().zip(destinations) {
            TempPath::try_from_path(staged.directory.path().join(&record.filename))?
                .persist_noclobber(&path)
                .with_context(|| tr_format!("安装 {}", record.filename))?;
            published.push(path);
        }

        records.splice(0..0, staged.records.iter().cloned());
        write_manifest(directory, &records)
    })();

    if let Err(error) = result {
        let mut cleanup = None;
        for path in published {
            if let Err(issue) = fs::remove_file(&path) {
                cleanup.get_or_insert_with(|| {
                    tr_format!("未能清理 {} - {issue}", path.display(), issue = issue)
                });
            }
        }

        if let Some(cleanup) = cleanup {
            return Err(error.context(cleanup));
        }

        return Err(error);
    }

    Ok(staged.records)
}

pub fn set_mod_enabled(directory: &Path, record: &ModRecord, enabled: bool) -> Result<()> {
    let _lock = lock(directory)?;
    recover_update(directory)?;
    let (active, disabled) = mod_paths(directory, record)?;
    let (from, to) = if enabled {
        (disabled, active)
    } else {
        (active, disabled)
    };

    if to.is_file() && !from.try_exists()? {
        return Ok(());
    }

    ensure!(
        !to.try_exists()?,
        tr_format!("目标文件 {} 已存在", to.display())
    );

    fs::rename(from, to).with_context(|| tr_format!("更改 {} 的启用状态", record.name))
}

pub fn remove_mod(directory: &Path, record: &ModRecord) -> Result<()> {
    let _lock = lock(directory)?;
    recover_update(directory)?;
    let mut records = records_with_local(directory)?;
    let (active, disabled) = mod_paths(directory, record)?;
    let active_exists = active.try_exists()?;
    let disabled_exists = disabled.try_exists()?;

    ensure!(
        !active_exists || !disabled_exists,
        tr!("模组存在两个文件，请先处理冲突")
    );
    ensure!(
        records.iter().any(|item| {
            item.project_id == record.project_id
                && item.version_id == record.version_id
                && item.filename == record.filename
        }),
        tr!("模组记录已更改，请重新打开实例")
    );
    records.retain(|item| item.filename != record.filename);
    let pending = tempfile::tempdir_in(directory)?;
    let backup = pending.path().join(&record.filename);

    let original = if active_exists {
        Some(active)
    } else {
        disabled_exists.then_some(disabled)
    };

    if let Some(original) = original.as_ref() {
        fs::rename(original, &backup).with_context(|| tr_format!("移除 {}", record.name))?;
    }

    if let Err(error) = write_manifest(directory, &records) {
        if let Some(original) = original {
            if fs::rename(&backup, original).is_err() {
                let location = pending.keep();
                anyhow::bail!(tr_format!(
                    "{error:#}，原模组文件保留在 {}",
                    location.display(),
                    error = error
                ));
            }
        }

        return Err(error);
    }

    Ok(())
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/store/mods.rs"]
mod tests;
mod update;

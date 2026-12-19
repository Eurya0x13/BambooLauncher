use crate::minecraft::{
    migration::incoming::{self, Item, Kind, Selection},
    modrinth::{ContentRecord, PackDirectory},
};
use anyhow::{Context as _, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Write},
    path::Path,
};
use tempfile::NamedTempFile;

pub(in crate::desktop) struct Plan {
    pub files: Vec<Item>,
    pub skipped: Vec<String>,
    pub world_copy: bool,
}

fn names(root: &Path, subdir: &str) -> Result<HashSet<String>> {
    let game = root.join("game");
    super::real_directory(&game)?;
    let dir = game.join(subdir);
    let mut files = HashSet::new();

    if super::real_directory(&dir)? {
        for entry in fs::read_dir(dir)? {
            files.insert(entry?.file_name().to_string_lossy().to_lowercase());
        }
    }

    Ok(files)
}

pub(in crate::desktop) fn plan(root: &Path, items: Vec<Item>) -> Result<Plan> {
    let mut existing = HashMap::new();
    let mut result = Plan {
        files: vec![],
        skipped: vec![],
        world_copy: false,
    };

    for item in items {
        item.verify_source()?;
        let folder = match &item.kind {
            Kind::Content(folder) => folder.name(),
            Kind::Mod => "mods",
            Kind::World(name) => {
                result.world_copy = names(root, "saves")?.contains(&name.to_lowercase());
                result.files.push(item);
                continue;
            }
        };
        let taken = match existing.entry(folder) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(names(root, folder)?),
        };
        let key = item.name.to_lowercase();

        if (folder == "mods" && taken.contains(&format!("{key}.disabled"))) || !taken.insert(key) {
            result.skipped.push(format!("{folder}/{}", item.name));
        } else {
            result.files.push(item);
        }
    }

    Ok(result)
}

// Use a sibling temporary file for each ZIP. Validate the copy and publish all
// destinations with no-clobber semantics while holding the content lock.
pub(in crate::desktop) fn install(root: &Path, files: Vec<Item>) -> Result<Vec<ContentRecord>> {
    let _lock = super::lock(&root.join("content.lock"))?;
    let batch = plan(root, files)?;
    ensure!(
        batch.skipped.is_empty(),
        tr!("目标文件已变化，请重新核对。")
    );
    let mut records = super::content::read_manifest(root)?;
    let mut pending = Vec::new();
    let mut added = Vec::new();

    for item in batch.files {
        let Kind::Content(folder) = item.kind else {
            anyhow::bail!("{}", tr!("内容位置或文件名无效"));
        };

        let target = root.join("game").join(folder.name());
        fs::create_dir_all(&target)?;
        super::real_directory(&target)?;
        let mut temp = tempfile::Builder::new()
            .suffix(".zip")
            .tempfile_in(&target)?;
        let mut source = File::open(&item.path)?;
        ensure!(source.metadata()?.is_file(), tr!("内容位置或文件名无效"));
        let size = io::copy(&mut source, &mut temp)?;
        ensure!(
            source.metadata()?.len() == size,
            tr!("目标文件已变化，请重新核对。")
        );
        item.verify_source()?;
        temp.flush()?;
        ensure!(
            matches!(incoming::inspect(vec![temp.path().to_owned()])?,
                Selection::Items(v) if v[0].kind == item.kind),
            tr!("目标文件已变化，请重新核对。")
        );
        pending.push((temp, target.join(&item.name)));
        added.push(ContentRecord {
            filename: item.name.clone(),
            name: item.name[..item.name.len() - 4].to_owned(),
            folder,
            world: None,
            release: None,
            kind: folder.default_kind(),
        });
    }

    // A previously deleted download may have left an old release entry behind.
    let replaced: HashSet<(PackDirectory, &str)> = added
        .iter()
        .map(|r| (r.folder, r.filename.as_str()))
        .collect();
    records.retain(|r| r.world.is_some() || !replaced.contains(&(r.folder, r.filename.as_str())));
    records.extend_from_slice(&added);
    let mut published = Vec::new();
    let result = (|| {
        for (temp, path) in pending {
            NamedTempFile::persist_noclobber(temp, &path)
                .with_context(|| tr_format!("安装 {}", path.display()))?;
            published.push(path);
        }

        super::write(&root.join(super::content::MANIFEST), &records)
    })();

    if let Err(e) = result {
        let mut failure = None;
        for path in published {
            if let Err(error) = fs::remove_file(&path) {
                failure.get_or_insert((path, error));
            }
        }

        if let Some((path, err)) = failure {
            return Err(e.context(tr_format!(
                "未能清理 {} - {cleanup}",
                path.display(),
                cleanup = err
            )));
        }

        return Err(e);
    }

    Ok(added)
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/incoming.rs"]
mod tests;

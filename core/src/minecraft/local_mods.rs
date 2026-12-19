use std::{
    collections::{HashMap, HashSet},
    fs::{self, Metadata},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Result;

use super::{Control, files::FileSpec, modrinth::valid_mod_filename};

/// Size index of possible sources for a single Modrinth installation.
#[derive(Default)]
pub(super) struct LocalModFiles {
    by_size: HashMap<u64, Vec<PathBuf>>,
}

impl LocalModFiles {
    pub(super) fn attach<'a>(
        root: &Path,
        target: Option<&Path>,
        files: impl IntoIterator<Item = &'a mut FileSpec>,
        control: &Control,
    ) -> Result<()> {
        let files: Vec<_> = files
            .into_iter()
            .filter(|file| file.size.is_some())
            .collect();

        if files.is_empty() {
            return Ok(());
        }

        let sizes = files.iter().filter_map(|file| file.size).collect();
        let mut sources = Self::default();
        sources.scan(root, target, &sizes, control)?;

        #[cfg(target_os = "android")]
        if let Ok(private) = super::private_data_dir()
            && private != root
        {
            sources.scan(&private, target, &sizes, control)?;
        }

        if !sources.by_size.is_empty() {
            let sources = Arc::new(sources);
            for file in files {
                file.local_mod_files = Some(sources.clone());
            }
        }

        Ok(())
    }

    fn scan(
        &mut self,
        root: &Path,
        target: Option<&Path>,
        sizes: &HashSet<u64>,
        control: &Control,
    ) -> Result<()> {
        let instances = root.join("instances");
        if metadata(&instances).is_some_and(|meta| meta.is_dir())
            && let Ok(entries) = fs::read_dir(instances)
        {
            for entry in entries.flatten() {
                control.checkpoint()?;
                let directory = entry.path();
                if entry.file_name().to_string_lossy().starts_with("instance-")
                    && metadata(&directory).is_some_and(|meta| meta.is_dir())
                    && metadata(&directory.join("instance.json")).is_some_and(|meta| meta.is_file())
                {
                    self.scan_mods(&directory, target, sizes, control)?;
                }
            }
        }

        self.scan_mods(&root.join("shared-game"), target, sizes, control)
    }

    fn scan_mods(
        &mut self,
        directory: &Path,
        target: Option<&Path>,
        sizes: &HashSet<u64>,
        control: &Control,
    ) -> Result<()> {
        if target == Some(directory) || !metadata(directory).is_some_and(|meta| meta.is_dir()) {
            return Ok(());
        }

        let game = directory.join("game");
        let mods = game.join("mods");

        if !metadata(&game).is_some_and(|meta| meta.is_dir())
            || !metadata(&mods).is_some_and(|meta| meta.is_dir())
        {
            return Ok(());
        }

        let Ok(entries) = fs::read_dir(mods) else {
            return Ok(());
        };

        for entry in entries.flatten() {
            control.checkpoint()?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };

            let name = name.strip_suffix(".disabled").unwrap_or(name);

            if valid_mod_filename(name)
                && let Some(meta) = metadata(&entry.path())
                && meta.is_file()
                && sizes.contains(&meta.len())
            {
                self.by_size
                    .entry(meta.len())
                    .or_default()
                    .push(entry.path());
            }
        }

        Ok(())
    }

    pub(super) fn candidates(&self, size: Option<u64>) -> &[PathBuf] {
        size.and_then(|size| self.by_size.get(&size))
            .map_or(&[], Vec::as_slice)
    }
}

fn metadata(path: &Path) -> Option<Metadata> {
    let meta = path.symlink_metadata().ok()?;
    if meta.file_type().is_symlink() {
        return None;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
    }

    Some(meta)
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/local_mods.rs"]
mod tests;

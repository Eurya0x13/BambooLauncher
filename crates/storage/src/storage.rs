//! Directory usage is logical file length, not physical blocks or reclaimable bytes.
//! Inspect directory entries only. Never open a game file or follow a link.
use super::snapshots;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct Capacity {
    pub available: u64,
    pub total: u64,
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
pub fn capacity(path: &Path) -> io::Result<Capacity> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut out = std::mem::MaybeUninit::<libc::statvfs>::uninit();

    // SAF document URIs are never passed here. We need the filesystem that
    // actually contains this root, including external Android app storage.
    if unsafe { libc::statvfs(path.as_ptr(), out.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }

    let stats = unsafe { out.assume_init() };
    let unit = if stats.f_frsize == 0 {
        stats.f_bsize
    } else {
        stats.f_frsize
    } as u64;

    Ok(Capacity {
        available: (stats.f_bavail as u64).saturating_mul(unit),
        total: (stats.f_blocks as u64).saturating_mul(unit),
    })
}

#[cfg(windows)]
pub fn capacity(path: &Path) -> io::Result<Capacity> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut out = Capacity {
        available: 0,
        total: 0,
    };

    // Use the caller's quota, not all free bytes on the volume.
    if unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut out.available,
            &mut out.total,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }

    Ok(out)
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "android",
    windows
)))]
pub fn capacity(_: &Path) -> io::Result<Capacity> {
    Err(io::ErrorKind::Unsupported.into())
}

/// A successful preflight cannot reserve space. Keep the OS error for diagnostics.
pub fn restore_error(error: anyhow::Error) -> anyhow::Error {
    if error
        .downcast_ref::<io::Error>()
        .is_some_and(|cause| cause.kind() == io::ErrorKind::StorageFull)
    {
        error.context(tr!("目标存储空间不足。"))
    } else {
        error
    }
}

/// The staged copy must fit alongside the live data, even on overwrite.
/// The quota can change later and some filesystems cannot report it. This
/// preflight does not replace the caller's write and rollback checks.
pub fn check_staging_space<'a>(
    parent: &Path,
    files: impl IntoIterator<Item = &'a snapshots::Blob>,
) -> anyhow::Result<()> {
    if let Ok(disk) = capacity(parent) {
        anyhow::ensure!(
            files
                .into_iter()
                .try_fold(disk.available, |left, file| left.checked_sub(file.size))
                .is_some(),
            tr!("目标存储空间不足。")
        );
    }

    Ok(())
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Usage {
    pub bytes: u64,
    pub files: u64,
    pub skipped: u64,
}

impl Usage {
    fn add(&mut self, other: Self) {
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.files += other.files;
        self.skipped += other.skipped;
    }
}

#[derive(Default, Debug)]
pub struct Folder {
    pub path: PathBuf,
    pub usage: Usage,
    pub children: Vec<Folder>,
}

#[derive(Debug)]
pub struct Report {
    pub root: PathBuf,
    pub exists: bool,
    pub capacity: Option<Capacity>,
    pub usage: Usage,
    pub folders: Vec<Folder>,
    pub other: Usage,
}

// Keep just the two levels used by the settings page. Even a large asset
// index or world needs no per-file state beyond the pending directories.
fn measure(path: &Path, detail: bool) -> Folder {
    let mut result = Folder {
        path: path.to_owned(),
        ..Default::default()
    };
    let mut stack = vec![path.to_owned()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            result.usage.skipped += 1;
            continue;
        };

        for entry in entries {
            let Ok(entry) = entry else {
                result.usage.skipped += 1;
                continue;
            };

            let child = entry.path();

            match snapshots::metadata(&child) {
                Ok(Some(meta)) if meta.is_file() => {
                    result.usage.bytes = result.usage.bytes.saturating_add(meta.len());
                    result.usage.files += 1;
                }
                Ok(Some(_)) if detail && dir == path => {
                    if entry.file_name().as_encoded_bytes().starts_with(b".") {
                        stack.push(child);
                    } else {
                        let sub = measure(&child, false);
                        result.usage.add(sub.usage);
                        result.children.push(sub);
                    }
                }
                Ok(Some(_)) => stack.push(child),
                _ => result.usage.skipped += 1,
            }
        }
    }

    result.children.sort_unstable_by(|a, b| {
        b.usage
            .bytes
            .cmp(&a.usage.bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    result
}

pub const CATEGORIES: [&str; 6] = [
    "instances",
    "shared-game",
    "minecraft",
    "runtimes",
    "download-objects",
    "download-parts",
];

pub fn scan(root: &Path) -> anyhow::Result<Report> {
    let mut report = Report {
        root: root.to_owned(),
        exists: snapshots::directory(root, false)?,
        capacity: None,
        usage: Usage::default(),
        folders: Vec::new(),
        other: Usage::default(),
    };

    if !report.exists {
        return Ok(report);
    }

    report.capacity = capacity(root).ok().filter(|v| v.total != 0);

    for item in fs::read_dir(root)? {
        let Ok(item) = item else {
            report.other.skipped += 1;
            continue;
        };

        let path = item.path();

        match snapshots::metadata(&path) {
            Ok(Some(meta)) if meta.is_file() => {
                report.other.files += 1;
                report.other.bytes = report.other.bytes.saturating_add(meta.len());
            }
            Ok(Some(_)) => {
                let name = item.file_name();
                let key = name.to_str().unwrap_or_default();
                let folder = measure(
                    &path,
                    matches!(key, "instances" | "minecraft" | "shared-game"),
                );

                if CATEGORIES.contains(&key) {
                    report.usage.add(folder.usage);
                    report.folders.push(folder);
                } else {
                    report.other.add(folder.usage);
                }
            }
            _ => report.other.skipped += 1,
        }
    }

    report.usage.add(report.other);

    Ok(report)
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/storage.rs"]
mod tests;

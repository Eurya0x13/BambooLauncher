//! Completed ticket files only. Partial files and their resume state stay
//! private to the ticket. A cache entry is always rehashed on the way out.
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use super::Expected;

const BYTES: u64 = 1024 * 1024 * 1024;
const FILES: usize = 4096;

pub(crate) struct ObjectCache {
    root: PathBuf,
    pending_bytes: AtomicU64,
}

impl ObjectCache {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            pending_bytes: AtomicU64::new(0),
        }
    }

    pub(crate) fn path(&self, digest: Expected<'_>) -> Option<PathBuf> {
        let (hex, len) = match digest {
            Expected::Sha1(_, Some(strong)) => (strong, 128),
            Expected::Sha1(sha1, None) => (sha1, 40),
            #[cfg(not(target_os = "android"))]
            Expected::Sha256(sha256) => (sha256, 64),
        };
        (hex.len() == len && hex.bytes().all(|c| c.is_ascii_hexdigit()))
            .then(|| self.root.join(hex.to_ascii_lowercase()))
    }

    // The destination has already been published independently. Rename the
    // verified ticket file without ever exposing a writable .part as a hit.
    // Failure (including cross-volume moves) leaves normal ticket cleanup intact.
    pub(crate) async fn retain(&self, part: &Path, entry: &Path, size: u64) {
        if size > BYTES
            || tokio::fs::create_dir_all(&self.root).await.is_err()
            || tokio::fs::rename(part, entry).await.is_err()
        {
            return;
        }
        // Amortize directory scans during large packs, including many tiny files.
        let weight = size.max(BYTES / FILES as u64);
        if self.pending_bytes.fetch_add(weight, Ordering::Relaxed) + weight >= BYTES / 8 {
            self.pending_bytes.swap(0, Ordering::Relaxed);
            let root = self.root.clone();
            let _ = super::disk(move || trim(&root, BYTES, FILES).map_err(Into::into)).await;
        }
    }

    pub(crate) fn finish(&self) {
        if self.pending_bytes.swap(0, Ordering::Relaxed) != 0 {
            let _ = trim(&self.root, BYTES, FILES);
        }
    }
}

// Only collectors need to serialize. Readers hold the opened file through
// verification, so a concurrent eviction is either harmless or a cache miss.
fn trim(root: &Path, max_bytes: u64, max_files: usize) -> io::Result<()> {
    let guard = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("gc.lock"))?;
    match guard.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(()),
        Err(fs::TryLockError::Error(e)) => return Err(e),
    }
    let mut entries = Vec::new();
    let mut total = 0u64;
    for item in fs::read_dir(root)?.flatten() {
        let name = item.file_name();
        let name = name.as_encoded_bytes();
        if !matches!(name.len(), 40 | 64 | 128) || !name.iter().all(u8::is_ascii_hexdigit) {
            continue;
        }
        if let Ok(meta) = item.metadata()
            && meta.is_file()
        {
            total = total.saturating_add(meta.len());
            entries.push((meta.modified()?, item.path(), meta.len()));
        }
    }
    let mut count = entries.len();
    if total <= max_bytes && count <= max_files {
        return Ok(());
    }
    entries.sort_unstable();
    for (_, path, size) in entries {
        if fs::remove_file(path).is_ok() {
            total -= size;
            count -= 1;
        }
        if total <= max_bytes && count <= max_files {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../test/core/download/object_cache.rs"]
mod object_cache;

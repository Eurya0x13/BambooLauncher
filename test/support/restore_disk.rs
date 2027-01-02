//! Linux-only tests run by scripts/core/test-restore-disk.sh in a private tmpfs.
use std::{fs, io, os::unix::fs::MetadataExt, path::Path};

/// Leave exactly one block. The small fixture passes the logical size check,
/// then a second staged file needs a new block and the kernel returns ENOSPC.
pub fn interrupt<T>(
    root: &Path,
    restore: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<()> {
    let disk = bamboo_storage::storage::capacity(root)?;
    anyhow::ensure!(
        disk.total == 8 * 1024 * 1024,
        "expected isolated 8 MiB filesystem"
    );
    let filler = tempfile::NamedTempFile::new_in(root)?;
    let block = fs::metadata(root)?.blksize() as usize;
    anyhow::ensure!(
        disk.available > block as u64,
        "fixture must fit before filling"
    );
    fs::write(filler.path(), vec![1u8; disk.available as usize - block])?;
    assert_eq!(
        bamboo_storage::storage::capacity(root)?.available,
        block as u64
    );
    let error = restore().err().expect("restore must run out of space");
    assert_eq!(error.to_string(), tr!("目标存储空间不足。"));
    let cause = error.downcast_ref::<io::Error>().expect("kernel I/O error");
    // NamedTempFile wraps the errno with the path, retaining only ErrorKind.
    assert_eq!(cause.kind(), io::ErrorKind::StorageFull, "{error:#}");
    if let Some(errno) = cause.raw_os_error() {
        assert_eq!(errno, 28);
    }
    eprintln!("staging failed with {cause}, releasing reserved blocks for retry");
    filler.close()?;
    Ok(())
}

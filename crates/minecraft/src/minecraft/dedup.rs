use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt as _, OpenOptionsExt as _},
    },
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use sha2::{Digest as _, Sha256};

use super::modrinth::valid_mod_filename;

#[derive(Default)]
pub struct Report {
    pub shared_files: usize,
    pub skipped_files: usize,
}

/// The caller holds the game and mod locks for each distinct isolated instance.
pub fn share_mod_data(instances: &[PathBuf]) -> Result<Report> {
    let mut files = BTreeMap::<_, Vec<_>>::new();
    for (instance, directory) in instances.iter().enumerate() {
        let game = directory.join("game");
        let mods = game.join("mods");

        if !real_directory(&game)? || !real_directory(&mods)? {
            continue;
        }

        for entry in fs::read_dir(mods)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };

            let filename = name.strip_suffix(".disabled").unwrap_or(name);

            if !valid_mod_filename(filename) {
                continue;
            }

            let meta = entry.metadata()?;
            if meta.is_file() && meta.len() > 0 {
                files
                    .entry((meta.dev(), meta.len()))
                    .or_default()
                    .push((instance, entry.path()));
            }
        }
    }

    let mut report = Report::default();
    for ((_, size), group) in files {
        if !group.iter().any(|item| item.0 != group[0].0) {
            continue;
        }

        let mut sources = HashMap::new();
        for (instance, path) in &group {
            let mut source = open_mod(path, false)?;
            let mut hash = Sha256::new();
            let mut read_total = 0;
            let mut buffer = [0u8; 64 * 1024];

            loop {
                let read = source.read(&mut buffer)?;
                if read == 0 {
                    break;
                }

                hash.update(&buffer[..read]);
                read_total += read as u64;
            }

            if read_total != size {
                continue;
            }

            let (prior_instance, prior_path) =
                sources.entry(hash.finalize()).or_insert((instance, path));

            if *prior_instance == instance {
                continue;
            }

            let source = open_mod(prior_path, false)?;
            let destination = open_mod(path, true)?;

            if share_ranges(&source, &destination, size)
                .with_context(|| tr_format!("去重模组文件 {}", path.display()))?
            {
                report.shared_files += 1;
            } else {
                report.skipped_files += 1;
            }
        }
    }

    Ok(report)
}

fn real_directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.is_dir()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn open_mod(path: &Path, write: bool) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(write)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

fn share_ranges(source: &File, destination: &File, size: u64) -> io::Result<bool> {
    // Linux UAPI file_dedupe_range with one inline file_dedupe_range_info.
    #[repr(C)]
    struct Request {
        source_offset: u64,
        length: u64,
        destination_count: u16,
        reserved1: u16,
        reserved2: u32,
        destination_fd: i64,
        destination_offset: u64,
        bytes_deduped: u64,
        status: i32,
        reserved3: u32,
    }

    // _IOWR(0x94, 54, struct file_dedupe_range). Only the 24-byte header is encoded.
    const FIDEDUPERANGE: libc::Ioctl = 0xc018_9436_u32 as libc::Ioctl;
    let mut offset = 0;
    while offset < size {
        let mut request = Request {
            source_offset: offset,
            length: size - offset,
            destination_count: 1,
            reserved1: 0,
            reserved2: 0,
            destination_fd: i64::from(destination.as_raw_fd()),
            destination_offset: offset,
            bytes_deduped: 0,
            status: 0,
            reserved3: 0,
        };

        // Both descriptors and the one-destination argument outlive the ioctl.
        // The kernel compares the bytes under filesystem locks before sharing blocks.
        let output = unsafe { libc::ioctl(source.as_raw_fd(), FIDEDUPERANGE, &mut request) };

        if output == -1 || request.status < 0 {
            let error = if output == -1 {
                io::Error::last_os_error()
            } else {
                io::Error::from_raw_os_error(-request.status)
            };

            return match error.raw_os_error() {
                Some(libc::ENOTTY | libc::EOPNOTSUPP | libc::EINVAL | libc::EXDEV) => Ok(false),
                _ => Err(error),
            };
        }

        if request.status != 0
            || request.bytes_deduped == 0
            || request.bytes_deduped > size - offset
        {
            return Ok(false);
        }

        offset += request.bytes_deduped;
    }

    Ok(true)
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/dedup.rs"]
mod tests;

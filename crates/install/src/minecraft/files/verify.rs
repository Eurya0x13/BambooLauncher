use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

use anyhow::{Context as _, Result, ensure};
use sha1::{Digest as _, Sha1};
use sha2::Sha512;
use tempfile::NamedTempFile;

use super::{ARTIFACT_LIMIT, BUFFER_SIZE, Control, Transfer, transfer};

pub fn valid_hash(hash: &str) -> bool {
    hash.len() == 40 && hash.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn file_sha1(file: &mut File, size: u64, control: &Control) -> Result<String> {
    let copied = copy_and_hash(
        file,
        &mut io::sink(),
        size,
        control,
        Transfer::Silent,
        false,
        &mut [0; BUFFER_SIZE],
    )?;
    ensure!(copied.size == size, "文件大小已变化");
    Ok(copied.sha1)
}

pub fn valid_sha512(hash: &str) -> bool {
    hash.len() == 128 && hash.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn verify(path: &Path, sha1: &str, size: Option<u64>, control: &Control) -> Result<()> {
    let file = copy_and_hash(
        &mut File::open(path).with_context(|| format!("打开 {}", path.display()))?,
        &mut io::sink(),
        size.unwrap_or(ARTIFACT_LIMIT),
        control,
        Transfer::Silent,
        false,
        &mut [0; BUFFER_SIZE],
    )?;
    ensure!(
        file.sha1.eq_ignore_ascii_case(sha1) && size.is_none_or(|expected| expected == file.size),
        "{} 的处理器产物校验失败",
        path.display()
    );
    Ok(())
}

pub fn publish(
    path: &Path,
    input: &mut impl Read,
    sha1: Option<&str>,
    size: Option<u64>,
    control: &Control,
) -> Result<()> {
    publish_with_digest(path, input, sha1, size, control).map(|_| ())
}

pub fn publish_with_digest(
    path: &Path,
    input: &mut impl Read,
    sha1: Option<&str>,
    size: Option<u64>,
    control: &Control,
) -> Result<FileDigest> {
    publish_file(path, input, sha1, size, control, false)
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct FileDigest {
    pub sha1: String,
    pub size: u64,
}

pub fn publish_if_damaged(
    path: &Path,
    input: &mut impl Read,
    sha1: Option<&str>,
    size: Option<u64>,
    control: &Control,
) -> Result<FileDigest> {
    publish_file(path, input, sha1, size, control, true)
}

fn publish_file(
    path: &Path,
    input: &mut impl Read,
    sha1: Option<&str>,
    size: Option<u64>,
    control: &Control,
    reuse_target: bool,
) -> Result<FileDigest> {
    let parent = path.parent().context("目标目录无效")?;
    fs::create_dir_all(parent)?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    let limit = size.unwrap_or(ARTIFACT_LIMIT);
    let file = copy_and_hash(
        input,
        &mut temporary,
        limit,
        control,
        Transfer::Silent,
        false,
        &mut [0; BUFFER_SIZE],
    )?;

    ensure!(
        sha1.is_none_or(|hash| file.sha1.eq_ignore_ascii_case(hash))
            && size.is_none_or(|size| size == file.size),
        "{} 的文件长度或校验值不匹配",
        path.display()
    );
    control.check_cancelled()?;

    if !reuse_target || verify(path, &file.sha1, Some(file.size), control).is_err() {
        control.check_cancelled()?;
        temporary.flush()?;
        temporary.persist(path)?;
    }

    Ok(FileDigest {
        sha1: file.sha1,
        size: file.size,
    })
}

pub(super) struct CopiedFile {
    pub(super) size: u64,
    pub(super) sha1: String,
    pub(super) sha512: Option<String>,
}

pub(super) fn copy_and_hash(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
    control: &Control,
    transfer: Transfer<'_>,
    check_sha512: bool,
    buffer: &mut [u8; BUFFER_SIZE],
) -> Result<CopiedFile> {
    let mut hash = Sha1::new();
    let mut sha512 = check_sha512.then(Sha512::new);
    let mut size = 0;

    loop {
        control.check_cancelled()?;
        let length = reader.read(buffer).context("读取文件数据")?;
        if length == 0 {
            break;
        }

        size += length as u64;
        ensure!(size <= limit, "文件超过官方目录中的大小限制");
        let bytes = &buffer[..length];
        writer.write_all(bytes)?;
        hash.update(bytes);

        if let Some(sha512) = &mut sha512 {
            sha512.update(bytes);
        }

        transfer.received(size, control);
    }

    Ok(CopiedFile {
        size,
        sha1: hex::encode(hash.finalize()),
        sha512: sha512.map(|hash| hex::encode(hash.finalize())),
    })
}

pub(super) async fn publish_download(
    part: &Path,
    path: &Path,
    size: u64,
    consume: bool,
    control: &Control,
) -> Result<()> {
    if consume {
        match tokio::fs::rename(part, path).await {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
            Err(e) => return Err(e.into()),
        }
    }

    let source = part.to_owned();
    let target = path.to_owned();
    let staged = transfer::disk(move || {
        let mut staged = NamedTempFile::new_in(target.parent().context("下载目录无效")?)?;
        ensure!(
            io::copy(&mut File::open(source)?, &mut staged)? == size,
            "下载缓存长度已变化"
        );
        Ok(staged)
    })
    .await?;

    control.check_cancelled()?;
    staged.persist(path)?;

    if consume {
        tokio::fs::remove_file(part).await?;
    }

    Ok(())
}

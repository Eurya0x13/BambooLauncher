use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek as _, SeekFrom, Write as _},
    path::Path,
};

use anyhow::{Context as _, Result, ensure};
use ureq::{
    Body,
    http::{Response, StatusCode},
};

use super::Control;

pub(super) struct Downloaded {
    pub file: File,
    pub size: u64,
    _lock: File,
}

pub(super) fn range(
    request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    offset: u64,
) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    let request = request.header("accept-encoding", "identity");
    if offset == 0 {
        request
    } else {
        request.header("range", format!("bytes={offset}-"))
    }
}

pub(super) fn fetch(
    path: &Path,
    size: Option<u64>,
    limit: u64,
    request: impl Fn(u64) -> Result<Response<Body>>,
    verify: impl Fn(&mut File, u64) -> Result<bool>,
    progress: impl Fn(u64, Option<u64>),
    control: &Control,
) -> Result<Downloaded> {
    fs::create_dir_all(path.parent().context("下载缓存目录无效")?)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    control.checkpoint()?;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    ensure!(
        size.is_none_or(|size| size <= limit),
        "下载文件超过大小限制"
    );
    let limit = size.unwrap_or(limit);
    let previous = file.metadata()?.len();
    if previous > 0 && previous <= limit && size.is_none_or(|size| previous == size) {
        if verify(&mut file, previous)? {
            progress(previous, Some(previous));
            file.rewind()?;
            return Ok(Downloaded {
                file,
                size: previous,
                _lock: lock,
            });
        }
    }
    let mut offset = previous;
    if previous >= limit || size == Some(previous) {
        offset = 0;
        file.set_len(0)?;
    }
    loop {
        control.checkpoint()?;
        progress(offset, size);
        let (mut response, total, append) = open_response(&request, offset, size, limit)?;
        let resumed = offset != 0 && append;
        if !resumed {
            offset = 0;
            file.set_len(0)?;
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = offset;
        let mut body = response.body_mut().as_reader();
        let mut buffer = [0; 64 * 1024];
        progress(bytes, total);
        loop {
            control.checkpoint()?;
            let len = body.read(&mut buffer).context("读取下载文件")?;
            if len == 0 {
                break;
            }
            let next = bytes + len as u64;
            ensure!(next <= total.unwrap_or(limit), "响应超出下载文件大小");
            file.write_all(&buffer[..len])?;
            bytes = next;
            progress(bytes, total);
        }
        if total.is_some_and(|total| bytes != total) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "下载文件不完整").into());
        }
        file.rewind()?;
        if verify(&mut file, bytes)? {
            control.check_cancelled()?;
            file.sync_all()?;
            file.rewind()?;
            return Ok(Downloaded {
                file,
                size: bytes,
                _lock: lock,
            });
        }
        file.set_len(0)?;
        ensure!(resumed, "文件长度或哈希校验失败");
        offset = 0;
    }
}

fn open_response(
    request: &impl Fn(u64) -> Result<Response<Body>>,
    offset: u64,
    size: Option<u64>,
    limit: u64,
) -> Result<(Response<Body>, Option<u64>, bool)> {
    let response = match request(offset) {
        Ok(response) => response,
        Err(error)
            if offset != 0
                && matches!(error.downcast_ref(), Some(ureq::Error::StatusCode(416))) =>
        {
            return open_response(request, 0, size, limit);
        }
        Err(error) => return Err(error),
    };
    let headers = response.headers();
    let length = headers
        .get("content-length")
        .map(|value| Ok::<u64, anyhow::Error>(value.to_str()?.parse()?))
        .transpose()?;
    let identity = headers
        .get("content-encoding")
        .is_none_or(|value| value.as_bytes().eq_ignore_ascii_case(b"identity"));
    if offset != 0 && response.status() == StatusCode::PARTIAL_CONTENT {
        let range = headers.get("content-range").and_then(|value| {
            let (range, total) = value
                .to_str()
                .ok()?
                .strip_prefix("bytes ")?
                .split_once('/')?;
            let (start, end) = range.split_once('-')?;
            Some((
                start.parse::<u64>().ok()?,
                end.parse::<u64>().ok()?,
                total.parse::<u64>().ok()?,
            ))
        });
        if let Some((start, end, total)) = range
            && identity
            && start == offset
            && start <= end
            && end.checked_add(1) == Some(total)
            && total <= limit
            && size.is_none_or(|size| size == total)
            && length.is_none_or(|length| length == total - offset)
        {
            return Ok((response, Some(total), true));
        }
        return open_response(request, 0, size, limit);
    }
    ensure!(
        response.status() == StatusCode::OK && identity,
        "无效的文件下载响应"
    );
    ensure!(
        length.is_none_or(|length| length <= limit && size.is_none_or(|size| size == length)),
        "下载长度与文件目录不一致"
    );
    Ok((response, size.or(length), false))
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/download_resume.rs"]
mod tests;

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};

use crate::minecraft::{Control, files};

use super::catalog::ArchiveType;

const MAX_ENTRIES: usize = 4096;
const MAX_EXPANDED: u64 = 1024 * 1024 * 1024;
const MAX_LINK: u64 = 4096;

pub(super) fn extract(
    archive: File,
    kind: ArchiveType,
    destination: &Path,
    control: &Control,
) -> Result<()> {
    let result = match kind {
        ArchiveType::Zip => extract_zip(archive, destination, control),
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        ArchiveType::TarGz => extract_tar(archive, destination, control),
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        ArchiveType::TarGz => anyhow::bail!("当前平台没有可用的 tar.gz JRE 安装方式"),
    };
    result.context("解压 Java 运行时")
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn extract_tar(file: File, destination: &Path, control: &Control) -> Result<()> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    archive.set_mask(0o7022);
    archive.set_overwrite(false);
    let mut total = 0;
    let mut links = Vec::new();

    for (index, entry) in archive.entries()?.enumerate() {
        control.checkpoint()?;
        ensure!(index < MAX_ENTRIES, "JRE 归档文件过多");
        let mut entry = entry?;
        check_expanded(&mut total, entry.size())?;
        let path = files::archive_path(
            entry
                .path()?
                .to_str()
                .context("JRE 归档路径无效")?
                .trim_end_matches('/'),
        )?;
        let kind = entry.header().entry_type();

        if kind.is_symlink() {
            let target = entry.link_name()?.context("JRE 符号链接缺少目标")?;
            links.push((path, target.into_owned()));
        } else {
            ensure!(
                kind.is_file() || kind.is_dir(),
                "JRE 归档包含不支持的文件类型"
            );
            ensure!(entry.unpack_in(destination)?, "JRE 归档路径无效");
        }
    }

    create_links(destination, links)
}

fn extract_zip(file: File, destination: &Path, control: &Control) -> Result<()> {
    use std::io::{self, Read as _};

    let mut archive = zip::ZipArchive::new(file)?;
    ensure!(archive.len() <= MAX_ENTRIES, "JRE 归档文件过多");
    let mut total = 0;
    let mut links = Vec::new();

    for index in 0..archive.len() {
        control.checkpoint()?;
        let entry = archive.by_index(index)?;
        let size = entry.size();
        check_expanded(&mut total, size)?;
        let relative = files::archive_path(entry.name()?.trim_end_matches('/'))?;
        let path = destination.join(&relative);

        if entry.is_dir() {
            fs::create_dir_all(path)?;
        } else if entry.is_symlink() {
            ensure!(size <= MAX_LINK, "JRE 符号链接路径过长");
            let mut target = String::new();
            entry.take(MAX_LINK + 1).read_to_string(&mut target)?;
            ensure!(target.len() as u64 == size, "JRE 符号链接长度无效");
            links.push((relative, PathBuf::from(target)));
        } else {
            #[cfg(unix)]
            let mode = entry.unix_mode().unwrap_or(0o644) & 0o755;
            fs::create_dir_all(path.parent().context("JRE 归档路径无效")?)?;
            let mut output = File::create_new(&path)?;
            ensure!(
                io::copy(&mut entry.take(size + 1), &mut output)? == size,
                "JRE 归档文件长度无效"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                output.set_permissions(fs::Permissions::from_mode(mode))?;
            }
        }
    }

    create_links(destination, links)
}

fn check_expanded(total: &mut u64, size: u64) -> Result<()> {
    ensure!(size <= MAX_EXPANDED - *total, "JRE 解压后的文件过大");
    *total += size;
    Ok(())
}

fn create_links(destination: &Path, links: Vec<(PathBuf, PathBuf)>) -> Result<()> {
    #[cfg(not(unix))]
    {
        let _ = destination;
        ensure!(links.is_empty(), "当前系统不支持此 JRE 归档中的符号链接");
    }
    #[cfg(unix)]
    {
        use std::path::Component;

        for (path, target) in &links {
            let parent = path.parent().context("JRE 符号链接缺少父目录")?;
            let mut depth = parent.components().count();
            ensure!(
                depth != 0
                    && !target.as_os_str().is_empty()
                    && target.as_os_str().len() as u64 <= MAX_LINK,
                "JRE 符号链接路径无效"
            );

            for part in target.components() {
                match part {
                    Component::Normal(_) => depth += 1,
                    Component::CurDir => {}
                    Component::ParentDir if depth > 1 => depth -= 1,
                    _ => anyhow::bail!("JRE 符号链接指向归档外"),
                }
            }

            fs::create_dir_all(destination.join(parent))?;
        }

        for (link, target) in &links {
            std::os::unix::fs::symlink(target, destination.join(link))?;
        }

        let root = destination.canonicalize()?;
        for (link, _) in links {
            ensure!(
                destination.join(link).canonicalize()?.starts_with(&root),
                "JRE 符号链接指向归档外"
            );
        }
    }

    Ok(())
}

#[cfg(all(test, unix))]
#[path = "../../../../test/core/minecraft/java/archive.rs"]
mod tests;

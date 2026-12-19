//! Advisory evidence only. A desktop native may be optional or have a Java fallback.
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};
use zip::ZipArchive;

pub fn preview(names: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<String> {
    let mut lines = Vec::new();
    for name in names {
        let file = name.as_ref().rsplit(['/', '\\']).next().unwrap_or_default();
        let lower = file.to_ascii_lowercase();

        let reason = if lower.ends_with(".dll")
            || lower.ends_with(".dylib")
            || lower.contains("natives-windows")
            || lower.contains("natives-macos")
        {
            tr!("清单包含桌面原生库")
        } else if (lower.contains("x86_64") || lower.contains("amd64") || lower.contains("x86-64"))
            && (lower.contains("native") || lower.ends_with(".so"))
        {
            tr!("清单包含 x86-64 原生库")
        } else if lower.starts_with("vulkanmod-") || lower.starts_with("vulkanmod_") {
            tr!("需要核对 Vulkan 及模组所需扩展")
        } else {
            continue;
        };

        lines.push(format!(
            "{reason} - {}",
            file.chars().take(90).collect::<String>()
        ));

        if lines.len() == 3 {
            break;
        }
    }

    lines.push(
        tr!("清单无法确认所有原生库及图形要求。安装后请在「工具 → 实例健康检查」中核对。").into(),
    );
    lines
}

// Android APKs ship arm64. Check ELF class, byte order and e_machine,
// not the architecture advertised in an archive directory name.
fn arm64(header: &[u8; 20]) -> bool {
    &header[..6] == b"\x7fELF\x02\x01" && u16::from_le_bytes([header[18], header[19]]) == 183
}

fn inspect(path: &Path) -> anyhow::Result<Option<&'static str>> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    let mut foreign = false;
    let mut matching = false;
    let mut count = 0;

    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i)?;
        let name = entry.name()?.to_ascii_lowercase();

        if name.ends_with(".dll") || name.ends_with(".dylib") {
            foreign = true;
        }

        if !name.ends_with(".so") && !name.contains(".so.") {
            continue;
        }

        count += 1;
        anyhow::ensure!(
            count <= 128 && entry.size() <= 512 * 1024 * 1024,
            "native scan limit"
        );
        drop(entry);
        let mut header = [0; 20];
        zip.by_index(i)?.read_exact(&mut header)?;

        if arm64(&header) {
            matching = true;
        } else {
            foreign = true;
        }
    }

    Ok((foreign && !matching).then(|| tr!("含其他平台原生库，未找到 ARM64 库")))
}

pub(crate) fn installed(mods: &Path) -> Vec<String> {
    let entries = match fs::read_dir(mods) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return vec![],
        Err(_) => return vec![tr!("无法核对模组原生库").into()],
    };
    let mut warnings = Vec::new();

    for file in entries.flatten() {
        let path = file.path();
        if !file.file_type().is_ok_and(|ty| ty.is_file())
            || !path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("jar"))
        {
            continue;
        }

        if let Some(reason) = inspect(&path).unwrap_or(Some(tr!("无法核对模组原生库"))) {
            warnings.push(format!("{reason} - {}", file.file_name().to_string_lossy()));
        }

        if warnings.len() == 8 {
            break;
        }
    }

    warnings
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/android_pack.rs"]
mod tests;

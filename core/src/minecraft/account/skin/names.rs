//! Display names never form a path. Texture identity remains pixel/model based.
use super::*;
use std::collections::HashSet;

const LIMIT: usize = 64;

pub fn error(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some(tr!("请输入名称。"))
    } else if name.chars().count() > LIMIT || name.chars().any(char::is_control) {
        Some(tr!("名称最多 64 个字符，且不能包含控制字符。"))
    } else {
        None
    }
}

#[derive(Deserialize)]
struct Label {
    #[serde(alias = "alias")]
    name: String,
}

// Only inspect labels. Avoid decoding the entire library for a single import.
fn taken(dir: &Path, except: &Path, reserved: &[&str]) -> Result<HashSet<String>> {
    let mut names: HashSet<_> = reserved.iter().map(|n| n.to_lowercase()).collect();
    if dir.try_exists()? {
        for file in fs::read_dir(dir)? {
            let file = file?;
            let path = file.path();

            if path != except
                && path.extension().is_some_and(|ext| ext == "json")
                && file.file_type()?.is_file()
                && let Ok(input) = fs::File::open(path)
                && let Ok(label) = serde_json::from_reader::<_, Label>(std::io::BufReader::new(
                    input.take(MAX * 2),
                ))
            {
                names.insert(label.name.trim().to_lowercase());
            }
        }
    }

    Ok(names)
}

pub(super) fn rename(path: &Path, value: &str, reserved: &[&str]) -> Result<String> {
    let value = value.trim();
    if let Some(message) = error(value) {
        bail!("{message}");
    }

    let names = taken(path.parent().unwrap(), path, reserved)?;
    ensure!(
        !names.contains(&value.to_lowercase()),
        tr!("库中已有同名条目。")
    );

    Ok(value.to_owned())
}

pub(super) fn imported(path: &Path, source: &Path, reserved: &[&str]) -> Result<String> {
    let names = taken(path.parent().unwrap(), path, reserved)?;
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let stem = stem
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(LIMIT)
        .collect::<String>();

    for number in 1.. {
        let name = if stem.trim().is_empty() {
            format!("{number:02}")
        } else if number == 1 {
            stem.trim().to_owned()
        } else {
            let suffix = format!(" ({number})");
            let prefix: String = stem.chars().take(LIMIT - suffix.len()).collect();
            format!("{}{suffix}", prefix.trim_end())
        };

        if !names.contains(&name.to_lowercase()) {
            return Ok(name);
        }
    }

    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_empty_reserved_and_long_unicode_names() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("new.json");
        assert_eq!(imported(&path, Path::new("  .png"), &[])?, "01");
        assert_eq!(
            imported(&path, Path::new("steve.png"), &["Steve"])?,
            "steve (2)"
        );
        let long = "竹".repeat(80);
        let source = format!("{long}.png");
        let name = imported(&path, Path::new(&source), &[&"竹".repeat(64)])?;

        assert_eq!(name.chars().count(), 64);
        assert!(name.ends_with(" (2)"));
        assert!(error("  ").is_some());
        assert!(error("a\nb").is_some());
        assert!(error(&long).is_some());

        Ok(())
    }
}

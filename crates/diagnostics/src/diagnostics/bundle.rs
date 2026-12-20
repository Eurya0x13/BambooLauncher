//! Export only the immutable, redacted sections shown in the preview.
use anyhow::{Result, ensure};
use regex::Regex;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::LazyLock,
};
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Environment,
    Checks,
    Launcher,
    Game,
    Crash,
}
impl Part {
    pub fn filename(self) -> &'static str {
        match self {
            Self::Environment => "environment.txt",
            Self::Checks => "checks.txt",
            Self::Launcher => "launcher.log",
            Self::Game => "minecraft.log",
            Self::Crash => "crash.txt",
        }
    }
}

pub struct Section {
    part: Part,
    text: String,
}
impl Section {
    pub fn redact(part: Part, input: &str, names: &[String]) -> Self {
        // Drop whole lines for sensitive fields, including values containing spaces.
        static DROP: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?i)token|authorization|bearer |xbl3|password|passwd|cookie|secret|",
                r"session(?:id|[-_ ]id|:)|",
                r"user(?:name|properties| id)|client[-_ ]?id|uuid|xuid|profileid|setting user|",
                r"玩家名称|账户|账号|令牌|用户名|登录|密码|\[chat\]|chat message|",
                r"command line|jvm (?:flags|args|arguments)|--gameDir|environment variables|",
                r"server (?:ip|address)|connecting to |multiplayer server|access key|private key"
            ))
            .unwrap()
        });
        static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?i)[a-z][a-z0-9+.-]*://\S+|(?:[a-z]:[\\/]|\\\\|(?:^|[\s=(])/[^\s]).*|",
                r"[\w.+-]+@[\w.-]+|\b(?:\d{1,3}\.){3}\d{1,3}(?::\d+)?\b|",
                r"(?:[0-9a-f]{0,4}:){3,}[0-9a-f:]*|::[0-9a-f]+|",
                r"[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}|[a-z0-9_+=.-]{32,}|\b\d{12,}\b"
            ))
            .unwrap()
        });
        let names = names
            .iter()
            .filter(|n| !n.trim().is_empty())
            .map(|n| n.to_lowercase())
            .collect::<Vec<_>>();
        let mut text = String::new();

        for line in input.lines() {
            let line = line
                .chars()
                .filter(|c| !c.is_control() || *c == '\t')
                .collect::<String>();
            let lower = line.to_lowercase();

            if DROP.is_match(&line) || names.iter().any(|name| lower.contains(name)) {
                if !text.ends_with("[redacted]\n") {
                    text.push_str("[redacted]\n");
                }
            } else {
                text.push_str(&PRIVATE.replace_all(&line, "[redacted]"));
                text.push('\n');
            }
        }

        Self { part, text }
    }

    pub fn part(&self) -> Part {
        self.part
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

pub fn export(folder: &Path, sections: &[Section], selected: &[Part]) -> Result<PathBuf> {
    ensure!(!selected.is_empty(), "No sections selected");
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    let mut zip = ZipWriter::new(temp.as_file_mut());

    for &part in selected {
        let section = sections
            .iter()
            .find(|s| s.part == part)
            .ok_or_else(|| anyhow::anyhow!("Missing preview"))?;
        zip.start_file(part.filename(), SimpleFileOptions::default())?;
        zip.write_all(section.text.as_bytes())?;
    }

    zip.finish()?.sync_all()?;
    let path = folder.join(format!(
        "Bamboo-diagnostics-{}.zip",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    temp.persist_noclobber(&path)?;

    Ok(path)
}

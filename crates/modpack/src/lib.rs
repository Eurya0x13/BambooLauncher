use anyhow::{Result, ensure};
use bamboo_game::{InstalledVersion, install};
use bamboo_install::{Control, Stage, files, version_catalog};
use bamboo_instance::{LoaderSelection, manifest::Version, settings};
use serde::{Deserialize, Serialize};

pub mod pack;
pub mod resources;

pub const SAVES: &[&str] = &["saves"];
pub const LOCAL_CONTENT: &[&str] = &[
    "mods",
    "resourcepacks",
    "texturepacks",
    "shaderpacks",
    "datapacks",
    "config",
    "defaultconfigs",
    "scripts",
    "kubejs",
    "options.txt",
    "optionsof.txt",
    "servers.dat",
];

#[derive(Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct PackPreview {
    pub name: String,
    pub version: String,
    pub game: String,
    pub loader: Option<LoaderSelection>,
    pub required_files: usize,
}

pub fn local_pack_target(preview: PackPreview, title: String) -> pack::PackTarget {
    pack::PackTarget {
        location: settings::GameLocation::Isolated,
        record: pack::PackRecord {
            project_id: "local:".into(),
            version_id: String::new(),
            version: preview.version,
            title,
        },
        icon_url: None,
        #[cfg(not(target_os = "android"))]
        java: settings::JavaChoice::Auto,
    }
}

pub fn checked_modrinth_id(id: &str) -> Result<&str> {
    ensure!(
        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric()),
        "Modrinth 返回了无效的标识"
    );
    Ok(id)
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ModRecord {
    pub project_id: String,
    pub version_id: String,
    pub name: String,
    pub version: String,
    pub filename: String,
}

impl ModRecord {
    /// Resolves an installed file to its platform page without guessing from its name.
    /// A CurseForge installation retains its original platform for cross-published mods.
    pub fn project_url(&self, matched_modrinth_id: Option<&str>) -> Option<String> {
        if let Some(id) = self
            .project_id
            .strip_prefix("curseforge:")
            .and_then(|id| id.parse::<std::num::NonZeroU32>().ok())
        {
            return Some(format!("https://www.curseforge.com/projects/{id}"));
        }

        let id = matched_modrinth_id.unwrap_or(&self.project_id);
        Some(format!(
            "https://modrinth.com/mod/{}",
            checked_modrinth_id(id).ok()?
        ))
    }

    pub fn local(filename: &str) -> Self {
        Self {
            project_id: format!("local:{filename}"),
            version_id: String::new(),
            name: filename
                .rsplit_once('.')
                .map_or(filename, |(name, _)| name)
                .to_owned(),
            version: String::new(),
            filename: filename.to_owned(),
        }
    }
}

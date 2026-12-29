use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Result, ensure};
use serde::Deserialize;
use url::Url;

use super::{API, api};

#[derive(Default)]
pub struct GameVersions {
    pub names: Vec<String>,
    pub(super) releases: Vec<String>,
    pub(super) special: HashMap<String, SpecialVersionKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialVersionKind {
    Preview,
    Candidate,
    Snapshot,
    Experimental,
    April,
    Legacy,
    Other,
}

impl SpecialVersionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Preview => "预发布版",
            Self::Candidate => "候选版",
            Self::Snapshot => "快照",
            Self::Experimental => "实验版本",
            Self::April => "愚人节版",
            Self::Legacy => "远古版本",
            Self::Other => "其他版本",
        }
    }

    fn from_version(id: &str, official_type: Option<&str>) -> Option<Self> {
        let lower = id.to_ascii_lowercase();
        let weekly = matches!(
            lower.as_bytes(),
            [
                b'0'..=b'9',
                b'0'..=b'9',
                b'w',
                b'0'..=b'9',
                b'0'..=b'9',
                b'a'..=b'z'
            ]
        );
        let legacy = matches!(lower.as_bytes(), [b'a' | b'b', b'0'..=b'9', ..]);

        if crate::minecraft::is_april_version(id) {
            Some(Self::April)
        } else if lower.contains("-pre") {
            Some(Self::Preview)
        } else if lower.contains("-rc") || lower.contains("-release-candidate") {
            Some(Self::Candidate)
        } else if lower.contains("experimental") {
            Some(Self::Experimental)
        } else if official_type == Some("snapshot") || weekly || lower.contains("-snapshot") {
            Some(Self::Snapshot)
        } else if matches!(
            official_type,
            Some("alpha" | "beta" | "old_alpha" | "old_beta")
        ) || legacy
        {
            Some(Self::Legacy)
        } else if release_order(id).is_some() {
            None
        } else {
            Some(Self::Other)
        }
    }
}

fn release_order(id: &str) -> Option<Vec<u32>> {
    id.split('.')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()
}

#[derive(serde::Serialize)]
pub struct SupportedGameVersions {
    pub releases: Vec<String>,
    pub special: BTreeMap<SpecialVersionKind, Vec<String>>,
}

impl GameVersions {
    pub fn supported_labels(&self, supported: &[String]) -> SupportedGameVersions {
        let mut remaining: HashSet<_> = supported.iter().map(String::as_str).collect();
        let mut labels = Vec::new();
        let mut run = Vec::new();

        let append_run = |labels: &mut Vec<String>, run: &mut Vec<&str>| {
            if let [first, .., last] = run.as_slice() {
                labels.push(format!("{first}–{last}"));
            } else {
                labels.extend(run.iter().map(|version| (*version).to_owned()));
            }

            run.clear();
        };

        for version in &self.releases {
            if remaining.remove(version.as_str()) {
                run.push(version.as_str());
            } else {
                append_run(&mut labels, &mut run);
            }
        }

        append_run(&mut labels, &mut run);
        let mut special = BTreeMap::<_, Vec<String>>::new();
        for version in supported
            .iter()
            .filter(|version| remaining.remove(version.as_str()))
        {
            match self
                .special
                .get(version)
                .copied()
                .or_else(|| SpecialVersionKind::from_version(version, None))
            {
                Some(kind) => special.entry(kind).or_default().push(version.clone()),
                None => labels.push(version.clone()),
            }
        }

        SupportedGameVersions {
            releases: labels,
            special,
        }
    }
}

pub fn game_versions() -> Result<GameVersions> {
    #[derive(Deserialize)]
    struct Tag {
        version: String,
        version_type: String,
        #[serde(default)]
        date: String,
    }
    let mut tags: Vec<Tag> = api(&Url::parse(&format!("{API}/tag/game_version"))?)?;
    ensure!(!tags.is_empty(), "Modrinth 游戏版本目录为空");
    tags.sort_by(|a, b| b.date.cmp(&a.date));
    let mut seen = HashSet::new();
    tags.retain(|tag| seen.insert(tag.version.clone()));
    let mut releases: Vec<_> = tags
        .iter()
        .filter(|tag| tag.version_type == "release")
        .filter_map(|tag| {
            let order = release_order(&tag.version)?;
            Some((order, tag.version.clone()))
        })
        .collect();
    releases.sort_unstable();
    releases.dedup();
    let special = tags
        .iter()
        .filter_map(|tag| {
            SpecialVersionKind::from_version(&tag.version, Some(&tag.version_type))
                .map(|kind| (tag.version.clone(), kind))
        })
        .collect();

    Ok(GameVersions {
        releases: releases.into_iter().map(|(_, version)| version).collect(),
        names: tags.into_iter().map(|tag| tag.version).collect(),
        special,
    })
}

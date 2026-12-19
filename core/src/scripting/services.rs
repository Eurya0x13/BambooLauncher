use std::path::PathBuf;

use anyhow::Context as _;
use mlua::Lua;
#[cfg(not(target_os = "android"))]
use mlua::Value;
use serde::{Deserialize, Serialize};

use crate::minecraft::{DownloadOptions, Job, Loader, curseforge, java, modrinth};

#[cfg(not(target_os = "android"))]
use super::decode;
use super::{Module, installation, native_error};

pub(super) fn java(lua: &Lua, root: PathBuf) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.java", move |module| {
        #[cfg(not(target_os = "android"))]
        {
            module.value("distributions", &java::Distribution::ALL)?;
            module.function("supported_majors", |lua, distribution: Value| {
                let distribution: java::Distribution = decode(lua, distribution)?;
                super::encode(lua, &distribution.majors())
            })?;
            module.query("discover", |()| java::discover())?;
            module.request("releases", |request: JavaReleases| {
                java::releases(request.distribution, request.major)
            })?;
            module.query("add_custom", |path: String| {
                java::add_custom(PathBuf::from(path).as_path())
            })?;
            module.query("set_enabled", |(path, enabled): (String, bool)| {
                java::set_runtime_enabled(&runtime(path)?, enabled)
            })?;
            module.query("remove", |path: String| {
                java::remove_runtime(&runtime(path)?)
            })?;

            let root = root.clone();

            module.function("install", move |lua, release: Value| {
                let job = Job::start_java(
                    DownloadOptions::default(),
                    decode(lua, release)?,
                    root.clone(),
                )
                .map_err(native_error)?;
                installation::bind(lua, job)
            })
        }
        #[cfg(target_os = "android")]
        {
            let _ = &root;
            module.value("bundled_versions", &java::ANDROID_JAVA_VERSIONS)?;
            module.query("discover", |()| java::android_runtimes())?;
            module.data("recommended_major", |major: u8| {
                Ok(java::android_auto_java(major))
            })?;
            module.query("remove", java::clear_android_runtime)?;

            module.function("install", |lua, major: u8| {
                let job =
                    Job::start_java(DownloadOptions::default(), major).map_err(native_error)?;
                installation::bind(lua, job)
            })
        }
    })
}

#[cfg(not(target_os = "android"))]
fn runtime(path: String) -> anyhow::Result<java::RuntimeEntry> {
    let path = PathBuf::from(path);

    java::discover()?
        .into_iter()
        .find(|entry| entry.executable == path)
        .context("Java runtime is not in the Core registry")
}

#[cfg(not(target_os = "android"))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JavaReleases {
    distribution: java::Distribution,
    major: u8,
}

pub(super) fn resources(lua: &Lua) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.modrinth", |module| {
        module.value("page_size", &modrinth::PAGE_SIZE)?;
        module.request("search", |request: Search<String, String>| {
            modrinth::search(&modrinth::Search {
                kind: request.kind.modrinth()?,
                query: request.query,
                game: request.game,
                loader: request.loader,
                category: request.category.as_deref(),
                sort: request.sort.as_deref().unwrap_or("relevance"),
                offset: request.offset,
            })
        })?;
        module.request("versions", |request: Versions<String>| {
            modrinth::versions(
                request.kind.modrinth()?,
                &request.project,
                request.game.as_deref(),
                request.loader,
            )
        })?;
        module.query("game_versions", |()| Ok(modrinth::game_versions()?.names))?;
        module.request("pack_game_versions", |request: PackGames| {
            let mut games =
                modrinth::pack_game_versions(request.loader, &request.candidates, request.initial)?
                    .into_iter()
                    .collect::<Vec<_>>();
            games.sort_unstable();
            Ok(games)
        })?;
        module.request("format_supported_versions", |request: SupportedVersions| {
            Ok(modrinth::game_versions()?.supported_labels(&request.versions))
        })?;

        module.request("check_mod_update", |check: CheckMod| {
            let mut checker =
                modrinth::ModUpdateChecker::new(&check.instance, check.game, check.loader)
                    .context("Modrinth update checking is unavailable for this loader")?;
            checker.check(&check.filename, &mut None)
        })
    })?;

    Module::preload(lua, "bamboo.curseforge", |module| {
        module.value("page_size", &curseforge::PAGE_SIZE)?;
        module.data("available", |()| {
            Ok(curseforge::Client::from_env()?.is_some())
        })?;
        module.request("categories", |kind: ResourceKind| {
            client()?.categories(kind.curseforge())
        })?;
        module.request("search", |request: Search<u32, u8>| {
            let page = client()?.search(&curseforge::Search {
                kind: request.kind.curseforge(),
                query: request.query,
                game: request.game,
                loader: request.loader,
                category: request.category,
                sort: request.sort,
                offset: request.offset,
            })?;

            Ok(CursePage {
                total: page.total(),
                projects: page
                    .data
                    .into_iter()
                    .map(|project| {
                        let downloadable = project.downloadable();
                        let games = project.games(request.loader).map(str::to_owned).collect();

                        CurseProject {
                            id: project.id,
                            name: project.name,
                            summary: project.summary,
                            downloads: project.download_count,
                            authors: project.authors,
                            categories: project.categories,
                            downloadable,
                            games,
                        }
                    })
                    .collect(),
            })
        })?;

        module.request("versions", |request: Versions<u32>| {
            client()?.versions(
                request.project,
                request.kind.curseforge(),
                request.game.as_deref(),
                request.loader,
            )
        })
    })
}

pub(super) fn client() -> anyhow::Result<curseforge::Client> {
    curseforge::Client::from_env()?.context("CurseForge is not configured")
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ResourceKind {
    Mod,
    Modpack,
    ResourcePack,
    Shader,
    DataPack,
    World,
}

impl ResourceKind {
    fn modrinth(self) -> anyhow::Result<modrinth::ProjectType> {
        Ok(match self {
            Self::Mod => modrinth::ProjectType::Mod,
            Self::Modpack => modrinth::ProjectType::Pack,
            Self::World => anyhow::bail!("Modrinth world search is unavailable in Core"),
            other => modrinth::ProjectType::Content(other.content()),
        })
    }

    fn curseforge(self) -> curseforge::ProjectType {
        match self {
            Self::Mod => curseforge::ProjectType::Mod,
            Self::Modpack => curseforge::ProjectType::Pack,
            Self::World => curseforge::ProjectType::World,
            other => curseforge::ProjectType::Content(other.content()),
        }
    }

    fn content(self) -> modrinth::ContentKind {
        match self {
            Self::ResourcePack => modrinth::ContentKind::ResourcePack,
            Self::Shader => modrinth::ContentKind::Shader,
            Self::DataPack => modrinth::ContentKind::DataPack,
            _ => unreachable!("not a content kind"),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search<Category, Sort> {
    kind: ResourceKind,
    #[serde(default)]
    query: String,
    game: Option<String>,
    loader: Option<Loader>,
    category: Option<Category>,
    sort: Option<Sort>,
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Versions<Project> {
    kind: ResourceKind,
    project: Project,
    game: Option<String>,
    loader: Option<Loader>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackGames {
    loader: Option<Loader>,
    candidates: Vec<String>,
    #[serde(default)]
    initial: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupportedVersions {
    versions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckMod {
    instance: PathBuf,
    game: String,
    loader: Loader,
    filename: String,
}

#[derive(Serialize)]
struct CursePage {
    projects: Vec<CurseProject>,
    total: usize,
}

#[derive(Serialize)]
struct CurseProject {
    id: u32,
    name: String,
    summary: String,
    downloads: Option<u64>,
    authors: Vec<curseforge::ProjectAuthor>,
    categories: Vec<curseforge::Category>,
    downloadable: bool,
    games: Vec<String>,
}

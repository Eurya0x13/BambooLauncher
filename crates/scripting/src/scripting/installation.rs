use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use mlua::{AnyUserData, Lua, UserData, UserDataFields, UserDataMethods, Value};
use serde::Deserialize;

use crate::minecraft::{
    DownloadOptions, InstallResult, Job, curseforge, migration, modrinth,
    settings::GameDownloadSource, world,
};

use super::{Module, decode, encode, native_error, services, task};

pub(super) fn bind(lua: &Lua, job: Job) -> mlua::Result<AnyUserData> {
    task::bind(lua, job, |lua, result| {
        Ok(Value::UserData(lua.create_userdata(Installation(result))?))
    })
}

pub(super) fn register(lua: &Lua, root: PathBuf) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.installation", move |module| {
        start(module, "prepare_mod", |request| {
            Job::start_mod(DownloadOptions::default(), request)
        })?;
        start(module, "prepare_mod_updates", |request| {
            Job::start_mod_updates(DownloadOptions::default(), request)
        })?;
        start(module, "prepare_content", |request| {
            Job::start_content(DownloadOptions::default(), request)
        })?;
        start(module, "prepare_world", |request| {
            Job::start_world(DownloadOptions::default(), request)
        })?;
        start(module, "prepare_local_mods", |request| {
            Job::start_local_mods(DownloadOptions::default(), request)
        })?;
        start(
            module,
            "prepare_curseforge_resource",
            |request: CurseResource| {
                Job::start_curseforge_resource(
                    DownloadOptions::default(),
                    curseforge::ResourceRequest {
                        client: services::client()?,
                        target: request.target,
                        directory: request.directory,
                        project: request.project,
                        title: request.title,
                        game: request.game,
                        release: request.release,
                    },
                )
            },
        )?;

        let data = root.clone();
        start(
            module,
            "prepare_modrinth_pack",
            move |request: WithSource<modrinth::PackRequest>| {
                Job::start_pack(
                    DownloadOptions::default(),
                    request.target,
                    data.clone(),
                    request.source,
                )
            },
        )?;
        let data = root.clone();
        start(
            module,
            "prepare_curseforge_pack",
            move |request: WithSource<CursePack>| {
                let target = request.target;

                Job::start_curseforge_pack(
                    DownloadOptions::default(),
                    curseforge::PackRequest {
                        isolation: target.isolation,
                        #[cfg(not(target_os = "android"))]
                        java: target.java,
                        client: services::client()?,
                        project: target.project,
                        title: target.title,
                        release: target.release,
                        game: target.game,
                        loader: target.loader,
                    },
                    data.clone(),
                    request.source,
                )
            },
        )?;
        let data = root.clone();
        start(
            module,
            "prepare_local_pack",
            move |request: WithSource<migration::LocalPack>| {
                Job::start_local_pack(
                    DownloadOptions::default(),
                    request.target,
                    data.clone(),
                    request.source,
                )
            },
        )?;
        let data = root.clone();

        start(
            module,
            "prepare_migration",
            move |request: WithSource<migration::Profile>| {
                Job::start_migration(
                    DownloadOptions::default(),
                    request.target,
                    data.clone(),
                    request.source,
                )
            },
        )
    })
}

pub(super) fn migration(lua: &Lua) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.migration", |module| {
        module.query("discover", |path: String| {
            migration::discover(&PathBuf::from(path).into())
        })?;
        module.query("inspect_pack", |path: String| {
            migration::LocalPack::open(PathBuf::from(path).into())
        })?;

        module.data("has_level_file", |path: String| {
            Ok(world::has_level_file(Path::new(&path)))
        })
    })
}

pub(super) fn packs(lua: &Lua, root: PathBuf) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.packs", move |module| {
        module.request("update_catalog", |record: modrinth::PackRecord| {
            modrinth::pack_update_catalog(&record)
        })?;
        module.function("scan_export", |lua, source: Value| {
            let source: modrinth::ExportSource = decode(lua, source)?;
            let job = Job::background("lua-pack-export-scan", move || {
                modrinth::ExportPlan::scan(source).map(Arc::new)
            })
            .map_err(native_error)?;

            task::bind(lua, job, |lua, plan| {
                Ok(Value::UserData(
                    lua.create_userdata(ExportPlan(plan.as_ref().clone()))?,
                ))
            })
        })?;
        let data = root.clone();
        module.function("preview_update", move |lua, request: Value| {
            let request: PackUpdate = decode(lua, request)?;
            let root = data.clone();
            let job = Job::background("lua-pack-update-preview", move || {
                modrinth::PackUpdatePlan::preview(
                    request.current,
                    &request.old_version,
                    request.target,
                    &request.directory,
                    &root,
                )
                .map(Arc::new)
            })
            .map_err(native_error)?;

            task::bind(lua, job, |lua, plan| {
                Ok(Value::UserData(
                    lua.create_userdata(UpdatePlan(plan.as_ref().clone()))?,
                ))
            })
        })?;
        let data = root.clone();

        module.function(
            "prepare_update",
            move |lua, (plan, request): (AnyUserData, Value)| {
                let request: PrepareUpdate = decode(lua, request)?;
                let plan = plan.borrow::<UpdatePlan>()?.0.clone();
                let job = Job::start_pack_update(
                    DownloadOptions::default(),
                    plan,
                    None,
                    data.clone(),
                    request.source,
                    #[cfg(not(target_os = "android"))]
                    request.java,
                    |_, _| Ok(()),
                )
                .map_err(native_error)?;

                bind(lua, job)
            },
        )
    })
}

fn start<T: serde::de::DeserializeOwned>(
    module: &Module<'_>,
    name: &str,
    create: impl Fn(T) -> anyhow::Result<Job> + 'static,
) -> mlua::Result<()> {
    module.function(name, move |lua, request: Value| {
        bind(lua, create(decode(lua, request)?).map_err(native_error)?)
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WithSource<T> {
    target: T,
    #[serde(default)]
    source: GameDownloadSource,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CurseResource {
    target: curseforge::ResourceTarget,
    directory: PathBuf,
    project: u32,
    title: String,
    game: String,
    release: Arc<curseforge::Release>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CursePack {
    #[serde(default)]
    isolation: crate::minecraft::settings::Isolation,
    #[cfg(not(target_os = "android"))]
    #[serde(default)]
    java: crate::minecraft::settings::JavaChoice,
    project: u32,
    title: String,
    release: Arc<curseforge::Release>,
    game: Option<String>,
    loader: Option<crate::minecraft::Loader>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackUpdate {
    current: modrinth::PackRecord,
    old_version: modrinth::Version,
    directory: PathBuf,
    target: Arc<modrinth::Version>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrepareUpdate {
    #[serde(default)]
    source: GameDownloadSource,
    #[cfg(not(target_os = "android"))]
    #[serde(default)]
    java: crate::minecraft::settings::JavaChoice,
}

struct UpdatePlan(Arc<modrinth::PackUpdatePlan>);

impl UserData for UpdatePlan {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("review", |lua, plan| encode(lua, &plan.0.review));
        fields.add_field_method_get("game", |_, plan| Ok(plan.0.game.clone()));
        fields.add_field_method_get("loader", |lua, plan| encode(lua, &plan.0.loader));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method(
            "changes",
            |lua, plan, (game, conflicts): (String, Value)| {
                let choices: Vec<usize> = decode(lua, conflicts)?;
                let mut conflicts = BTreeSet::new();

                for choice in choices {
                    if !(1..=plan.0.review.conflicts.len()).contains(&choice) {
                        return Err(mlua::Error::runtime("Pack conflict index is out of range"));
                    }

                    conflicts.insert(choice - 1);
                }

                let changes = plan
                    .0
                    .changes(Path::new(&game), &conflicts)
                    .map_err(native_error)?;

                encode(lua, &changes)
            },
        );
    }
}

struct ExportPlan(Arc<modrinth::ExportPlan>);

impl UserData for ExportPlan {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("files", |lua, plan| {
            let files = lua.create_table()?;
            for (index, file) in plan.0.files().iter().enumerate() {
                let record = lua.create_table()?;
                record.raw_set("path", file.path.as_str())?;
                record.raw_set("size", file.size)?;
                record.raw_set(
                    "kind",
                    match file.kind() {
                        modrinth::ExportFileKind::Reference => "reference",
                        modrinth::ExportFileKind::Local => "local",
                        modrinth::ExportFileKind::Save => "save",
                    },
                )?;
                files.raw_set(index + 1, record)?;
            }

            Ok(files)
        });
        fields.add_field_method_get("lookup_failed", |_, plan| Ok(plan.0.lookup_failed));
        fields.add_field_method_get("skipped_links", |_, plan| Ok(plan.0.skipped_links));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method(
            "write",
            |lua, plan, (directory, saves, local): (String, bool, bool)| {
                let plan = plan.0.clone();

                super::module::background(lua, "lua-pack-export-write", move || {
                    plan.write(
                        Path::new(&directory),
                        modrinth::ExportOptions { saves, local },
                    )
                })
            },
        );
    }
}

struct Installation(Rc<InstallResult>);

impl Installation {
    fn kind(&self) -> &'static str {
        match self.0.as_ref() {
            InstallResult::Instance(_) => "instance",
            InstallResult::Migration(_) => "migration",
            InstallResult::Java => "java",
            InstallResult::Mods(_) => "mods",
            InstallResult::ModUpdates(_) => "mod_updates",
            InstallResult::Content(_) => "content",
            InstallResult::World(_) => "world",
            InstallResult::Pack(_) => "pack",
            InstallResult::PackUpdated(_) => "pack_update",
        }
    }

    fn directory(&self) -> Option<&Path> {
        let directory = match self.0.as_ref() {
            InstallResult::Instance(_) | InstallResult::Java => return None,
            InstallResult::Migration(item) => &item.directory,
            InstallResult::Mods(item) => &item.directory,
            InstallResult::ModUpdates(item) => &item.directory,
            InstallResult::Content(item) => &item.directory,
            InstallResult::World(item) => &item.directory,
            InstallResult::Pack(item) | InstallResult::PackUpdated(item) => &item.directory,
        };
        Some(directory.path())
    }
}

impl UserData for Installation {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("kind", |_, item| Ok(item.kind()));
        fields.add_field_method_get("directory", |_, item| {
            Ok(item
                .directory()
                .map(|path| path.to_string_lossy().into_owned()))
        });
        fields.add_field_method_get("info", |lua, item| {
            let info = lua.create_table()?;
            match item.0.as_ref() {
                InstallResult::Instance(version) => {
                    info.raw_set("required_java", version.required_java)?;
                    info.raw_set("launch_version", version.launch_version.as_str())?;
                }
                InstallResult::Migration(migration) => {
                    info.raw_set("version", encode(lua, &migration.version)?)?;
                    info.raw_set("required_java", migration.runtime.required_java)?;
                    info.raw_set("launch_version", migration.runtime.launch_version.as_str())?;
                }
                InstallResult::Java => {}
                InstallResult::Mods(mods) => info.raw_set("mods", encode(lua, &mods.records)?)?,
                InstallResult::ModUpdates(mods) => {
                    info.raw_set("installed", encode(lua, &mods.installed)?)?;
                    let updates = lua.create_table()?;
                    for (index, update) in mods.updates.iter().enumerate() {
                        let update_info = lua.create_table()?;
                        update_info.raw_set("before", encode(lua, &update.before)?)?;
                        update_info.raw_set("after", encode(lua, &update.after)?)?;
                        update_info.raw_set("sha1", update.sha1.as_str())?;
                        updates.raw_set(index + 1, update_info)?;
                    }

                    info.raw_set("updates", updates)?;
                }
                InstallResult::Content(content) => {
                    info.raw_set("record", encode(lua, &content.record)?)?
                }
                InstallResult::World(world) => {
                    info.raw_set("path", world.world().to_string_lossy().as_ref())?;
                    info.raw_set("name", world.name.as_str())?;
                }
                InstallResult::Pack(pack) | InstallResult::PackUpdated(pack) => {
                    info.raw_set("record", encode(lua, &pack.pack)?)?;
                    info.raw_set("version", encode(lua, &pack.game)?)?;
                    info.raw_set("loader", encode(lua, &pack.loader)?)?;
                    info.raw_set("location", encode(lua, &pack.location)?)?;
                    info.raw_set("mods", encode(lua, &pack.mods)?)?;
                    info.raw_set("required_java", pack.runtime.required_java)?;
                    info.raw_set("launch_version", pack.runtime.launch_version.as_str())?;

                    if let Some(icon) = &pack.icon {
                        info.raw_set("icon", lua.create_string(icon)?)?;
                    }
                }
            }

            Ok(info)
        });
    }
}

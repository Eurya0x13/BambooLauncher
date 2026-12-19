use std::path::PathBuf;

use mlua::{Lua, LuaString, Value};
use serde::Deserialize;

use crate::{
    i18n::{self, LanguagePreference, Locale},
    images,
    minecraft::{
        self, DownloadOptions, Job, Loader, LoaderCatalog, LoaderSelection, Version, account,
        launch,
        settings::{
            GameDownloadSource, GameOptions, GlobalSettings, InstanceOptions, Isolation, MemoryInfo,
        },
    },
};

use super::{Module, decode, encode, installation, native_error};

pub(super) fn register(lua: &Lua, root: PathBuf) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.platform", move |module| {
        module.value("os", &std::env::consts::OS)?;
        module.value("arch", &std::env::consts::ARCH)?;
        module.value("data_directory", &root)
    })?;
    Module::preload(lua, "bamboo.accounts", |module| {
        module.data("offline", |name: String| {
            account::OfflineProfile::new(&name)
        })?;

        module.data("offline_name_error", |name: String| {
            Ok(account::offline_name_error(&name))
        })
    })?;
    Module::preload(lua, "bamboo.i18n", |module| {
        module.data("current", |()| Ok(locale_key(Locale::current())))?;
        module.data("text", |text: String| Ok(i18n::text(&text).to_owned()))?;

        module.function("resolve", |lua, key: Value| {
            let preference: LanguagePreference = decode(lua, key)?;
            Ok(locale_key(preference.resolve()))
        })
    })?;
    Module::preload(lua, "bamboo.images", |module| {
        module.function(
            "thumbnail_png",
            |lua, (bytes, width, height): (LuaString, u32, u32)| {
                if !(1..=2048).contains(&width) || !(1..=2048).contains(&height) {
                    return Err(mlua::Error::runtime(
                        "Thumbnail dimensions must be 1 through 2048",
                    ));
                }

                images::thumbnail_png(&bytes.as_bytes(), width, height)
                    .map(|png| lua.create_string(png))
                    .transpose()
            },
        )
    })?;

    Module::preload(lua, "bamboo.settings", |module| {
        module.data("defaults", |()| Ok(GlobalSettings::default()))?;
        module.data("memory", |()| Ok(MemoryInfo::read()))?;
        module.data("jvm_arguments", |raw: String| {
            minecraft::settings::jvm_arguments(&raw)
        })?;
        module.function("resolve", |lua, (instance, global): (Value, Value)| {
            let instance: InstanceOptions = decode(lua, instance)?;
            let global: GameOptions = decode(lua, global)?;
            encode(lua, &instance.resolve(&global))
        })?;

        module.function("location", |lua, (isolation, loader): (Value, Value)| {
            let isolation: Isolation = decode(lua, isolation)?;
            let loader: Loader = decode(lua, loader)?;
            encode(lua, &isolation.location(loader))
        })
    })
}

pub(super) fn minecraft(lua: &Lua, root: PathBuf) -> mlua::Result<()> {
    Module::preload(lua, "bamboo.minecraft", move |module| {
        module.request("versions", |request: Option<Source>| {
            minecraft::versions(request.unwrap_or_default().source)
        })?;
        module.data("is_april_version", |id: String| {
            Ok(minecraft::is_april_version(&id))
        })?;
        let local_root = root.clone();
        module.function("has_version", move |_, id: String| {
            Ok(launch::has_local_game_version(&local_root, &id))
        })?;
        module.request("required_java", |request: VersionRequest| {
            minecraft::required_java_for(&request.version, request.source)
        })?;
        let root = root.clone();

        module.function("install", move |lua, request: Value| {
            let request: InstallRequest = decode(lua, request)?;
            let job = Job::start(
                DownloadOptions::default(),
                request.version,
                request.loader,
                root.clone(),
                request.source,
                #[cfg(not(target_os = "android"))]
                request.java,
            )
            .map_err(native_error)?;
            installation::bind(lua, job)
        })
    })?;

    Module::preload(lua, "bamboo.loaders", |module| {
        module.value("available", &Loader::installable().collect::<Vec<_>>())?;

        module.request("builds", |request: LoaderRequest| {
            LoaderCatalog::new(request.game, request.source).builds(request.loader)
        })
    })
}

pub(super) fn locale_key(locale: Locale) -> &'static str {
    match locale {
        Locale::Chinese => "zh-CN",
        Locale::English => "en-US",
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Source {
    source: GameDownloadSource,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VersionRequest {
    version: Version,
    #[serde(default)]
    source: GameDownloadSource,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallRequest {
    version: Version,
    loader: Option<LoaderSelection>,
    #[serde(default)]
    source: GameDownloadSource,
    #[cfg(not(target_os = "android"))]
    #[serde(default)]
    java: minecraft::settings::JavaChoice,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoaderRequest {
    game: String,
    loader: Loader,
    #[serde(default)]
    source: GameDownloadSource,
}

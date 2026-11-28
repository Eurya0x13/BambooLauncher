use anyhow::{Result, bail, ensure};

use super::LaunchLibrary;

const LEGACY_291: &str = "2.9.1";
const LEGACY_294: &str = "2.9.4-nightly-20150209";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Lwjgl {
    Legacy,
    V333,
    V341,
    V343,
}

fn legacy_revision(client: Option<&str>) -> Option<&'static str> {
    match client? {
        "1.7.10" | "1.8" | "1.8.1" => Some(LEGACY_291),
        version if legacy_294_vbo_release(version) => Some(LEGACY_294),
        _ => None,
    }
}

struct Module<'a> {
    group: &'a str,
    name: &'a str,
    revision: Option<&'a str>,
    classifier: Option<&'a str>,
}

impl<'a> Module<'a> {
    fn lwjgl(coordinate: &'a str) -> Option<Self> {
        let mut parts = coordinate.split(':');
        let group = parts.next()?;
        if !matches!(group, "org.lwjgl" | "org.lwjgl.lwjgl") {
            return None;
        }
        let name = parts.next()?;
        let revision = parts.next();
        let classifier = parts.next();
        if classifier.is_some_and(|classifier| classifier.starts_with("natives-")) {
            return None;
        }
        Some(Self {
            group,
            name,
            revision,
            classifier,
        })
    }

    fn is_legacy_core(&self) -> bool {
        self.group == "org.lwjgl.lwjgl" && self.name == "lwjgl" && self.classifier.is_none()
    }
}

impl Lwjgl {
    pub(super) fn select(
        libraries: &mut Vec<LaunchLibrary<'_>>,
        legacy_client: Option<&str>,
    ) -> Result<Self> {
        let modules = libraries
            .iter()
            .filter_map(|entry| Module::lwjgl(&entry.library.name));
        let revision = modules
            .clone()
            .find(|module| module.name == "lwjgl")
            .and_then(|module| module.revision);
        let bindings = match revision {
            Some(revision) if legacy_revision(legacy_client) == Some(revision) => Self::Legacy,
            Some("3.3.3") => Self::V333,
            Some("3.4.1") => Self::V341,
            Some("3.4.3") => Self::V343,
            _ => bail!(tr_format!(
                "此版本的 LWJGL {version} 尚未接入 Android 游戏宿主。",
                version = revision.unwrap_or(tr!("未知版本"))
            )),
        };
        for module in modules {
            let matching_revision = module.revision == revision
                || (bindings == Self::V343
                    && module.name == "lwjgl-freetype"
                    && module.revision == Some("3.4.3-mojang-2.15.0"));
            let supported = matching_revision
                && module.classifier.is_none()
                && match bindings {
                    Self::Legacy => {
                        module.group == "org.lwjgl.lwjgl"
                            && matches!(module.name, "lwjgl" | "lwjgl_util" | "lwjgl-platform")
                    }
                    Self::V333 => true,
                    Self::V341 => matches!(
                        module.name,
                        "lwjgl"
                            | "lwjgl-glfw"
                            | "lwjgl-opengl"
                            | "lwjgl-openal"
                            | "lwjgl-jemalloc"
                            | "lwjgl-freetype"
                            | "lwjgl-stb"
                            | "lwjgl-tinyfd"
                            | "lwjgl-spng"
                    ),
                    Self::V343 => {
                        module.group == "org.lwjgl"
                            && matches!(
                                module.name,
                                "lwjgl"
                                    | "lwjgl-sdl"
                                    | "lwjgl-opengl"
                                    | "lwjgl-openal"
                                    | "lwjgl-jemalloc"
                                    | "lwjgl-freetype"
                                    | "lwjgl-stb"
                                    | "lwjgl-tinyfd"
                                    | "lwjgl-shaderc"
                                    | "lwjgl-spvc"
                                    | "lwjgl-vma"
                                    | "lwjgl-vulkan"
                            )
                    }
                };
            ensure!(
                supported,
                tr_format!(
                    "Android 游戏宿主尚未支持此游戏配置中的 LWJGL 模块 {module}。",
                    module = module.name
                )
            );
        }
        if bindings == Self::V343 {
            ensure!(
                libraries.iter().any(|entry| {
                    entry.regular.is_some()
                        && Module::lwjgl(&entry.library.name)
                            .is_some_and(|module| module.name == "lwjgl-sdl")
                }),
                tr!("游戏启动配置缺少 LWJGL 的 SDL3 Java 绑定。")
            );
        }
        if bindings == Self::Legacy {
            let is_core = |entry: &LaunchLibrary<'_>| {
                Module::lwjgl(&entry.library.name).is_some_and(|module| module.is_legacy_core())
            };
            ensure!(
                libraries
                    .iter()
                    .any(|entry| entry.regular.is_some() && is_core(entry)),
                "缺少原版 LWJGL 2 核心依赖。"
            );
            if revision == Some(LEGACY_291) {
                ensure!(
                    libraries.iter().any(|entry| {
                        entry.regular.is_some()
                            && Module::lwjgl(&entry.library.name)
                                .is_some_and(|module| module.name == "lwjgl_util")
                    }),
                    "缺少原版 LWJGL 2.9.1 工具库。"
                );
            }
            // The bundled Java binding supplies the core that matches Bamboo's JNI.
            libraries.retain(|entry| !is_core(entry));
        }
        Ok(bindings)
    }

    pub(super) fn version(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::V333 => "3.3.3",
            Self::V341 => "3.4.1",
            Self::V343 => "3.4.3",
        }
    }
}

fn legacy_294_vbo_release(version: &str) -> bool {
    let mut parts = version.split('.');
    let (Some("1"), Some(minor), patch, None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (Ok(minor), Ok(patch)) = (minor.parse::<u32>(), patch.unwrap_or("0").parse::<u32>()) else {
        return false;
    };
    ((8, 2)..=(12, 2)).contains(&(minor, patch))
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/launch/lwjgl.rs"]
mod tests;

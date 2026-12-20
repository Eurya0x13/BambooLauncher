use std::sync::LazyLock;

use anyhow::{Result, bail, ensure};

use super::{Artifact, LaunchLibrary};

const LEGACY_290: &str = "2.9.0";
const LEGACY_291_NIGHTLY: &str = "2.9.1-nightly-20131120";
const LEGACY_291: &str = "2.9.1";
const LEGACY_294: &str = "2.9.4-nightly-20150209";

// Official Java artifacts from Mojang's 1.21.4 manifest. Older GLFW clients
// use these as a set so that the Java and Android native ABIs agree.
static GLFW_COMPATIBILITY_JARS: LazyLock<Vec<(&str, Artifact)>> = LazyLock::new(|| {
    [
        ("lwjgl", 785029, "29589b5f87ed335a6c7e7ee6a5775f81f97ecb84"),
        (
            "lwjgl-glfw",
            135546,
            "efa1eb78c5ccd840e9f329717109b5e892d72f8e",
        ),
        (
            "lwjgl-jemalloc",
            43896,
            "b543467b7ff3c6920539a88ee602d34098628be5",
        ),
        (
            "lwjgl-openal",
            110586,
            "daada81ceb5fc0c291fbfdd4433cb8d9423577f2",
        ),
        (
            "lwjgl-opengl",
            929192,
            "02f6b0147078396a58979125a4c947664e98293a",
        ),
        (
            "lwjgl-stb",
            120283,
            "25dd6161988d7e65f71d5065c99902402ee32746",
        ),
        (
            "lwjgl-tinyfd",
            13400,
            "82d755ca94b102e9ca77283b9e2dc46d1b15fbe5",
        ),
        (
            "lwjgl-freetype",
            450896,
            "a0db6c84a8becc8ca05f9dbfa985edc348a824c7",
        ),
    ]
    .into_iter()
    .map(|(name, size, sha1)| {
        let path = format!("org/lwjgl/{name}/3.3.3/{name}-3.3.3.jar");

        (
            name,
            Artifact {
                url: format!("https://libraries.minecraft.net/{path}"),
                sha1: sha1.into(),
                size,
                path: Some(path),
            },
        )
    })
    .collect()
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Lwjgl {
    Legacy,
    V333,
    V341,
    V343,
}

fn older_glfw_revision(revision: Option<&str>) -> bool {
    // In official releases, 1.13 uses 3.1.6, 1.14–1.18 uses 3.2.x,
    // and 1.19–1.20.4 uses 3.3.1 or 3.3.2. Match the binding, not the game ID.
    matches!(
        revision,
        Some("3.1.6" | "3.2.0" | "3.2.1" | "3.2.2" | "3.2.3" | "3.3.1" | "3.3.2")
    )
}

fn legacy_revision(client: Option<&str>) -> Option<&'static str> {
    match client? {
        // These vanilla releases use the same LWJGL 2 compatibility binding with
        // their original utility JAR. 1.7.4 shipped a separate nightly.
        "1.6.1" | "1.6.2" | "1.6.4" | "1.7.2" => Some(LEGACY_290),
        "1.7.4" => Some(LEGACY_291_NIGHTLY),
        "1.7.5" | "1.7.6" | "1.7.7" | "1.7.8" | "1.7.9" | "1.7.10" | "1.8" | "1.8.1" => {
            Some(LEGACY_291)
        }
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

    fn compatibility_jar(&self) -> Option<&'static Artifact> {
        if self.group != "org.lwjgl"
            || self.classifier.is_some()
            || !older_glfw_revision(self.revision)
        {
            return None;
        }

        GLFW_COMPATIBILITY_JARS
            .iter()
            .find_map(|(name, artifact)| (*name == self.name).then_some(artifact))
    }
}

pub(super) fn compatibility_jar(coordinate: &str) -> Option<&'static Artifact> {
    Module::lwjgl(coordinate)?.compatibility_jar()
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
        let use_compatibility_jars = older_glfw_revision(revision);
        let bindings = match revision {
            Some(revision) if legacy_revision(legacy_client) == Some(revision) => Self::Legacy,
            _ if use_compatibility_jars => Self::V333,
            Some("3.3.3") => Self::V333,
            Some("3.4.1") => Self::V341,
            // 26.4 ships Mojang's 3.4.3 Java bindings with the same JNI
            // descriptors as 26.3. Keep those jars and reuse the SDL3 native ABI.
            Some("3.4.3" | "3.4.3-mojang") => Self::V343,
            _ => bail!(tr_format!(
                "此版本的 LWJGL {version} 尚未接入 Android 游戏宿主。",
                version = revision.unwrap_or(tr!("未知版本"))
            )),
        };

        for module in modules {
            // Mojang ships its FreeType binding under a distinct revision. 26.1–26.2
            // also use the 3.4.1 profile, with the unsafe core classifier in 26.2.
            let matching_revision = module.revision == revision
                || (module.group == "org.lwjgl"
                    && module.name == "lwjgl-freetype"
                    && matches!(
                        (bindings, module.revision),
                        (Self::V341, Some("3.4.1-mojang-2.15.0.3"))
                            | (Self::V343, Some("3.4.3-mojang-2.15.0"))
                    ));
            let matching_classifier = module.classifier.is_none()
                || (bindings == Self::V341
                    && module.group == "org.lwjgl"
                    && module.name == "lwjgl"
                    && module.classifier == Some("unsafe"));
            let supported = matching_revision
                && matching_classifier
                && match bindings {
                    Self::Legacy => {
                        module.group == "org.lwjgl.lwjgl"
                            && matches!(module.name, "lwjgl" | "lwjgl_util" | "lwjgl-platform")
                    }
                    Self::V333 if use_compatibility_jars => module.compatibility_jar().is_some(),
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
                            | "lwjgl-shaderc"
                            | "lwjgl-spvc"
                            | "lwjgl-vma"
                            | "lwjgl-vulkan"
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

        if use_compatibility_jars {
            for entry in libraries.iter_mut() {
                if let Some(artifact) = compatibility_jar(&entry.library.name) {
                    entry.regular = Some(artifact);
                    entry.native = None;
                }
            }
        } else if bindings == Self::V343 {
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

            if revision != Some(LEGACY_294) {
                ensure!(
                    libraries.iter().any(|entry| {
                        entry.regular.is_some()
                            && Module::lwjgl(&entry.library.name)
                                .is_some_and(|module| module.name == "lwjgl_util")
                    }),
                    "缺少原版 LWJGL 2 工具库。"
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
#[path = "../../../../../test/core/minecraft/launch/lwjgl.rs"]
mod tests;

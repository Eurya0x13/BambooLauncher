use crate::minecraft::Loader;

pub(super) fn loader(
    loader: Loader,
    inherited: bool,
    main: &str,
    legacy: bool,
) -> Option<&'static str> {
    match (loader, inherited, main) {
        (Loader::Vanilla, false, "net.minecraft.client.main.Main") => Some("vanilla"),
        (Loader::Fabric, true, "net.fabricmc.loader.impl.launch.knot.KnotClient") => Some("fabric"),
        (Loader::Quilt, true, "org.quiltmc.loader.impl.launch.knot.KnotClient") => Some("quilt"),
        (Loader::Forge, true, "net.minecraft.launchwrapper.Launch") if legacy => Some("forge"),
        (
            Loader::Forge,
            true,
            "net.minecraftforge.bootstrap.ForgeBootstrap"
            | "cpw.mods.bootstraplauncher.BootstrapLauncher",
        ) => Some("forge"),
        (
            Loader::NeoForge,
            true,
            "cpw.mods.bootstraplauncher.BootstrapLauncher" | "net.neoforged.fml.startup.Client",
        ) => Some("neoforge"),
        _ => None,
    }
}

#[cfg(any(target_os = "android", test))]
pub(super) fn android_input_only_entry(loader: Loader, inherited: bool, main: &str) -> bool {
    matches!(
        (loader, inherited, main),
        (Loader::Forge, true, "cpw.mods.modlauncher.Launcher")
    )
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AndroidAgent {
    Modern,
    LegacyLwjgl,
    LegacyRenderer,
    TextInputOnly,
}

#[cfg(any(target_os = "android", test))]
impl AndroidAgent {
    pub(super) fn select(
        java8: bool,
        lwjgl2: bool,
        mapped_vanilla: bool,
        input_only_entry: bool,
    ) -> Self {
        match (java8, lwjgl2, mapped_vanilla, input_only_entry) {
            (_, _, _, true) => Self::TextInputOnly,
            (_, true, _, _) => Self::LegacyLwjgl,
            (true, false, true, _) => Self::LegacyRenderer,
            (true, false, false, _) => Self::TextInputOnly,
            _ => Self::Modern,
        }
    }
}

#[cfg(not(target_os = "android"))]
pub(super) use desktop::{available, jvm_arguments};

pub(super) fn has_bundled_renderer_mappings(client_sha1: &str) -> bool {
    include_str!("../../../java/dev/bamboo/terrain/legacy-renderer-mappings.txt")
        .lines()
        .any(|line| {
            line.strip_prefix('[').and_then(|key| key.strip_suffix(']')) == Some(client_sha1)
        })
}

#[cfg(not(target_os = "android"))]
mod desktop {
    use std::{fs, path::Path};

    use anyhow::{Context as _, Result, ensure};

    use super::super::path_text;

    struct AgentAssets {
        agent: &'static [u8],
        bridge: &'static [u8],
        legacy: Option<&'static [u8]>,
    }

    include!(concat!(env!("OUT_DIR"), "/minecraft_agent.rs"));

    pub(in crate::minecraft::launch) fn available(legacy: bool) -> bool {
        ASSETS.is_some_and(|assets| !legacy || assets.legacy.is_some())
    }

    pub(in crate::minecraft::launch) fn jvm_arguments(
        directory: &Path,
        client: &Path,
        mappings: Option<&Path>,
        loader: &str,
        legacy: bool,
        client_sha1: &str,
    ) -> Result<Vec<String>> {
        let assets = ASSETS.context("Minecraft agent was not bundled")?;
        let directory = directory.join("bamboo-minecraft");
        let (file_name, payload) = if legacy {
            (
                "bamboo-legacy-renderer.jar",
                assets
                    .legacy
                    .context("Legacy Minecraft agent was not bundled")?,
            )
        } else {
            ("bamboo-minecraft-agent.jar", assets.agent)
        };
        let path = directory.join(file_name);
        let agent_path = path_text(&path)?;
        ensure!(
            !agent_path.contains('='),
            "Java agent JAR path contains '='"
        );
        fs::create_dir(&directory)?;
        fs::write(&path, payload)?;
        let mut jvm = Vec::new();
        if !legacy && matches!(loader, "forge" | "neoforge") {
            let bridge = directory.join("bamboo-neoforge-bootstrap.jar");
            fs::write(&bridge, assets.bridge)?;
            jvm.push(format!("-Xbootclasspath/a:{}", path_text(&bridge)?));
        }
        jvm.push(format!("-javaagent:{agent_path}={}", path_text(client)?));
        jvm.push(format!("-Dbamboo.minecraft.loader={loader}"));
        jvm.push(format!("-Dbamboo.minecraft.clientSha1={client_sha1}"));
        if let Some(path) = mappings {
            jvm.push(format!(
                "-Dbamboo.minecraft.clientMappings={}",
                path_text(path)?
            ));
        }
        Ok(jvm)
    }
}

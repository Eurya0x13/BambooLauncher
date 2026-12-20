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

pub(super) fn android_input_only_entry(loader: Loader, inherited: bool, main: &str) -> bool {
    matches!(
        (loader, inherited, main),
        (Loader::Forge, true, "cpw.mods.modlauncher.Launcher")
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AndroidAgent {
    Modern,
    LegacyLwjgl,
    TextInputOnly,
}

impl AndroidAgent {
    pub(super) fn select(java8: bool, lwjgl2: bool, input_only_entry: bool) -> Self {
        match (java8, lwjgl2, input_only_entry) {
            (_, _, true) => Self::TextInputOnly,
            (_, true, _) => Self::LegacyLwjgl,
            (true, false, _) => Self::TextInputOnly,
            _ => Self::Modern,
        }
    }
}

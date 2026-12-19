use std::{ffi::OsStr, path::Path};

use anyhow::{Context as _, Result};
use bamboo_core::scripting::LuaRuntime;

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let command = arguments.next();

    #[cfg(not(target_os = "android"))]
    if command.as_deref() == Some(OsStr::new("--run-lua-ui")) {
        let result = match (arguments.next(), arguments.next()) {
            (Some(path), None) => bamboo_ui::run_lua_ui(Path::new(&path)),
            _ => Err(anyhow::anyhow!(
                "Usage: bamboo-launcher --run-lua-ui <script.lua>"
            )),
        };

        if let Err(error) = result {
            eprintln!("{error:#}");
            std::process::exit(1);
        }

        return;
    }

    if command.as_deref() == Some(OsStr::new("--run-lua")) {
        let result = match (arguments.next(), arguments.next()) {
            (Some(path), None) => run_lua(Path::new(&path)),
            _ => Err(anyhow::anyhow!(
                "Usage: bamboo-launcher --run-lua <script.lua>"
            )),
        };

        if let Err(error) = result {
            eprintln!("{error:#}");
            std::process::exit(1);
        }

        return;
    }

    #[cfg(target_os = "linux")]
    if command.as_deref()
        == Some(OsStr::new(
            bamboo_core::minecraft::launch::vulkan::PROBE_ARGUMENT,
        ))
    {
        if let Err(error) = bamboo_core::minecraft::launch::vulkan::write_probe_result() {
            eprintln!("{error:#}");
            std::process::exit(1);
        }

        return;
    }

    if matches!(
        command.as_deref().and_then(OsStr::to_str),
        Some("--help" | "-h")
    ) {
        println!(
            "bamboo-launcher [--launch <name> | --launch-id <folder>] [--account \
                <name-or-uuid>] [--server <host[:port]>] [--safe]\n  --safe  Run \
                without mods, resource packs, shaders or original saves in a private \
                game directory.\n  --open <file>...  Review local files for \
                import.\n  --run-lua <file> | --run-lua-ui <file>"
        );
        return;
    }

    bamboo_ui::run_desktop();
}

fn run_lua(path: &Path) -> Result<()> {
    let source = std::fs::read(path).with_context(|| format!("Read {}", path.display()))?;
    let runtime = LuaRuntime::with_core_modules(bamboo_core::minecraft::data_dir()?)?;
    runtime.run::<()>(&format!("@{}", path.display()), &source)?;
    Ok(())
}

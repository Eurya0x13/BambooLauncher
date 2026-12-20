use std::{env, fs, path::PathBuf};

use lua_src as _;

#[allow(dead_code)]
#[path = "src/desktop/settings/wallpaper/preview.rs"]
mod wallpaper_preview;

const BUILTIN_WALLPAPER: &str = "docs/previews/appearance-bamboo-wallpaper.png";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let destination = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo output path")?);
    println!("cargo:rerun-if-changed={BUILTIN_WALLPAPER}");
    println!("cargo:rerun-if-changed=src/desktop/settings/wallpaper/preview.rs");
    let wallpaper = image::open(BUILTIN_WALLPAPER)?;
    fs::write(
        destination.join("wallpaper-preview.rgba"),
        wallpaper_preview::encode(&wallpaper.into_rgba8()),
    )?;

    Ok(())
}

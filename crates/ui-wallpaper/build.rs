use std::{env, fs, path::PathBuf};

#[allow(dead_code)]
#[path = "src/preview.rs"]
mod wallpaper_preview;

const BUILTIN_WALLPAPER: &str = "../../ui/docs/previews/appearance-bamboo-wallpaper.png";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let destination = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo output path")?);
    println!("cargo:rerun-if-changed={BUILTIN_WALLPAPER}");
    println!("cargo:rerun-if-changed=src/preview.rs");
    let wallpaper = image::open(BUILTIN_WALLPAPER)?;
    fs::write(
        destination.join("wallpaper-preview.rgba"),
        wallpaper_preview::encode(&wallpaper.into_rgba8()),
    )?;

    Ok(())
}

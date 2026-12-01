//! Artwork packaged inside installed mod JARs.
use std::{
    fs::File,
    io::{BufReader, Read},
    path::Path,
};

use serde_json::Value;
use zip::ZipArchive;

const THUMBNAIL_SIZE: u32 = 64;
const METADATA_LIMIT: u64 = 512 * 1024;
const ICON_LIMIT: u64 = 4 * 1024 * 1024;
type Jar = ZipArchive<BufReader<File>>;

fn entry(jar: &mut Jar, name: &str, limit: u64) -> Option<Vec<u8>> {
    let file = jar.by_name(name).ok()?;
    if !file.is_file() || file.size() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn artwork(jar: &mut Jar, path: &str) -> Option<Vec<u8>> {
    let bytes = entry(jar, path.trim_start_matches('/'), ICON_LIMIT)?;
    crate::images::contained_thumbnail_png(&bytes, THUMBNAIL_SIZE)
}

fn json(jar: &mut Jar, name: &str) -> Option<Value> {
    serde_json::from_slice(&entry(jar, name, METADATA_LIMIT)?).ok()
}

fn json_icon_path(icon: &Value) -> Option<&str> {
    if let Some(path) = icon.as_str() {
        return Some(path);
    }
    // Prefer the smallest image large enough for the thumbnail, else the largest available.
    icon.as_object()?
        .iter()
        .filter_map(|(size, path)| Some((size.parse::<u32>().ok()?, path.as_str()?)))
        .min_by_key(|(size, _)| (*size < THUMBNAIL_SIZE, size.abs_diff(THUMBNAIL_SIZE)))
        .map(|(_, path)| path)
}

/// Resolves the logo inside the archive. Nothing is extracted to the file system.
pub fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut jar = ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
    for (name, field) in [
        ("quilt.mod.json", "/quilt_loader/metadata/icon"),
        ("fabric.mod.json", "/icon"),
    ] {
        let Some(metadata) = json(&mut jar, name) else {
            continue;
        };
        if let Some(image) = metadata
            .pointer(field)
            .and_then(json_icon_path)
            .and_then(|path| artwork(&mut jar, path))
        {
            return Some(image);
        }
        if name == "fabric.mod.json"
            && let Some(id) = metadata["id"].as_str()
            && let Some(image) = artwork(&mut jar, &format!("assets/{id}/icon.png"))
        {
            return Some(image);
        }
    }
    for name in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        let Some(bytes) = entry(&mut jar, name, METADATA_LIMIT) else {
            continue;
        };
        let Some(metadata) = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| toml::from_str::<toml::Table>(text).ok())
        else {
            continue;
        };
        if let Some(mods) = metadata.get("mods").and_then(toml::Value::as_array)
            && let Some(image) = mods
                .iter()
                .filter_map(|item| item.get("logoFile")?.as_str())
                .find_map(|path| artwork(&mut jar, path))
        {
            return Some(image);
        }
    }
    let metadata = json(&mut jar, "mcmod.info")?;
    metadata
        .as_array()
        .or_else(|| metadata["modList"].as_array())?
        .iter()
        .filter_map(|item| item["logoFile"].as_str())
        .find_map(|path| artwork(&mut jar, path))
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/mod_icon.rs"]
mod tests;

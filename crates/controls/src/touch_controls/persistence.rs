//! Coordinate writers across the launcher, game and standalone editor processes.
use super::*;
use serde_json::Value;
use std::{fs::File, io::Write};

fn directory(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn lock(path: &Path) -> Result<File> {
    fs::create_dir_all(directory(path))?;
    // Lock a stable sibling, not the inode that the atomic rename replaces.
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_added_extension("lock"))?;
    file.try_lock()
        .context("Another window is saving touch controls")?;
    Ok(file)
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn persist(path: &Path, value: &impl Serialize, expected: Option<Option<&[u8]>>) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(directory(path))?;
    serde_json::to_writer_pretty(&mut tmp, value)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    if let Some(before) = expected {
        ensure!(
            read(path)?.as_deref() == before,
            "Control layout has changed"
        );
    }
    tmp.persist(path)?;
    Ok(())
}

pub fn save_store(path: &Path, store: &TouchControlsStore) -> Result<()> {
    let _lock = lock(path)?;
    let mut sanitized = store.clone();
    sanitized.sanitize("zh-CN");
    persist(path, &sanitized, None)
}

pub fn save_store_if_unchanged(
    path: &Path,
    store: &TouchControlsStore,
    original: Option<&[u8]>,
) -> Result<()> {
    if let Some(bytes) = original {
        document(bytes)?;
    }
    let _lock = lock(path)?;
    let mut sanitized = store.clone();
    sanitized.sanitize("zh-CN");
    persist(path, &sanitized, Some(original))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SensitivityAxis {
    Horizontal,
    Vertical,
}

impl SensitivityAxis {
    pub fn value(self, profile: &TouchProfile) -> f32 {
        match self {
            Self::Horizontal => profile.look.sensitivity_x,
            Self::Vertical => profile.look.sensitivity_y,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Horizontal => "sensitivity_x",
            Self::Vertical => "sensitivity_y",
        }
    }
}

/// Edit exactly the bytes used for conflict detection. A corrupt file is not a
/// new layout, even when the game can continue running with its defaults.
pub fn load_editor_store(
    path: &Path,
    language: &str,
) -> Result<(TouchControlsStore, Option<Vec<u8>>)> {
    let Some(bytes) = read(path)? else {
        return Ok((load_store(Some(path), language), None));
    };
    let (_, store) = document(&bytes)?;
    Ok((prepare_store(store, language), Some(bytes)))
}

fn document(bytes: &[u8]) -> Result<(Value, TouchControlsStore)> {
    let raw: Value = serde_json::from_slice(bytes)?;
    ensure!(
        raw["version"].as_u64() == Some(u64::from(SCHEMA_VERSION)),
        "Invalid controls version"
    );
    let profiles = raw["profiles"].as_array().context("Missing profiles")?;
    ensure!(
        (1..=MAX_PROFILES).contains(&profiles.len()),
        "Invalid profile count"
    );
    let mut ids = std::collections::HashSet::new();
    for profile in profiles {
        let id = profile["id"].as_str().context("Missing profile ID")?;
        ensure!(
            !id.trim().is_empty() && ids.insert(id),
            "Invalid or duplicate profile ID"
        );
        ensure!(
            profile["widgets"]
                .as_array()
                .is_some_and(|w| w.len() <= MAX_WIDGETS),
            "Invalid widget list"
        );
    }
    ensure!(
        raw["active_profile_id"]
            .as_str()
            .is_some_and(|id| ids.contains(id)),
        "Invalid active profile"
    );
    // Check field types without serializing the typed structure back over unknown data.
    Ok((raw, serde_json::from_slice(bytes)?))
}

/// Patch only the selected axis of the live profile. The global selection and
/// other fields may have changed since launch, including fields we don't know.
pub fn save_sensitivity(
    path: &Path,
    language: &str,
    live: &TouchProfile,
    axis: SensitivityAxis,
    percent: u16,
) -> Result<TouchProfile> {
    ensure!((20..=300).contains(&percent), "Sensitivity out of range");
    let _lock = lock(path)?;
    let before = read(path)?;
    let mut raw = match &before {
        Some(bytes) => document(bytes)?.0,
        None => {
            let store = load_store(Some(path), language);
            ensure!(
                !path.with_file_name("touch-layout.lua").try_exists()?
                    || store.profiles.iter().any(|p| p.id == "legacy-layout"),
                "Cannot migrate previous layout"
            );
            serde_json::to_value(store)?
        }
    };

    let entry = raw["profiles"]
        .as_array_mut()
        .context("Missing profiles")?
        .iter_mut()
        .find(|p| p["id"].as_str() == Some(live.id.as_str()))
        .context("The current game's layout no longer exists")?;
    let current: TouchProfile = serde_json::from_value(entry.clone())?;
    let updated = f32::from(percent) / 100.;
    let old = axis.value(&current);
    if old != updated {
        ensure!(
            old == axis.value(live),
            "Sensitivity changed in another window"
        );
        if entry.get("look").is_none() {
            entry["look"] = serde_json::json!({});
        }
        entry["look"][axis.key()] = Value::from(f64::from(percent) / 100.);
        persist(path, &raw, Some(before.as_deref()))?;
    }

    // The running game keeps its original layout and the other live axis.
    let mut applied = live.clone();
    match axis {
        SensitivityAxis::Horizontal => applied.look.sensitivity_x = updated,
        SensitivityAxis::Vertical => applied.look.sensitivity_y = updated,
    }
    Ok(applied)
}

use std::sync::Arc;

use serde_json::json;

use super::*;

fn version(project: &str, id: &str, dependencies: serde_json::Value) -> Result<Arc<Version>> {
    Ok(Arc::new(serde_json::from_value(json!({
        "id": id, "project_id": project, "version_number": id,
        "version_type": "release", "date_published": "2025-01-01T00:00:00Z",
        "game_versions": ["1.20.1"], "loaders": ["fabric"], "files": [],
        "dependencies": dependencies,
    }))?))
}

fn input(current: Arc<Version>, available: Arc<Version>, selected: bool) -> ModUpdateInput {
    ModUpdateInput {
        installed: InstalledMod {
            record: ModRecord {
                project_id: current.project_id.clone(),
                version_id: current.id.clone(),
                name: current.project_id.clone(),
                version: current.version_number.clone(),
                filename: format!("{}.jar", current.project_id),
            },
            enabled: true,
        },
        checked: Some(ModVersionCheck {
            current,
            available: Some(available),
            sha1: String::new(),
        }),
        selected,
    }
}

#[test]
fn respects_pinned_dependencies_across_the_selected_batch() -> Result<()> {
    let dependency = input(
        version("Library", "Library1", json!([]))?,
        version("Library", "Library2", json!([]))?,
        true,
    );
    let dependant = input(
        version(
            "Addon",
            "Addon1",
            json!([{
                "project_id": "Library", "version_id": "Library1", "dependency_type": "required",
            }]),
        )?,
        version(
            "Addon",
            "Addon2",
            json!([{
                "project_id": "Library", "version_id": "Library2", "dependency_type": "required",
            }]),
        )?,
        false,
    );
    let mut inputs = vec![dependency, dependant];

    assert!(check_dependencies(&inputs).is_err());
    inputs[1].selected = true;
    assert!(check_dependencies(&inputs).is_ok());
    inputs[0].installed.enabled = false;
    assert!(check_dependencies(&inputs).is_err());

    Ok(())
}

#[test]
fn replay_checks_the_entire_committed_batch_and_installed_hashes() -> Result<()> {
    let work = tempfile::tempdir()?;
    let mods = work.path().join("game/mods");
    std::fs::create_dir_all(&mods)?;
    let mut request = ModUpdateRequest {
        directory: work.path().into(),
        game: "1.20.1".into(),
        loader: Loader::Fabric,
        inputs: Vec::new(),
    };
    let mut records = Vec::new();

    for project in ["A", "B"] {
        let filename = format!("{project}.jar");
        let current = version(project, "1", json!([]))?;
        let mut next = version(project, "2", json!([]))?;
        Arc::get_mut(&mut next)
            .unwrap()
            .files
            .push(serde_json::from_value(json!({
                "filename": filename, "size": 3, "primary": true,
                "url": format!("https://cdn.modrinth.com/data/{project}/versions/2/{filename}"),
                "hashes": {"sha1": "a9993e364706816aba3e25717850c26c9cd0d89d"}
            }))?);
        let mut item = input(current, next, true);
        item.installed.enabled = project == "A";
        let mut record = item.installed.record.clone();
        record.version_id = "2".into();
        record.version = "2".into();
        records.push(record);
        request.inputs.push(item);
    }

    std::fs::write(mods.join("A.jar"), b"abc")?;
    std::fs::write(mods.join("B.jar.disabled"), b"abc")?;
    assert!(!request.committed(&records[..1])?);
    assert!(request.committed(&records)?);
    std::fs::write(mods.join("B.jar.disabled"), b"xyz")?;
    assert!(request.committed(&records).is_err());
    Ok(())
}

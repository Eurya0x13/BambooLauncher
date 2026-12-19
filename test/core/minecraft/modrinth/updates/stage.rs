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

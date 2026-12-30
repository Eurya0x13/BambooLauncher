use crate::modrinth::{ContentKind, PackDirectory};

#[test]
fn routes_resource_packs_and_both_shader_formats_to_the_game_directories() {
    assert_eq!(
        ContentKind::ResourcePack.directory(&[]),
        PackDirectory::ResourcePacks
    );
    assert_eq!(
        ContentKind::Shader.directory(&["iris".into(), "optifine".into()]),
        PackDirectory::ShaderPacks
    );

    for loader in ["canvas", "vanilla"] {
        assert_eq!(
            ContentKind::Shader.directory(&[loader.into()]),
            PackDirectory::ResourcePacks
        );
    }
}

#[test]
fn shared_resources_preserve_legacy_records_from_both_providers() -> anyhow::Result<()> {
    use crate::modrinth::{ContentRecord, InstalledMod};
    use serde_json::json;

    let content = json!({
        "kind": "data_pack", "folder": "data_packs", "world": "World",
        "name": "Pack", "filename": "pack.zip",
        "release": {"project_id": "curseforge:120", "version_id": "250", "version": "1.0"}
    });
    let item: ContentRecord = serde_json::from_value(content.clone())?;
    let project = "curseforge:120";
    let kind = ContentKind::DataPack;
    assert!(item.matches_project(kind, project, Some("World")));
    assert!(!item.matches_project(kind, project, Some("Other")));
    assert!(!item.matches_project(kind, project, None));
    assert!(!item.matches_project(kind, "120", Some("World")));
    let shared: bamboo_modpack::resources::ContentRecord = item;
    assert_eq!(serde_json::to_value(shared)?, content);

    let installed = json!({
        "enabled": false,
        "record": {
            "project_id": "Abcd", "version_id": "V1", "version": "1.0",
            "name": "Example", "filename": "example.jar"
        }
    });
    let item: InstalledMod = serde_json::from_value(installed.clone())?;
    let shared: bamboo_modpack::resources::InstalledMod = item;
    assert_eq!(serde_json::to_value(shared)?, installed);
    Ok(())
}

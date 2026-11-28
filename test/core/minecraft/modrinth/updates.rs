use super::*;

#[test]
fn only_offers_a_newer_supported_file_in_the_installed_channel() -> Result<()> {
    let mut current: Version = serde_json::from_value(json!({
        "id": "OldVersion", "project_id": "Project1", "version_number": "201",
        "version_type": "release", "date_published": "2025-01-01T14:00:00+02:00",
        "game_versions": ["1.20.1"], "loaders": ["fabric"], "files": []
    }))?;
    let mut candidate: Version = serde_json::from_value(json!({
        "id": "NewVersion", "project_id": "Project1", "version_number": "206",
        "version_type": "release", "date_published": "2025-01-01T12:00:00.010Z",
        "game_versions": ["1.20.1"], "loaders": ["fabric"],
        "files": [{ "filename": "new.jar", "primary": true, "size": 5,
            "url": "https://cdn.modrinth.com/data/example/new.jar",
            "hashes": { "sha1": "b".repeat(40) } }]
    }))?;
    let old_hash = "a".repeat(40);
    let check = |old: &Version, candidate: &Version, game: &str, loader| {
        newer(old, candidate, &old_hash, game, loader)
    };
    assert!(check(&current, &candidate, "1.20.1", Loader::Fabric));
    assert!(!check(&current, &candidate, "1.21.1", Loader::Fabric));
    assert!(!check(&current, &candidate, "1.20.1", Loader::Forge));
    assert!(!newer(
        &current,
        &candidate,
        &"b".repeat(40),
        "1.20.1",
        Loader::Fabric
    ));
    candidate.version_type = "beta".into();
    assert!(!check(&current, &candidate, "1.20.1", Loader::Fabric));
    current.version_type = "beta".into();
    assert!(check(&current, &candidate, "1.20.1", Loader::Fabric));
    candidate.date_published = "2025-01-01T11:59:59Z".into();
    assert!(!check(&current, &candidate, "1.20.1", Loader::Fabric));
    Ok(())
}

use super::*;
use bamboo_modrinth::modrinth::ContentKind;

fn shared(id: ItemId, path: &str) -> Instance {
    let mut item = Instance::new(id, id.to_string(), "1.21".into(), Loader::Vanilla, None);
    item.directory = Some(item.name.clone().into());
    item.shared_directory = Some(path.into());
    item.worlds.push(WorldSave {
        id,
        record: WorldRecord {
            name: "Island".into(),
            folder: "world".into(),
        },
    });

    item
}

#[test]
fn inherit_uses_first_installed_peer_and_distinguishes_missing_content() {
    let mut library = Library::default();
    assert!(library.inherit_shared_content(7));
    let mut isolated = shared(1, "shared");
    isolated.shared_directory = None;
    let mut pending = shared(2, "shared");
    pending.directory = None;
    library.instances = vec![isolated, pending, shared(3, "other"), shared(4, "shared")];
    assert!(library.inherit_shared_content(1));
    assert!(!library.inherit_shared_content(4));
    library
        .instances
        .extend([shared(5, "shared"), shared(6, "shared")]);

    assert!(library.inherit_shared_content(4));
    let target = library.instance(4).unwrap();
    assert_eq!(target.worlds[0].id, 5);
    assert_eq!(target.mod_updates.revision, 0);
}

#[test]
fn sync_copies_all_content_and_invalidates_only_installed_peers_on_both_sides() {
    let mut library = Library::default();
    let mut source = shared(2, "shared");
    source.mods.push(InstalledMod {
        id: 10,
        enabled: false,
        record: ModRecord {
            name: "Demo".into(),
            project_id: "project".into(),
            version_id: "release".into(),
            version: "1.0".into(),
            filename: "demo.jar".into(),
        },
    });
    let kind = ContentKind::Shader;
    source.assets.push(InstalledAsset {
        id: 11,
        record: ContentRecord {
            kind,
            folder: kind.directory(&[]),
            world: None,
            name: "Light".into(),
            filename: "light.zip".into(),
            release: None,
        },
    });
    let mut pending = shared(3, "shared");
    pending.directory = None;
    library.instances = vec![
        shared(1, "shared"),
        source,
        pending,
        shared(4, "other"),
        shared(5, "shared"),
    ];

    assert_eq!(library.sync_shared_content(2), Some("shared".into()));
    for id in [1, 5] {
        let target = library.instance(id).unwrap();
        assert_eq!(target.worlds[0].id, 2);
        assert_eq!(target.assets[0].id, 11);
        assert_eq!(target.mods[0].id, 10);
        assert!(!target.mods[0].enabled);
        assert_eq!(target.mod_updates.revision, 1);
    }
    for id in [2, 3, 4] {
        let other = library.instance(id).unwrap();
        assert_eq!(other.worlds[0].id, id);
        assert_eq!(other.mod_updates.revision, 0);
    }
}

#[test]
fn category_counts_include_all_matching_assets_and_worlds() {
    let mut instance = shared(1, "shared");
    for (kind, name) in [
        (ContentKind::DataPack, "Hills"),
        (ContentKind::Shader, "Glass"),
        (ContentKind::DataPack, "Valleys"),
        (ContentKind::DataPack, "Rivers"),
    ] {
        instance.assets.push(InstalledAsset {
            id: instance.assets.len() as ItemId + 1,
            record: ContentRecord {
                kind,
                folder: kind.directory(&[]),
                world: None,
                name: name.into(),
                filename: format!("{name}.zip"),
                release: None,
            },
        });
    }

    assert_eq!(instance.content_count(ResourceKind::Data), 3);
    assert_eq!(instance.content_count(ResourceKind::Shader), 1);
    assert_eq!(instance.content_count(ResourceKind::World), 1);
    assert_eq!(instance.content_count(ResourceKind::Texture), 0);
}

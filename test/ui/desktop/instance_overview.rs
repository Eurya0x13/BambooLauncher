use super::*;
use crate::{
    desktop::model::{InstalledAsset, WorldSave},
    minecraft::{
        modrinth::{ContentKind, ContentRecord},
        world::WorldRecord,
    },
};

#[test]
fn category_preview_keeps_full_count_and_only_two_matching_names() {
    let mut instance = Instance::new(1, "Test".into(), "1.21.4".into(), Loader::Vanilla, None);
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

    instance.worlds.push(WorldSave {
        id: 5,
        record: WorldRecord {
            name: "Island".into(),
            folder: "save".into(),
        },
    });
    let (count, names) = instance.content_summary(ResourceKind::Data);
    assert_eq!((count, names), (3, ["Hills", "Valleys"]));
    assert_eq!(
        content_preview(ResourceKind::Data, count, names),
        "Hills - Valleys …"
    );
    assert_eq!(
        instance.content_summary(ResourceKind::World),
        (1, ["Island", ""])
    );
    assert_eq!(instance.content_summary(ResourceKind::Texture).0, 0);
}

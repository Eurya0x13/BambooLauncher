use super::*;

#[test]
fn loader_filter_only_offers_installed_variants_in_catalog_order() {
    let instances = [Loader::Fabric, Loader::Vanilla, Loader::Fabric]
        .into_iter()
        .enumerate()
        .map(|(id, loader)| {
            Instance::new(
                id as ItemId,
                id.to_string(),
                "1.21".to_owned(),
                loader,
                None,
            )
        })
        .collect::<Vec<_>>();
    let values = |items: &[Instance]| {
        loader_choices(items)
            .into_iter()
            .map(|choice| choice.value)
            .collect::<Vec<_>>()
    };

    assert_eq!(values(&[]), [None]);
    assert_eq!(values(&instances[..1]), [None, Some(Loader::Fabric)]);
    assert_eq!(
        values(&instances),
        [None, Some(Loader::Vanilla), Some(Loader::Fabric)]
    );
}

#[test]
fn each_group_count_matches_its_filter_after_members_move() {
    let mut entries = HashMap::new();
    let (_, empty) = choices(&entries);
    assert_eq!(&*empty, &[0, 0]);

    for (id, group) in [(1, "Survival"), (2, ""), (3, "Creative"), (4, "Survival")] {
        let mut entry = Entry::default();
        entry.tags.group = group.into();
        entries.insert(id, entry);
    }

    for expected in [[4, 1, 1, 2], [4, 0, 2, 2]] {
        let (options, counts) = choices(&entries);
        assert_eq!(&*counts, &expected);
        assert_eq!(options.len(), counts.len());
        for (option, count) in options.iter().zip(counts.iter()) {
            let actual = entries.values().filter(|e| option.value.matches(e)).count();
            assert_eq!(*count, actual);
        }

        entries.get_mut(&2).unwrap().tags.group = "Creative".into();
    }
}

#[test]
fn tags_are_independent_of_shared_game_directory_and_stale_saves_fail() -> anyhow::Result<()> {
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let original = Tags::default();
    let new = Tags {
        favorite: true,
        pinned: true,
        group: "模组测试".into(),
    };

    new.write(a.path(), &original)?;
    assert_eq!(Tags::read(a.path())?, new);
    assert_eq!(Tags::read(b.path())?, original);
    assert!(original.write(a.path(), &original).is_err());
    assert!(
        Tags {
            group: "x".repeat(33),
            ..Tags::default()
        }
        .write(a.path(), &new)
        .is_err()
    );
    original.write(a.path(), &new)?;
    assert_eq!(Tags::read(a.path())?, original);

    Ok(())
}

#[test]
fn recent_uses_play_time_while_groups_preserve_the_pinned_order() {
    let mut a = Entry::default();
    a.tags.pinned = true;
    a.tags.group = "custom".into();
    let mut b = Entry::default();
    b.tags.favorite = true;
    b.played = Some(42);
    assert!(!Filter::Recent.matches(&a));
    assert!(Filter::Ungrouped.matches(&b));
    assert!(Filter::Group("custom".into()).matches(&a));
    assert!(Filter::Favorites.matches(&b));
    assert!(Filter::All.sort_key(&a) < Filter::All.sort_key(&b));
    a.played = Some(12);
    assert!(Filter::Recent.sort_key(&a) > Filter::Recent.sort_key(&b));
}

#[test]
fn release_versions_sort_by_component_and_snapshots_have_a_stable_fallback() {
    assert!(version_key("1.21.10") > version_key("1.21.9"));
    assert!(version_key("1.21.1") > version_key("1.21"));
    assert!(version_key("25w08a") > version_key("24w48a"));
    assert!(version_key("1.20") > version_key("25w08a"));
}

#[test]
fn pinned_groups_keep_stable_secondary_order_and_recent_uses_playtime() {
    let items = [
        (1, "Zulu", "1.21.9", false, 90),
        (2, "Beta", "1.21.10", true, 10),
        (3, "alpha", "1.20", true, 70),
        (4, "BETA", "1.21.10", true, 50),
    ];
    let mut entries = HashMap::new();
    let instances = items.map(|(id, name, version, pinned, played)| {
        let mut entry = Entry::default();
        entry.tags.pinned = pinned;
        entry.played = Some(played);
        entries.insert(id, entry);
        Instance::new(id, name.into(), version.into(), Loader::Vanilla, None)
    });
    let ids = |order| {
        let mut visible: Vec<_> = instances.iter().enumerate().collect();
        sort_visible(&mut visible, &entries, order);
        visible.iter().map(|(_, item)| item.id).collect::<Vec<_>>()
    };

    assert_eq!(ids(Order::Default), [2, 3, 4, 1]);
    assert_eq!(ids(Order::Name), [3, 2, 4, 1]);
    assert_eq!(ids(Order::Version), [2, 4, 3, 1]);
    assert_eq!(ids(Order::Recent), [1, 3, 4, 2]);
}

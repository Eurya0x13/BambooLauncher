use super::*;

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

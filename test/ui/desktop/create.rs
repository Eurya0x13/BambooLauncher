use super::*;

fn catalog() -> Arc<LoaderCatalog> {
    Arc::new(LoaderCatalog::new("1.21.4".into(), Default::default()))
}

#[test]
fn android_checks_compatibility_before_install_only() {
    assert!(Step::Game.compatibility_allows(false));
    assert!(Step::Loader.compatibility_allows(false));
    assert!(!Step::Settings.compatibility_allows(false));
    assert!(Step::Settings.compatibility_allows(true));
}

#[test]
fn cached_catalog_is_immediately_usable_and_never_overwrites_new_results() {
    let request = Arc::new(());
    let mut state = VersionCatalog::Loading(request.clone());
    let versions = |id: &str| {
        vec![
            serde_json::from_value(serde_json::json!({
                "id":id, "type":"release", "releaseTime":"2024-12-03T10:00:00Z",
                "url":"https://piston-meta.mojang.com/test", "sha1":"0".repeat(40)
            }))
            .unwrap(),
        ]
    };

    assert!(state.preview(request.clone(), versions("cached")));
    assert!(matches!(&state, VersionCatalog::Cached(_, list) if list[0].id=="cached"));
    assert!(!state.finish(&Arc::new(()), Ok(versions("obsolete"))));
    assert!(state.finish(&request, Ok(versions("network"))));
    assert!(!state.preview(request.clone(), versions("late")));
    assert!(matches!(&state, VersionCatalog::Ready(list) if list[0].id=="network"));

    let mut state = VersionCatalog::Loading(request.clone());
    assert!(state.preview(request.clone(), versions("cached")));
    assert!(state.finish(&request, Err(anyhow::anyhow!("offline"))));
    assert!(matches!(&state, VersionCatalog::Ready(list) if list[0].id=="cached"));
}

#[test]
fn forge_is_ready_before_promotions_and_rejects_obsolete_updates() {
    let catalog = catalog();
    let token = Arc::downgrade(&catalog);
    let mut state = LoaderVersionState::Loading(catalog.clone());
    let builds = || {
        ["54.1.23", "54.1.22"]
            .into_iter()
            .map(|v| LoaderBuild {
                version: v.into(),
                stable: true,
                recommended: false,
            })
            .collect()
    };
    let (_, first) = state.publish(&token, Loader::Forge, Ok(builds())).unwrap();

    let LoaderVersionState::Ready(list) = &state else {
        panic!("Forge blocked on promotions")
    };

    assert_eq!(list.len(), 2);
    assert!(!list[1].recommended);
    state = LoaderVersionState::Loading(catalog.clone());
    let (_, second) = state.publish(&token, Loader::Forge, Ok(builds())).unwrap();
    assert!(!state.recommend(&first, "54.1.23"));
    assert!(state.recommend(&second, "54.1.22"));

    let LoaderVersionState::Ready(list) = state else {
        panic!()
    };

    assert_eq!(list[0].version, "54.1.23");
    assert!(!list[0].recommended);
    assert!(list[1].recommended);
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_navigation_visits_each_step_in_both_directions() {
    assert!(Step::Game.previous().is_none());
    assert!(Step::Game.next() == Some(Step::Loader));
    assert!(Step::Loader.previous() == Some(Step::Game));
    assert!(Step::Loader.next() == Some(Step::Settings));
    assert!(Step::Settings.previous() == Some(Step::Loader));
    assert!(Step::Settings.next().is_none());
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_settings_require_a_resolved_loader_even_on_direct_navigation() {
    assert!(Step::Game.accessible(false, false));
    assert!(!Step::Loader.accessible(false, false));
    assert!(Step::Loader.accessible(true, false));
    assert!(!Step::Settings.accessible(true, false));
    assert!(Step::Settings.accessible(true, true));
}

#[test]
fn version_filter_prioritizes_exact_matches_and_preserves_the_infinity_alias() {
    let versions = [
        ("1.21.1", "release"),
        ("1.21", "release"),
        ("20w14infinite", "snapshot"),
    ]
    .map(|(id, kind)| {
        serde_json::from_value(serde_json::json!({
            "id":id, "type":kind, "releaseTime":"2024-12-03T10:00:00Z",
            "url":"https://piston-meta.mojang.com/test", "sha1":"0".repeat(40)
        }))
        .unwrap()
    });

    let release = Some(VersionKind::Release);
    assert_eq!(filtered_versions(&versions, release, "1.21"), [1, 0]);
    assert!(filtered_versions(&versions, release, "20w14∞").is_empty());
    assert_eq!(filtered_versions(&versions, None, "20w14∞"), [2]);
}

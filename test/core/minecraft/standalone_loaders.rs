use super::*;

#[test]
fn optifine_catalog_matches_exact_game_versions_and_deduplicates_links() -> Result<()> {
    let html = r#"
        <a href="adloadx?f=preview_OptiFine_1.12.2_HD_U_G6_pre1.jar">Preview</a>
        <a href="adloadx?f=OptiFine_1.12.2_HD_U_G5.jar&x=ref">Download</a>
        <a href="adloadx?f=OptiFine_1.12.2_HD_U_G5.jar">Mirror</a>
        <a href="adloadx?f=OptiFine_1.12_HD_U_G1.jar">Mirror</a>
    "#;
    let builds = optifine::catalog(html, "1.12.2")?;
    assert_eq!(builds.len(), 2);
    assert_eq!(builds[0].build, "HD_U_G5");
    assert!(builds[0].stable);
    assert_eq!(builds[1].build, "HD_U_G6_pre1");
    assert!(!builds[1].stable);
    assert!(optifine::catalog(html, "1.21.4")?.is_empty());

    Ok(())
}

#[test]
fn liteloader_catalog_selects_an_exact_version_and_only_the_current_snapshot() -> Result<()> {
    let snapshot = json!({
        "file": "liteloader-1.12.2-SNAPSHOT.jar",
        "version": "1.12.2-SNAPSHOT",
        "tweakClass": LITE_TWEAKER,
        "libraries": [{"name": "net.minecraft:launchwrapper:1.12"}],
        "md5": "1420785ecbfed5aff4a586c5c9dd97eb"
    });
    let index = json!({"versions": {
        "1.12.2": {"snapshots": {"com.mumfrey:liteloader": {
            "latest": snapshot,
            "archived": snapshot
        }}}
    }});
    let bytes = serde_json::to_vec(&index)?;
    let builds = parse_lite_releases(&bytes, "1.12.2")?;

    assert_eq!(builds.len(), 1);
    assert!(builds[0].snapshot);
    assert!(parse_lite_releases(&bytes, "1.12.1")?.is_empty());
    assert!(!lite_game("1.12.2-pre"));
    assert!(!lite_game("1.21.4"));

    Ok(())
}

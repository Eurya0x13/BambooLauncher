use super::*;

#[test]
fn pack_manifest_prefers_the_pinned_primary_loader() -> Result<()> {
    let mut manifest: Manifest = serde_json::from_value(serde_json::json!({
        "manifestType": "minecraftModpack",
        "manifestVersion": 1,
        "minecraft": {
            "version": "1.20.1",
            "modLoaders": [
                { "id": "fabric-0.16.14", "primary": false },
                { "id": "forge-1.20.1-47.4.29", "primary": true }
            ]
        },
        "overrides": "overrides",
        "files": []
    }))?;
    let (game, loader) = manifest.runtime()?;
    let loader = loader.context("missing loader")?;

    assert_eq!(game, "1.20.1");
    assert_eq!(loader.loader, Loader::Forge);
    assert_eq!(loader.build, "47.4.29");
    manifest.minecraft.mod_loaders[0].primary = true;
    assert!(manifest.runtime().is_err());

    Ok(())
}

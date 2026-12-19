use super::artifact::{GitHub, LIMIT};
use super::*;
use crate::download::SourcePolicy;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use std::{cell::Cell, fs};
use url::Url;

fn asset() -> serde_json::Value {
    json!({
        "name":"BambooLauncher-v1.2.3-android-arm64.apk",
        "state":"uploaded", "size":3,
        "digest":format!("sha256:{}", hex::encode(Sha256::digest(b"apk")))
    })
}

fn package(assets: serde_json::Value) -> Option<AndroidPackage> {
    let bytes = serde_json::to_vec(&json!({
        "tag_name":"v1.2.3","draft":false,"prerelease":false,"assets":assets
    }))
    .unwrap();
    let update = super::super::select(&bytes, "0.1.0", Some(ARM64))
        .unwrap()
        .unwrap();
    assert!(update.download.is_none());
    update.android
}

#[test]
fn requires_unique_complete_release_metadata() {
    assert!(package(json!([asset(), asset()])).is_none());

    for (key, value) in [
        ("name", json!("BambooLauncher-android-arm64-validation.apk")),
        ("name", json!("BambooLauncher-v1.2.2-android-arm64.apk")),
        ("state", json!("open")),
        ("size", json!(0)),
        ("size", json!(LIMIT + 1)),
        ("digest", json!(null)),
        ("digest", json!("sha256:bad")),
        ("digest", json!(format!("sha256:{}", "z".repeat(64)))),
    ] {
        let mut bad = asset();
        bad[key] = value;
        assert!(package(json!([bad])).is_none(), "{key}");
    }
}

#[test]
fn restricts_original_and_redirect_origins() {
    let allows = |s: &str, redirect| GitHub.allows(&Url::parse(s).unwrap(), redirect);
    assert!(allows(
        &format!("{RELEASES}/download/v1.2.3/file.apk"),
        false
    ));
    let cdn = "https://release-assets.githubusercontent.com/file";
    assert!(allows(cdn, true));
    assert!(!allows(cdn, false));

    for url in [
        "http://release-assets.githubusercontent.com/file",
        "https://github.com/other",
        "https://github.com.evil.example/file",
        "https://user@objects.githubusercontent.com/file",
        "https://objects.githubusercontent.com:8443/file",
    ] {
        assert!(!allows(url, true));
    }
}

#[test]
fn rechecks_cached_apk_and_rejects_links() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("launcher-updates");
    fs::create_dir(&dir)?;
    let path = dir.join("pending.apk");
    fs::write(&path, b"apk")?;
    let package = package(json!([asset()])).unwrap();
    let bytes = Cell::new(0);
    package.fetch(root.path(), &AndroidTransfer::default(), |n| bytes.set(n))?;
    assert_eq!(bytes.get(), 3);
    let cancelled = AndroidTransfer::default();
    cancelled.cancel();
    assert!(cancelled.cancelled());
    assert!(package.fetch(root.path(), &cancelled, |_| {}).is_err());
    #[cfg(unix)]
    {
        fs::remove_file(&path)?;
        std::os::unix::fs::symlink(root.path().join("instance"), &path)?;
        assert!(
            package
                .fetch(root.path(), &AndroidTransfer::default(), |_| {})
                .is_err()
        );
        assert!(!root.path().join("instance").exists());
    }

    Ok(())
}

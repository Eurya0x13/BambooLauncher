use super::*;
use anyhow::anyhow;

const CATALOG: &[u8] = br#"{"versions":[
  {"id":"1.21.4","type":"release","releaseTime":"2024-12-03T10:00:00Z",
   "url":"https://piston-meta.mojang.com/test",
   "sha1":"0123456789012345678901234567890123456789"},
  {"id":"bogus","type":"release","releaseTime":"2024-12-03T10:00:00Z",
   "url":"https://example.invalid/test",
   "sha1":"0123456789012345678901234567890123456789"}
]}"#;

#[test]
fn keeps_the_last_valid_manifest_when_refresh_fails() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("manifest.json");
    let control = Control::default();
    let from_network = with_version_cache(Some(&cache), &control, || {
        Ok((CATALOG.to_vec(), parse_version_catalog(CATALOG)?))
    })
    .unwrap();

    assert_eq!(from_network.len(), 1);
    assert_eq!(from_network[0].id, "1.21.4");

    for response in [
        Err(anyhow!("offline")),
        parse_version_catalog(br#"{"versions":[]}"#).map(|versions| (vec![], versions)),
        parse_version_catalog(b"invalid json").map(|versions| (vec![], versions)),
    ] {
        let offline = with_version_cache(Some(&cache), &control, || response).unwrap();
        assert_eq!(offline[0].id, "1.21.4");
        assert_eq!(fs::read(&cache).unwrap(), CATALOG);
    }
}

#[test]
fn corrupted_cache_cannot_mask_a_connection_failure() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("manifest.json");
    fs::write(&cache, b"corrupt").unwrap();
    let result = with_version_cache(Some(&cache), &Control::default(), || {
        Err(anyhow!("offline"))
    });
    assert_eq!(result.err().unwrap().to_string(), "offline");
}

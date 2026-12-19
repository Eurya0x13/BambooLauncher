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

#[test]
fn lookup_retries_only_one_confirmed_rate_limit_and_preserves_the_json() -> Result<()> {
    const BUSY: &str = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: \
        0\r\nConnection: close\r\n\r\n";
    const OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
    let body = br#"{"hashes":["fixture"]}"#;
    for last in [OK, BUSY] {
        let (url, server) = transfer::serve(vec![BUSY, last]);
        let mut client = VersionClient::new();
        let result = transfer::run(client.lookup::<serde_json::Value>(
            &url,
            transfer::Policy::Loopback,
            Some(body),
        ));

        if last == OK {
            assert_eq!(result?, Some(json!({})));
        } else {
            assert!(result.unwrap_err().to_string().contains("429"));
        }

        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].at.duration_since(requests[0].at) >= Duration::from_secs(1));
        assert!(
            requests
                .iter()
                .all(|r| r.post && !r.has_api_key && r.body == body)
        );
    }

    Ok(())
}

#[test]
fn lookup_honors_long_deadlines_and_does_not_replay_other_errors() -> Result<()> {
    for (code, extra) in [
        (429, "Retry-After: 180\r\n"),
        (503, ""),
        (404, ""),
        (401, ""),
    ] {
        let response = format!(
            "HTTP/1.1 {code} Error\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let (url, server) = transfer::serve(vec![response]);
        let mut client = VersionClient::new();
        let result = transfer::run(async {
            tokio::time::timeout(
                Duration::from_secs(3),
                client.lookup::<serde_json::Value>(&url, transfer::Policy::Loopback, Some(b"{}")),
            )
            .await
            .map_err(anyhow::Error::from)
        })?;

        if code == 404 {
            assert_eq!(result?, None);
        } else {
            assert!(format!("{:#}", result.unwrap_err()).contains(&code.to_string()));
        }

        if code == 429 {
            assert_eq!(client.cooldown.unwrap().1, Duration::from_secs(180));
        }

        assert_eq!(server.join().unwrap().len(), 1);
    }

    Ok(())
}

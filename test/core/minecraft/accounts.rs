use super::*;

#[test]
fn offline_profiles_and_selection_survive_new_sessions() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path();
    let (saved, first) = update(path, |accounts| accounts.add(" BambooPlayer "))?;

    assert_eq!(saved.active, Some(first));
    assert_eq!(first.to_string(), "32a264b1-e0b8-33d6-8528-11849a528a7c");
    assert!(update(path, |accounts| accounts.add("bambooplayer")).is_err());
    let (saved, second) = update(path, |accounts| accounts.add("竹林玩家"))?;
    assert_eq!(saved.active, Some(first));
    update(path, |accounts| accounts.select(second))?;
    assert_eq!(read(&path.join(FILE))?.active, Some(second));
    update(path, |accounts| accounts.select(first))?;
    let loaded = read(&path.join(FILE))?;
    assert_eq!(loaded.active, Some(first));
    assert_eq!(loaded.profiles[1].uuid, second);

    let (_, renamed) = update(path, |accounts| accounts.rename(first, "BambooBuild"))?;
    assert_ne!(first, renamed);
    let loaded = read(&path.join(FILE))?;
    assert_eq!(loaded.active, Some(renamed));
    assert_eq!(loaded.profiles[0].name, "BambooBuild");

    update(path, |accounts| accounts.remove(renamed))?;
    let loaded = read(&path.join(FILE))?;
    assert_eq!(loaded.active, Some(second));
    assert_eq!(loaded.profiles.len(), 1);
    assert_eq!(loaded.profiles[0].uuid, second);
    update(path, |accounts| accounts.remove(second))?;
    assert!(read(&path.join(FILE))?.active.is_none());

    Ok(())
}

#[test]
fn saved_accounts_without_a_selection_use_the_first_profile() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join(FILE);
    let profile = OfflineProfile::new("BambooPlayer")?;
    let expected = profile.uuid;

    write(
        &path,
        &Accounts {
            profiles: vec![profile],
            active: None,
            ..Default::default()
        },
    )?;
    assert_eq!(read(&path)?.active, Some(expected));

    Ok(())
}

#[test]
fn unreadable_account_data_is_kept_on_failed_registration() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join(FILE);
    let original = b"{ incomplete";

    fs::write(&path, original)?;
    assert!(update(directory.path(), |accounts| accounts.add("BambooPlayer")).is_err());
    assert_eq!(fs::read(&path)?.as_slice(), original);

    Ok(())
}

#[test]
fn first_edit_migrates_legacy_offline_profiles() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path();
    let original = concat!(
        r#"{"profiles":[{"name":"BambooPlayer","#,
        r#""uuid":"32a264b1-e0b8-33d6-8528-11849a528a7c"}],"#,
        r#""active":null}"#,
    )
    .as_bytes();

    fs::write(path.join(LEGACY_FILE), original)?;
    let initial = read_accounts(path)?;
    assert_eq!(initial.active, Some(initial.profiles[0].uuid));
    let (saved, _) = update(path, |accounts| accounts.add("Second"))?;
    assert_eq!(saved.profiles.len(), 2);
    assert_eq!(read_accounts(path)?.active, initial.active);
    assert_eq!(fs::read(path.join(LEGACY_FILE))?, original);

    Ok(())
}

#[test]
fn microsoft_account_selection_and_credentials_survive_restart() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path();
    let (_, offline) = update(path, |accounts| accounts.add("BambooOffline"))?;
    let uuid = Uuid::from_u128(123);
    let account = |name: &str, refresh: &str| microsoft::Account {
        uuid,
        name: name.into(),
        client_id: Uuid::from_u128(456),
        refresh_token: refresh.into(),
    };

    update(path, |accounts| {
        accounts.set_microsoft(account("FirstName", "previous"))
    })?;
    assert_eq!(read(&path.join(FILE))?.active, Some(offline));
    update(path, |accounts| accounts.select(uuid))?;
    update(path, |accounts| {
        accounts.set_microsoft(account("NewName", "current"))
    })?;
    let saved = read(&path.join(FILE))?;
    assert_eq!(saved.active, Some(uuid));
    assert_eq!(saved.microsoft.len(), 1);
    assert_eq!(saved.microsoft[0].name, "NewName");
    assert_eq!(saved.microsoft[0].refresh_token, "current");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            fs::metadata(path.join(FILE))?.permissions().mode() & 0o077,
            0
        );
    }
    update(path, |accounts| accounts.remove(uuid))?;
    let saved = read(&path.join(FILE))?;
    assert_eq!(saved.active, Some(offline));
    assert!(saved.microsoft.is_empty());

    Ok(())
}

#[test]
fn startup_and_launch_share_a_session_until_near_expiry() -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    let directory = tempfile::tempdir()?;
    let path = directory.path();
    let uuid = Uuid::from_u128(41);

    update(path, |accounts| {
        accounts.set_microsoft(microsoft::Account {
            uuid,
            name: "Fixture".into(),
            client_id: Uuid::from_u128(42),
            refresh_token: "refresh-0".into(),
        })
    })?;
    let sessions = Sessions::default();
    let calls = AtomicUsize::new(0);
    let refresh = |account: &microsoft::Account| {
        let n = calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(account.refresh_token, format!("refresh-{n}"));

        Ok((
            microsoft::Account {
                uuid,
                name: "Fixture".into(),
                client_id: account.client_id,
                refresh_token: format!("refresh-{}", n + 1),
            },
            microsoft::Session {
                name: "Fixture".into(),
                client_id: account.client_id,
                token: format!("access-{n}"),
                xuid: None,
                expires_at: SystemTime::now() + Duration::from_secs(3600),
            },
        ))
    };

    std::thread::scope(|scope| -> Result<()> {
        let startup = scope.spawn(|| sessions.session(path, uuid, refresh));
        let launch = sessions.session(path, uuid, refresh)?;
        assert_eq!(startup.join().unwrap()?.token, launch.token);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        Ok(())
    })?;
    sessions.0.lock().unwrap()[&uuid]
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .session
        .expires_at = SystemTime::now() + Duration::from_secs(60);
    assert_eq!(sessions.session(path, uuid, refresh)?.token, "access-1");

    // A new launcher process has no cached access token but can use the
    // updated refresh token saved by its predecessor.
    assert_eq!(
        Sessions::default().session(path, uuid, refresh)?.token,
        "access-2"
    );
    assert_eq!(read_accounts(path)?.microsoft[0].refresh_token, "refresh-3");

    Ok(())
}

#[test]
fn failed_or_stale_refresh_preserves_the_selected_microsoft_account() -> Result<()> {
    use std::time::SystemTime;
    let directory = tempfile::tempdir()?;
    let path = directory.path();
    let uuid = Uuid::from_u128(51);
    let account = |token: &str| microsoft::Account {
        uuid,
        name: "Fixture".into(),
        client_id: Uuid::from_u128(52),
        refresh_token: token.into(),
    };

    update(path, |accounts| accounts.set_microsoft(account("original")))?;
    let sessions = Sessions::default();

    let unavailable = sessions.session(path, uuid, |_| Err(anyhow::anyhow!("offline")));
    assert!(unavailable.is_err_and(|error| !error.is::<microsoft::ReauthorizationRequired>()));
    let rejected = sessions.session(path, uuid, |_| {
        Err(microsoft::ReauthorizationRequired.into())
    });
    assert!(rejected.is_err_and(|error| error.is::<microsoft::ReauthorizationRequired>()));
    assert_eq!(read_accounts(path)?.microsoft[0].refresh_token, "original");

    let race = sessions.session(path, uuid, |old| {
        update(path, |saved| saved.set_microsoft(account("interactive")))?;

        Ok((
            account("stale-renewal"),
            microsoft::Session {
                name: old.name.clone(),
                client_id: old.client_id,
                token: "stale-access".into(),
                xuid: None,
                expires_at: SystemTime::now(),
            },
        ))
    });
    assert!(race.is_err());
    let saved = read_accounts(path)?;
    assert_eq!(saved.active, Some(uuid));
    assert_eq!(saved.microsoft[0].refresh_token, "interactive");

    Ok(())
}

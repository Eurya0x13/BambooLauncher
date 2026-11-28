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
    super::super::write(
        &path,
        &OfflineAccounts {
            profiles: vec![profile],
            active: None,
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

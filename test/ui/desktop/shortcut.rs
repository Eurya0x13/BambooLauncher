use super::*;
use crate::desktop::model::{Account, AccountKind};

fn sample() -> Library {
    let mut lib = Library::default();
    for id in 1..=2 {
        let mut item = Instance::new(
            id,
            "Survival".into(),
            "1.21.4".into(),
            Loader::Vanilla,
            None,
        );
        item.directory = Some(format!("instances/instance-{id}").into());
        lib.instances.push(item);
        lib.accounts.push(Account {
            id,
            name: format!("Player{id}"),
            uuid: Uuid::from_u128(id.into()),
            kind: AccountKind::Offline,
            server: None,
        });
    }

    lib.active_account = Some(1);
    lib
}

fn parse(args: &[&str]) -> Result<Request> {
    Request::parse(args.iter().map(|s| s.to_string()))
}

#[test]
fn launch_rejects_ambiguous_or_stale_requests_without_falling_back() {
    let lib = sample();
    for args in [
        &["--launch", "Survival"][..],
        &["--launch-id", "../instance-1"],
        &["--launch-id", "instance-1", "--account", "Unknown"],
        &["--launch-id", "instance-1", "--server", "invalid host"],
        &["--launch-id", "instance-1", "--launch", "Survival"],
        &["--launch-id", "instance-1", "--safe", "--safe"],
        &["--launch-id", "instance-1", "--server"],
        &["--account", "Player2"],
    ] {
        assert!(
            parse(args).and_then(|r| r.resolve(&lib)).is_err(),
            "{args:?}"
        );
    }
}

#[test]
fn external_shortcuts_resolve_by_site_specific_account_id() -> Result<()> {
    let mut lib = sample();
    for (index, account) in lib.accounts.iter_mut().enumerate() {
        account.kind = AccountKind::External;
        account.name = "Alex".into();
        account.server = Some(format!("https://skin{index}.example.org/"));
    }

    assert_ne!(lib.accounts[0].description(), lib.accounts[1].description());
    assert!(
        parse(&["--launch-id", "instance-1", "--account", "Alex"])?
            .resolve(&lib)
            .is_err()
    );
    let id = lib.accounts[1].uuid;
    let (_, selected) =
        parse(&["--launch-id", "instance-1", "--account", &id.to_string()])?.resolve(&lib)?;
    assert_eq!(selected.account, Some(id));

    Ok(())
}

#[test]
fn named_launch_can_override_account_without_changing_default() -> Result<()> {
    let mut lib = sample();
    lib.instances[1].name = "Creative".into();
    let (id, options) = parse(&[
        "--launch",
        "Creative",
        "--account",
        "player2",
        "--safe",
        "--server",
        "[::1]:25566",
    ])?
    .resolve(&lib)?;
    assert_eq!(id, 2);
    assert_eq!(options.account, Some(Uuid::from_u128(2)));
    assert_eq!(options.exclusions, Some(Default::default()));
    assert_eq!(options.server, Some("[::1]:25566".parse()?));
    assert_eq!(lib.active_account, Some(1));

    Ok(())
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn shortcut_arguments_survive_a_rename() -> Result<()> {
    let lib = sample();
    let args = create::arguments(
        "instance-2",
        Some(lib.accounts[0].uuid),
        Some("example.org".parse()?),
        true,
    );
    let (id, opts) = Request::parse(args.into_iter())?.resolve(&lib)?;

    assert_eq!(id, 2);
    assert!(opts.exclusions.is_some());
    assert_eq!(opts.account, Some(lib.accounts[0].uuid));
    assert_eq!(opts.server, Some("example.org".parse()?));

    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn desktop_file_escapes_fields_and_does_not_replace_existing_files() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let exe = root.path().join("Bamboo $v 50% \"app\"");
    let write = || {
        create::save(
            root.path(),
            &exe,
            "Test\nExec=/tmp",
            &create::arguments("one %f", None, None, false),
        )
    };
    let file = write()?;
    let text = std::fs::read_to_string(&file)?;

    assert_eq!(text.lines().filter(|s| s.starts_with("Exec=")).count(), 1);
    assert!(text.contains(r#"Bamboo \\$v 50%% \\"app\\""#));
    assert!(text.contains(r#""one %%f""#));
    assert_ne!(file.metadata()?.permissions().mode() & 0o100, 0);
    std::fs::write(&file, "preserved")?;
    assert_ne!(file, write()?);
    assert_eq!(std::fs::read_to_string(file)?, "preserved");

    Ok(())
}

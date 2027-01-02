use super::*;

fn profile() -> Profile {
    Profile {
        version: "1.21.4".into(),
        loader: Loader::Fabric,
        build: Some("0.16.9".into()),
    }
}

fn setup() -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("game/mods"))?;
    Ok(dir)
}

fn start(from: &Path, scope: Scope) -> Result<Share> {
    share(
        from.to_owned(),
        profile(),
        scope,
        Ipv4Addr::LOCALHOST,
        Progress::default(),
    )
}

fn check(to: &Path, s: &Share) -> Result<Review> {
    inspect(
        to.to_owned(),
        &profile(),
        &s.invitation,
        &Progress::default(),
    )
}

fn receive(to: &Path, s: &Share) -> Result<Outcome> {
    check(to, s)?.receive(&Progress::default())
}

fn world(root: &Path, region: &[u8]) -> Result<()> {
    use flate2::{Compression, write::GzEncoder};
    let path = root.join("game/saves/River");
    fs::create_dir_all(path.join("region"))?;
    let mut level = GzEncoder::new(File::create(path.join("level.dat"))?, Compression::fast());
    level.write_all(&[10, 0, 0, 0])?;
    level.finish()?;
    fs::write(path.join("region/a.mca"), region)?;
    fs::write(path.join("session.lock"), "reserved")?;

    Ok(())
}

#[test]
fn pairing_code_in_a_light_launcher_screenshot() -> Result<()> {
    let invite = pairing::Invite {
        addr: "192.168.1.12:34567".parse()?,
        key: [42; 32],
    }
    .text();
    let mut qr = image::load_from_memory(&qr_png(&invite)?)?.into_luma8();

    // Simulate a dimmed QR panel against a brighter page and a gray sidebar.
    let mut screen = image::GrayImage::from_fn(1280, 720, |x, _| {
        image::Luma([if x < 390 { 160 } else { 248 }])
    });

    for pixel in qr.pixels_mut() {
        if pixel[0] == 255 {
            pixel[0] = 192;
        }
    }

    image::imageops::replace(&mut screen, &qr, 431, 245);
    let dst = setup()?;
    let file = dst.path().join("screenshot.png");
    screen.save(&file)?;
    assert_eq!(invitation_from_image(&file)?, invite);

    Ok(())
}

#[test]
fn invitation_round_trips_and_rejects_bad_keys_and_different_builds() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    fs::write(src.path().join("game/mods/a.jar"), "jar")?;
    let s = start(src.path(), Scope::Content)?;
    let png = dst.path().join("code.png");
    fs::write(&png, qr_png(&s.invitation)?)?;
    assert!(invitation_from_image(&png)? == s.invitation);
    let mut bad = pairing::Invite::parse(&s.invitation)?;
    bad.key[0] ^= 8;
    let progress = Progress::default();
    assert!(inspect(dst.path().to_owned(), &profile(), &bad.text(), &progress).is_err());
    bad.addr.set_ip(Ipv4Addr::new(8, 8, 8, 8));
    assert!(pairing::Invite::parse(&bad.text()).is_err());
    let mut version = profile();
    version.build = None;
    assert!(inspect(dst.path().to_owned(), &version, &s.invitation, &progress).is_err());
    let review = check(dst.path(), &s)?;
    assert!(!dst.path().join("game/mods/a.jar").exists());
    fs::write(dst.path().join("game/mods/a.jar"), "local")?;
    assert!(review.receive(&progress).is_err());
    assert_eq!(fs::read(dst.path().join("game/mods/a.jar"))?, b"local");

    Ok(())
}

#[test]
fn only_missing_hashes_are_sent_and_local_settings_stay_local() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    let game = src.path().join("game");
    let out = dst.path().join("game");

    world(src.path(), b"private")?;
    fs::write(game.join("mods/a.jar"), "A")?;
    fs::write(game.join("mods/b.jar.disabled"), "A")?;
    fs::write(game.join("mods/c.jar"), "C")?;
    fs::write(game.join("mods/d.jar"), "D")?;
    fs::write(game.join("options.txt"), "settings")?;
    fs::write(game.join("mods/password.json"), "private")?;
    fs::write(src.path().join("accounts.json"), "private")?;
    fs::write(out.join("mods/c.jar.disabled"), "custom")?;
    fs::write(out.join("mods/local.jar"), "D")?;
    fs::write(out.join("options.txt"), "keep-me")?;
    let s = start(src.path(), Scope::Content)?;
    let review = check(dst.path(), &s)?;
    assert_eq!(review.network, 1);
    assert_eq!(review.skipped, ["mods/c.jar"]);
    assert_eq!(review.files.len(), 3);
    assert_eq!(review.receive(&Progress::default())?.received, 1);
    assert_eq!(s.progress.bytes(), 1);
    assert_eq!(fs::read(out.join("mods/a.jar"))?, b"A");
    assert_eq!(fs::read(out.join("mods/b.jar.disabled"))?, b"A");
    assert_eq!(fs::read(out.join("mods/d.jar"))?, b"D");
    assert_eq!(fs::read(out.join("mods/c.jar.disabled"))?, b"custom");
    assert_eq!(fs::read(out.join("options.txt"))?, b"keep-me");

    for path in [
        "mods/c.jar",
        "mods/password.json",
        "saves/River",
        "../accounts.json",
    ] {
        assert!(!out.join(path).exists());
    }

    let s = start(src.path(), Scope::Content)?;
    assert_eq!(receive(dst.path(), &s)?.received, 0);

    Ok(())
}

#[test]
fn interrupted_transfer_reuses_only_a_verified_object_and_rejects_corruption() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    let content = vec![42; 512 * 1024];
    let key = "game/mods/archive.jar";

    fs::write(src.path().join(key), &content)?;
    let s = start(src.path(), Scope::Content)?;
    let cache = dst.path().join("lan-partials");
    fs::create_dir(&cache)?;
    let part = cache.join(snapshots::hash(&content));
    fs::write(&part, b"not the start")?;
    assert!(receive(dst.path(), &s).is_err());
    assert!(!part.exists());
    assert!(!dst.path().join(key).exists());
    fs::write(&part, &content[..70000])?;
    let review = check(dst.path(), &s)?;
    assert_eq!(review.resumed, 70000);
    assert_eq!(
        review.receive(&Progress::default())?.received,
        content.len() as u64 - 70000
    );
    assert_eq!(fs::read(dst.path().join(key))?, content);
    assert!(!part.exists());

    Ok(())
}

#[test]
fn world_fast_forward_has_history_and_two_sided_changes_fork_once() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    let key = "game/saves/River/region/a.mca";
    world(src.path(), b"one")?;
    receive(dst.path(), &start(src.path(), Scope::Worlds)?)?;
    assert_eq!(fs::read(dst.path().join(key))?, b"one");
    assert!(!dst.path().join("game/saves/River/session.lock").exists());
    fs::write(src.path().join(key), b"two")?;
    let s = start(src.path(), Scope::Worlds)?;
    let review = check(dst.path(), &s)?;
    assert_eq!(review.updates, ["River"]);
    assert_eq!(review.network, 3);
    review.receive(&Progress::default())?;
    let (history, _) = backup::perform(dst.path(), backup::Action::List)?;
    assert_eq!(history.backups.len(), 1);
    assert_eq!(history.backups[0].kind, backup::Kind::BeforeOverwrite);
    fs::write(dst.path().join(key), b"local")?;
    assert_eq!(
        receive(dst.path(), &start(src.path(), Scope::Worlds)?)?.files,
        0
    );
    fs::write(src.path().join(key), b"remote")?;
    let result = receive(dst.path(), &start(src.path(), Scope::Worlds)?)?;
    assert_eq!(result.copies, ["River (2)"]);
    assert_eq!(fs::read(dst.path().join(key))?, b"local");
    assert_eq!(
        fs::read(dst.path().join(key.replace("River", "River (2)")))?,
        b"remote"
    );
    assert_eq!(
        receive(dst.path(), &start(src.path(), Scope::Worlds)?)?.files,
        0
    );

    Ok(())
}

#[test]
fn scope_rejects_unapproved_paths_and_active_world() -> Result<()> {
    for path in [
        "mods/../../file.jar",
        "mods/..\\file.jar",
        "saves/../level.dat",
        "saves/River/session.lock",
        "config/mod.json",
        "options.txt",
        "mods/a/b.jar",
        "mods/CON.jar",
    ] {
        assert!(!accepted(path, Scope::Both));
    }

    let src = setup()?;
    world(src.path(), b"block")?;
    let lock = File::open(src.path().join("game/saves/River/session.lock"))?;
    lock.try_lock()?;
    assert!(start(src.path(), Scope::Both).is_err());

    Ok(())
}

#[test]
fn swap_roles_and_keep_independent_baselines_for_each_peer() -> Result<()> {
    let (a, b, c) = (setup()?, setup()?, setup()?);
    let key = "game/saves/River/region/a.mca";
    world(a.path(), b"first")?;
    let out = receive(b.path(), &start(a.path(), Scope::Worlds)?)?;
    assert!(out.confirmed);
    fs::write(b.path().join(key), b"second")?;
    let second = start(b.path(), Scope::Worlds)?;
    let back = check(a.path(), &second)?;
    assert_eq!(back.updates, ["River"]);
    assert!(back.receive(&Progress::default())?.confirmed);
    assert_eq!(fs::read(a.path().join(key))?, b"second");
    world(c.path(), b"unrelated")?;
    let third = start(c.path(), Scope::Worlds)?;
    let incoming = check(a.path(), &third)?;
    assert!(incoming.updates.is_empty());
    assert_eq!(incoming.copies, ["River (2)"]);
    assert!(incoming.receive(&Progress::default())?.confirmed);
    assert_eq!(fs::read(a.path().join(key))?, b"second");

    Ok(())
}

#[test]
fn interrupted_socket_reuses_received_prefix_after_pairing_again() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    let content = vec![0x5a; 4 * 1024 * 1024];
    let key = "game/mods/large.jar";

    fs::write(src.path().join(key), &content)?;
    let s = start(src.path(), Scope::Content)?;
    let review = check(dst.path(), &s)?;
    let progress = Progress::default();
    let task = std::thread::spawn({
        let progress = progress.clone();
        move || review.receive(&progress)
    });
    let deadline = Instant::now() + Duration::from_secs(20);

    while progress.bytes() == 0 && !task.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }

    drop(s);
    assert!(task.join().unwrap().is_err());
    assert!(!dst.path().join(key).exists());
    let s = start(src.path(), Scope::Content)?;
    let review = check(dst.path(), &s)?;
    let prefix = review.resumed;

    assert!(prefix > 0 && prefix < content.len() as u64);
    let out = review.receive(&Progress::default())?;
    assert_eq!(out.received + prefix, content.len() as u64);
    assert_eq!(fs::read(dst.path().join(key))?, content);

    Ok(())
}

#[test]
fn interrupted_transfer_offers_repairing_without_publishing() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    let key = "game/mods/sample.jar";
    fs::write(src.path().join(key), b"original")?;
    let host = start(src.path(), Scope::Content)?;
    let review = check(dst.path(), &host)?;

    // The sender closes the connection when a file disappears after review.
    fs::remove_file(src.path().join(key))?;
    let error = review
        .receive(&Progress::default())
        .err()
        .expect("interrupted");
    assert_eq!(
        error.to_string(),
        tr!("局域网传输已中断。请重新配对，未完成的文件可断点续传。")
    );
    assert!(!dst.path().join(key).exists());

    Ok(())
}

#[test]
fn a_changed_sender_cannot_publish_a_partial_batch() -> Result<()> {
    let (a, b) = (setup()?, setup()?);
    let first = "game/mods/first.jar";
    let last = "game/mods/last.jar";

    fs::write(a.path().join(first), b"first")?;
    fs::write(a.path().join(last), b"original")?;
    let host = start(a.path(), Scope::Content)?;
    let review = check(b.path(), &host)?;
    fs::write(a.path().join(last), b"modified")?;
    assert!(review.receive(&Progress::default()).is_err());
    assert!(!b.path().join(first).exists());
    assert!(!b.path().join(last).exists());
    drop(host);
    let host = start(a.path(), Scope::Content)?;
    let review = check(b.path(), &host)?;
    assert_eq!(review.resumed, 5);
    assert_eq!(review.network, 8);
    review.receive(&Progress::default())?;
    assert_eq!(fs::read(b.path().join(last))?, b"modified");

    Ok(())
}

#[cfg(unix)]
#[test]
fn replaced_directory_is_not_followed_after_review() -> Result<()> {
    let (a, b) = (setup()?, setup()?);
    let key = "game/mods/test.jar";
    fs::write(a.path().join(key), b"data")?;
    let host = start(a.path(), Scope::Content)?;
    let review = check(b.path(), &host)?;
    let outside = tempfile::tempdir()?;

    fs::write(outside.path().join("test.jar"), b"data")?;
    fs::rename(a.path().join("game/mods"), a.path().join("original"))?;
    std::os::unix::fs::symlink(outside.path(), a.path().join("game/mods"))?;
    assert!(review.receive(&Progress::default()).is_err());
    assert!(!b.path().join(key).exists());

    Ok(())
}

#[test]
fn a_local_edit_during_transfer_blocks_world_replacement() -> Result<()> {
    let dst = setup()?;
    let key = "game/saves/River/region/a.mca";
    world(dst.path(), b"before")?;
    let mut guard = Guard::acquire(dst.path())?;
    let initial = inventory(dst.path(), Scope::Worlds, &mut guard, &Progress::default())?;
    let baseline = receive::worlds(&initial);

    fs::write(dst.path().join(key), b"edited")?;
    assert!(
        guard
            .store
            .save_before_sync("River", &guard.sessions["River"], &baseline["River"])
            .is_err()
    );
    assert_eq!(fs::read(dst.path().join(key))?, b"edited");

    Ok(())
}

#[test]
fn new_instance_rejects_invalid_profiles_before_creating_a_directory() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    fs::write(src.path().join("game/mods/a.jar"), b"mod")?;
    let instances = dst.path().join("instances");

    for (version, loader, build) in [
        ("../escape", Loader::Vanilla, None),
        ("1.21.4", Loader::Vanilla, Some("0.16.9")),
        ("1.21.4", Loader::Fabric, None),
        ("1.21.4", Loader::Quilt, Some(" ")),
        ("1.21.4", Loader::Forge, Some("../escape")),
        ("1.21.4", Loader::NeoForge, Some("CON")),
    ] {
        let invalid = Profile {
            version: version.into(),
            loader,
            build: build.map(String::from),
        };
        let host = share(
            src.path().to_owned(),
            invalid,
            Scope::Content,
            Ipv4Addr::LOCALHOST,
            Progress::default(),
        )?;

        assert!(inspect_new(&instances, &host.invitation, &Progress::default()).is_err());
        assert!(!instances.exists());
        assert!(!host.completed());
    }

    Ok(())
}

#[test]
fn new_instance_publishes_isolated_content_and_keeps_the_world_baseline() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    let instances = dst.path().join("instances");
    let sibling = instances.join("instance-existing/game/mods");
    fs::create_dir_all(&sibling)?;
    fs::write(sibling.join("a.jar"), b"existing")?;
    fs::write(src.path().join("game/mods/a.jar"), b"new")?;
    fs::write(src.path().join("game/options.txt"), b"private")?;
    fs::write(src.path().join("instance.json"), b"remote")?;
    world(src.path(), b"first")?;
    let host = start(src.path(), Scope::Both)?;
    let progress = Progress::default();
    let incoming = inspect_new(&instances, &host.invitation, &progress)?;
    assert_eq!(incoming.profile(), &profile());
    assert_eq!(incoming.review().files.len(), 3);
    assert_eq!(host.progress.bytes(), 0);

    let destination = instances.join("instance-new");
    let (root, outcome) = incoming.receive_with(&progress, |staged| {
        assert!(!host.completed());
        assert_eq!(staged.path().ancestors().nth(2), Some(instances.as_path()));
        assert!(!staged.path().join("instance.json").exists());
        assert!(!staged.path().join("game/options.txt").exists());
        assert!(
            fs::read_dir(staged.path().join("lan-partials"))?
                .next()
                .is_none()
        );
        fs::write(staged.path().join("instance.json"), b"local")?;
        fs::rename(staged.path(), &destination)?;
        Ok(destination.clone())
    })?;

    assert!(outcome.confirmed);
    assert_eq!(fs::read_dir(&instances)?.count(), 2);
    assert_eq!(outcome.files, 3);
    assert_eq!(fs::read(sibling.join("a.jar"))?, b"existing");
    assert_eq!(fs::read(root.join("game/mods/a.jar"))?, b"new");
    assert_eq!(fs::read(root.join("instance.json"))?, b"local");
    assert!(!root.join("game/saves/River/session.lock").exists());
    fs::write(src.path().join("game/saves/River/region/a.mca"), b"second")?;
    let next = start(src.path(), Scope::Worlds)?;
    assert_eq!(check(&root, &next)?.updates, ["River"]);

    Ok(())
}

#[test]
fn new_instance_drop_cancel_and_publish_failure_leave_the_sender_available() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    world(src.path(), b"first")?;
    let instances = dst.path().join("instances");
    let host = start(src.path(), Scope::Worlds)?;
    let progress = Progress::default();
    let occupied = instances.join("instance-existing");
    fs::create_dir_all(&occupied)?;
    fs::write(occupied.join("instance.json"), b"existing")?;
    let review = || inspect_new(&instances, &host.invitation, &progress);
    let clean = || -> Result<()> {
        assert_eq!(fs::read_dir(&instances)?.count(), 1);
        assert_eq!(fs::read(occupied.join("instance.json"))?, b"existing");
        assert!(!host.completed());
        assert!(!src.path().join("lan-history").exists());
        Ok(())
    };

    drop(review()?);
    clean()?;
    let cancelled = Progress::default();
    let pending = review()?;
    cancelled.cancel();
    assert!(
        pending
            .receive_with(&cancelled, |_| -> Result<()> {
                panic!("cancelled transfer reached publication")
            })
            .is_err()
    );
    clean()?;

    let failed = review()?.receive_with(&progress, |staged| -> Result<()> {
        fs::write(staged.path().join("instance.json"), b"incomplete")?;
        fs::rename(staged.path(), &occupied).context("destination unavailable")
    });
    assert_eq!(failed.err().unwrap().to_string(), "destination unavailable");
    clean()?;

    // The same invitation must still work after a failed local publication.
    let incoming = review()?;
    assert!(!src.path().join("lan-history").exists());
    let (_, outcome) = incoming.receive_with(&Progress::default(), |staged| {
        fs::rename(staged.path(), instances.join("instance-retried"))?;
        Ok(())
    })?;
    assert!(outcome.confirmed);

    Ok(())
}

#[test]
fn new_vanilla_instance_cleans_up_if_a_source_changes_after_review() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    let instances = dst.path().join("instances");
    let key = src.path().join("game/mods/example.jar");
    fs::write(&key, b"original")?;
    let vanilla = Profile {
        version: "1.21.4".into(),
        loader: Loader::Vanilla,
        build: None,
    };
    let host = share(
        src.path().to_owned(),
        vanilla.clone(),
        Scope::Content,
        Ipv4Addr::LOCALHOST,
        Progress::default(),
    )?;
    let progress = Progress::default();
    let incoming = inspect_new(&instances, &host.invitation, &progress)?;
    assert_eq!(incoming.profile(), &vanilla);
    fs::write(&key, b"modified")?;
    assert!(
        incoming
            .receive_with(&progress, |_| -> Result<()> {
                panic!("failed verification reached publication")
            })
            .is_err()
    );
    assert!(fs::read_dir(instances)?.next().is_none());
    assert!(!host.completed());

    Ok(())
}

#[test]
fn new_instance_interruption_does_not_advertise_discarded_partials() -> Result<()> {
    let (src, dst) = (setup()?, setup()?);
    let instances = dst.path().join("instances");
    let key = src.path().join("game/mods/example.jar");
    fs::write(&key, b"original")?;
    let host = start(src.path(), Scope::Content)?;
    let progress = Progress::default();
    let incoming = inspect_new(&instances, &host.invitation, &progress)?;
    fs::remove_file(&key)?;
    let error = incoming
        .receive_with(&progress, |_| Ok(()))
        .err()
        .expect("interrupted");
    assert_eq!(
        error.to_string(),
        tr!("局域网传输已中断。请重新配对并接收。")
    );
    assert!(fs::read_dir(instances)?.next().is_none());
    assert!(!host.completed());

    Ok(())
}

#[path = "webdav.rs"]
mod webdav_tests;

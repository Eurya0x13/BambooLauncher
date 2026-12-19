use super::*;

#[test]
fn safe_launch_excludes_only_selected_content_and_never_exposes_worlds() -> Result<()> {
    let root = tempfile::tempdir()?;
    let game = root.path().join("shared/game");

    for dir in [
        "mods",
        "shaderpacks",
        "resourcepacks",
        "saves/Test",
        "config",
    ] {
        fs::create_dir_all(game.join(dir))?;
        fs::write(game.join(dir).join("a"), b"original")?;
    }

    fs::write(game.join("config/iris.properties"), b"enableShaders=true")?;
    fs::write(
        game.join("options.txt"),
        "resourcePacks:[\"test\"]\nlang:en_us\n",
    )?;

    for flags in 1..8 {
        let skip = Exclusions {
            mods: flags & 1 != 0,
            shaders: flags & 2 != 0,
            resource_packs: flags & 4 != 0,
        };
        let session = Session::new(root.path(), skip)?;
        session.prepare(&root.path().join("shared"), &Control::default())?;
        let temp = session.root().join("game");
        assert!(!temp.join("saves").exists());

        for (name, omitted) in [
            ("mods", skip.mods),
            ("resourcepacks", skip.resource_packs),
            ("shaderpacks", skip.shaders),
        ] {
            let path = temp.join(name).join("a");
            assert_eq!(path.exists(), !omitted);

            if !omitted {
                fs::write(path, "changed")?;
            }

            assert_eq!(fs::read(game.join(name).join("a"))?, b"original");
        }

        if !skip.mods {
            assert_eq!(
                fs::read_to_string(temp.join("config/iris.properties"))?
                    .contains("enableShaders=false"),
                skip.shaders
            );
        }

        assert_eq!(
            fs::read_to_string(temp.join("options.txt"))?.contains("resourcePacks:[]"),
            skip.resource_packs
        );
        drop(session);
        assert!(!temp.exists());
    }

    assert_eq!(
        fs::read(game.join("config/iris.properties"))?,
        b"enableShaders=true"
    );
    assert_eq!(fs::read(game.join("saves/Test/a"))?, b"original");

    Ok(())
}

#[test]
fn keeps_new_saves_and_screenshots_after_safe_launch() -> Result<()> {
    let root = tempfile::tempdir()?;
    for data in ["saves/New", "screenshots/new.png"] {
        let session = Session::new(root.path(), Exclusions::default())?;
        session.prepare(root.path(), &Control::default())?;
        let file = session.root().join("game").join(data);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(&file, b"new")?;
        drop(session);
        assert_eq!(fs::read(file)?, b"new");
    }

    Ok(())
}

#[cfg(unix)]
#[test]
fn refuse_links_to_player_data() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::create_dir_all(root.path().join("game/mods"))?;
    std::os::unix::fs::symlink(root.path(), root.path().join("game/mods/link"))?;
    let session = Session::new(
        root.path(),
        Exclusions {
            mods: false,
            ..Default::default()
        },
    )?;
    assert!(session.prepare(root.path(), &Control::default()).is_err());

    Ok(())
}

#[test]
fn redirected_game_directory_cannot_override_isolation() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut args = Vec::new();
    check_directory(&mut args, root.path())?;
    check_directory(&mut args, root.path())?;
    assert_eq!(args.len(), 2);
    args.push("--gameDir=other".into());
    assert!(check_directory(&mut args, root.path()).is_err());
    assert!(check_directory(&mut vec!["--gameDir".into(), "other".into()], root.path()).is_err());

    Ok(())
}

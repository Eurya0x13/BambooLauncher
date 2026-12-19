use super::*;
use std::os::unix::fs::PermissionsExt as _;

#[test]
fn disabling_one_installation_keeps_other_build_of_same_java_available() -> Result<()> {
    let root = tempfile::tempdir()?;
    let installs = ["java-21-zulu-21.0.10", "java-21-temurin-21.0.10+7-LTS"];

    for id in installs {
        let executable = java_in(&root.path().join(id));
        fs::create_dir_all(executable.parent().unwrap())?;
        fs::write(
            &executable,
            format!(
                "#!/bin/sh\nprintf '%s\\n' 'java.version = 21.0.10' 'os.arch = {}'\n",
                std::env::consts::ARCH
            ),
        )?;
        fs::set_permissions(executable, fs::Permissions::from_mode(0o700))?;
    }

    let control = Control::default();
    let installed = discover_at(root.path(), &control)?;
    let first = installed
        .iter()
        .find(|entry| matches!(&entry.origin, RuntimeOrigin::Managed(id) if id == installs[0]))
        .context("缺少第一个安装记录")?;

    set_enabled_at(root.path(), first, false)?;
    let available =
        find_runtime(root.path(), |major| major == 21, &control)?.context("缺少可用的 Java 21")?;
    assert!(
        available
            .executable
            .starts_with(root.path().join(installs[1]))
    );
    remove_at(root.path(), first)?;
    assert!(!root.path().join(installs[0]).exists());
    assert!(available.executable.is_file());
    assert!(Registry::load(root.path())?.disabled.is_empty());

    Ok(())
}

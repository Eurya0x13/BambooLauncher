use super::*;
use crate::minecraft::settings::GameOptions;

fn add(root: &Path, n: u32, slot: &str, driver: &str) -> Result<()> {
    let dir = root.join(format!("renderD{n}/device"));
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("uevent"),
        format!("PCI_ID=1002:1234\nPCI_SLOT_NAME={slot}\nDRIVER={driver}\n"),
    )?;
    Ok(())
}

fn env<'a>(cmd: &'a Command, key: &str) -> Option<&'a str> {
    cmd.get_envs().find(|(k, _)| *k == key)?.1?.to_str()
}

#[test]
fn equal_pci_models_with_different_slots_remain_distinct() -> Result<()> {
    let root = tempfile::tempdir()?;
    for (i, slot) in ["0000:05:00.0", "0000:01:00.0", "invalid", "0000:05:00.0"]
        .iter()
        .enumerate()
    {
        add(root.path(), i as u32 + 128, slot, "amdgpu")?;
    }

    let devices = discover(root.path(), "1002  AMD\n\t1234  Test GPU\n", || panic!());
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].label, "AMD Test GPU - 0000:01:00.0");
    let mut cmd = Command::new("java");
    cmd.env("VK_DRIVER_FILES", "selected.json");
    let mut details = Vec::new();
    apply(
        &mut cmd,
        &devices[1].key,
        Backend::Vulkan,
        &devices,
        &mut details,
        &mut vec![],
    );
    assert_eq!(env(&cmd, "DRI_PRIME"), Some("pci-0000_05_00_0"));
    assert_eq!(env(&cmd, "VK_DRIVER_FILES"), Some("selected.json"));
    assert!(details[0].contains("0000:05:00.0"));

    Ok(())
}

#[test]
fn multiple_nvidia_screens_are_never_guessed_from_pci_order() -> Result<()> {
    let root = tempfile::tempdir()?;
    add(root.path(), 128, "0000:01:00.0", "nvidia")?;
    add(root.path(), 129, "0000:03:00.0", "nvidia")?;
    add(root.path(), 130, "0000:00:02.0", "i915")?;
    let devices = discover(root.path(), "", || {
        vec!["NVIDIA-G1".into(), "NVIDIA-G0".into()]
    });
    assert_eq!(devices.len(), 4);
    let mut cmd = Command::new("java");
    apply(
        &mut cmd,
        "provider/NVIDIA-G1",
        Backend::OpenGl,
        &devices,
        &mut vec![],
        &mut vec![],
    );
    assert_eq!(
        env(&cmd, "__NV_PRIME_RENDER_OFFLOAD_PROVIDER"),
        Some("NVIDIA-G1")
    );
    let mut cmd = Command::new("java");
    cmd.env("__GLX_VENDOR_LIBRARY_NAME", "mesa");
    apply(
        &mut cmd,
        "nvidia",
        Backend::Zink,
        &devices,
        &mut vec![],
        &mut vec![],
    );
    assert_eq!(env(&cmd, "__GLX_VENDOR_LIBRARY_NAME"), Some("mesa"));
    assert_eq!(env(&cmd, "__VK_LAYER_NV_optimus"), Some("NVIDIA_only"));

    for (key, backend) in [
        ("provider/NVIDIA-G0", Backend::Vulkan),
        ("missing", Backend::OpenGl),
        ("nvidia", Backend::Software),
    ] {
        let mut cmd = Command::new("java");
        let mut warnings = Vec::new();
        apply(&mut cmd, key, backend, &devices, &mut vec![], &mut warnings);
        assert_eq!(warnings.len(), 1);
        assert_eq!(cmd.get_envs().count(), 0);
    }

    Ok(())
}

#[test]
fn local_system_default_overrides_an_inherited_preference() {
    use crate::minecraft::settings::InstanceOptions;
    let global = GameOptions {
        gpu: "nvidia".into(),
        ..Default::default()
    };
    let mut local = InstanceOptions::default();
    assert_eq!(local.resolve(&global).gpu, "nvidia");
    local.gpu = Some(String::new());
    assert!(local.resolve(&global).gpu.is_empty());
    let mut cmd = Command::new("java");
    configure(&mut cmd, "", Backend::OpenGl, &mut vec![], &mut vec![]);
    assert_eq!(cmd.get_envs().count(), 0);
}

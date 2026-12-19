use super::*;
use crate::minecraft::{
    Loader,
    settings::{GameOptions, GraphicsApi, WindowMode},
};
use ash::vk;

fn device(vulkan_version: u32, native_features: bool) -> Device {
    let strings = |values: &[&str]| values.iter().map(|value| (*value).to_owned()).collect();

    Device {
        name: "Test GPU".into(),
        vendor_id: 0,
        driver_id: vk::DriverId::default(),
        driver: "Test driver".into(),
        version: vulkan_version,
        extensions: if native_features {
            strings(&[
                "VK_KHR_dynamic_rendering",
                "VK_KHR_push_descriptor",
                "VK_KHR_synchronization2",
                "VK_EXT_vertex_attribute_divisor",
                "VK_KHR_swapchain",
            ])
        } else {
            strings(&["VK_KHR_swapchain"])
        },
        features: if native_features {
            strings(&[
                "multiDrawIndirect",
                "drawIndirectFirstInstance",
                "fillModeNonSolid",
                "samplerAnisotropy",
                "shaderDrawParameters",
                "timelineSemaphore",
                "hostQueryReset",
                "dynamicRendering",
                "synchronization2",
                "vertexAttributeInstanceRateDivisor",
            ])
        } else {
            Vec::new()
        },
        graphics_compute_queue: true,
    }
}

#[test]
fn verified_client_requirements_change_with_the_minecraft_version() {
    let mut device = device(vk::API_VERSION_1_2, true);
    let passes = |device: &Device, version: &str| {
        device.verifies_native_requirements(native_requirements(version).unwrap())
    };
    let diagnostic =
        |device: &Device, version: &str| device.diagnostic(native_requirements(version));

    device
        .features
        .retain(|feature| feature != "fillModeNonSolid");
    assert!(!passes(&device, "26.2"));
    assert!(diagnostic(&device, "26.2").contains("fillModeNonSolid"));
    assert!(!passes(&device, "26.3-snapshot-5"));
    assert!(passes(&device, "26.3-snapshot-6"));
    assert!(passes(&device, "26.3"));
    device.extensions.retain(|extension| {
        extension != "VK_KHR_push_descriptor" && extension != "VK_KHR_dynamic_rendering"
    });
    device
        .features
        .retain(|feature| feature != "dynamicRendering");
    assert!(!passes(&device, "26.3"));
    assert!(passes(&device, "26.4-snapshot-1"));
    assert!(passes(&device, "26.4-pre-1"));
    device
        .features
        .retain(|feature| feature != "drawIndirectFirstInstance");
    assert!(!passes(&device, "26.4-pre-1"));
    assert!(diagnostic(&device, "26.3-snapshot-4").contains("drawIndirectFirstInstance"));
    assert!(!diagnostic(&device, "26.3-snapshot-3").contains("drawIndirectFirstInstance"));
}

#[test]
fn core_version_and_extension_alias_do_not_hide_missing_native_requirements() {
    let mut device = device(vk::make_api_version(0, 1, 4, 0), true);
    device.extensions.retain(|extension| {
        extension != "VK_KHR_push_descriptor" && extension != "VK_EXT_vertex_attribute_divisor"
    });
    device
        .extensions
        .push("VK_KHR_vertex_attribute_divisor".into());
    device
        .features
        .retain(|feature| feature != "synchronization2");
    device.graphics_compute_queue = false;
    let (_, args, warnings, details) = plan(
        request(
            GraphicsApi::Vulkan,
            OpenGlRenderer::System,
            VulkanDriver::System,
            "26.2",
        ),
        Catalog {
            system: Ok(vec![device]),
            candidates: Vec::new(),
        },
    );
    assert_eq!(args.last().unwrap(), "opengl");
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("设备未满足"));
    assert!(details[0].contains("VK_KHR_push_descriptor"));
    assert!(details[0].contains("VK_EXT_vertex_attribute_divisor"));
    assert!(details[0].contains(" synchronization2"));
    assert!(!details[0].contains("VK_KHR_synchronization2"));
    assert!(details[0].contains("同一队列族"));
}

fn request(
    api: GraphicsApi,
    opengl: OpenGlRenderer,
    vulkan: VulkanDriver,
    version: &str,
) -> Request {
    Request {
        root: PathBuf::new(),
        instance: PathBuf::new(),
        content: PathBuf::new(),
        version: version.into(),
        launch_version: version.into(),
        loader: Loader::Vanilla,
        loader_build: None,
        game: GameOptions {
            api,
            opengl,
            vulkan,
            ..Default::default()
        },
        window_mode: WindowMode::FollowGame,
        check_integrity: true,
        download_source: Default::default(),
        language: None,
        player: "test".into(),
        uuid: uuid::Uuid::nil(),
        login: Default::default(),
        server: None,
    }
}

fn plan(request: Request, catalog: Catalog) -> (Command, Vec<String>, Vec<String>, Vec<String>) {
    let host = HostOptions {
        zink: true,
        software_gl: true,
        ..Default::default()
    };
    let mut command = Command::new("java");
    let mut args = vec!["--gameDir".into(), "/game".into()];
    let mut warnings = Vec::new();
    let arch = std::env::consts::ARCH;
    let catalog = needs_vulkan_probe(&host, &request, arch).then_some(&catalog);
    let (_, diagnostics) = configure_from_catalog(
        &host,
        &mut command,
        &mut args,
        &request,
        arch,
        catalog,
        &mut warnings,
    );

    (command, args, warnings, diagnostics)
}

fn env<'a>(command: &'a Command, name: &str) -> Option<&'a std::ffi::OsStr> {
    command
        .get_envs()
        .find_map(|(key, value)| (key == name).then_some(value).flatten())
}

#[test]
fn automatic_api_follows_the_client_and_keeps_explicit_preferences() {
    for (version, api, capable, expected) in [
        ("26.3", GraphicsApi::Auto, true, "opengl"),
        ("26.4", GraphicsApi::Auto, true, "vulkan"),
        ("26.4", GraphicsApi::Auto, false, "opengl"),
        ("26.4", GraphicsApi::OpenGl, true, "opengl"),
        ("26.3", GraphicsApi::Vulkan, true, "vulkan"),
    ] {
        let (_, args, _, _) = plan(
            request(api, OpenGlRenderer::System, VulkanDriver::System, version),
            Catalog {
                system: Ok(vec![device(vk::API_VERSION_1_2, capable)]),
                candidates: Vec::new(),
            },
        );
        assert_eq!(args.last().unwrap(), expected, "{version} {api:?}");
    }

    assert_eq!(
        serde_json::to_string(&GraphicsApi::Auto).unwrap(),
        r#""auto""#
    );
}

#[test]
fn native_backend_prepares_zink_for_runtime_fallback() {
    let path = PathBuf::from("/etc/vulkan/icd.d/test.json");
    let (command, args, warnings, _) = plan(
        request(
            GraphicsApi::Vulkan,
            OpenGlRenderer::Zink,
            VulkanDriver::Manifest(path.clone()),
            "26.2",
        ),
        Catalog {
            system: Err("unavailable".into()),
            candidates: vec![Candidate {
                path: path.clone(),
                devices: Ok(vec![device(vk::API_VERSION_1_2, true)]),
            }],
        },
    );
    assert_eq!(env(&command, "VK_DRIVER_FILES"), Some(path.as_os_str()));
    assert_eq!(env(&command, "GALLIUM_DRIVER"), Some("zink".as_ref()));
    assert_eq!(args, ["--gameDir", "/game", "--graphicsBackend", "vulkan"]);
    assert!(warnings.is_empty());
}

#[test]
fn failed_icd_tries_system_then_falls_back_to_opengl_if_it_lacks_features() {
    let bad = PathBuf::from("virtio_icd.json");
    for (native_features, expected) in [(true, "vulkan"), (false, "opengl")] {
        let (command, args, warnings, details) = plan(
            request(
                GraphicsApi::Vulkan,
                OpenGlRenderer::Zink,
                VulkanDriver::Manifest(bad.clone()),
                "26.3",
            ),
            Catalog {
                system: Ok(vec![device(vk::API_VERSION_1_2, native_features)]),
                candidates: vec![Candidate {
                    path: bad.clone(),
                    devices: Err("VK_ERROR_INITIALIZATION_FAILED".into()),
                }],
            },
        );
        assert_eq!(args.last().unwrap(), expected);
        assert_eq!(env(&command, "VK_DRIVER_FILES"), None);
        assert_eq!(env(&command, "GALLIUM_DRIVER"), Some("zink".as_ref()));
        assert_eq!(warnings.len(), if native_features { 1 } else { 2 });
        assert_eq!(warnings[0].contains("改用系统默认 Vulkan"), native_features);
        assert!(
            details.iter().any(|row| row.contains("virtio_icd.json")
                && row.contains("VK_ERROR_INITIALIZATION_FAILED"))
        );
    }
}

#[test]
fn zink_does_not_inherit_the_native_minecraft_feature_gate() {
    let (command, args, warnings, _) = plan(
        request(
            GraphicsApi::OpenGl,
            OpenGlRenderer::Zink,
            VulkanDriver::System,
            "26.4-snapshot-9",
        ),
        Catalog {
            system: Ok(vec![device(vk::API_VERSION_1_1, false)]),
            candidates: Vec::new(),
        },
    );
    assert_eq!(env(&command, "GALLIUM_DRIVER"), Some("zink".as_ref()));
    assert_eq!(args.last().unwrap(), "opengl");
    assert!(warnings.is_empty());
}

#[test]
fn legacy_game_versions_keep_valid_arguments_and_legacy_settings_keep_zink() {
    for version in ["1.12.2", "26.1.2", "26.2-snapshot-2", "26.2-rc-1", "26.2-"] {
        assert!(!accepts_graphics_backend(version), "{version}");
    }

    for version in ["26.2", "26.2.1", "26.3", "26.4-pre-1"] {
        assert!(accepts_graphics_backend(version), "{version}");
    }

    let (command, args, warnings, details) = plan(
        request(
            GraphicsApi::Vulkan,
            OpenGlRenderer::System,
            VulkanDriver::System,
            "1.21.4",
        ),
        Catalog {
            system: Ok(vec![device(vk::API_VERSION_1_3, true)]),
            candidates: Vec::new(),
        },
    );
    assert_eq!(args, ["--gameDir", "/game"]);
    assert_eq!(env(&command, "GALLIUM_DRIVER"), None);
    assert_eq!(warnings.len(), 1);
    assert!(details.is_empty());
    assert_eq!(
        serde_json::from_str::<GraphicsApi>(r#""vulkan""#).unwrap(),
        GraphicsApi::LegacyZink
    );
    assert_eq!(
        serde_json::to_string(&GraphicsApi::Vulkan).unwrap(),
        r#""native_vulkan""#
    );
}

#[test]
fn failed_probe_does_not_report_incompatible_hardware() {
    let (_, args, warnings, details) = plan(
        request(
            GraphicsApi::Vulkan,
            OpenGlRenderer::System,
            VulkanDriver::System,
            "26.4",
        ),
        Catalog {
            system: Err("os error 2".into()),
            candidates: Vec::new(),
        },
    );
    assert_eq!(args.last().unwrap(), "opengl");
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("探测失败"));
    assert!(details[0].contains("os error 2"));
}

#[test]
fn software_fallback_is_ready_before_and_after_native_preflight() {
    for capable in [false, true] {
        let (command, args, _, _) = plan(
            request(
                GraphicsApi::Auto,
                OpenGlRenderer::LlvmPipe,
                VulkanDriver::System,
                "26.4",
            ),
            Catalog {
                system: Ok(vec![device(vk::API_VERSION_1_2, capable)]),
                candidates: vec![],
            },
        );
        assert_eq!(
            args.last().unwrap(),
            if capable { "vulkan" } else { "opengl" }
        );
        assert_eq!(env(&command, "GALLIUM_DRIVER"), Some("llvmpipe".as_ref()));
    }
}

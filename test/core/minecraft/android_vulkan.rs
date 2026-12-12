use super::*;

const MC: NativeRequirements = NativeRequirements::Release26_3;

fn adreno() -> Device {
    Device {
        name: "Adreno (TM) 610".into(),
        driver: "Qualcomm Technologies".into(),
        driver_id: vk::DriverId::QUALCOMM_PROPRIETARY,
        vendor_id: 0x5143,
        version: vk::API_VERSION_1_3,
        extensions: [
            "VK_KHR_synchronization2",
            "VK_EXT_vertex_attribute_divisor",
            "VK_KHR_swapchain",
            "VK_KHR_dynamic_rendering",
            "VK_KHR_push_descriptor",
        ]
        .map(String::from)
        .into(),
        features: [
            "multiDrawIndirect",
            "samplerAnisotropy",
            "shaderDrawParameters",
            "timelineSemaphore",
            "hostQueryReset",
            "synchronization2",
            "vertexAttributeInstanceRateDivisor",
            "dynamicRendering",
            "drawIndirectFirstInstance",
        ]
        .map(String::from)
        .into(),
        graphics_compute_queue: true,
        #[cfg(target_os = "android")]
        driver_version: 0,
        #[cfg(target_os = "android")]
        driver_info: String::new(),
    }
}

fn turnip() -> Device {
    Device {
        driver_id: vk::DriverId::MESA_TURNIP,
        driver: "turnip Mesa driver".into(),
        name: "Turnip Adreno (TM) 610".into(),
        ..adreno()
    }
}

#[test]
fn any_compatible_system_device_wins_without_opening_private_hal() {
    let mut unsupported = adreno();
    unsupported.features.clear();
    let (route, name) = choose(
        &[unsupported, adreno()],
        MC,
        &VulkanDriver::System,
        |_| panic!(),
    );
    assert_eq!(route.wire(), "system");
    assert_eq!(name.as_deref(), Some("Qualcomm Technologies"));
}

#[test]
fn adreno_missing_required_capabilities_can_use_verified_turnip() {
    let mut device = adreno();
    device.extensions.pop();
    assert_eq!(
        choose(&[device.clone()], MC, &VulkanDriver::System, |_| vec![
            turnip()
        ]),
        (Route::Mesa(Hal::Turnip), Some("Mesa Turnip".into()))
    );
    assert_eq!(
        choose(
            &[device.clone()],
            NativeRequirements::Release26_4,
            &VulkanDriver::System,
            |_| panic!()
        )
        .0,
        Route::System
    );
    assert_eq!(
        choose(
            &[device.clone()],
            MC,
            &VulkanDriver::AndroidSystem,
            |_| panic!()
        )
        .0,
        Route::OpenGl
    );
    device.driver.clear();
    device.version = vk::API_VERSION_1_1;
    assert_eq!(
        choose(&[device], MC, &VulkanDriver::System, |_| vec![turnip()])
            .0
            .wire(),
        "turnip"
    );
}

#[test]
fn reject_wrong_gpu_private_loader_fallback_and_missing_features() {
    let mut bad = adreno();
    bad.graphics_compute_queue = false;
    for rejected in [
        vec![],
        vec![adreno()],
        vec![Device {
            version: vk::API_VERSION_1_0,
            ..turnip()
        }],
        vec![Device {
            features: vec![],
            ..turnip()
        }],
    ] {
        assert_eq!(
            choose(
                std::slice::from_ref(&bad),
                MC,
                &VulkanDriver::System,
                |_| { rejected }
            )
            .0,
            Route::OpenGl
        );
    }
    for device in [
        Device {
            vendor_id: 0x13b5,
            ..bad.clone()
        },
        Device {
            name: "Other".into(),
            ..bad.clone()
        },
        Device {
            graphics_compute_queue: false,
            ..turnip()
        },
    ] {
        assert_eq!(
            choose(&[device], MC, &VulkanDriver::System, |_| panic!())
                .0
                .wire(),
            "opengl"
        );
    }
    assert_eq!(
        choose(&[], MC, &VulkanDriver::System, |_| panic!()).0,
        Route::OpenGl
    );
    assert_eq!(
        choose(&[bad], MC, &VulkanDriver::AndroidMesa, |_| vec![]).0,
        Route::OpenGl
    );
}

#[test]
fn normalize_the_single_backend_argument_and_keep_unrelated_flags() {
    let mut args = vec![
        "--graphicsBackend=opengl".into(),
        "--graphicsBackend".into(),
        "vulkan".into(),
        "--demo".into(),
    ];
    apply(&mut args, Route::Mesa(Hal::Turnip));
    assert_eq!(args, ["--demo", "--graphicsBackend", "vulkan"]);
    apply(&mut args, Route::OpenGl);
    assert_eq!(args, ["--demo", "--graphicsBackend", "opengl"]);
}

#[test]
fn manual_mesa_uses_the_matching_gpu_even_when_system_passes() {
    let mali = Device {
        vendor_id: 0x13b5,
        driver_id: vk::DriverId::ARM_PROPRIETARY,
        name: "Mali-G78".into(),
        driver: "Arm".into(),
        ..adreno()
    };
    let panvk = Device {
        driver_id: vk::DriverId::MESA_PANVK,
        name: "Mali-G78 (PanVK)".into(),
        ..mali.clone()
    };
    for (system, mesa, expected, wire) in [
        (adreno(), turnip(), Hal::Turnip, "turnip"),
        (mali, panvk, Hal::PanVk, "panvk"),
    ] {
        let probe = |hal| {
            assert_eq!(hal, expected);
            vec![mesa.clone()]
        };
        let devices = std::slice::from_ref(&system);
        for pref in [VulkanDriver::System, VulkanDriver::AndroidSystem] {
            assert_eq!(choose(devices, MC, &pref, |_| panic!()).0, Route::System);
        }
        let (route, label) = choose(devices, MC, &VulkanDriver::AndroidMesa, probe);
        assert_eq!(route.wire(), wire);
        assert_eq!(label, Some(format!("Mesa {}", expected.label())));
        assert_eq!(
            choose(devices, MC, &VulkanDriver::AndroidMesa, |_| vec![
                system.clone()
            ])
            .0,
            Route::OpenGl
        );
        let mut limited = system;
        limited.features.clear();
        assert_eq!(
            choose(&[limited.clone()], MC, &VulkanDriver::System, probe).0,
            route
        );
        assert_eq!(
            choose(&[limited], MC, &VulkanDriver::AndroidSystem, |_| panic!()).0,
            Route::OpenGl
        );
    }
}

#[test]
fn zink_inherits_the_driver_order_but_not_native_game_requirements() {
    let mut gpu = adreno();
    gpu.features.clear();
    gpu.version = vk::API_VERSION_1_1;
    for (vendor, name, auto, manual) in [
        (0x5143, "Adreno", "zink-auto-turnip", "zink-turnip"),
        (0x13b5, "Mali", "zink-auto-panvk", "zink-panvk"),
    ] {
        gpu.vendor_id = vendor;
        gpu.name = name.into();
        for (pref, expected) in [
            (VulkanDriver::System, auto),
            (VulkanDriver::AndroidMesa, manual),
            (VulkanDriver::AndroidSystem, "zink-system"),
        ] {
            let route = Route::Zink(drivers(std::slice::from_ref(&gpu), &pref));
            assert_eq!(route.wire(), expected);
            let mut args = vec!["--graphicsBackend=vulkan".into()];
            apply(&mut args, route);
            assert_eq!(args, ["--graphicsBackend", "opengl"]);
        }
    }
    assert_eq!(
        Route::Zink(drivers(&[], &VulkanDriver::AndroidMesa)).wire(),
        "opengl"
    );
    assert_eq!(
        Route::Zink(drivers(&[], &VulkanDriver::System)).wire(),
        "zink-system"
    );
}

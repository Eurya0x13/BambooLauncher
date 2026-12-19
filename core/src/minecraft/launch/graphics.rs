use std::ffi::CStr;

use anyhow::{Context as _, Result, ensure};
use ash::{Entry, vk};

const FIRST_NATIVE_RELEASE: (u32, u32, u32) = (26, 2, 0);
const COMMON_EXTENSIONS: &[&str] = &[
    "VK_KHR_synchronization2",
    "VK_EXT_vertex_attribute_divisor",
    "VK_KHR_swapchain",
];
const COMMON_FEATURES: &[&str] = &[
    "multiDrawIndirect",
    "samplerAnisotropy",
    "shaderDrawParameters",
    "timelineSemaphore",
    "hostQueryReset",
    "synchronization2",
    "vertexAttributeInstanceRateDivisor",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NativeRequirements {
    Release26_2,
    Snapshot26_3_4,
    Release26_3,
    Release26_4,
}

// The default switched to Vulkan with the 26.4 capability profile.
// A preference never bypasses the per-device feature checks.
pub(super) fn prefers_vulkan(
    api: crate::minecraft::settings::GraphicsApi,
    requirements: Option<NativeRequirements>,
) -> bool {
    use crate::minecraft::settings::GraphicsApi;

    match api {
        GraphicsApi::Auto => requirements == Some(NativeRequirements::Release26_4),
        GraphicsApi::Vulkan => true,
        GraphicsApi::OpenGl | GraphicsApi::LegacyZink => false,
    }
}

#[derive(Clone)]
#[cfg_attr(target_os = "linux", derive(serde::Serialize, serde::Deserialize))]
pub(super) struct Device {
    pub(super) name: String,
    pub(super) driver: String,
    pub(super) version: u32,
    #[cfg(any(target_os = "android", test))]
    #[cfg_attr(target_os = "linux", serde(skip))]
    pub(super) vendor_id: u32,
    #[cfg(any(target_os = "android", test))]
    #[cfg_attr(target_os = "linux", serde(skip))]
    pub(super) driver_id: vk::DriverId,
    #[cfg(target_os = "android")]
    pub(super) driver_version: u32,
    #[cfg(target_os = "android")]
    pub(super) driver_info: String,
    pub(super) extensions: Vec<String>,
    pub(super) features: Vec<String>,
    pub(super) graphics_compute_queue: bool,
}

impl Device {
    pub(super) fn label(&self) -> String {
        if self.driver.is_empty() || self.driver == self.name {
            self.name.clone()
        } else {
            let name = self
                .name
                .strip_prefix(&self.driver)
                .and_then(|name| name.strip_prefix(' '))
                .unwrap_or(&self.name);
            format!("{} - {name}", self.driver)
        }
    }

    pub(super) fn verifies_native_requirements(&self, requirements: NativeRequirements) -> bool {
        self.missing_native_requirements(requirements).is_empty()
    }

    fn missing_native_requirements(&self, requirements: NativeRequirements) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.version < vk::API_VERSION_1_2 {
            missing.push("Vulkan 1.2");

            // Devices below 1.2 were not queried for the 1.2 feature chain.
            // Do not report unqueried features as absent.
            return missing;
        }

        let missing_extensions = |names: &'static [&'static str]| {
            names
                .iter()
                .copied()
                .filter(|&name| !has_name(&self.extensions, name))
        };
        let missing_features = |names: &'static [&'static str]| {
            names
                .iter()
                .copied()
                .filter(|&name| !has_name(&self.features, name))
        };
        missing.extend(missing_extensions(COMMON_EXTENSIONS));
        missing.extend(missing_features(COMMON_FEATURES));

        if requirements != NativeRequirements::Release26_4 {
            // The client asks for these extension names when creating its device.
            missing.extend(missing_extensions(&[
                "VK_KHR_dynamic_rendering",
                "VK_KHR_push_descriptor",
            ]));
            missing.extend(missing_features(&["dynamicRendering"]));
        }

        if matches!(
            requirements,
            NativeRequirements::Release26_2 | NativeRequirements::Snapshot26_3_4
        ) {
            missing.extend(missing_features(&["fillModeNonSolid"]));
        }

        if requirements != NativeRequirements::Release26_2 {
            missing.extend(missing_features(&["drawIndirectFirstInstance"]));

            if has_name(&self.extensions, "VK_KHR_portability_subset") {
                missing.extend(missing_features(&["triangleFans"]));
            }
        }

        if !self.graphics_compute_queue {
            missing.push(tr!("同一队列族的图形和计算支持"));
        }

        missing
    }

    pub(super) fn diagnostic(&self, requirements: Option<NativeRequirements>) -> String {
        let version = self.version;
        let label = format!(
            "{} - Vulkan {}.{}.{}",
            self.label(),
            vk::api_version_major(version),
            vk::api_version_minor(version),
            vk::api_version_patch(version),
        );

        if let Some(requirements) = requirements {
            let missing = self.missing_native_requirements(requirements);
            if !missing.is_empty() {
                return tr_format!("{} - 缺少 {}", label, missing.join(", "));
            }
        }

        label
    }
}

fn has_name(names: &[String], name: &str) -> bool {
    names.iter().any(|value| value == name)
}

pub(super) fn enumerate() -> Result<Vec<Device>> {
    #[cfg(target_os = "linux")]
    const LOADER: &str = "libvulkan.so.1";
    #[cfg(target_os = "android")]
    const LOADER: &str = "libvulkan.so";
    let entry = unsafe { Entry::load() }.context(LOADER)?;

    enumerate_with(&entry)
}

pub(super) fn enumerate_with(entry: &Entry) -> Result<Vec<Device>> {
    // A private loader can be present but fail to open its HAL. Do not call
    // ash's missing-function stub when the loader returned no entry points.
    ensure!(
        unsafe { entry.get_instance_proc_addr(vk::Instance::null(), c"vkCreateInstance".as_ptr()) }
            .is_some(),
        "vkCreateInstance"
    );
    let loader_version = unsafe { entry.try_enumerate_instance_version() }
        .context("vkEnumerateInstanceVersion")?
        .unwrap_or(vk::API_VERSION_1_0);

    // VkApplicationInfo allows a 1.1 loader and a newer physical device.
    // Android's WSI loader may report 1.1 even when Turnip implements 1.3.
    let use_device_api = cfg!(target_os = "android") && loader_version >= vk::API_VERSION_1_1;

    let target = if use_device_api {
        vk::API_VERSION_1_2
    } else {
        loader_version.min(vk::API_VERSION_1_2)
    };

    let application = vk::ApplicationInfo::default().api_version(target);
    let create = vk::InstanceCreateInfo::default().application_info(&application);
    let instance = unsafe { entry.create_instance(&create, None) }.context("vkCreateInstance")?;

    // All calls below use physical devices owned by this live instance.
    let result = (|| {
        let physical = unsafe { instance.enumerate_physical_devices() }
            .context("vkEnumeratePhysicalDevices")?;
        let mut devices = Vec::new();

        for device in physical {
            let queues = unsafe { instance.get_physical_device_queue_family_properties(device) };
            if !queues.iter().any(|queue| {
                queue.queue_count > 0 && queue.queue_flags.contains(vk::QueueFlags::GRAPHICS)
            }) {
                continue;
            }

            let properties = unsafe { instance.get_physical_device_properties(device) };
            let api = if use_device_api {
                properties.api_version
            } else {
                loader_version.min(properties.api_version)
            };

            let extensions: Vec<String> =
                unsafe { instance.enumerate_device_extension_properties(device) }
                    .context("vkEnumerateDeviceExtensionProperties")?
                    .iter()
                    .filter_map(|extension| extension.extension_name_as_c_str().ok())
                    .filter_map(|name| name.to_str().ok())
                    .map(str::to_owned)
                    .collect();
            let mut driver = vk::PhysicalDeviceDriverProperties::default();

            if api >= vk::API_VERSION_1_2 {
                let mut extended = vk::PhysicalDeviceProperties2::default().push_next(&mut driver);
                unsafe { instance.get_physical_device_properties2(device, &mut extended) };
            }

            let features = if api >= vk::API_VERSION_1_2 {
                read_features(&instance, device, &extensions)
            } else {
                Vec::new()
            };

            devices.push(Device {
                name: properties
                    .device_name_as_c_str()?
                    .to_string_lossy()
                    .into_owned(),
                driver: driver
                    .driver_name_as_c_str()?
                    .to_string_lossy()
                    .into_owned(),
                version: api,
                #[cfg(target_os = "android")]
                driver_version: properties.driver_version,
                #[cfg(any(target_os = "android", test))]
                vendor_id: properties.vendor_id,
                #[cfg(any(target_os = "android", test))]
                driver_id: driver.driver_id,
                #[cfg(target_os = "android")]
                driver_info: driver
                    .driver_info_as_c_str()?
                    .to_string_lossy()
                    .into_owned(),
                extensions,
                features,
                graphics_compute_queue: queues.iter().any(|queue| {
                    queue.queue_count > 0
                        && queue
                            .queue_flags
                            .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
                }),
            });
        }

        ensure!(
            !devices.is_empty(),
            "{}",
            tr!("未检测到可用于图形渲染的 Vulkan 设备")
        );

        Ok(devices)
    })();

    unsafe { instance.destroy_instance(None) };
    result
}

fn read_features(
    instance: &ash::Instance,
    device: vk::PhysicalDevice,
    extensions: &[String],
) -> Vec<String> {
    let has_extension = |name: &CStr| name.to_str().is_ok_and(|name| has_name(extensions, name));
    let mut core11 = vk::PhysicalDeviceVulkan11Features::default();
    let mut core12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut dynamic = vk::PhysicalDeviceDynamicRenderingFeatures::default();
    let mut sync2 = vk::PhysicalDeviceSynchronization2Features::default();
    let mut divisor = vk::PhysicalDeviceVertexAttributeDivisorFeaturesEXT::default();
    let mut portability = vk::PhysicalDevicePortabilitySubsetFeaturesKHR::default();
    let mut features = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut core11)
        .push_next(&mut core12);

    if has_extension(ash::khr::dynamic_rendering::NAME) {
        features = features.push_next(&mut dynamic);
    }

    if has_extension(ash::khr::synchronization2::NAME) {
        features = features.push_next(&mut sync2);
    }

    if has_extension(ash::ext::vertex_attribute_divisor::NAME) {
        features = features.push_next(&mut divisor);
    }

    if has_extension(ash::khr::portability_subset::NAME) {
        features = features.push_next(&mut portability);
    }

    // The device belongs to this instance, and all structures remain live for the query.
    unsafe { instance.get_physical_device_features2(device, &mut features) };
    let core = features.features;

    [
        ("multiDrawIndirect", core.multi_draw_indirect),
        (
            "drawIndirectFirstInstance",
            core.draw_indirect_first_instance,
        ),
        ("fillModeNonSolid", core.fill_mode_non_solid),
        ("samplerAnisotropy", core.sampler_anisotropy),
        ("shaderDrawParameters", core11.shader_draw_parameters),
        ("timelineSemaphore", core12.timeline_semaphore),
        ("hostQueryReset", core12.host_query_reset),
        ("dynamicRendering", dynamic.dynamic_rendering),
        ("synchronization2", sync2.synchronization2),
        (
            "vertexAttributeInstanceRateDivisor",
            divisor.vertex_attribute_instance_rate_divisor,
        ),
        ("triangleFans", portability.triangle_fans),
    ]
    .into_iter()
    .filter(|&(_, supported)| supported == vk::TRUE)
    .map(|(name, _)| name.to_owned())
    .collect()
}

pub(super) fn set_backend(args: &mut Vec<String>, backend: &'static str) {
    let mut remove_value = false;
    args.retain(|arg| {
        if std::mem::take(&mut remove_value) && !arg.starts_with('-') {
            return false;
        }

        remove_value = arg == "--graphicsBackend";
        !remove_value && !arg.starts_with("--graphicsBackend=")
    });
    args.extend(["--graphicsBackend".into(), backend.into()]);
}

// Bamboo starts checking the native backend at the 26.2 release.
// Previews qualify when their target release is newer than that boundary.
#[cfg(target_os = "linux")]
pub(super) fn accepts_graphics_backend(version: &str) -> bool {
    native_requirements(version).is_some()
}

pub(super) fn native_requirements(version: &str) -> Option<NativeRequirements> {
    let (release, suffix) = version
        .split_once('-')
        .map_or((version, None), |(release, suffix)| (release, Some(suffix)));
    let mut parts = release.split('.');
    let year = parts.next()?.parse::<u32>().ok()?;
    let update = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().map_or(Some(0), |patch| patch.parse().ok())?;
    let release = (year, update, patch);

    if parts.next().is_some() || release < FIRST_NATIVE_RELEASE {
        return None;
    }

    let preview = if let Some(suffix) = suffix {
        if release == FIRST_NATIVE_RELEASE {
            return None;
        }

        let (kind, ordinal) = suffix.split_once('-')?;
        let ordinal = ordinal.parse::<u32>().ok()?;

        if !matches!(kind, "snapshot" | "pre" | "rc") || ordinal == 0 {
            return None;
        }

        Some((kind, ordinal))
    } else {
        None
    };

    // From the vanilla clients' required feature sets. Use the latest checked
    // set as a preflight for games newer than 26.4.
    match (year, update) {
        (26, 2) => Some(NativeRequirements::Release26_2),
        (26, 3) if matches!(preview, Some(("snapshot", 1..=3))) => {
            Some(NativeRequirements::Release26_2)
        }
        (26, 3) if matches!(preview, Some(("snapshot", 4..=5))) => {
            Some(NativeRequirements::Snapshot26_3_4)
        }
        (26, 3) => Some(NativeRequirements::Release26_3),
        _ => Some(NativeRequirements::Release26_4),
    }
}

//! Android keeps the platform WSI for both the system and the bundled Vulkan HAL.
#[cfg(target_os = "android")]
use super::graphics::native_requirements;
use super::graphics::{Device, NativeRequirements, set_backend};
#[cfg(target_os = "android")]
use crate::minecraft::settings::GameOptions;
use crate::minecraft::settings::VulkanDriver;
use ash::vk;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    OpenGl,
    System,
    Mesa(Hal),
    Zink(Drivers),
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub native: Route,
    pub opengl: Route,
}

impl Plan {
    fn new(
        native: Route,
        zink: bool,
        mut candidates: Drivers,
        available: impl Fn(Hal) -> bool,
    ) -> Self {
        let mut opengl = Route::OpenGl;
        if zink {
            candidates.mesa = candidates.mesa.filter(|hal| available(*hal));

            if candidates.system || candidates.mesa.is_some() {
                opengl = Route::Zink(candidates);
            }
        }

        Self { native, opengl }
    }

    pub(super) fn primary(self) -> Route {
        if self.native == Route::OpenGl {
            self.opengl
        } else {
            self.native
        }
    }
}

impl Route {
    pub(super) fn wire(self) -> &'static str {
        match self {
            Self::OpenGl => "opengl",
            Self::System => "system",
            Self::Mesa(Hal::Turnip) => "turnip",
            Self::Mesa(Hal::PanVk) => "panvk",
            Self::Zink(Drivers { system, mesa }) => match (system, mesa) {
                (true, None) => "zink-system",
                (true, Some(Hal::Turnip)) => "zink-auto-turnip",
                (true, Some(Hal::PanVk)) => "zink-auto-panvk",
                (false, Some(Hal::Turnip)) => "zink-turnip",
                (false, Some(Hal::PanVk)) => "zink-panvk",
                (false, None) => "opengl",
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hal {
    Turnip,
    PanVk,
}

impl Hal {
    fn for_system(system: &[Device]) -> Option<Self> {
        system.iter().find_map(|device| {
            [Self::Turnip, Self::PanVk]
                .into_iter()
                .find(|hal| hal.accepts(device))
        })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Turnip => "Turnip",
            Self::PanVk => "PanVK",
        }
    }

    fn accepts(self, device: &Device) -> bool {
        // Vulkan 1.0/1.1 devices may not expose driver properties. Use the
        // physical vendor and GPU family, never the phone model or an SoC list.
        let name = device.name.to_ascii_lowercase();
        match self {
            Self::Turnip => {
                device.vendor_id == 0x5143
                    && name.contains("adreno")
                    && device.driver_id != vk::DriverId::MESA_TURNIP
            }
            Self::PanVk => {
                device.vendor_id == 0x13b5
                    && name.contains("mali")
                    && device.driver_id != vk::DriverId::MESA_PANVK
            }
        }
    }

    fn matches(self, device: &Device) -> bool {
        // A failed private load can silently enumerate the system HAL again.
        match self {
            Self::Turnip => {
                device.vendor_id == 0x5143 && device.driver_id == vk::DriverId::MESA_TURNIP
            }
            Self::PanVk => {
                device.vendor_id == 0x13b5 && device.driver_id == vk::DriverId::MESA_PANVK
            }
        }
    }
}

fn driver_name(device: &Device) -> String {
    match device.driver_id {
        vk::DriverId::MESA_TURNIP => format!("Mesa {}", Hal::Turnip.label()),
        vk::DriverId::MESA_PANVK => format!("Mesa {}", Hal::PanVk.label()),
        _ if !device.driver.is_empty() => device.driver.clone(),
        _ => device.name.clone(),
    }
}

// Both native Vulkan and Zink use this order. Each renderer validates its
// own requirements: Minecraft's native extensions do not gate desktop GL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Drivers {
    system: bool,
    mesa: Option<Hal>,
}

fn drivers(system: &[Device], preference: &VulkanDriver) -> Drivers {
    Drivers {
        system: *preference != VulkanDriver::AndroidMesa,
        mesa: if matches!(preference, VulkanDriver::System | VulkanDriver::AndroidMesa) {
            Hal::for_system(system)
        } else {
            None
        },
    }
}

fn choose(
    system: &[Device],
    requirements: NativeRequirements,
    preference: &VulkanDriver,
    probe: impl FnOnce(Hal) -> Vec<Device>,
) -> (Route, Option<String>) {
    let supports = |device: &&Device| device.verifies_native_requirements(requirements);

    // System is the legacy serialized default ("system"), i.e. automatic on Android.
    // An explicit selection must never silently select a different Vulkan HAL.
    let candidates = drivers(system, preference);

    if candidates.system
        && let Some(device) = system.iter().find(supports)
    {
        return (Route::System, Some(driver_name(device)));
    }

    if let Some(hal) = candidates.mesa
        && let Some(device) = probe(hal).iter().filter(|d| hal.matches(d)).find(supports)
    {
        return (Route::Mesa(hal), Some(driver_name(device)));
    }

    (Route::OpenGl, None)
}

fn apply(args: &mut Vec<String>, route: Route) {
    set_backend(
        args,
        if matches!(route, Route::OpenGl | Route::Zink(_)) {
            "opengl"
        } else {
            "vulkan"
        },
    );
}

#[cfg(target_os = "android")]
fn packaged(hal: Hal) -> bool {
    let Ok(app) = crate::android::app() else {
        return false;
    };

    let notice = match hal {
        Hal::Turnip => c"licenses/vulkan/TURNIP-NOTICE",
        Hal::PanVk => c"licenses/vulkan/PANVK-NOTICE",
    };
    app.asset_manager().open(notice).is_some()
}

#[cfg(target_os = "android")]
fn bundled(hal: Hal) -> anyhow::Result<Vec<Device>> {
    // The game process independently opens the same loader through LWJGL and SDL.
    static TURNIP: std::sync::OnceLock<ash::Entry> = std::sync::OnceLock::new();
    static PANVK: std::sync::OnceLock<ash::Entry> = std::sync::OnceLock::new();
    let (slot, library) = match hal {
        Hal::Turnip => (&TURNIP, "libbamboo_vulkan_turnip.so"),
        Hal::PanVk => (&PANVK, "libbamboo_vulkan_panvk.so"),
    };

    if slot.get().is_none() {
        let entry = unsafe { ash::Entry::load_from(library) }?;
        let _ = slot.set(entry);
    }

    super::graphics::enumerate_with(slot.get().unwrap())
}

#[cfg(target_os = "android")]
fn inspect(
    result: anyhow::Result<Vec<Device>>,
    requirements: Option<NativeRequirements>,
    details: &mut Vec<String>,
) -> Vec<Device> {
    match result {
        Ok(devices) => {
            for device in &devices {
                details.push(device.diagnostic(requirements));

                let driver = if device.driver_info.is_empty() {
                    format!("0x{:08x}", device.driver_version)
                } else {
                    device.driver_info.clone()
                };

                details.push(tr_format!("Vulkan 驱动信息 - {}", driver));
            }

            devices
        }
        Err(error) => {
            details.push(tr_format!(
                "Android Vulkan 探测失败 - {error:#}",
                error = error
            ));
            Vec::new()
        }
    }
}

#[cfg(target_os = "android")]
pub(super) fn configure(
    version: &str,
    game: &GameOptions,
    args: &mut Vec<String>,
    supported: bool,
) -> (Plan, Vec<String>) {
    use crate::minecraft::settings::{GraphicsApi, OpenGlRenderer};
    let requirements = native_requirements(version);
    let zink = game.requested_opengl() == OpenGlRenderer::Zink;

    if requirements.is_none() && !zink && game.api != GraphicsApi::Vulkan {
        return (
            Plan {
                native: Route::OpenGl,
                opengl: Route::OpenGl,
            },
            vec![format!("Minecraft {version} - OpenGL / MobileGL")],
        );
    }

    let api = match game.api {
        GraphicsApi::Auto => tr!("自动"),
        GraphicsApi::OpenGl | GraphicsApi::LegacyZink if zink => "OpenGL / Zink",
        GraphicsApi::OpenGl | GraphicsApi::LegacyZink => "OpenGL",
        GraphicsApi::Vulkan => "Vulkan",
    };
    let driver = match game.vulkan {
        VulkanDriver::AndroidMesa => "Mesa",
        VulkanDriver::AndroidSystem | VulkanDriver::Manifest(_) => "Android",
        VulkanDriver::System => tr!("自动"),
    };
    let mut details = vec![format!("Minecraft {version} - {api} / {driver}")];
    let requested = super::graphics::prefers_vulkan(game.api, requirements);
    let system = inspect(
        super::graphics::enumerate(),
        requirements.filter(|_| requested),
        &mut details,
    );

    let (native, name) = if let Some(requirements) = requirements.filter(|_| supported && requested)
    {
        choose(&system, requirements, &game.vulkan, |hal| {
            if !packaged(hal) {
                return Vec::new();
            }

            inspect(bundled(hal), Some(requirements), &mut details)
        })
    } else {
        (Route::OpenGl, None)
    };

    if requested && name.is_none() {
        details.push(
            if !supported || requirements.is_none() {
                tr!("当前窗口或加载器不支持原生 Vulkan，已选择 OpenGL。")
            } else {
                tr!("所选驱动未通过 Vulkan 能力检查，已选择 OpenGL。")
            }
            .into(),
        );
    }

    if let Some(name) = name {
        details.push(tr_format!("选用 Vulkan 驱动 - {}", name));
    }

    let plan = Plan::new(native, zink, drivers(&system, &game.vulkan), packaged);
    let opengl = plan.opengl;

    if zink && opengl == Route::OpenGl {
        details.push(tr!("所选 Vulkan 驱动不可用，Zink 将回退到 MobileGL。").into());
    }

    let gl = if opengl == Route::OpenGl {
        "MobileGL"
    } else {
        opengl.wire()
    };

    details.push(if native == Route::OpenGl {
        format!("OpenGL - {gl}")
    } else {
        tr_format!("备用 OpenGL 渲染器 - {}", gl)
    });

    if requirements.is_some() && (supported || requested) {
        apply(args, plan.primary());
    }

    (plan, details)
}

/// Settings only identify the installed Mesa package for this GPU. Do not
/// initialize a private HAL just to populate a menu or predict a game version.
#[cfg(target_os = "android")]
pub fn mesa_driver_label() -> Option<&'static str> {
    let system = super::graphics::enumerate().ok()?;

    Hal::for_system(&system)
        .filter(|hal| packaged(*hal))
        .map(Hal::label)
}

// Read host records and Minecraft backend messages from the launch log. A probe or a JVM exit alone
// never establishes that a renderer presented a frame or caused a crash.
pub(super) fn runtime_details(route: Route, bytes: &[u8]) -> Vec<String> {
    let mut details = Vec::new();
    let mut runtime = super::graphics_runtime::RuntimeGraphics::default();
    let mut frame = None;
    let mut failure = None;

    for line in String::from_utf8_lossy(bytes)
        .lines()
        .filter(|line| line.len() <= 512)
    {
        runtime.read_line(line.trim());

        if let Some(info) = line.strip_prefix("Bamboo graphics: ") {
            if details.len() < 6 {
                if info.starts_with("GLES - ") || info.starts_with("Zink - ") {
                    details.push(tr_format!("OpenGL 探测 - {}", info));
                } else {
                    details.push(info.to_string());
                }
            }
        } else if let Some(value) = line.strip_prefix("Bamboo graphics frame: ") {
            frame = Some(value.to_string());
        } else if let Some(error) = line.strip_prefix("Bamboo graphics error: ") {
            failure = Some(error.to_string());
        } else if line.starts_with("Zink ") && details.len() < 6 {
            details.push(line.to_string());
        }
    }

    if runtime.has_evidence() {
        details.extend(runtime.details());
    }

    if let Some(name) = frame {
        let actual = if name == "Vulkan" {
            format!("{name} / {}", route.wire())
        } else {
            name
        };

        details.push(tr_format!("已提交游戏画面 - {}", actual));
    }

    if let Some(error) = failure {
        details.push(tr_format!("运行时图形错误 - {}", error));

        if error == "VK_ERROR_DEVICE_LOST"
            || matches!(route, Route::Zink(_)) && !details.iter().any(|s| s.contains("MobileGL"))
        {
            details.push(tr!("可尝试 OpenGL 优先并选择 MobileGL。").into());
        }
    }

    details
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/android_vulkan.rs"]
mod tests;

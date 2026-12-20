//! GPU selection is an application preference, independent of the Vulkan ICD.
//! Only use freshly enumerated values in the child environment.
use super::*;
use std::{collections::BTreeMap, fs};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Mesa(String),
    Nvidia,
    Provider(String),
}

#[derive(Clone, Debug)]
pub struct Adapter {
    pub key: String,
    pub label: String,
    kind: Kind,
}

fn pci_name(vendor: &str, device: &str, ids: &str) -> Option<String> {
    let mut lines = ids
        .lines()
        .skip_while(|l| !l.starts_with(vendor) || !l[4..].starts_with(' '));
    let manufacturer = lines.next()?[4..].trim();
    let name = lines
        .take_while(|l| l.is_empty() || l.starts_with(['\t', '#']))
        .find_map(|l| {
            l.strip_prefix('\t')?
                .strip_prefix(device)?
                .strip_prefix(' ')
        })?
        .trim();

    Some(format!("{manufacturer} {name}"))
}

fn provider_names() -> Option<Vec<String>> {
    use x11rb::{connection::Connection as _, protocol::randr::ConnectionExt as _};
    std::env::var_os("DISPLAY")?;
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let info = conn.randr_get_providers(root).ok()?.reply().ok()?;
    let mut names = Vec::new();

    for id in info.providers {
        let Some(provider) = conn
            .randr_get_provider_info(id, info.timestamp)
            .ok()
            .and_then(|c| c.reply().ok())
        else {
            continue;
        };

        if let Ok(name) = String::from_utf8(provider.name)
            && name.starts_with("NVIDIA-")
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            names.push(name);
        }
    }

    Some(names)
}

fn adapter(path: &Path, ids: &str) -> Option<Adapter> {
    let data = fs::read_to_string(path.join("uevent")).ok()?;
    let value = |prefix: &str| data.lines().find_map(|l| l.strip_prefix(prefix));
    let slot = value("PCI_SLOT_NAME=")?;
    let id = value("PCI_ID=")?.to_lowercase();
    let (vendor, device) = id.split_once(':')?;

    if !valid_slot(slot)
        || vendor.len() != 4
        || device.len() != 4
        || !vendor
            .bytes()
            .chain(device.bytes())
            .all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }

    let driver = value("DRIVER=")?;
    let kind = match driver {
        "nvidia" => Kind::Nvidia,
        "amdgpu" | "radeon" | "i915" | "xe" | "nouveau" | "virtio_gpu" => {
            Kind::Mesa(format!("pci-{}", slot.replace([':', '.'], "_")))
        }
        _ => return None,
    };
    let label = pci_name(vendor, device, ids).unwrap_or_else(|| format!("{driver} {id}"));

    Some(Adapter {
        key: format!("{slot}/{id}/{driver}"),
        label: format!("{label} - {slot}"),
        kind,
    })
}

fn valid_slot(slot: &str) -> bool {
    slot.len() == 12
        && slot.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b':',
            10 => b == b'.',
            _ => b.is_ascii_hexdigit(),
        })
}

fn discover(root: &Path, ids: &str, providers: impl FnOnce() -> Vec<String>) -> Vec<Adapter> {
    let mut devices = BTreeMap::new();
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();

        if !name
            .strip_prefix("renderD")
            .is_some_and(|s| s.parse::<u32>().is_ok())
        {
            continue;
        }

        if let Some(device) = adapter(&entry.path().join("device"), ids) {
            devices.insert(device.key.clone(), device);
        }
    }

    let nvidia = devices.values().filter(|d| d.kind == Kind::Nvidia).count();
    if nvidia > 1 {
        // A provider name identifies an X screen, not necessarily a PCI slot.
        // Do not guess its physical mapping from enumeration order.
        devices.retain(|_, d| d.kind != Kind::Nvidia);
        devices.insert(
            "nvidia".into(),
            Adapter {
                key: "nvidia".into(),
                label: "NVIDIA PRIME".into(),
                kind: Kind::Nvidia,
            },
        );

        for name in providers() {
            let key = format!("provider/{name}");
            devices.insert(
                key.clone(),
                Adapter {
                    key,
                    label: format!("{name} - OpenGL"),
                    kind: Kind::Provider(name),
                },
            );
        }
    }

    devices.into_values().collect()
}

pub fn adapters() -> Vec<Adapter> {
    let ids = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"]
        .iter()
        .find_map(|path| fs::read_to_string(path).ok())
        .unwrap_or_default();

    discover(Path::new("/sys/class/drm"), &ids, || {
        provider_names().unwrap_or_default()
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Backend {
    OpenGl,
    Zink,
    Software,
    Vulkan,
}

pub(super) fn configure(
    command: &mut Command,
    key: &str,
    renderer: Backend,
    details: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    if key.is_empty() {
        return;
    }

    apply(command, key, renderer, &adapters(), details, warnings);
}

fn apply(
    command: &mut Command,
    key: &str,
    renderer: Backend,
    devices: &[Adapter],
    details: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let Some(adapter) = devices.iter().find(|gpu| gpu.key == key) else {
        warnings.push(tr!("首选显卡当前不可用，本次沿用系统选择。").into());
        return;
    };

    details.push(tr_format!("请求显卡 - {}", adapter.label));
    let zink = renderer == Backend::Zink;
    let native = renderer == Backend::Vulkan;

    if renderer == Backend::Software {
        warnings.push(tr!("当前使用软件渲染，已跳过显卡偏好。").into());
        return;
    }

    if matches!(adapter.kind, Kind::Provider(_)) && (zink || native) {
        warnings.push(tr!("X11 显卡提供程序仅适用于直接 OpenGL 渲染，本次跳过该偏好。").into());
        return;
    }

    command
        .env_remove("__NV_PRIME_RENDER_OFFLOAD_PROVIDER")
        .env_remove("__VK_LAYER_NV_optimus");

    match &adapter.kind {
        Kind::Mesa(pci) => {
            command
                .env("DRI_PRIME", pci)
                .env_remove("__NV_PRIME_RENDER_OFFLOAD");

            if !native {
                command.env("__GLX_VENDOR_LIBRARY_NAME", "mesa");
            }
        }
        Kind::Nvidia | Kind::Provider(_) => {
            command
                .env_remove("DRI_PRIME")
                .env("__NV_PRIME_RENDER_OFFLOAD", "1");

            if zink || native {
                command.env("__VK_LAYER_NV_optimus", "NVIDIA_only");
            } else {
                command.env("__GLX_VENDOR_LIBRARY_NAME", "nvidia");

                if let Kind::Provider(name) = &adapter.kind {
                    command.env("__NV_PRIME_RENDER_OFFLOAD_PROVIDER", name);
                }
            }
        }
    }

    details.push(tr!("已向驱动提交显卡偏好，实际设备以游戏日志为准。").into());
}

#[cfg(test)]
#[path = "../../../../../../test/core/minecraft/launch/gpu.rs"]
mod tests;

//! Read-only diagnostics. A failed exit is a prerequisite, never evidence of a particular cause.
#[cfg(any(target_os = "android", test))]
pub mod android_pack;
pub mod bundle;
pub mod log;
mod mods;
mod versions;
pub(super) use mods::verify_repair;
pub use mods::{Audit, Finding, Problem, RepairTarget, audit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Heap,
    NativeMemory,
    JavaVersion,
    JavaOption,
    Mods,
    Mixin,
    Graphics,
    NativeLibrary,
}

impl Cause {
    fn priority(self) -> u8 {
        match self {
            Self::Mixin => 0,
            Self::Mods => 1,
            _ => 2,
        }
    }

    pub fn guidance(self) -> (&'static str, &'static str) {
        match self {
            Self::Heap => (
                tr!("Java 堆内存不足"),
                tr!("检查可用内存，适当提高实例的最大内存或降低资源占用。"),
            ),
            Self::NativeMemory => (
                tr!("系统或堆外内存不足"),
                tr!("关闭其他程序，为系统和显卡保留内存，检查 JVM 参数。"),
            ),
            Self::JavaVersion => (
                tr!("Java 版本不兼容"),
                tr!("核对游戏和模组所需的 Java 版本，检查实例指定的运行时。"),
            ),
            Self::JavaOption => (
                tr!("JVM 参数无效"),
                tr!("检查高级启动选项，移除当前 Java 不支持的参数。"),
            ),
            Self::Mods => (
                tr!("模组依赖或版本冲突"),
                tr!("在模组管理中检查依赖，按加载器提示核对缺失前置和冲突版本。"),
            ),
            Self::Mixin => (
                tr!("模组注入失败"),
                tr!("查看日志中的 Mixin 名称，核对最近变更的模组和加载器版本。"),
            ),
            Self::Graphics => (
                tr!("图形初始化或设备异常"),
                tr!("核对实际渲染器和驱动，尝试恢复默认图形设置。"),
            ),
            Self::NativeLibrary => (
                tr!("原生库加载失败"),
                tr!("检查原生库的平台与架构是否匹配，并核对相关模组。"),
            ),
        }
    }
}

pub struct Diagnosis {
    pub cause: Cause,
    pub source: &'static str,
    pub evidence: String,
}

/// Prefer explicit VM failures over wrappers such as a failed Mixin transformation.
pub fn diagnose<'a>(
    sources: impl IntoIterator<Item = (&'static str, &'a str)>,
) -> Option<Diagnosis> {
    use Cause::*;
    let mut result: Option<Diagnosis> = None;
    for (source, text) in sources {
        for line in text.lines().rev() {
            let line = line.trim();
            if line.is_empty() || line.len() > 8192 || line.contains("[CHAT]") {
                continue;
            }

            let cause = if line.contains("OutOfMemoryError: Java heap space")
                || line.contains("OutOfMemoryError: GC overhead limit exceeded")
            {
                Heap
            } else if line.contains("Could not reserve enough space for object heap")
                || line.contains("There is insufficient memory for the Java Runtime Environment")
                || line.contains("Native memory allocation (malloc) failed")
                || line.contains("OutOfMemoryError: Direct buffer memory")
                || line.contains("OutOfMemoryError: Cannot reserve")
                || line.contains("OutOfMemoryError: unable to create native thread")
                || line.contains("OutOfMemoryError: Metaspace")
            {
                NativeMemory
            } else if line.contains("UnsupportedClassVersionError")
                || line.contains("Unsupported major.minor version")
            {
                JavaVersion
            } else if line.contains("Unrecognized VM option")
                || line.contains("Unrecognized option:")
                || line.contains("Invalid maximum heap size")
            {
                JavaOption
            } else if [
                "Incompatible mods found!",
                "Mod resolution encountered an incompatible mod set",
                "Missing or unsupported mandatory dependencies",
                "DuplicateModsFoundException",
                "Found duplicate mods",
                "MissingModsException",
                "ModResolutionException:",
            ]
            .iter()
            .any(|s| line.contains(s))
            {
                Mods
            } else if [
                "VK_ERROR_DEVICE_LOST",
                "VK_ERROR_INCOMPATIBLE_DRIVER",
                "GLFW error 65542",
                "GLFW error 65543",
                "Failed to create OpenGL context",
                "Pixel format not accelerated",
                "Failed to create Vulkan instance",
            ]
            .iter()
            .any(|s| line.contains(s))
            {
                Graphics
            } else if line.contains("UnsatisfiedLinkError:") {
                NativeLibrary
            } else if [
                "MixinApplyError",
                "MixinTransformerError",
                "InvalidInjectionException",
                "Mixin apply for mod",
            ]
            .iter()
            .any(|s| line.contains(s))
            {
                Mixin
            } else {
                continue;
            };

            if result
                .as_ref()
                .is_none_or(|prev| cause.priority() > prev.cause.priority())
            {
                result = Some(Diagnosis {
                    cause,
                    source,
                    evidence: line.chars().take(320).collect(),
                });
            }
        }
    }

    result
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/diagnostics.rs"]
mod tests;

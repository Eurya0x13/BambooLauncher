//! Read-only diagnostics. A failed exit is a prerequisite, never evidence of a particular cause.
#[cfg(any(target_os = "android", test))]
pub mod android_pack;
pub mod bundle;
pub mod log;
mod mods;
mod versions;
pub use mods::verify_repair;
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
    fn from_line(line: &str) -> Option<Self> {
        use Cause::*;

        // Order decides which cause wins when a single line contains several signals.
        const MARKERS: &[(&str, Cause)] = &[
            ("OutOfMemoryError: Java heap space", Heap),
            ("OutOfMemoryError: GC overhead limit exceeded", Heap),
            (
                "Could not reserve enough space for object heap",
                NativeMemory,
            ),
            (
                "There is insufficient memory for the Java Runtime Environment",
                NativeMemory,
            ),
            ("Native memory allocation (malloc) failed", NativeMemory),
            ("OutOfMemoryError: Direct buffer memory", NativeMemory),
            ("OutOfMemoryError: Cannot reserve", NativeMemory),
            (
                "OutOfMemoryError: unable to create native thread",
                NativeMemory,
            ),
            ("OutOfMemoryError: Metaspace", NativeMemory),
            ("UnsupportedClassVersionError", JavaVersion),
            ("Unsupported major.minor version", JavaVersion),
            ("Unrecognized VM option", JavaOption),
            ("Unrecognized option:", JavaOption),
            ("Invalid maximum heap size", JavaOption),
            ("Incompatible mods found!", Mods),
            ("Mod resolution encountered an incompatible mod set", Mods),
            ("Missing or unsupported mandatory dependencies", Mods),
            ("DuplicateModsFoundException", Mods),
            ("Found duplicate mods", Mods),
            ("MissingModsException", Mods),
            ("ModResolutionException:", Mods),
            ("VK_ERROR_DEVICE_LOST", Graphics),
            ("VK_ERROR_INCOMPATIBLE_DRIVER", Graphics),
            ("GLFW error 65542", Graphics),
            ("GLFW error 65543", Graphics),
            ("Failed to create OpenGL context", Graphics),
            ("Pixel format not accelerated", Graphics),
            ("Failed to create Vulkan instance", Graphics),
            ("UnsatisfiedLinkError:", NativeLibrary),
            ("MixinApplyError", Mixin),
            ("MixinTransformerError", Mixin),
            ("InvalidInjectionException", Mixin),
            ("Mixin apply for mod", Mixin),
        ];

        MARKERS
            .iter()
            .find_map(|&(marker, cause)| line.contains(marker).then_some(cause))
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
    let mut mixin = None;
    let mut mods = None;

    for (source, text) in sources {
        for line in text.lines().rev() {
            let line = line.trim();
            if line.is_empty() || line.len() > 8192 || line.contains("[CHAT]") {
                continue;
            }

            let Some(cause) = Cause::from_line(line) else {
                continue;
            };
            let diagnosis = || Diagnosis {
                cause,
                source,
                evidence: line.chars().take(320).collect(),
            };

            // Keep the newest fallback in the first matching source. Direct failures take priority.
            match cause {
                Cause::Mixin => mixin.get_or_insert_with(diagnosis),
                Cause::Mods => mods.get_or_insert_with(diagnosis),
                _ => return Some(diagnosis()),
            };
        }
    }

    mods.or(mixin)
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/diagnostics.rs"]
mod tests;

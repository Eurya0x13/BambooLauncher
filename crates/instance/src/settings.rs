use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

use super::Loader;

pub const GAME_USE_LOCK: &str = ".game-use.lock";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameDownloadSource {
    #[default]
    Official,
    Bmclapi,
    Auto,
}

impl GameDownloadSource {
    pub const OPTIONS: [(Self, &'static str); 3] = [
        (Self::Auto, "自动选择"),
        (Self::Official, "官方源"),
        (Self::Bmclapi, "BMCLAPI 镜像"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Isolation {
    All,
    #[default]
    Modded,
    None,
}

impl Isolation {
    pub const OPTIONS: [(Self, &'static str); 3] = [
        (Self::All, "隔离所有实例"),
        (Self::Modded, "隔离所有模组实例"),
        (Self::None, "不隔离实例"),
    ];

    pub fn location(self, loader: Loader) -> GameLocation {
        match self {
            Self::All => GameLocation::Isolated,
            Self::Modded if loader != Loader::Vanilla => GameLocation::Isolated,
            Self::Modded | Self::None => GameLocation::Shared,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameLocation {
    #[default]
    Isolated,
    Shared,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMode {
    #[default]
    FollowGame,
    Borderless,
    Exclusive,
}

impl WindowMode {
    pub const OPTIONS: [(Self, &'static str); 3] = [
        (Self::FollowGame, "跟随游戏"),
        (Self::Borderless, "全屏窗口"),
        (Self::Exclusive, "全屏独占"),
    ];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JavaChoice {
    #[default]
    Auto,
    Major(u8),
    Runtime(PathBuf),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryMode {
    #[default]
    Auto,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct MemorySetting {
    pub mode: MemoryMode,
    pub limit_mib: u32,
}

impl Default for MemorySetting {
    fn default() -> Self {
        Self {
            mode: MemoryMode::Auto,
            limit_mib: 4096,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    BelowNormal,
    #[default]
    Normal,
    AboveNormal,
}

impl Priority {
    pub const OPTIONS: [(Self, &'static str); 3] = [
        (Self::BelowNormal, "低于正常"),
        (Self::Normal, "正常"),
        (Self::AboveNormal, "高于正常"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JavaScheduling {
    #[default]
    System,
    GameFirst,
    CoreAffinity,
}

impl JavaScheduling {
    pub const OPTIONS: [(Self, &'static str); 3] = [
        (Self::System, "系统默认"),
        (Self::GameFirst, "游戏优先"),
        (Self::CoreAffinity, "核心亲和性"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsApi {
    #[cfg_attr(target_os = "android", default)]
    Auto,
    #[cfg_attr(not(target_os = "android"), default)]
    OpenGl,
    #[serde(rename = "native_vulkan")]
    Vulkan,
    #[serde(rename = "vulkan")]
    LegacyZink,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenGlRenderer {
    #[default]
    System,
    LlvmPipe,
    Zink,
    MobileGl,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VulkanDriver {
    #[default]
    System,
    Manifest(PathBuf),
    AndroidSystem,
    // A portable preference. Resolve Turnip or PanVK on the current GPU.
    AndroidMesa,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct GameOptions {
    pub java: JavaChoice,
    pub memory: MemorySetting,
    pub priority: Priority,
    pub java_scheduling: JavaScheduling,
    pub api: GraphicsApi,
    pub opengl: OpenGlRenderer,
    pub vulkan: VulkanDriver,
    /// Empty means system default. A key is resolved against local hardware before use.
    #[cfg(target_os = "linux")]
    #[serde(skip_serializing_if = "String::is_empty")]
    pub gpu: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render_percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touch_profile: Option<String>,
    pub jvm_args: String,
}

impl GameOptions {
    pub fn requested_opengl(&self) -> OpenGlRenderer {
        if self.api == GraphicsApi::LegacyZink {
            OpenGlRenderer::Zink
        } else {
            self.opengl
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct InstanceOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java: Option<JavaChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemorySetting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_scheduling: Option<JavaScheduling>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api: Option<GraphicsApi>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opengl: Option<OpenGlRenderer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vulkan: Option<VulkanDriver>,
    #[cfg(target_os = "linux")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render_percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub touch_profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jvm_args: Option<String>,
}

impl InstanceOptions {
    pub fn resolve(&self, global: &GameOptions) -> GameOptions {
        GameOptions {
            java: self.java.clone().unwrap_or_else(|| global.java.clone()),
            memory: self.memory.unwrap_or(global.memory),
            priority: self.priority.unwrap_or(global.priority),
            java_scheduling: self.java_scheduling.unwrap_or(global.java_scheduling),
            api: self.api.unwrap_or(global.api),
            opengl: self.opengl.unwrap_or(global.opengl),
            vulkan: self.vulkan.clone().unwrap_or_else(|| global.vulkan.clone()),
            #[cfg(target_os = "linux")]
            gpu: self.gpu.clone().unwrap_or_else(|| global.gpu.clone()),
            render_percent: self
                .render_percent
                .or(global.render_percent)
                .filter(|value| (50..=100).contains(value)),
            touch_profile: self
                .touch_profile
                .clone()
                .or_else(|| global.touch_profile.clone()),
            jvm_args: self
                .jvm_args
                .clone()
                .unwrap_or_else(|| global.jvm_args.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct GlobalSettings {
    #[cfg(not(target_os = "android"))]
    pub commands: LaunchCommands,
    pub language: crate::i18n::LanguagePreference,
    pub sync_game_language: bool,
    pub isolation: Isolation,
    pub check_integrity: bool,
    // Configurations written before source selection used the official servers.
    #[serde(default)]
    pub download_source: GameDownloadSource,
    pub window_mode: WindowMode,
    pub game: GameOptions,
}

#[cfg(not(target_os = "android"))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct LaunchCommands {
    pub before: String,
    pub after: String,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            #[cfg(not(target_os = "android"))]
            commands: LaunchCommands::default(),
            language: crate::i18n::LanguagePreference::Auto,
            sync_game_language: true,
            isolation: Isolation::Modded,
            check_integrity: true,
            download_source: GameDownloadSource::Auto,
            window_mode: WindowMode::FollowGame,
            game: GameOptions::default(),
        }
    }
}

#[cfg(not(target_os = "android"))]
pub fn command_argv(line: &str) -> Result<Option<Vec<String>>> {
    use std::path::Path;

    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }

    ensure!(
        line.len() <= 8192 && !line.contains(['\n', '\r', '\0']),
        tr!("请填写一行有效的命令。")
    );

    // Accept native Windows paths without requiring double escaping.
    #[cfg(windows)]
    let line = &line.replace('\\', "\\\\");
    let args = shlex::split(line).context(tr!("命令中的引号未闭合。"))?;
    let path = args
        .first()
        .map(Path::new)
        .context(tr!("请填写可执行文件的绝对路径。"))?;

    ensure!(path.is_absolute(), tr!("请填写可执行文件的绝对路径。"));
    #[cfg(windows)]
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
        tr!("请选择 .exe 可执行文件。")
    );

    Ok(Some(args))
}

#[cfg(not(target_os = "android"))]
impl LaunchCommands {
    pub fn validate(&self) -> Result<()> {
        command_argv(&self.before).context(tr!("启动前命令"))?;
        command_argv(&self.after).context(tr!("退出后命令"))?;
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.before.trim().is_empty() && self.after.trim().is_empty()
    }
}

pub fn jvm_arguments(raw: &str) -> Result<Vec<String>> {
    let args = shlex::split(raw).context(tr!("JVM 参数中的引号未闭合"))?;
    ensure!(
        args.iter().all(|arg| !arg.contains('\0')),
        tr!("JVM 参数包含无效字符")
    );
    Ok(args)
}

#[derive(Clone, Copy, Serialize)]
pub struct MemoryInfo {
    pub total_mib: u32,
    pub available_mib: u32,
}

impl MemoryInfo {
    pub fn base_heap(modded: bool) -> u32 {
        if modded { 4096 } else { 2560 }
    }

    #[cfg(not(target_os = "android"))]
    pub fn read() -> Option<Self> {
        let mut system = sysinfo::System::new().ok()?;
        system.refresh_memory();
        let mib = |value: u64| (value / (1024 * 1024)).min(u64::from(u32::MAX)) as u32;
        let total_mib = mib(system.total_memory());

        (total_mib != 0).then(|| Self {
            total_mib,
            available_mib: mib(system.available_memory()).min(total_mib),
        })
    }

    #[cfg(target_os = "android")]
    pub fn read() -> Option<Self> {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        let get = |field: &str| -> Option<u32> {
            Some(
                info.lines()
                    .find_map(|line| line.strip_prefix(field))?
                    .split_whitespace()
                    .next()?
                    .parse::<u32>()
                    .ok()?
                    / 1024,
            )
        };
        let total_mib = get("MemTotal:")?;

        (total_mib != 0).then(|| Self {
            total_mib,
            available_mib: get("MemAvailable:").unwrap_or(total_mib).min(total_mib),
        })
    }

    pub fn minimum(self) -> u32 {
        self.total_mib.min(1024)
    }

    pub fn allocation(info: Option<Self>, setting: MemorySetting, modded: bool) -> u32 {
        if setting.mode == MemoryMode::Manual {
            return info.map_or(setting.limit_mib.max(1), |info| {
                setting.limit_mib.clamp(info.minimum(), info.total_mib)
            });
        }

        let base = Self::base_heap(modded);
        info.map_or(base, |host| host.heap_budget(base))
    }

    pub fn heap_budget(self, planned: u32) -> u32 {
        // MemAvailable includes reclaimable pages. Reserve room for native allocations,
        // graphics and the OS, but keep the existing minimum for low-memory launches.
        let reserve = if cfg!(target_os = "android") {
            (self.total_mib / 8).clamp(768, 2048)
        } else {
            (self.total_mib / 16).clamp(512, 2048)
        };

        planned
            .min(self.available_mib.saturating_sub(reserve))
            .clamp(self.minimum(), self.total_mib)
    }
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/settings.rs"]
mod tests;

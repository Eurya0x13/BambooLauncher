use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};

use super::super::settings::{OpenGlRenderer, Priority, WindowMode};

#[derive(Clone, Default, serde::Serialize)]
pub struct HostOptions {
    pub borderless: bool,
    pub software_gl: bool,
    pub zink: bool,
    pub vulkan_drivers: Vec<PathBuf>,
}

impl HostOptions {
    pub fn read() -> Self {
        #[cfg(target_os = "linux")]
        return {
            let driver_paths: Vec<PathBuf> = std::env::var_os("LIBGL_DRIVERS_PATH")
                .map(|paths| std::env::split_paths(&paths).collect())
                .unwrap_or_else(|| {
                    let arch = if cfg!(target_arch = "x86") {
                        "i386"
                    } else {
                        std::env::consts::ARCH
                    };

                    [
                        PathBuf::from("/usr/lib/dri"),
                        PathBuf::from("/usr/lib64/dri"),
                        PathBuf::from(format!("/usr/lib/{arch}-linux-gnu/dri")),
                        PathBuf::from("/usr/local/lib/dri"),
                        PathBuf::from("/run/opengl-driver/lib/dri"),
                    ]
                    .into()
                });
            let vulkan_drivers = linux_vulkan_drivers();

            Self {
                borderless: x11::WindowManager::connect().is_ok(),
                software_gl: driver_paths
                    .iter()
                    .any(|path| path.join("swrast_dri.so").is_file()),
                zink: driver_paths
                    .iter()
                    .any(|path| path.join("zink_dri.so").is_file())
                    && !vulkan_drivers.is_empty(),
                vulkan_drivers,
            }
        };

        #[cfg(not(target_os = "linux"))]
        Self {
            borderless: cfg!(windows),
            ..Self::default()
        }
    }

    pub(super) fn apply_opengl(
        &self,
        command: &mut Command,
        renderer: OpenGlRenderer,
        warnings: &mut Vec<String>,
    ) -> &'static str {
        if renderer == OpenGlRenderer::Zink {
            if self.zink {
                command
                    .env("__GLX_VENDOR_LIBRARY_NAME", "mesa")
                    .env("MESA_LOADER_DRIVER_OVERRIDE", "zink")
                    .env("GALLIUM_DRIVER", "zink")
                    .env_remove("LIBGL_ALWAYS_SOFTWARE");

                if std::env::var_os("DISPLAY").is_some()
                    && std::env::var_os("LIBGL_KOPPER_DRI2").is_none()
                {
                    command.env("LIBGL_KOPPER_DRI2", "1");
                }

                return "Mesa Zink";
            }

            warnings
                .push(tr!("当前宿主没有检测到 Mesa Zink 与 Vulkan 驱动，已回退到 OpenGL。").into());
        }

        if renderer == OpenGlRenderer::LlvmPipe {
            if self.software_gl {
                command
                    .env("__GLX_VENDOR_LIBRARY_NAME", "mesa")
                    .env_remove("MESA_LOADER_DRIVER_OVERRIDE")
                    .env("LIBGL_ALWAYS_SOFTWARE", "1")
                    .env("GALLIUM_DRIVER", "llvmpipe");
                return "Mesa llvmpipe";
            }

            warnings.push(tr!("Mesa 软件渲染器已不可用，本次使用系统 OpenGL。").into());
        }

        tr!("系统 OpenGL")
    }
}

#[cfg(target_os = "linux")]
fn linux_vulkan_drivers() -> Vec<PathBuf> {
    let env_paths = |name: &str| -> Option<Vec<PathBuf>> {
        std::env::var_os(name).map(|paths| {
            std::env::split_paths(&paths)
                .filter(|path| !path.as_os_str().is_empty())
                .collect()
        })
    };
    let override_paths = env_paths("VK_DRIVER_FILES").or_else(|| env_paths("VK_ICD_FILENAMES"));
    let search = override_paths.unwrap_or_else(|| {
        let mut paths = env_paths("VK_ADD_DRIVER_FILES").unwrap_or_default();
        let directories = dirs::config_dir()
            .into_iter()
            .chain(env_paths("XDG_CONFIG_DIRS").unwrap_or_else(|| vec![PathBuf::from("/etc/xdg")]))
            .chain([PathBuf::from("/usr/local/etc"), PathBuf::from("/etc")])
            .chain(dirs::data_dir())
            .chain(env_paths("XDG_DATA_DIRS").unwrap_or_else(|| {
                vec![
                    PathBuf::from("/usr/local/share"),
                    PathBuf::from("/usr/share"),
                ]
            }));
        paths.extend(
            directories
                .filter(|path| path.is_absolute())
                .map(|path| path.join("vulkan/icd.d")),
        );
        paths
    });

    let mut drivers = Vec::new();

    let mut add = |path: PathBuf| {
        if path.extension().is_some_and(|ext| ext == "json") && path.is_file() {
            let path = if path.is_absolute() {
                path
            } else {
                let Ok(directory) = std::env::current_dir() else {
                    return;
                };

                directory.join(path)
            };

            if !drivers.contains(&path) {
                drivers.push(path);
            }
        }
    };

    for path in search {
        if path.is_dir() {
            for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                add(entry.path());
            }
        } else {
            add(path);
        }
    }

    drivers.sort();
    drivers
}

pub(super) fn configure_priority(command: &mut Command, priority: Priority) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const PRIORITY_NORMAL: u32 = 0x20;
        const PRIORITY_BELOW_NORMAL: u32 = 0x4000;
        const PRIORITY_ABOVE_NORMAL: u32 = 0x8000;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let class = match priority {
            Priority::BelowNormal => PRIORITY_BELOW_NORMAL,
            Priority::Normal => PRIORITY_NORMAL,
            Priority::AboveNormal => PRIORITY_ABOVE_NORMAL,
        };
        command.creation_flags(CREATE_NO_WINDOW | class);
    }
    #[cfg(not(windows))]
    let _ = (command, priority);
}

pub(super) fn apply_child_priority(child: &Child, priority: Priority) -> Option<String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let nice = match priority {
            Priority::BelowNormal => 5,
            Priority::Normal => 0,
            Priority::AboveNormal => -5,
        };

        // setpriority targets only the game process launched by this app.
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, child.id() as _, nice) } != 0 {
            return Some(tr_format!(
                "系统无法应用进程优先级 nice {nice}，游戏使用继承的优先级。{}",
                std::io::Error::last_os_error(),
                nice = nice
            ));
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let _ = (child, priority);
    None
}

pub(super) fn apply_borderless(child: &mut Child) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(25);
    #[cfg(target_os = "linux")]
    let backend = x11::WindowManager::connect()?;

    loop {
        if child.try_wait()?.is_some() {
            return Ok(());
        }

        #[cfg(target_os = "linux")]
        if backend.fullscreen(child.id())? {
            return Ok(());
        }

        #[cfg(windows)]
        if windows_window::fullscreen(child.id())? {
            return Ok(());
        }

        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        anyhow::bail!("当前宿主无法设置全屏窗口");
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            ensure!(
                Instant::now() < deadline,
                "未找到游戏窗口，无法应用全屏窗口模式"
            );
            std::thread::sleep(Duration::from_millis(125));
        }
    }
}

pub(super) struct FullscreenOption {
    game: PathBuf,
    previous: Option<String>,
    applied: &'static str,
}

impl FullscreenOption {
    pub(super) fn apply(game: &Path, mode: WindowMode) -> Result<Option<Self>> {
        let applied = match mode {
            WindowMode::FollowGame => return Ok(None),
            WindowMode::Borderless => "false",
            WindowMode::Exclusive => "true",
        };
        let options = super::options::GameOptionsFile::open(game)?;
        let previous = options.value("fullscreen").map(str::to_owned);

        if previous.as_deref() == Some(applied) {
            return Ok(None);
        }

        options
            .set("fullscreen", Some(applied))
            .context(tr!("设置游戏全屏选项"))?;

        Ok(Some(Self {
            game: game.to_owned(),
            previous,
            applied,
        }))
    }

    pub(super) fn restore(self) -> Result<()> {
        let options = super::options::GameOptionsFile::open(&self.game)?;
        if options.value("fullscreen") == Some(self.applied) {
            options
                .set("fullscreen", self.previous.as_deref())
                .context(tr!("恢复游戏全屏选项"))?;
        }

        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use anyhow::{Context as _, Result, ensure};
    use x11rb::{
        connection::Connection,
        protocol::xproto::{
            Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ConnectionExt as _, EventMask,
            Window,
        },
        rust_connection::RustConnection,
    };

    pub(super) struct WindowManager {
        connection: RustConnection,
        root: Window,
        clients: Atom,
        pid: Atom,
        state: Atom,
        fullscreen: Atom,
    }

    impl WindowManager {
        pub(super) fn connect() -> Result<Self> {
            let (connection, screen) = x11rb::connect(None).context("连接 X11 窗口系统")?;
            let root = connection.setup().roots[screen].root;
            let atom = |name: &[u8]| -> Result<Atom> {
                Ok(connection.intern_atom(false, name)?.reply()?.atom)
            };
            let supported = atom(b"_NET_SUPPORTED")?;
            let clients = atom(b"_NET_CLIENT_LIST")?;
            let pid = atom(b"_NET_WM_PID")?;
            let state = atom(b"_NET_WM_STATE")?;
            let fullscreen = atom(b"_NET_WM_STATE_FULLSCREEN")?;
            let properties = connection
                .get_property(false, root, supported, AtomEnum::ATOM, 0, 4096)?
                .reply()?;

            ensure!(
                properties
                    .value32()
                    .is_some_and(|mut properties| properties.any(|value| value == fullscreen)),
                "当前 X11 窗口管理器没有全屏窗口能力"
            );

            Ok(Self {
                connection,
                root,
                clients,
                pid,
                state,
                fullscreen,
            })
        }

        pub(super) fn fullscreen(&self, game_pid: u32) -> Result<bool> {
            let reply = self
                .connection
                .get_property(false, self.root, self.clients, AtomEnum::WINDOW, 0, 4096)?
                .reply()?;

            for window in reply.value32().into_iter().flatten() {
                let pid = self
                    .connection
                    .get_property(false, window, self.pid, AtomEnum::CARDINAL, 0, 1)?
                    .reply();

                if pid.ok().and_then(|pid| pid.value32()?.next()) == Some(game_pid) {
                    let event = ClientMessageEvent::new(
                        32,
                        window,
                        self.state,
                        ClientMessageData::from([1, self.fullscreen, 0, 1, 0]),
                    );
                    self.connection
                        .send_event(
                            false,
                            self.root,
                            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                            event,
                        )?
                        .check()?;
                    return Ok(true);
                }
            }

            Ok(false)
        }
    }
}

#[cfg(windows)]
pub(super) fn close_window(pid: u32) -> std::io::Result<()> {
    windows_window::request_close(pid)
}

#[cfg(windows)]
mod windows_window {
    use anyhow::Result;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_STYLE, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongW, SetWindowPos,
            WS_OVERLAPPEDWINDOW,
        },
    };
    use windows_sys::core::BOOL;

    struct Search {
        pid: u32,
        window: HWND,
    }

    unsafe extern "system" fn find_window(window: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data as *mut Search) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, &mut pid) };

        if pid == search.pid && unsafe { IsWindowVisible(window) } != 0 {
            search.window = window;
            return 0;
        }

        1
    }

    fn find(pid: u32) -> HWND {
        let mut search = Search {
            pid,
            window: std::ptr::null_mut(),
        };
        unsafe { EnumWindows(Some(find_window), &mut search as *mut Search as LPARAM) };
        search.window
    }

    pub(super) fn request_close(pid: u32) -> std::io::Result<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let window = find(pid);
        if window.is_null() {
            return Err(std::io::ErrorKind::NotFound.into());
        }

        if unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } == 0 {
            return Err(std::io::Error::last_os_error());
        }

        Ok(())
    }

    pub(super) fn fullscreen(pid: u32) -> Result<bool> {
        let window = find(pid);
        if window.is_null() {
            return Ok(false);
        }

        let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..unsafe { std::mem::zeroed() }
        };

        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }

        let style = unsafe { GetWindowLongW(window, GWL_STYLE) } as u32 & !WS_OVERLAPPEDWINDOW;
        unsafe { SetWindowLongW(window, GWL_STYLE, style as i32) };
        let rect = info.rcMonitor;
        if unsafe {
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }

        Ok(true)
    }
}

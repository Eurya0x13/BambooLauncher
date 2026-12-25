//! Apply the saved window policy only after the game is ready and the launch record is durable.
use super::*;
use serde::{Deserialize, Serialize};

#[cfg(any(target_os = "linux", windows))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::desktop) enum Action {
    #[default]
    Keep,
    Minimize,
    Hide,
    Exit,
}

impl Action {
    pub(in crate::desktop) fn supported(self, window: &Window) -> Self {
        if self == Self::Hide && !can_hide(window) {
            Self::Minimize
        } else {
            self
        }
    }
}

#[cfg(target_os = "linux")]
fn xid(window: &Window) -> Option<u32> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        RawWindowHandle::Xlib(h) => h.window.try_into().ok(),
        _ => None,
    }
}

fn can_hide(_window: &Window) -> bool {
    #[cfg(target_os = "linux")]
    {
        xid(_window).is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(any(windows, target_os = "macos"))
    }
}

#[cfg(target_os = "linux")]
fn visibility(window: &Window, show: bool, _: &mut Context<AppShell>) -> anyhow::Result<()> {
    use x11rb::protocol::xproto::ConnectionExt as _;
    let id = xid(window).ok_or_else(|| anyhow::anyhow!("X11 window unavailable"))?;
    let (connection, _) = x11rb::connect(None)?;

    if show {
        connection.map_window(id)?.check()?;
    } else {
        connection.unmap_window(id)?.check()?;
    }

    Ok(())
}

#[cfg(windows)]
fn visibility(window: &Window, show: bool, _: &mut Context<AppShell>) -> anyhow::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_RESTORE, ShowWindow};

    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)?.as_raw() else {
        anyhow::bail!("Win32 window unavailable");
    };

    // The GPUI window owns this handle. Both calls run on its UI thread.
    unsafe {
        ShowWindow(
            handle.hwnd.get() as _,
            if show { SW_RESTORE } else { SW_HIDE },
        );
    }

    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn visibility(_window: &Window, show: bool, cx: &mut Context<AppShell>) -> anyhow::Result<()> {
    if show {
        cx.activate(true);
    } else {
        cx.hide();
    }

    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    Room,
    Download,
    OtherGame,
    Maintenance,
    Safe,
    Backup,
}
impl Block {
    fn label(self) -> &'static str {
        match self {
            Self::Room => tr!("正在联机，退出会中断房间转发。启动器将保持打开。"),
            Self::Download => tr!("尚有下载任务，退出会中断下载。启动器将保持打开。"),
            Self::OtherGame => tr!("还有其他游戏进程，启动器将保持打开。"),
            Self::Maintenance => tr!("实例维护尚未完成，启动器将保持打开。"),
            Self::Safe => tr!("安全启动需要在退出后处理独立目录，启动器将保持打开。"),
            Self::Backup => tr!("已开启退出后自动备份，启动器将保持打开。"),
        }
    }
}

fn exit_blocker(
    room: bool,
    downloads: bool,
    others: bool,
    maintenance: bool,
    safe: bool,
    backup: bool,
) -> Option<Block> {
    [
        (room, Block::Room),
        (downloads, Block::Download),
        (others, Block::OtherGame),
        (maintenance, Block::Maintenance),
        (safe, Block::Safe),
        (backup, Block::Backup),
    ]
    .into_iter()
    .find_map(|(blocked, reason)| blocked.then_some(reason))
}

impl AppShell {
    pub(super) fn game_ready_window(
        &mut self,
        id: ItemId,
        record: uuid::Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.game_launch.sessions.get(&id).filter(|s| {
            s.record_id == record
                && s.state == LaunchState::Running
                && s.process
                    .as_ref()
                    .and_then(LaunchControl::process_id)
                    .is_some()
        }) else {
            return;
        };

        let (mode, restore) = self.appearance.launch_behavior();

        match mode.supported(window) {
            Action::Keep => {}
            Action::Exit => {
                if session
                    .process
                    .as_ref()
                    .is_some_and(LaunchControl::has_exit_command)
                {
                    self.notify_warning(tr!("已设置退出后命令，启动器将保持打开。"), cx);
                    return;
                }

                let automatic = session.directory.join("world-backups/automatic.json");
                let backup = match std::fs::read_to_string(automatic) {
                    Ok(s) => s.trim() != "0",
                    Err(e) => e.kind() != std::io::ErrorKind::NotFound,
                };
                let blocked = exit_blocker(
                    self.forwarding_room(),
                    self.downloads.iter().any(|d| d.in_progress()),
                    self.game_launch
                        .sessions
                        .iter()
                        .any(|(other, s)| *other != id && s.state.is_active()),
                    !self.repairing.is_empty()
                        || !self.detail.saving.is_empty()
                        || self.instance_export.is_some(),
                    session.overrides.exclusions.is_some(),
                    backup,
                );

                if let Some(reason) = blocked {
                    self.notify_warning(reason.label(), cx);
                } else {
                    cx.quit();
                }
            }
            Action::Minimize => {
                if restore && self.game_launch.restore.is_none() {
                    self.game_launch.restore = Some(Action::Minimize);
                }

                window.minimize_window();
            }
            Action::Hide => match visibility(window, false, cx) {
                Ok(()) => self.game_launch.restore = Some(Action::Hide),
                Err(e) => self.notify_warning(tr_format!("隐藏启动器失败 - {}", e), cx),
            },
        }
    }

    pub(super) fn restore_after_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .game_launch
            .sessions
            .values()
            .any(|s| s.state.is_active())
        {
            return;
        }

        if self.game_launch.restore.is_some() {
            self.reveal_launcher(window, cx);
        }
    }

    pub(in crate::desktop) fn reveal_launcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.game_launch.restore.take() == Some(Action::Hide)
            && let Err(error) = visibility(window, true, cx)
        {
            self.notify_warning(tr_format!("恢复启动器窗口失败 - {}", error), cx);
        }

        window.activate_window();
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/window_behavior.rs"]
mod tests;

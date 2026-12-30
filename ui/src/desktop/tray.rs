//! Native menus own only a snapshot. Instance names are for display only,
//! actions resolve the original item again on the GPUI thread.
use super::{AppShell, app_shell::Route, instances::DetailTab, model::ItemId};
use crate::design_system::StatusTone;
use async_channel::{Receiver, Sender};
use gpui_kit::{Context, Window};
use std::time::Duration;

mod icon;
#[cfg(target_os = "linux")]
#[path = "tray/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "tray/windows.rs"]
mod platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Show,
    Start(ItemId),
    Logs(ItemId),
    Download(ItemId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    label: String,
    action: Action,
    enabled: bool,
}

impl Entry {
    fn new(label: String, action: Action) -> Self {
        let mut text: String = label.chars().filter(|c| !c.is_control()).take(80).collect();
        if text.len() < label.len() {
            text.push('…');
        }

        Self {
            label: text,
            action,
            enabled: true,
        }
    }
}

type Menu = Vec<Entry>;

impl AppShell {
    fn tray_menu(&self) -> Menu {
        let mut menu = vec![Entry::new(tr!("显示启动器").into(), Action::Show)];
        let mut installed = self.library.instances.iter().filter(|i| {
            i.directory.is_some() && self.library.local_game_versions.contains(&i.version)
        });
        let current = installed
            .clone()
            .find(|i| Some(i.id) == self.library.home)
            .or_else(|| installed.next());

        if let Some(i) = current {
            let mut item = Entry::new(
                format!("{} - {}", tr!("启动游戏"), i.name),
                Action::Start(i.id),
            );
            item.enabled = !self.launch_blocked(i.id);
            menu.push(item);
        }

        if self.game_launch.is_active() {
            for i in &self.library.instances {
                if let Some((state, StatusTone::Active)) = self.game_launch.status(i.id) {
                    menu.push(Entry::new(
                        format!("{state} - {}", i.name),
                        Action::Logs(i.id),
                    ));
                }
            }
        }

        for job in &self.downloads {
            let (title, status) = job.task_summary();
            let percent = job
                .fraction()
                .map_or(String::new(), |n| format!(" {:.0}%", n * 100.));
            menu.push(Entry::new(
                format!("{status}{percent} - {title}"),
                Action::Download(job.id),
            ));
        }

        menu
    }

    fn tray_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_launcher(window, cx);

        if self.overlay.is_some() || self.icon_picker.is_some() || self.installing_launcher() {
            return;
        }

        // Do not act on a stale menu after a selection change or task completion.
        if !self
            .tray_menu()
            .iter()
            .any(|item| item.action == action && item.enabled)
        {
            return;
        }

        match action {
            Action::Show => {}
            Action::Start(id) => self.launch_from(id, Route::Home, None, window, cx),
            Action::Logs(id) => self.show_detail(id, Route::Home, DetailTab::Logs, window, cx),
            Action::Download(id) => self.open_download(id, window, cx),
        }
    }

    pub(crate) fn start_tray(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (send, actions) = async_channel::bounded(8);
        let (menus, updates) = async_channel::bounded(1);
        let mut previous = self.tray_menu();
        let first = previous.clone();

        if let Err(error) = std::thread::Builder::new()
            .name("bamboo-tray".into())
            .spawn(move || platform::run(first, updates, send))
        {
            log::warn!("Native tray unavailable: {error}");
            return;
        }

        // Coalesce UI notifications. An idle window has no recurring timer.
        let (wake, dirty) = async_channel::bounded(1);
        let transfers = wake.clone();
        cx.observe(&self.monitor, move |_, _, _| {
            let _ = transfers.try_send(());
        })
        .detach();
        cx.observe_self(move |_, _| {
            let _ = wake.try_send(());
        })
        .detach();
        cx.on_app_quit({
            let menus = menus.clone();

            move |_, _| {
                menus.close();
                #[cfg(windows)]
                platform::shutdown();
                std::future::ready(())
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            while dirty.recv().await.is_ok() && !menus.is_closed() {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let _ = dirty.try_recv();
                let Ok(next) = view.read_with(cx, |view, _| view.tray_menu()) else {
                    break;
                };

                if next != previous {
                    previous = next.clone();

                    if menus.force_send(next).is_err() {
                        break;
                    }
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(action) = actions.recv().await {
                if view
                    .update_in(cx, |view, window, cx| view.tray_action(action, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/tray.rs"]
mod tests;

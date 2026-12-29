mod monitor;
mod persistence;
mod tasks;
mod worker;

use std::time::Instant;

pub(super) use bamboo_ui_downloads::Download;
use bamboo_ui_downloads::{Action, DownloadKind, DownloadPage, DownloadState};
use bamboo_ui_widgets::Dispatch;
use gpui_kit::{ClipboardItem, Context, Window};
pub(super) use monitor::DownloadMonitor;

use crate::{
    design_system::{Button, ButtonVariant, StatusTone},
    minecraft::world,
};

use super::{
    app_shell::{AppShell, Route},
    model::{Instance, ItemId},
    page_scaffold::PageScaffold,
    store,
};

impl AppShell {
    pub(super) fn sync_shared_content(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.library.sync_shared_content(id)
            && let Route::Detail(active) = self.route
            && self
                .library
                .instance(active)
                .and_then(Instance::content_directory)
                == Some(path.as_path())
        {
            self.sync_content_worlds(active, window, cx);
            self.prune_mod_selection(cx);
        }

        cx.notify();
    }

    pub(super) fn instance_busy(&self, id: ItemId) -> bool {
        self.instance_occupied(id, true)
    }

    /// Health reads can run alongside a game. Wait for pending edits and installers.
    pub(super) fn inspection_blocked(&self, id: ItemId) -> bool {
        self.instance_occupied(id, false)
    }

    fn instance_occupied(&self, id: ItemId, include_game: bool) -> bool {
        let directory = self
            .library
            .instance(id)
            .and_then(Instance::content_directory);

        if self.detail.saving.contains_key(&id)
            || directory.is_some_and(|dir| self.repairing.contains(dir))
            || (include_game && self.game_launch.uses(id, directory))
        {
            return true;
        }

        self.downloads.iter().any(|job| {
            matches!(job.state, DownloadState::Running { .. })
                && (job.id == id
                    || directory.is_some_and(|path| {
                        self.library
                            .instance(job.id)
                            .and_then(Instance::content_directory)
                            == Some(path)
                    }))
        })
    }

    pub(super) fn forget_failed_download(&mut self, id: ItemId) {
        if let Some(index) = self
            .downloads
            .iter()
            .position(|job| job.id == id && matches!(job.state, DownloadState::Failed(_)))
        {
            self.downloads.remove(index).finish();
        }
    }

    pub(super) fn instance_install_state(&self, id: ItemId) -> Option<(&'static str, StatusTone)> {
        let job = self.downloads.iter().find(|job| job.id == id)?;
        Some((job.stage(), job.tone()))
    }

    pub(super) fn instance_download_button(
        &self,
        id: ItemId,
        cx: &Context<Self>,
    ) -> Option<Button> {
        let job = self.downloads.iter().find(|job| job.id == id)?;

        Some(
            Button::new(
                "view-instance-progress",
                if matches!(job.state, DownloadState::Failed(_)) {
                    tr!("查看错误")
                } else {
                    tr!("查看进度")
                },
            )
            .footer_action()
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(move |view, _, window, cx| view.open_download(id, window, cx))),
        )
    }

    fn start_download(
        &mut self,
        id: ItemId,
        title: String,
        kind: DownloadKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forget_failed_download(id);
        let source = self.game_settings.saved.download_source;
        let draft = matches!(kind, DownloadKind::Instance { .. });
        let prepared = persistence::Ticket::create().and_then(|ticket| {
            let target = if draft {
                persistence::Target::Draft(store::Record::new(
                    self.library.instance(id).expect("instance draft"),
                ))
            } else if kind.needs_existing_instance() {
                let directory = self
                    .library
                    .instance(id)
                    .and_then(|instance| instance.directory.clone())
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例目录不存在")))?;
                persistence::Target::Instance(directory)
            } else {
                persistence::Target::Independent
            };

            let mut download = Download {
                id,
                title,
                progress: kind.initial_progress(),
                kind,
                state: DownloadState::Failed(String::new()),
                source,
                pause_changed_at: None,
                rate: Default::default(),
                ticket,
                target,
            };
            download.save(persistence::State::Running)?;
            download
                .kind
                .with_imports(world::WorldSource::retain_for_download);
            download.start(false);

            Ok(download)
        });

        match prepared {
            Ok(download) => self.downloads.push(download),
            Err(error) => {
                if draft {
                    self.library.instances.retain(|instance| instance.id != id);
                    self.instance_list
                        .refresh(&self.library.instances, window, cx);
                }

                cx.notify();
                self.notify_error(format!("{error:#}"), cx);
                return;
            }
        }

        self.open_download(id, window, cx);
        self.watch_download(window, cx);
    }

    #[cfg(target_os = "android")]
    fn publish_downloads(&self, cx: &mut Context<Self>) {
        let (mut active, mut paused_count) = (0, 0);
        for task in &self.downloads {
            if let DownloadState::Running {
                paused, cancelling, ..
            } = task.state
            {
                if paused && !cancelling {
                    paused_count += 1;
                } else {
                    active += 1;
                }
            }
        }

        crate::android::downloads(cx, active, paused_count);
    }

    #[cfg(target_os = "android")]
    fn notification_action(&mut self, cx: &mut Context<Self>) {
        let Some(next) = crate::android::take_download_action() else {
            return;
        };

        let ids: Vec<_> = self
            .downloads
            .iter()
            .filter_map(|task| match task.state {
                DownloadState::Running {
                    paused,
                    cancelling: false,
                    ..
                } if paused != next => Some(task.id),
                _ => None,
            })
            .collect();

        for id in ids {
            self.toggle_download_pause(id, cx);
        }

        self.publish_downloads(cx);
    }

    pub(super) fn retry_download(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            self.notify_warning(tr!("实例正在使用，请稍后重试下载。"), cx);
            return;
        }

        let Some(download) = self.downloads.iter_mut().find(|job| job.id == id) else {
            return;
        };

        if matches!(download.state, DownloadState::Failed(_)) {
            let previous = download.source;
            download.source = self.game_settings.saved.download_source;

            if let Err(error) = download.save(persistence::State::Running) {
                download.source = previous;
                self.notify_error(format!("{error:#}"), cx);
                return;
            }

            download.progress = download.kind.initial_progress();
            download.pause_changed_at = None;
            download.start(false);
            self.watch_download(window, cx);
            cx.notify();
        }
    }

    fn toggle_download_pause(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if let Some(download) = self.downloads.iter_mut().find(|job| job.id == id) {
            let next = match &download.state {
                DownloadState::Running {
                    paused,
                    cancelling: false,
                    ..
                } => !paused,
                _ => return,
            };

            if let Err(error) = download.save(if next {
                persistence::State::Paused
            } else {
                persistence::State::Running
            }) {
                self.notify_error(format!("{error:#}"), cx);
                return;
            }

            if let DownloadState::Running {
                job,
                paused,
                cancelling: false,
            } = &mut download.state
            {
                *paused = next;
                job.set_paused(next);
                download.pause_changed_at = Some(Instant::now());
                #[cfg(target_os = "android")]
                self.publish_downloads(cx);
                cx.notify();
            }
        }
    }

    fn cancel_download(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.downloads.iter().position(|job| job.id == id) else {
            return;
        };

        if let Err(error) = self.downloads[index].save(persistence::State::Cancelled) {
            self.notify_error(format!("{error:#}"), cx);
            return;
        }

        match &mut self.downloads[index].state {
            DownloadState::Running {
                job, cancelling, ..
            } => {
                *cancelling = true;
                job.cancel();
                cx.notify();
            }
            DownloadState::Failed(_) => self.discard_download(index, window, cx),
        }
    }

    fn discard_download(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let download = self.downloads.remove(index);
        let id = download.id;
        let creates_instance = matches!(download.kind, DownloadKind::Instance { .. });

        if creates_instance {
            self.library.instances.retain(|instance| instance.id != id);
            self.detail.settings.remove(&id);
            self.instance_list
                .refresh(&self.library.instances, window, cx);
        }

        if self.route == Route::Download(id)
            || (creates_instance && self.route == Route::Detail(id))
        {
            self.leave_download(window, cx);
        } else if self.route == Route::Resources {
            self.sync_resources(window, cx);
        }

        let message = if download.kind.is_java_extract() {
            tr!("已取消解包")
        } else {
            tr!("已取消下载")
        };

        download.finish();
        cx.notify();
        self.notify_message(message, cx);
    }

    pub(super) fn open_download(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route == Route::Create {
            self.download_origin = self.create_origin;
        } else if !matches!(self.route, Route::Download(_)) {
            self.download_origin = self.route;
        }

        self.navigate(Route::Download(id), window, cx);
    }

    fn download_parent(&self) -> Route {
        match self.download_origin {
            Route::Detail(id) if self.library.instance(id).is_none() => Route::Instances,
            origin => origin,
        }
    }

    pub(super) fn leave_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self.download_parent();
        self.navigate_back(origin, window, cx);

        if origin == Route::Resources {
            self.sync_resources(window, cx);
        }
    }

    fn download_view(&self, cx: &Context<Self>) -> DownloadPage<'_> {
        DownloadPage {
            downloads: &self.downloads,
            library: &self.library,
            parent: self.download_parent(),
            surface: self.appearance.workspace_surface(cx),
            surface_opacity: self.appearance.workspace_surface_opacity(),
            actions: Dispatch::new(cx, |view, action, window, cx| match action {
                Action::Open(id) => view.open_download(id, window, cx),
                Action::Back => view.leave_download(window, cx),
                Action::Cancel(id) => view.cancel_download(id, window, cx),
                Action::Toggle(id) => view.toggle_download_pause(id, cx),
                Action::Retry(id) => view.retry_download(id, window, cx),
                Action::CopyError(details) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(details));
                    view.notify_success(tr!("已复制错误详情"), cx);
                }
            }),
        }
    }

    pub(super) fn download_page(
        &self,
        id: ItemId,
        layout: bamboo_ui_home::layout::Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let world = self.library.instance(id).map_or_else(
            || bamboo_ui_home::terrain::World::for_instance(None, None),
            super::home::landscape,
        );
        let island = super::create::installation_island(world, cx);
        let area = gpui_kit::size(
            layout.width / layout.scale,
            (layout.height - layout.header) / layout.scale,
        );

        self.download_view(cx)
            .download_page(id, area, island, window, cx)
    }
}

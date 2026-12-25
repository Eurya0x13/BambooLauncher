mod persistence;

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) use bamboo_ui_downloads::Download;
use bamboo_ui_downloads::{Action, DownloadKind, DownloadPage, DownloadState};
use bamboo_ui_widgets::Dispatch;
use gpui_kit::{ClipboardItem, Context, Image, ImageFormat, Window};

use crate::{
    design_system::{Button, ButtonVariant, StatusTone},
    minecraft::{
        self, InstallResult, LoaderSelection, Version, curseforge, migration, modrinth, world,
    },
};

use super::{
    app_shell::{AppShell, Route},
    catalog::{Loader, ResourceKind},
    create::version_kind,
    instances::DetailTab,
    model::{InstalledAsset, InstalledMod, InstalledPack, Instance, ItemId, WorldSave},
    page_scaffold::PageScaffold,
    store,
};

impl AppShell {
    pub(super) fn start_local_pack(
        &mut self,
        request: migration::LocalPack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.library.allocate_id();
        self.start_download(
            id,
            request.title.clone(),
            DownloadKind::LocalPack(request),
            window,
            cx,
        );
    }

    pub(super) fn start_migration(
        &mut self,
        name: String,
        profile: migration::Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.library.allocate_id();
        self.start_download(id, name, DownloadKind::Migration(profile), window, cx);
    }

    pub(super) fn start_local_mods(
        &mut self,
        id: ItemId,
        request: migration::LocalMods,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_download(
            id,
            tr!("导入本地模组").to_owned(),
            DownloadKind::LocalMods {
                request,
                origin: self.detail.origin,
            },
            window,
            cx,
        );
    }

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
        let directory = self
            .library
            .instance(id)
            .and_then(Instance::content_directory);

        if self.detail.saving.contains_key(&id)
            || directory.is_some_and(|dir| self.repairing.contains(dir))
            || self.game_launch.uses(id, directory)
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

    pub(super) fn download_feedback(
        &self,
        id: ItemId,
    ) -> Option<(String, StatusTone, Option<f32>)> {
        let job = self.downloads.iter().find(|job| job.id == id)?;
        let tone = job.tone();

        Some((
            job.feedback(),
            tone,
            job.fraction()
                .filter(|_| !matches!(tone, StatusTone::Danger)),
        ))
    }

    pub(super) fn install_instance(
        &mut self,
        mut instance: Instance,
        version: Version,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if instance.version != version.id {
            self.notify_warning(tr!("选择的版本和实例配置不一致"), cx);
            return;
        }

        let java = instance
            .options
            .resolve(&self.game_settings.saved.game)
            .java;
        let location = self.game_settings.saved.isolation.location(instance.loader);

        if let Err(error) = self.apply_storage_policy(&mut instance, location) {
            self.notify_error(
                tr_format!("无法确定实例目录 - {error:#}", error = error),
                cx,
            );
            return;
        }

        let loader = if instance.loader == Loader::Vanilla {
            None
        } else {
            let Some(build) = &instance.build else {
                self.notify_warning(tr!("请先选择加载器版本"), cx);
                return;
            };

            Some(LoaderSelection {
                loader: instance.loader,
                build: build.clone(),
                java: match java {
                    minecraft::settings::JavaChoice::Major(major) => Some(major),
                    _ => None,
                },
            })
        };

        let id = instance.id;
        let title = instance.name.clone();

        self.library.instances.insert(0, instance);
        self.instance_list
            .refresh(&self.library.instances, window, cx);
        self.start_download(
            id,
            title,
            DownloadKind::Instance {
                version,
                loader,
                #[cfg(not(target_os = "android"))]
                java,
            },
            window,
            cx,
        );
    }

    pub(super) fn install_loader_change(
        &mut self,
        id: ItemId,
        version: Version,
        mut loader: Option<LoaderSelection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(instance) = self.library.instance(id) else {
            return false;
        };

        if self.instance_busy(id) || instance.directory.is_none() || instance.version != version.id
        {
            return false;
        }

        let java = instance
            .options
            .resolve(&self.game_settings.saved.game)
            .java;

        if let Some(selection) = &mut loader
            && let minecraft::settings::JavaChoice::Major(major) = java
        {
            selection.java = Some(major);
        }

        self.start_download(
            id,
            instance.name.clone(),
            DownloadKind::LoaderChange {
                version,
                loader,
                origin: self.detail.origin,
                #[cfg(not(target_os = "android"))]
                java,
            },
            window,
            cx,
        );
        true
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn java_downloads(
        &self,
    ) -> impl Iterator<Item = (ItemId, &minecraft::java::Release, &'static str, StatusTone)> {
        self.downloads
            .iter()
            .filter_map(|download| match &download.kind {
                DownloadKind::Java(release) => {
                    let label = match download.tone() {
                        StatusTone::Active => tr!("安装中"),
                        _ => download.stage(),
                    };
                    Some((download.id, release, label, download.tone()))
                }
                _ => None,
            })
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn java_download(&self, release: &minecraft::java::Release) -> Option<ItemId> {
        self.java_downloads().find_map(|(id, queued, _, _)| {
            (queued.major == release.major
                && queued.distribution == release.distribution
                && queued.version == release.version)
                .then_some(id)
        })
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn install_java(
        &mut self,
        release: minecraft::java::Release,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.java_download(&release) {
            self.open_download(id, window, cx);
            return;
        }

        let id = self.library.allocate_id();
        self.start_download(id, release.label(), DownloadKind::Java(release), window, cx);
    }

    #[cfg(target_os = "android")]
    pub(super) fn android_java_download(
        &self,
        major: u8,
    ) -> Option<(ItemId, &'static str, StatusTone)> {
        let download = self.downloads.iter().find(
            |download| matches!(download.kind, DownloadKind::Java(queued) if queued == major),
        )?;

        let label = if matches!(download.tone(), StatusTone::Active) {
            tr!("正在解包 Java…")
        } else {
            download.stage()
        };

        Some((download.id, label, download.tone()))
    }

    #[cfg(target_os = "android")]
    pub(super) fn unpack_java(&mut self, major: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, _, _)) = self.android_java_download(major) {
            self.open_download(id, window, cx);
        } else {
            let id = self.library.allocate_id();
            self.start_download(
                id,
                tr_format!("内置 Java {major}", major = major),
                DownloadKind::Java(major),
                window,
                cx,
            );
        }
    }

    pub(super) fn install_mod(
        &mut self,
        id: ItemId,
        request: modrinth::InstallRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::Mod { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn pack_download(&self, version_id: &str) -> Option<ItemId> {
        self.downloads.iter().find_map(|job| match &job.kind {
            DownloadKind::Pack(request) if request.version.id == version_id => Some(job.id),
            _ => None,
        })
    }

    pub(super) fn update_mods(
        &mut self,
        id: ItemId,
        request: modrinth::ModUpdateRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            let count = request.inputs.iter().filter(|item| item.selected).count();
            self.start_download(
                id,
                tr_format!("{count} 个模组", count = count),
                DownloadKind::ModUpdates { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn install_content(
        &mut self,
        id: ItemId,
        request: modrinth::ContentRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::Content { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn import_world(
        &mut self,
        id: ItemId,
        request: world::WorldRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            let title = request.source.path().file_name().map_or_else(
                || tr!("世界存档").into(),
                |name| name.to_string_lossy().into_owned(),
            );
            self.start_download(
                id,
                title,
                DownloadKind::World { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn install_curseforge_resource(
        &mut self,
        id: ItemId,
        request: curseforge::ResourceRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::CurseForgeResource { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn install_pack(
        &mut self,
        request: modrinth::PackRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.pack_download(&request.version.id) {
            self.open_download(id, window, cx);
        } else {
            let id = self.library.allocate_id();
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::Pack(request),
                window,
                cx,
            );
        }
    }

    pub(super) fn start_pack_update(
        &mut self,
        id: ItemId,
        plan: Arc<modrinth::PackUpdatePlan>,
        choices: BTreeSet<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }

        let Some(instance) = self
            .library
            .instance(id)
            .filter(|item| item.shared_directory.is_none())
        else {
            return;
        };

        let Some(directory) = instance.directory.clone() else {
            return;
        };

        self.start_download(
            id,
            instance.name.clone(),
            DownloadKind::PackUpdate {
                plan,
                choices,
                directory,
                origin: self.detail.origin,
                #[cfg(not(target_os = "android"))]
                java: instance
                    .options
                    .resolve(&self.game_settings.saved.game)
                    .java,
            },
            window,
            cx,
        );

        if self.route == Route::Download(id) {
            self.download_origin = Route::Detail(id);
        }
    }

    pub(super) fn curseforge_pack_download(&self, id: u32) -> Option<ItemId> {
        self.downloads.iter().find_map(|job| match &job.kind {
            DownloadKind::CurseForgePack(request) if request.release.id == id => Some(job.id),
            _ => None,
        })
    }

    pub(super) fn install_curseforge_pack(
        &mut self,
        request: curseforge::PackRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.curseforge_pack_download(request.release.id) {
            self.open_download(id, window, cx);
        } else {
            let id = self.library.allocate_id();
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::CurseForgePack(request),
                window,
                cx,
            );
        }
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

                self.notify_error(format!("{error:#}"), cx);
                return;
            }
        }

        self.open_download(id, window, cx);
        self.watch_download(id, window, cx);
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

    fn watch_download(&self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        self.publish_downloads(cx);
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let active = view.update_in(cx, |view, window, cx| {
                    #[cfg(target_os = "android")]
                    view.notification_action(cx);
                    let running = view.poll_download(id, window, cx);
                    #[cfg(target_os = "android")]
                    if !running {
                        view.publish_downloads(cx);
                    }

                    running
                });

                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn poll_download(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.downloads.iter().position(|job| job.id == id) else {
            return false;
        };

        let download = &mut self.downloads[index];

        let DownloadState::Running {
            job,
            cancelling,
            paused,
        } = &download.state
        else {
            return false;
        };

        let progress = job.progress();

        let old_rate = download.rate.current();
        if *paused || *cancelling {
            download.rate = Default::default();
        } else {
            download.rate.observe(&progress, Instant::now());
        }

        if progress != download.progress || old_rate != download.rate.current() {
            download.progress = progress;
            cx.notify();
        }

        let Some(result) = job.result() else {
            return true;
        };

        download.progress = job.progress();

        if *cancelling
            && (!(download.kind.is_java_extract()
                || matches!(
                    download.kind,
                    DownloadKind::PackUpdate { .. } | DownloadKind::ModUpdates { .. }
                ))
                || result.is_err())
        {
            self.discard_download(index, window, cx);
            return false;
        }

        if download.kind.needs_existing_instance() && self.library.instance(id).is_none() {
            self.discard_download(index, window, cx);
            return false;
        }

        if let Err(error) =
            result.and_then(|installed| self.complete_download(id, installed, window, cx))
        {
            let message = match self.downloads[index].kind {
                DownloadKind::ModUpdates { .. } | DownloadKind::PackUpdate { .. } => {
                    tr!("更新失败，可在进度页查看原因或重试")
                }
                DownloadKind::Migration(_)
                | DownloadKind::LocalPack(_)
                | DownloadKind::LocalMods { .. } => {
                    tr!("导入失败，可在进度页查看原因或重试")
                }
                _ => tr!("安装失败，可在进度页重试"),
            };
            self.downloads[index].state = DownloadState::Failed(format!("{error:#}"));
            self.downloads[index].save_failure();
            self.notify_error(message, cx);
            return false;
        }

        let download = self.downloads.remove(index);
        let action = match &download.kind {
            #[cfg(target_os = "android")]
            DownloadKind::Java(_) => tr!("已解包"),
            DownloadKind::ModUpdates { .. } | DownloadKind::PackUpdate { .. } => tr!("已更新"),
            DownloadKind::LoaderChange { .. } => tr!("已更换加载器"),
            DownloadKind::World { .. }
            | DownloadKind::Migration(_)
            | DownloadKind::LocalPack(_)
            | DownloadKind::LocalMods { .. } => tr!("已导入"),
            DownloadKind::Content { request, .. }
                if request.kind == modrinth::ContentKind::DataPack && request.world.is_none() =>
            {
                tr!("已下载")
            }
            DownloadKind::CurseForgeResource { request, .. } => match &request.target {
                curseforge::ResourceTarget::World => tr!("已导入"),
                curseforge::ResourceTarget::Content {
                    kind: modrinth::ContentKind::DataPack,
                    world: None,
                    ..
                } => tr!("已下载"),
                _ => tr!("已安装"),
            },
            _ => tr!("已安装"),
        };

        if let Err(error) = download.ticket.finish() {
            log::warn!("Clear finished download: {error:#}");
        } else {
            download.kind.release_imports();
        }

        if self.route == Route::Download(id) {
            match download.kind {
                DownloadKind::Java(_) => {
                    self.settings_tab = super::settings::SettingsTab::Java;
                    self.navigate_back(Route::Settings, window, cx);
                }
                DownloadKind::Instance { .. }
                | DownloadKind::Migration(_)
                | DownloadKind::LocalPack(_)
                | DownloadKind::Pack(_)
                | DownloadKind::CurseForgePack(_) => {
                    self.reveal_created_instance(id, window, cx);
                    self.show_detail(id, Route::Instances, DetailTab::Overview, window, cx);
                }
                DownloadKind::LoaderChange { origin, .. }
                | DownloadKind::PackUpdate { origin, .. } => {
                    self.show_detail(id, origin, DetailTab::Overview, window, cx);
                }
                DownloadKind::Mod { origin, .. }
                | DownloadKind::ModUpdates { origin, .. }
                | DownloadKind::LocalMods { origin, .. } => {
                    self.show_detail(id, origin, DetailTab::Mods, window, cx);
                }
                DownloadKind::Content { request, origin } => {
                    self.reveal_installed_content(
                        id,
                        origin,
                        request.kind.into(),
                        request.world.as_deref(),
                        window,
                        cx,
                    );
                }
                DownloadKind::World { origin, .. } => {
                    self.reveal_installed_content(
                        id,
                        origin,
                        ResourceKind::World,
                        None,
                        window,
                        cx,
                    );
                }
                DownloadKind::CurseForgeResource { request, origin } => match request.target {
                    curseforge::ResourceTarget::Mod { .. } => {
                        self.show_detail(id, origin, DetailTab::Mods, window, cx)
                    }
                    curseforge::ResourceTarget::Content { kind, world, .. } => self
                        .reveal_installed_content(
                            id,
                            origin,
                            kind.into(),
                            world.as_deref(),
                            window,
                            cx,
                        ),
                    curseforge::ResourceTarget::World => self.reveal_installed_content(
                        id,
                        origin,
                        ResourceKind::World,
                        None,
                        window,
                        cx,
                    ),
                },
            }
        } else if self.route == Route::Resources {
            self.sync_resources(window, cx);
        }

        self.check_visible_mod_updates(id, cx);
        self.notify_success(format!("「{}」{action}", download.title), cx);
        false
    }

    fn reveal_installed_content(
        &mut self,
        id: ItemId,
        origin: Route,
        kind: ResourceKind,
        world: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let world = world.and_then(|folder| {
            self.library
                .instance(id)?
                .worlds
                .iter()
                .find(|world| world.record.folder == folder)
                .map(|world| world.id)
        });
        self.show_detail(id, origin, DetailTab::Content, window, cx);
        self.set_content_kind(kind, world, window, cx);
    }

    fn complete_download(
        &mut self,
        id: ItemId,
        result: InstallResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let destination = self
            .downloads
            .iter()
            .find(|download| download.id == id)
            .ok_or_else(|| anyhow::anyhow!(tr!("下载任务不存在")))?
            .ticket
            .destination()?;

        match result {
            InstallResult::Migration(staged) => {
                let download = self
                    .downloads
                    .iter()
                    .find(|download| download.id == id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("下载任务不存在")))?;

                let DownloadKind::Migration(profile) = &download.kind else {
                    unreachable!("migration result");
                };

                let mut instance = Instance::new(
                    id,
                    download.title.clone(),
                    staged.version.id.clone(),
                    profile
                        .loader
                        .as_ref()
                        .map_or(Loader::Vanilla, |loader| loader.loader),
                    profile.loader.as_ref().map(|loader| loader.build.clone()),
                );

                instance.home_scene = Some(self.draft_island().key());
                instance.version_kind = Some(version_kind(&staged.version));
                instance.java_requirement = staged.runtime.required_java;
                instance.launch_version = Some(staged.runtime.launch_version);
                instance.directory = Some(store::finish_migration(
                    &instance,
                    staged.directory,
                    &destination,
                )?);
                self.library
                    .local_game_versions
                    .insert(instance.version.clone());
                self.insert_transferred_instance(instance, window, cx);
            }
            InstallResult::Java => {
                if self.route != Route::Download(id) {
                    self.refresh_java(window, cx);
                }

                return Ok(());
            }
            InstallResult::Instance(version) => {
                if let Some(DownloadKind::LoaderChange { loader, .. }) = self
                    .downloads
                    .iter()
                    .find(|job| job.id == id)
                    .map(|job| &job.kind)
                {
                    let instance = self
                        .library
                        .instance_mut(id)
                        .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                    store::save_loader_change(instance, loader.as_ref(), &version)?;
                    instance.loader = loader
                        .as_ref()
                        .map_or(Loader::Vanilla, |selection| selection.loader);
                    instance.build = loader.as_ref().map(|selection| selection.build.clone());
                    instance.java_requirement = version.required_java;
                    instance.launch_version = Some(version.launch_version);
                    instance.mod_updates.invalidate();

                    if let Some(form) = self.detail.settings.get_mut(&id) {
                        form.game.set_java_requirement(
                            version.required_java,
                            &self.game_settings,
                            window,
                            cx,
                        );
                    }

                    self.instance_list
                        .refresh(&self.library.instances, window, cx);
                    return Ok(());
                }

                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                instance.directory = Some(store::save_new_instance(
                    instance,
                    &version,
                    None,
                    &destination,
                )?);
                instance.java_requirement = version.required_java;
                instance.launch_version = Some(version.launch_version);
                let installed_game = instance.version.clone();
                if let Some(form) = self.detail.settings.get_mut(&id) {
                    form.game.set_java_requirement(
                        version.required_java,
                        &self.game_settings,
                        window,
                        cx,
                    );
                }

                if !self.library.inherit_shared_content(id)
                    && store::reload_instance_contents(&mut self.library, id) != 0
                {
                    self.notify_warning(tr!("实例已创建，部分共享内容读取失败。"), cx);
                }

                if self.library.home.is_none() {
                    self.library.home = Some(id);
                }

                self.library.local_game_versions.insert(installed_game);
            }
            InstallResult::Mods(staged) => {
                let instance = self
                    .library
                    .instance(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                let installed: Vec<_> = store::install_mods(instance, staged)?
                    .into_iter()
                    .map(|record| InstalledMod {
                        id: self.library.allocate_id(),
                        record,
                        enabled: true,
                    })
                    .collect();
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;

                instance.mods.splice(0..0, installed);
                instance.mod_updates.invalidate();
            }
            InstallResult::ModUpdates(staged) => {
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;

                for change in staged.updates {
                    if let Some(item) = instance
                        .mods
                        .iter_mut()
                        .find(|item| item.record == change.before.record)
                    {
                        item.record = change.after;
                        item.enabled = change.before.enabled;
                    }
                }

                instance.mod_updates.invalidate();
                self.prune_mod_selection(cx);
            }
            InstallResult::Content(staged) => {
                let directory = self
                    .library
                    .instance(id)
                    .and_then(Instance::content_directory)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例目录不存在")))?;
                let record = store::install_content(directory, staged)?;
                let item = InstalledAsset {
                    id: self.library.allocate_id(),
                    record,
                };

                self.library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?
                    .assets
                    .insert(0, item);
            }
            InstallResult::World(staged) => {
                let directory = self
                    .library
                    .instance(id)
                    .and_then(Instance::content_directory)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例目录不存在")))?;
                let download = self
                    .downloads
                    .iter()
                    .find(|download| download.id == id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("下载任务不存在")))?;
                let (record, contents) = store::install_world(directory, staged, |folder| {
                    download.save(persistence::State::PublishingWorld(folder.to_owned()))
                })?;
                let world_id = self.library.allocate_id();
                let assets: Vec<_> = contents
                    .into_iter()
                    .map(|record| InstalledAsset {
                        id: self.library.allocate_id(),
                        record,
                    })
                    .collect();
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;

                instance.worlds.insert(
                    0,
                    WorldSave {
                        id: world_id,
                        record,
                    },
                );
                instance.assets.extend(assets);

                if self.route == Route::Detail(id) {
                    self.sync_content_worlds(id, window, cx);
                }
            }
            InstallResult::PackUpdated(staged) => {
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                instance.version_kind = Some(version_kind(&staged.game));
                instance.version = staged.game.id.clone();
                instance.loader = staged
                    .loader
                    .as_ref()
                    .map_or(Loader::Vanilla, |loader| loader.loader);
                instance.build = staged.loader.map(|loader| loader.build);
                instance.java_requirement = staged.runtime.required_java;
                instance.launch_version = Some(staged.runtime.launch_version);

                if let Some(pack) = &mut instance.pack {
                    pack.record = staged.pack;
                }

                self.library.local_game_versions.insert(staged.game.id);
                let failed = store::reload_instance_contents(&mut self.library, id);
                if failed != 0 {
                    self.notify_warning(tr!("部分实例内容读取失败。"), cx);
                }

                if let Some(form) = self.detail.settings.get_mut(&id) {
                    form.game.set_java_requirement(
                        staged.runtime.required_java,
                        &self.game_settings,
                        window,
                        cx,
                    );
                }

                self.instance_list
                    .refresh(&self.library.instances, window, cx);
            }
            InstallResult::Pack(staged) => {
                let mut instance = Instance::new(
                    id,
                    staged.pack.title.clone(),
                    staged.game.id.clone(),
                    staged
                        .loader
                        .as_ref()
                        .map_or(Loader::Vanilla, |loader| loader.loader),
                    staged.loader.map(|loader| loader.build),
                );
                instance.home_scene = Some(self.draft_island().key());
                instance.version_kind = Some(version_kind(&staged.game));
                instance.java_requirement = staged.runtime.required_java;
                instance.launch_version = Some(staged.runtime.launch_version.clone());
                instance.pack = Some(InstalledPack {
                    record: staged.pack,
                    icon: staged
                        .icon
                        .map(|bytes| Image::from_bytes(ImageFormat::Png, bytes).into()),
                });
                self.apply_storage_policy(&mut instance, staged.location)?;
                let worlds = store::installed_worlds(staged.directory.path())?;
                instance.assets = store::installed_content(staged.directory.path(), &worlds)?
                    .into_iter()
                    .map(|record| InstalledAsset {
                        id: self.library.allocate_id(),
                        record,
                    })
                    .collect();
                instance.worlds = worlds
                    .into_iter()
                    .map(|record| WorldSave {
                        id: self.library.allocate_id(),
                        record,
                    })
                    .collect();
                let game = staged.directory.path().join("game");
                instance.directory = Some(store::save_new_instance(
                    &instance,
                    &staged.runtime,
                    Some((&game, &staged.mods)),
                    &destination,
                )?);
                instance.mods = staged
                    .mods
                    .into_iter()
                    .map(|record| InstalledMod {
                        id: self.library.allocate_id(),
                        record,
                        enabled: true,
                    })
                    .collect();

                if instance.shared_directory.is_some()
                    || self.downloads.iter().any(|download| {
                        download.id == id && matches!(download.kind, DownloadKind::LocalPack(_))
                    })
                {
                    let failed = store::load_instance_contents(&mut instance, &mut self.library);
                    if failed != 0 {
                        self.notify_warning(tr!("部分实例内容读取失败。"), cx);
                    }
                }

                self.library
                    .local_game_versions
                    .insert(instance.version.clone());
                self.library.instances.insert(0, instance);

                if self.library.home.is_none() {
                    self.library.home = Some(id);
                }

                self.instance_list
                    .refresh(&self.library.instances, window, cx);
            }
        }

        self.sync_shared_content(id, window, cx);
        Ok(())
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
            download.progress = download.kind.initial_progress();
            download.pause_changed_at = None;
            let previous = download.source;
            download.source = self.game_settings.saved.download_source;

            if let Err(error) = download.save(persistence::State::Running) {
                download.source = previous;
                self.notify_error(format!("{error:#}"), cx);
                return;
            }

            download.start(false);
            self.watch_download(id, window, cx);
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

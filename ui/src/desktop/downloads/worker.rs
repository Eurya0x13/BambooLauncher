use bamboo_ui_downloads::{DownloadKind, DownloadState};
use gpui_kit::{Context, Image, ImageFormat, Window};

use crate::minecraft::{InstallResult, curseforge, modrinth};

use super::{
    super::{
        app_shell::{AppShell, Route},
        catalog::{Loader, ResourceKind},
        create::version_kind,
        instances::DetailTab,
        model::{InstalledAsset, InstalledMod, InstalledPack, Instance, ItemId, WorldSave},
        settings::SettingsTab,
        store,
    },
    persistence,
};

impl AppShell {
    pub(super) fn watch_download(&self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        self.publish_downloads(cx);
        self.monitor
            .update(cx, |monitor, cx| monitor.watch(window, cx));
    }

    pub(super) fn finish_download(
        &mut self,
        index: usize,
        result: anyhow::Result<InstallResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let download = &self.downloads[index];
        let id = download.id;
        let DownloadState::Running { cancelling, .. } = &download.state else {
            return;
        };

        cx.notify();
        if *cancelling
            && (!(download.kind.is_java_extract()
                || matches!(
                    download.kind,
                    DownloadKind::PackUpdate { .. } | DownloadKind::ModUpdates { .. }
                ))
                || result.is_err())
        {
            self.discard_download(index, window, cx);
            return;
        }

        if download.kind.needs_existing_instance() && self.library.instance(id).is_none() {
            self.discard_download(index, window, cx);
            return;
        }

        let warning = match result
            .and_then(|installed| self.complete_download(index, installed, window, cx))
        {
            Ok(warning) => warning,
            Err(error) => {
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
                return;
            }
        };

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
                    self.settings_tab = SettingsTab::Java;
                    self.navigate_back(Route::Settings, window, cx);
                }
                DownloadKind::Instance { .. }
                | DownloadKind::Migration(_)
                | DownloadKind::LocalPack(_)
                | DownloadKind::Pack(_)
                | DownloadKind::CurseForgePack(_) => {
                    self.reveal_created_instance(id, window, cx);
                    self.show_detail(id, Route::Instances, DetailTab::Settings, window, cx);
                }
                DownloadKind::LoaderChange { origin, .. }
                | DownloadKind::PackUpdate { origin, .. } => {
                    self.show_detail(id, origin, DetailTab::Settings, window, cx);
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
        if let Some(message) = warning {
            self.notify_warning(format!("「{}」{message}", download.title), cx);
        } else {
            self.notify_success(format!("「{}」{action}", download.title), cx);
        }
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
        index: usize,
        result: InstallResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<&'static str>> {
        let mut warning = None;
        let download = &self.downloads[index];
        let id = download.id;
        let destination = download.ticket.destination()?;

        match result {
            InstallResult::Migration(staged) => {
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

                return Ok(None);
            }
            InstallResult::Instance(version) => {
                if let DownloadKind::LoaderChange { loader, .. } = &download.kind {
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
                    return Ok(None);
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
                    warning = Some(tr!("实例已创建，部分共享内容读取失败。"));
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
                    warning = Some(tr!("部分实例内容读取失败。"));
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
                    Some(store::PackContents {
                        game: &game,
                        mods: &staged.mods,
                        shared_hashes: &staged.shared_hashes,
                    }),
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
                    || matches!(download.kind, DownloadKind::LocalPack(_))
                {
                    let failed = store::load_instance_contents(&mut instance, &mut self.library);
                    if failed != 0 {
                        warning = Some(tr!("部分实例内容读取失败。"));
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
        Ok(warning)
    }
}

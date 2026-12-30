use std::{collections::BTreeSet, sync::Arc};

use bamboo_ui_downloads::DownloadKind;
use gpui_kit::{Context, Window};

use crate::{
    design_system::StatusTone,
    minecraft::{self, LoaderSelection, Version, curseforge, migration, modrinth, world},
};

use super::super::{
    app_shell::{AppShell, Route},
    catalog::Loader,
    model::{Instance, ItemId},
};

impl AppShell {
    pub(in crate::desktop) fn start_local_pack(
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

    pub(in crate::desktop) fn start_migration(
        &mut self,
        name: String,
        profile: migration::Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.library.allocate_id();
        self.start_download(id, name, DownloadKind::Migration(profile), window, cx);
    }

    pub(in crate::desktop) fn start_local_mods(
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

    pub(in crate::desktop) fn install_instance(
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

    pub(in crate::desktop) fn install_loader_change(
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
    pub(in crate::desktop) fn java_downloads(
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
    pub(in crate::desktop) fn java_download(
        &self,
        release: &minecraft::java::Release,
    ) -> Option<ItemId> {
        self.java_downloads().find_map(|(id, queued, _, _)| {
            (queued.major == release.major
                && queued.distribution == release.distribution
                && queued.version == release.version)
                .then_some(id)
        })
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::desktop) fn install_java(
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
    pub(in crate::desktop) fn android_java_download(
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
    pub(in crate::desktop) fn unpack_java(
        &mut self,
        major: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(in crate::desktop) fn install_mod(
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

    pub(in crate::desktop) fn pack_download(&self, version_id: &str) -> Option<ItemId> {
        self.downloads.iter().find_map(|job| match &job.kind {
            DownloadKind::Pack(request) if request.version.id == version_id => Some(job.id),
            _ => None,
        })
    }

    pub(in crate::desktop) fn update_mods(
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

    pub(in crate::desktop) fn install_content(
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

    pub(in crate::desktop) fn import_world(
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

    pub(in crate::desktop) fn install_curseforge_resource(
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

    pub(in crate::desktop) fn install_pack(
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

    pub(in crate::desktop) fn start_pack_update(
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
            self.pack_update = None;
        }
    }

    pub(in crate::desktop) fn curseforge_pack_download(&self, id: u32) -> Option<ItemId> {
        self.downloads.iter().find_map(|job| match &job.kind {
            DownloadKind::CurseForgePack(request) if request.release.id == id => Some(job.id),
            _ => None,
        })
    }

    pub(in crate::desktop) fn install_curseforge_pack(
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
}

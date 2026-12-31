use std::collections::{HashMap, HashSet};

use super::*;
use crate::{
    design_system::StatusTone,
    desktop::{app_shell::Workspace, home::Wings, model::Library, page_scaffold::PageExposure},
    minecraft::settings::Isolation,
};
use bamboo_ui_downloads::{Download, DownloadKind};
use gpui_kit::{FocusHandle, Render};

type Feedback = (String, StatusTone, Option<u8>);

fn job_feedback(job: &Download) -> Feedback {
    let tone = job.tone();
    let percent = job
        .whole_percent()
        .filter(|_| !matches!(tone, StatusTone::Danger));
    (job.feedback(), tone, percent)
}

pub(in crate::desktop) struct ResourcesView {
    pub(super) resources: ResourceBrowser,
    pub(super) stage_title: crate::desktop::staging::StageTitle,
    pub(super) active: bool,
    pub(super) library: Library,
    pub(super) installed_packs: HashSet<String>,
    pub(super) isolation: Isolation,
    #[cfg(not(target_os = "android"))]
    pub(super) java: crate::minecraft::settings::JavaChoice,
    pub(in crate::desktop) frame: Option<(Workspace, Wings, PageExposure)>,
    pub(in crate::desktop) scale: f32,
    pub(in crate::desktop) compact: bool,
    pub(in crate::desktop) staged: bool,
    pub(in crate::desktop) backdrop: bool,
    pub(in crate::desktop) blocked: bool,
    #[cfg(target_os = "android")]
    pub(in crate::desktop) preview: crate::design_system::BackPreview,
    pub(super) detail: Option<stage::ProjectDialog>,
    pub(super) page_focus: FocusHandle,
    busy: Option<ItemId>,
    jobs: HashMap<ItemId, Feedback>,
    packs: HashMap<String, ItemId>,
    curseforge_packs: HashMap<u32, ItemId>,
}

impl ResourcesView {
    #[cfg(target_os = "android")]
    pub(in crate::desktop) fn back_layer(&self) -> (bool, bool) {
        (self.detail.is_some(), self.resources.filters_expanded)
    }

    pub(in crate::desktop) fn new(
        stage_title: crate::desktop::staging::StageTitle,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Entity<Self> {
        let view = cx.new(|cx| Self {
            resources: new_browser(window, cx),
            stage_title,
            detail: None,
            page_focus: cx.focus_handle().tab_stop(false),
            frame: None,
            active: false,
            scale: 1.,
            compact: false,
            staged: false,
            backdrop: false,
            blocked: false,
            #[cfg(target_os = "android")]
            preview: Default::default(),
            library: Library::default(),
            isolation: Isolation::default(),
            #[cfg(not(target_os = "android"))]
            java: Default::default(),
            installed_packs: HashSet::new(),
            busy: None,
            jobs: HashMap::new(),
            packs: HashMap::new(),
            curseforge_packs: HashMap::new(),
        });
        cx.subscribe_in(&view, window, AppShell::resource_event)
            .detach();
        cx.observe_self(|shell, cx| {
            if shell.route == Route::Resources {
                shell.resources.update(cx, |view, cx| {
                    view.refresh_jobs(shell, cx);
                    cx.notify();
                });
            }
        })
        .detach();
        view
    }

    pub(in crate::desktop) fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        self.active = active;
        self.frame = None;
        self.resources.filters_expanded = false;
        if !active {
            self.resources.pending_page = None;
            self.dismiss_detail();
            self.resources.wheel.reset();
        }
        cx.notify();
    }

    pub(in crate::desktop) fn localize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resources.refresh_options(&self.library, window, cx);
    }

    pub(in crate::desktop) fn landscape_target(&self, cx: &App) -> Option<ItemId> {
        (self.resources.kind != ResourceKind::Pack)
            .then(|| self.resources.target_id(cx))
            .flatten()
    }

    pub(in crate::desktop) fn has_detail_origin(&self) -> bool {
        self.resources.origin.is_some()
    }

    // Only the selected instance needs file records. A search result or scroll
    // must never clone the library, account data or unrelated instance contents.
    fn snapshot(
        &mut self,
        shell: &AppShell,
        target: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.home = shell.library.home;
        self.library.instances = shell
            .library
            .instances
            .iter()
            .map(|item| {
                Instance::new(
                    item.id,
                    item.name.clone(),
                    item.version.clone(),
                    item.loader,
                    None,
                )
            })
            .collect();
        self.installed_packs = shell
            .library
            .instances
            .iter()
            .filter_map(|instance| Some(instance.pack.as_ref()?.record.project_id.clone()))
            .collect();
        self.isolation = shell.game_settings.saved.isolation;
        #[cfg(not(target_os = "android"))]
        {
            self.java = shell.game_settings.saved.game.java.clone();
        }
        let previous = self.resources.target_id(cx);
        self.resources
            .refresh_targets(&self.library, target, window, cx);
        if previous != self.resources.target_id(cx) {
            self.dismiss_detail();
        }
        self.refresh_target(shell, cx);
    }

    pub(super) fn refresh_target(&mut self, shell: &AppShell, cx: &App) {
        let selected = self.resources.target_id(cx);
        for item in &mut self.library.instances {
            if Some(item.id) == selected
                && let Some(source) = shell.library.instance(item.id)
            {
                item.directory.clone_from(&source.directory);
                item.shared_directory.clone_from(&source.shared_directory);
                item.mods.clone_from(&source.mods);
                item.assets.clone_from(&source.assets);
                item.worlds.clone_from(&source.worlds);
            } else {
                item.directory = None;
                item.shared_directory = None;
                item.mods = Vec::new();
                item.assets = Vec::new();
                item.worlds = Vec::new();
            }
        }
        self.refresh_jobs(shell, cx);
    }

    fn refresh_jobs(&mut self, shell: &AppShell, cx: &App) {
        let target = self.resources.target_id(cx);
        self.busy = target.filter(|&id| shell.instance_busy(id));
        self.jobs.clear();
        self.packs.clear();
        self.curseforge_packs.clear();
        for job in &shell.downloads {
            match &job.kind {
                DownloadKind::Pack(request) => {
                    self.packs.insert(request.version.id.clone(), job.id);
                }
                DownloadKind::CurseForgePack(request) => {
                    self.curseforge_packs.insert(request.release.id, job.id);
                }
                _ if Some(job.id) == target => {}
                _ => continue,
            }
            self.jobs.insert(job.id, job_feedback(job));
        }
    }

    // Keep progress current even for a collapsed release, but only invalidate
    // the view if the open detail footer displays a different status or percent.
    pub(in crate::desktop) fn refresh_progress(
        &mut self,
        downloads: &[Download],
        cx: &mut Context<Self>,
    ) {
        if self.jobs.is_empty() {
            return;
        }

        let visible = match self.resources.source() {
            ResourceSource::Modrinth if self.resources.remote.project.is_none() => None,
            ResourceSource::CurseForge if self.resources.curseforge.project.is_none() => None,
            _ if self.resources.kind != ResourceKind::Pack => self.resources.target_id(cx),
            ResourceSource::Modrinth => self
                .picked_modrinth_version()
                .and_then(|version| self.pack_download(&version.id)),
            ResourceSource::CurseForge => self
                .curseforge_release()
                .and_then(|file| self.curseforge_pack_download(file.id)),
        };
        for job in downloads {
            let Some(current) = self.jobs.get_mut(&job.id) else {
                continue;
            };
            let next = job_feedback(job);
            if Some(job.id) == visible
                && (current.0 != next.0
                    || std::mem::discriminant(&current.1) != std::mem::discriminant(&next.1)
                    || current.2 != next.2)
            {
                cx.notify();
            }
            *current = next;
        }
    }

    pub(super) fn instance_busy(&self, id: ItemId) -> bool {
        self.busy == Some(id)
    }

    pub(super) fn download_feedback(&self, id: ItemId) -> Option<Feedback> {
        self.jobs.get(&id).cloned()
    }

    pub(super) fn pack_download(&self, version: &str) -> Option<ItemId> {
        self.packs.get(version).copied()
    }

    pub(super) fn curseforge_pack_download(&self, file: u32) -> Option<ItemId> {
        self.curseforge_packs.get(&file).copied()
    }
}

impl Render for ResourcesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((frame, wings, exposure)) = self.frame else {
            return div();
        };
        let page = self.resources_stage(wings, frame.chrome, exposure, window, cx);
        div()
            .relative()
            .size_full()
            .child(
                frame
                    .wrap(page.track_focus(&self.page_focus), cx)
                    .when(self.blocked, |panel| {
                        panel.child(div().absolute().inset_0().occlude())
                    }),
            )
            .children(self.project_dialog(window, cx))
    }
}

impl AppShell {
    pub(in crate::desktop) fn close_resource_filters(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.resources.update(cx, |view, cx| {
            if view.detail.is_some() {
                view.close_detail(window, cx);
                return true;
            }
            if std::mem::take(&mut view.resources.filters_expanded) {
                view.page_focus.focus(window, cx);
                cx.notify();
                return true;
            }
            false
        })
    }

    pub(in crate::desktop) fn leave_resources_origin(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(origin) = self.resources.read(cx).resources.origin else {
            return false;
        };
        self.restore_detail(origin.instance, origin.return_route, origin.tab, window, cx);
        true
    }

    pub(in crate::desktop) fn open_resources(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resources.update(cx, |view, _| {
            view.resources.filters_expanded = false;
            view.resources.origin = None;
        });
        self.navigate(Route::Resources, window, cx);
        self.sync_resources(window, cx);
    }

    pub(in crate::desktop) fn browse_resources(
        &mut self,
        kind: ResourceKind,
        target: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = match (self.route, target) {
            (Route::Detail(instance), Some(_)) => Some(ResourceOrigin {
                instance,
                return_route: self.detail.origin,
                tab: if kind == ResourceKind::Mod {
                    DetailTab::Mods
                } else {
                    DetailTab::Content
                },
            }),
            _ => None,
        };
        let world = if kind == ResourceKind::Data {
            self.selected_content_world(cx)
        } else {
            None
        };
        self.resources.update(cx, |view, cx| {
            view.resources.filters_expanded = false;
            view.resources.origin = origin;
            view.snapshot(self, target, window, cx);
            if view.resources.kind != kind {
                view.resources.clear_searches(cx);
            }
            view.resources.kind = kind;
            view.resources
                .refresh_worlds(&view.library, world, window, cx);
            view.resources.set_filters_default(window, cx);
            view.resources.refresh_options(&view.library, window, cx);
        });
        self.navigate(Route::Resources, window, cx);
        self.resources.update(cx, |view, cx| {
            view.refresh_resource_results(SearchAction::Browse, window, cx);
        });
    }

    pub(in crate::desktop) fn sync_resources(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resources.update(cx, |view, cx| {
            let world = view.resources.world_id(cx);
            view.snapshot(self, None, window, cx);
            view.resources.refresh_options(&view.library, window, cx);
            view.resources
                .refresh_worlds(&view.library, world, window, cx);
            view.refresh_resource_selection(SearchAction::Browse, window, cx);
            cx.notify();
        });
    }
}

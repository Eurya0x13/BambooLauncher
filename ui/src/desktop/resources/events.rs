use super::*;
use crate::{
    design_system::StatusTone,
    minecraft::{curseforge, modrinth, world::WorldRequest},
};

pub(super) enum ResourcesEvent {
    Confirm(Box<Confirmation>),
    Install(Box<Install>),
    Notify { message: String, tone: StatusTone },
    OpenDownload(ItemId),
    LeaveOrigin,
    TargetChanged,
    LandscapeChanged,
    PetKeeper,
}

#[derive(Clone)]
pub(super) enum Install {
    Pack(modrinth::PackRequest),
    Mod(ItemId, modrinth::InstallRequest, Route),
    Content(ItemId, modrinth::ContentRequest, Route),
    World(ItemId, WorldRequest, Route),
    CurseForgePack(curseforge::PackRequest),
    CurseForgeResource(ItemId, curseforge::ResourceRequest, Route),
}

pub(super) struct Confirmation {
    title: &'static str,
    description: String,
    lines: Vec<String>,
    button: &'static str,
    install: Install,
}

impl gpui_kit::EventEmitter<ResourcesEvent> for ResourcesView {}

impl ResourcesView {
    pub(super) fn confirm(
        &self,
        title: &'static str,
        description: String,
        lines: Vec<String>,
        button: &'static str,
        cx: &mut Context<Self>,
        install: Install,
    ) {
        cx.emit(ResourcesEvent::Confirm(Box::new(Confirmation {
            title,
            description,
            lines,
            button,
            install,
        })));
    }

    pub(super) fn notify_warning(&self, message: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(ResourcesEvent::Notify {
            message: message.into(),
            tone: StatusTone::Warning,
        });
    }

    pub(super) fn notify_success(&self, message: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(ResourcesEvent::Notify {
            message: message.into(),
            tone: StatusTone::Success,
        });
    }

    pub(super) fn notify_error(&self, message: String, cx: &mut Context<Self>) {
        cx.emit(ResourcesEvent::Notify {
            message,
            tone: StatusTone::Danger,
        });
    }
}

impl AppShell {
    pub(super) fn resource_event(
        &mut self,
        view: &Entity<ResourcesView>,
        event: &ResourcesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route != Route::Resources {
            return;
        }
        match event {
            ResourcesEvent::Notify { message, tone } => {
                self.show_notice(message.clone(), *tone, cx)
            }
            ResourcesEvent::OpenDownload(id) => {
                if self.downloads.iter().any(|job| job.id == *id) {
                    self.open_download(*id, window, cx);
                }
            }
            ResourcesEvent::LeaveOrigin => {
                self.leave_resources_origin(window, cx);
            }
            ResourcesEvent::PetKeeper => {
                self.home.scene.update(cx, |stage, cx| stage.pet_keeper(cx));
            }
            ResourcesEvent::TargetChanged => {
                view.update(cx, |view, cx| {
                    view.refresh_target(self, cx);
                    view.resources.refresh_options(&view.library, window, cx);
                    view.resources
                        .refresh_worlds(&view.library, None, window, cx);
                    view.refresh_resource_results(SearchAction::Browse, window, cx);
                });
                cx.notify();
            }
            ResourcesEvent::LandscapeChanged => cx.notify(),
            ResourcesEvent::Install(install) => {
                self.submit_resource(*install.clone(), window, cx);
            }
            ResourcesEvent::Confirm(prompt) => {
                let install = prompt.install.clone();
                self.confirm(
                    prompt.title,
                    prompt.description.clone(),
                    prompt.lines.clone(),
                    prompt.button,
                    ButtonVariant::Primary,
                    window,
                    cx,
                    move |shell, window, cx| shell.submit_resource(install, window, cx),
                );
            }
        }
    }

    fn submit_resource(&mut self, install: Install, window: &mut Window, cx: &mut Context<Self>) {
        match install {
            Install::Pack(request) => self.install_pack(request, window, cx),
            Install::Mod(id, request, origin) => self.install_mod(id, request, origin, window, cx),
            Install::Content(id, request, origin) => {
                self.install_content(id, request, origin, window, cx)
            }
            Install::World(id, request, origin) => {
                self.import_world(id, request, origin, window, cx)
            }
            Install::CurseForgePack(request) => self.install_curseforge_pack(request, window, cx),
            Install::CurseForgeResource(id, request, origin) => {
                self.install_curseforge_resource(id, request, origin, window, cx)
            }
        }
    }
}

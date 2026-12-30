use bamboo_ui_java::{Job, Record};
use gpui_kit::{Context, Div, Window};

use crate::{design_system::ButtonVariant, minecraft::java};

pub(super) use crate::minecraft::java::BundledRuntime as RuntimeEntry;

use super::super::{app_shell::AppShell, model::ItemId};

#[derive(Clone)]
pub(super) enum Action {
    Progress(ItemId),
    Edit(u8, bool),
}

pub(super) enum Activity {
    Check,
    Clear,
}

impl Activity {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Check => tr!("正在检查内置 Java…"),
            Self::Clear => tr!("正在清理 Java 解包文件…"),
        }
    }
}

pub(super) struct State;

impl State {
    pub(super) fn new(_cx: &Context<AppShell>) -> Self {
        Self
    }
}

pub(super) fn discover() -> anyhow::Result<Vec<RuntimeEntry>> {
    java::android_runtimes()
}

impl AppShell {
    pub(super) fn on_java_scan_complete(
        &mut self,
        _scanned: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    pub(super) fn java_panel_actions(&self, _cx: &Context<Self>) -> Option<Div> {
        None
    }

    pub(super) fn java_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::Progress(id) => self.open_java_progress(id, window, cx),
            Action::Edit(major, installed) => self.edit_bundled_java(major, installed, window, cx),
        }
    }

    fn edit_bundled_java(
        &mut self,
        major: u8,
        installed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, _, _)) = self.android_java_download(major) {
            self.open_download(id, window, cx);
            return;
        }

        if self.game_launch.is_active() || self.java_settings.work.is_some() {
            return;
        }

        if installed {
            self.confirm(
                tr!("清理解包文件"),
                tr!("下次需要这个运行时时，将从应用包重新解包。").into(),
                vec![tr_format!("内置 Java {major}", major = major)],
                tr!("清理解包文件"),
                ButtonVariant::Danger,
                window,
                cx,
                move |view, window, cx| {
                    if !view.game_launch.is_active() {
                        view.java_operation(
                            Activity::Clear,
                            None,
                            move || java::clear_android_runtime(major),
                            window,
                            cx,
                        );
                    }
                },
            );
        } else {
            self.unpack_java(major, window, cx);
        }
    }

    pub(super) fn java_records(&self) -> Vec<Record<Action>> {
        let game_active = self.game_launch.is_active();
        self.java_settings
            .runtimes
            .iter()
            .map(|entry| {
                let major = entry.major;
                let job = self
                    .android_java_download(major)
                    .map(|(id, state, tone)| Job {
                        state,
                        tone,
                        progress: Action::Progress(id),
                    });
                Record::bundled(
                    major,
                    entry.version.clone(),
                    job,
                    Action::Edit(major, entry.version.is_some()),
                    game_active,
                )
            })
            .collect()
    }
}

use bamboo_ui_java::Panel;
use bamboo_ui_widgets::Dispatch;
use gpui_kit::{Context, Div, ParentElement as _, ScrollHandle, Task, Window};

use super::{app_shell::AppShell, model::ItemId, settings::cards};

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
mod dialogs;

#[cfg(target_os = "android")]
use android as platform;
#[cfg(not(target_os = "android"))]
use desktop as platform;

pub(super) struct JavaSettings {
    pub(super) scroll: ScrollHandle,
    runtimes: Vec<platform::RuntimeEntry>,
    work: Option<(platform::Activity, Task<()>)>,
    refresh_after_work: bool,
    error: Option<String>,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    platform: platform::State,
}

impl JavaSettings {
    pub(super) fn activity(&self) -> Option<&'static str> {
        self.work.as_ref().map(|(activity, _)| activity.label())
    }

    pub(super) fn new(cx: &Context<AppShell>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            runtimes: Vec::new(),
            work: None,
            refresh_after_work: false,
            error: None,
            platform: platform::State::new(cx),
        }
    }
}

impl AppShell {
    pub(super) fn refresh_java(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.java_settings.work.is_some() {
            self.java_settings.refresh_after_work = true;
            return;
        }

        self.java_operation(platform::Activity::Check, None, || Ok(()), window, cx);
    }

    fn java_operation(
        &mut self,
        activity: platform::Activity,
        completion: Option<&'static str>,
        operation: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.java_settings.work.is_some() {
            return;
        }

        self.java_settings.error = None;
        let request = cx.background_executor().spawn(async move {
            let outcome = operation();
            (outcome, platform::discover())
        });
        let task = cx.spawn_in(window, async move |view, cx| {
            let (outcome, scanned) = request.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let settings = &mut view.java_settings;
                settings.work = None;
                let (scanned_ok, scan_error) = match scanned {
                    Ok(runtimes) => {
                        settings.runtimes = runtimes;
                        (true, None)
                    }
                    Err(error) => (false, Some(format!("{error:#}"))),
                };
                settings.error = outcome
                    .err()
                    .map(|error| format!("{error:#}"))
                    .or(scan_error);
                let succeeded = settings.error.is_none();
                if !succeeded {
                    // The error is above the runtime list, including when retried from its end.
                    super::widgets::reset_scroll(&settings.scroll);
                }

                let refresh = std::mem::take(&mut settings.refresh_after_work);
                view.on_java_scan_complete(scanned_ok, window, cx);

                if refresh && succeeded {
                    view.refresh_java(window, cx);
                }

                if succeeded && let Some(completion) = completion {
                    view.notify_success(completion, cx);
                }

                cx.notify();
            });
        });
        self.java_settings.work = Some((activity, task));
        cx.notify();
    }

    pub(super) fn java_stage_panel(&self, width: f32, cx: &Context<Self>) -> Div {
        let settings = &self.java_settings;
        let panel = Panel {
            busy: settings.work.is_some(),
            error: settings.error.as_ref(),
            actions: Dispatch::new(cx, Self::java_action),
        };

        cards::stack().child(panel.render(
            self.settings_panel(cx),
            cards::heading(tr!("Java 运行时"), cx),
            width,
            self.java_panel_actions(cx),
            self.java_records(),
            cx,
        ))
    }

    fn open_java_progress(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if self.downloads.iter().any(|job| job.id == id) {
            self.open_download(id, window, cx);
        }
    }
}

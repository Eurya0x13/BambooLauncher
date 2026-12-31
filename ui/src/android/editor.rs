//! JNI callbacks can race startup and resume. Only mutate a view on its GPUI thread.
use super::*;
use crate::{controls_editor::ControlsEditor, desktop::editor_appearance};
use gpui_kit::{Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, div};
use std::{
    path::PathBuf,
    sync::{LazyLock, OnceLock},
};

pub struct EditorHost {
    pub reduce_motion: bool,
    pub haptic: fn(Haptic),
    pub finish: fn(bool),
    pub transfer: fn(i32, &str),
    pub set_masked_input_provider: fn(MaskedInputProvider),
}

enum EditorInput {
    Back,
    Import(String),
}

static HOST: OnceLock<EditorHost> = OnceLock::new();
static INPUT: LazyLock<(
    async_channel::Sender<EditorInput>,
    async_channel::Receiver<EditorInput>,
)> = LazyLock::new(async_channel::unbounded);
static SAVED: LazyLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
    LazyLock::new(|| async_channel::bounded(1));

pub fn editor_finish(saved: bool) {
    if let Some(host) = HOST.get() {
        (host.finish)(saved);
    }
}

// Keep these request codes in sync with LayoutEditorActivity.
pub fn editor_import() {
    if let Some(host) = HOST.get() {
        (host.transfer)(101, "");
    }
}

pub fn editor_export(json: &str) {
    if let Some(host) = HOST.get() {
        (host.transfer)(102, json);
    }
}

pub fn editor_share(json: &str) {
    if let Some(host) = HOST.get() {
        (host.transfer)(103, json);
    }
}

pub fn editor_back() {
    let _ = INPUT.0.try_send(EditorInput::Back);
}

pub fn editor_imported(json: String) {
    let _ = INPUT.0.try_send(EditorInput::Import(json));
}

pub fn layout_saved() {
    let _ = SAVED.0.try_send(());
}

pub(super) fn observe_saves(shell: &Entity<AppShell>, window: &Window, cx: &mut App) {
    shell.update(cx, |_, cx| {
        cx.spawn_in(window, async move |shell, cx| {
            while SAVED.1.recv().await.is_ok() {
                if shell
                    .update_in(cx, AppShell::reload_touch_controls)
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    });
}

struct EditorWindow {
    editor: Entity<ControlsEditor>,
    scale: f32,
}

impl Render for EditorWindow {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (safe, _) = crate::android_insets::logical(window);
        let size = window.viewport_size();
        let density = crate::design_system::tokens::landscape_density(
            (size.width - safe.left - safe.right).into(),
            (size.height - safe.top - safe.bottom).into(),
        );
        window.set_rem_size(px(16.) * (density * self.scale));
        div().size_full().child(self.editor.clone())
    }
}

pub fn run_editor(
    platform: Rc<dyn gpui_kit::Platform>,
    path: PathBuf,
    language: String,
    host: EditorHost,
) {
    let host = HOST.get_or_init(|| host);
    let fonts = platform.text_system();
    let app = Application::with_platform(platform);
    app.with_assets(LauncherAssets).run(move |cx| {
        bamboo_gpui_effects::install(cx, fonts);
        let navigation = Navigation {
            publish_back: |_| {},
            haptic: host.haptic,
        };
        bamboo_design::android::register(cx, navigation, |_| {});
        init_android_theme(cx);
        cx.set_reduce_motion(host.reduce_motion);
        let locale = if language.starts_with("zh") {
            crate::i18n::Locale::Chinese
        } else {
            crate::i18n::Locale::English
        };
        crate::i18n::apply(locale, cx);
        let opening = open_window(WindowOptions::default(), cx, move |window, cx| {
            install_input(window, cx, host.set_masked_input_provider);
            let scale = editor_appearance(window, cx);
            let editor = cx.new(|cx| {
                cx.spawn_in(window, async move |view, cx| {
                    while let Ok(input) = INPUT.1.recv().await {
                        let result =
                            view.update_in(
                                cx,
                                |view: &mut ControlsEditor, window, cx| match input {
                                    EditorInput::Back => {
                                        if !AppShell::dismiss_menu(window, cx) {
                                            view.back(window, cx);
                                        }
                                    }
                                    EditorInput::Import(json) => view.import(json, window, cx),
                                },
                            );
                        if result.is_err() {
                            break;
                        }
                    }
                })
                .detach();
                ControlsEditor::new(path, language, window, cx)
            });
            cx.new(|cx| {
                crate::android_insets::observe(cx);
                cx.observe_window_appearance(window, |view: &mut EditorWindow, window, cx| {
                    view.scale = editor_appearance(window, cx);
                    cx.notify();
                })
                .detach();
                EditorWindow { editor, scale }
            })
        });
        cx.spawn(async move |_| {
            if let Err(error) = opening.await {
                log::error!("Could not open controls editor: {error}");
                editor_finish(false);
            }
        })
        .detach();
    });
}

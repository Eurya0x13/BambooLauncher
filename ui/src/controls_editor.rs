//! Full-screen touch layout editor. Platform code only hosts the window and document pickers.
mod backdrop;
mod board;
#[cfg(target_os = "android")]
pub(crate) use board::{hud_room, live_board};
mod icons;
mod inspector;
mod tools;

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, Continuous as _, Curve, FormDialog, IconName,
    palette, tokens::*,
};
use bamboo_core::{
    editor::{Canvas, Editor, Layer, Target},
    touch_controls::{
        PresetKind, TouchControlsStore, WidgetKind, load_editor_store, save_store_if_unchanged,
    },
};
use bamboo_ui_widgets::{menu, row, settings::Select, staging::units};
use gpui_kit::{
    AnyElement, Context, Div, Edges, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, Render, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use std::path::PathBuf;

#[derive(Clone, Copy)]
enum Prompt {
    Discard,
    Reset,
    Replace(PresetKind),
}

#[cfg(target_os = "android")]
struct GameDraft {
    session: i64,
    global: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
struct EditorViewport {
    left: Pixels,
    top: Pixels,
    area: Canvas,
    scale: f32,
}

pub(crate) struct ControlsEditor {
    #[cfg(target_os = "android")]
    game: Option<GameDraft>,
    model: Editor,
    path: PathBuf,
    original: Option<Vec<u8>>,
    open_error: Option<&'static str>,
    inspector: inspector::Inspector,
    hidden: bool,
    contact: Option<u64>,
    viewport: Option<EditorViewport>,
    focus: FocusHandle,
    dialog: FocusHandle,
    prompt: Option<Prompt>,
    error: Option<String>,
    #[cfg(not(target_os = "android"))]
    pub(crate) on_saved: Option<Box<dyn FnOnce(&mut gpui_kit::App)>>,
}

impl ControlsEditor {
    pub(crate) fn new(
        path: PathBuf,
        language: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        cx.observe_window_activation(window, |view, window, cx| {
            if !window.is_window_active() {
                view.cancel_touch();
                cx.notify();
            }
        })
        .detach();
        let (store, original, open_error) = match load_editor_store(&path, &language) {
            Ok((store, bytes)) => (store, bytes, None),
            Err(error) => {
                log::warn!("Cannot open touch layout: {error:#}");
                (
                    TouchControlsStore::default_for_language(&language),
                    None,
                    Some(tr!("无法读取按键布局。请检查文件后重新打开编辑器。")),
                )
            }
        };
        Self {
            #[cfg(target_os = "android")]
            game: None,
            model: Editor::new(store, &language),
            path,
            original,
            open_error,
            inspector: Default::default(),
            hidden: false,
            contact: None,
            viewport: None,
            focus,
            dialog: cx.focus_handle(),
            prompt: None,
            error: None,
            #[cfg(not(target_os = "android"))]
            on_saved: None,
        }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn bind_game(
        &mut self,
        session: i64,
        profile: &bamboo_core::touch_controls::TouchProfile,
        bound: bool,
        language: &str,
    ) {
        let mut store = self.model.store().clone();
        let global = bound.then(|| store.active_profile_id.clone());
        self.game = Some(GameDraft { session, global });
        if self.open_error.is_some() {
            return;
        }
        if store.profiles.iter().any(|p| p.id == profile.id) {
            store.active_profile_id = profile.id.clone();
        } else if store.profiles.len() < bamboo_core::touch_controls::MAX_PROFILES {
            store.profiles.push(profile.clone());
            store.active_profile_id = profile.id.clone();
        } else {
            self.open_error = Some(tr!("当前游戏的布局已不存在，且方案数量已达上限。"));
            return;
        }
        self.model = Editor::new(store, language);
    }

    fn in_game(&self) -> bool {
        #[cfg(target_os = "android")]
        return self.game.is_some();
        #[cfg(not(target_os = "android"))]
        false
    }

    fn cancel_touch(&mut self) {
        self.contact = None;
        self.model.end_drag(true);
        self.model.test_cancel();
    }

    fn finish(&mut self, saved: bool, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        {
            let _ = (window, cx);
            if let Some(game) = &self.game {
                crate::android::game::finish_editor(
                    game.session,
                    saved.then(|| self.model.profile().clone()),
                );
            } else {
                crate::android::editor_finish(saved);
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            if saved && let Some(done) = self.on_saved.take() {
                done(cx);
            }
            window.remove_window();
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_error.is_some() {
            return;
        }
        // A running game can edit the same file. Do not silently clobber a newer profile.
        let current = match std::fs::read(&self.path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return self.fail(error.to_string(), window, cx),
        };
        if current != self.original {
            self.fail(
                tr!("方案已在其他窗口更改，请重新打开编辑器。").into(),
                window,
                cx,
            );
            return;
        }
        #[cfg(target_os = "android")]
        let mut store = self.model.store().clone();
        #[cfg(not(target_os = "android"))]
        let store = self.model.store();
        #[cfg(target_os = "android")]
        if let Some(id) = self.game.as_ref().and_then(|game| game.global.as_ref()) {
            store.active_profile_id.clone_from(id);
        }
        if let Err(error) = save_store_if_unchanged(&self.path, &store, self.original.as_deref()) {
            self.fail(error.to_string(), window, cx);
            return;
        }
        self.finish(true, window, cx);
    }

    fn fail(&mut self, error: String, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_touch();
        self.error = Some(error);
        self.dialog.focus(window, cx);
        cx.notify();
    }

    #[cfg(target_os = "android")]
    pub(crate) fn import(&mut self, json: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = self.model.import_profile(&json) {
            self.fail(error.to_string(), window, cx);
        } else {
            cx.notify();
        }
    }

    fn ask(&mut self, prompt: Prompt, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt = Some(prompt);
        self.dialog.focus(window, cx);
        cx.notify();
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_error.is_some() {
            self.finish(false, window, cx);
            return;
        }
        self.prompt = None;
        self.error = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_error.is_some() || self.prompt.is_some() || self.error.is_some() {
            self.dismiss(window, cx);
        } else if self.contact.is_some() {
            self.cancel_touch();
        } else if self.model.testing || self.hidden {
            self.model.set_testing(false);
            self.hidden = false;
        } else if self.inspector.back(window, cx) {
            cx.notify();
            return;
        } else if self.model.selected().is_some() {
            self.model.select(None);
        } else {
            self.close(window, cx);
        }
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.dirty() {
            self.ask(Prompt::Discard, window, cx);
        } else {
            self.finish(false, window, cx);
        }
    }

    fn confirmation(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let prompt = self.prompt;
        let (title, message, action) = match prompt {
            Some(Prompt::Discard) => (
                tr!("放弃修改？"),
                tr!("未保存的布局修改将丢失。"),
                tr!("放弃"),
            ),
            Some(Prompt::Reset) => (
                tr!("重置当前布局"),
                tr!("恢复默认按键和位置，保留灵敏度。"),
                tr!("重置"),
            ),
            Some(Prompt::Replace(_)) => (
                tr!("载入预设"),
                tr!("替换当前方案中的游戏按键和菜单按键。"),
                tr!("载入"),
            ),
            None => (
                tr!("操作失败"),
                self.open_error.or(self.error.as_deref())?,
                tr!("知道了"),
            ),
        };
        let cancel = Button::new("editor-cancel", tr!("取消"))
            .variant(ButtonVariant::Tonal)
            .on_click(cx.listener(|v, _, w, cx| v.dismiss(w, cx)));
        let accept = Button::new("editor-accept", action)
            .variant(if prompt.is_some() {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Primary
            })
            .on_click(cx.listener(move |v, _, w, cx| {
                v.dismiss(w, cx);
                match prompt {
                    Some(Prompt::Discard) => v.finish(false, w, cx),
                    Some(Prompt::Reset) => {
                        v.model.reset();
                    }
                    Some(Prompt::Replace(p)) => {
                        v.model.load_preset(p);
                    }
                    None => {}
                }
            }));
        let footer = row()
            .justify_end()
            .children(prompt.map(|_| cancel))
            .child(accept);
        let owner = cx.weak_entity();
        let body = TEXT_BODY.label(div().whitespace_normal(), message.to_owned());
        Some(
            FormDialog::new(title, &self.dialog)
                .alert(true)
                .footer(footer)
                .render(
                    body,
                    move |w, cx| {
                        let _ = owner.update(cx, |v, cx| v.dismiss(w, cx));
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }

    fn safe(window: &Window) -> Edges<Pixels> {
        #[cfg(target_os = "android")]
        {
            crate::android_insets::logical(window).0
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = window;
            Edges::default()
        }
    }

    fn sync_viewport(&mut self, window: &Window) -> EditorViewport {
        let space = window.viewport_size();
        let safe = Self::safe(window);
        let viewport = EditorViewport {
            left: safe.left,
            top: safe.top,
            area: Canvas::new(
                (space.width - safe.left - safe.right).into(),
                (space.height - safe.top - safe.bottom).into(),
                1.,
            ),
            scale: window.scale_factor(),
        };
        // An inset can move the origin without resizing the board. Cancel the preview
        // before it can be committed in another coordinate space, even without a MOVE.
        if self
            .viewport
            .replace(viewport)
            .is_some_and(|old| old != viewport)
        {
            self.cancel_touch();
        }
        viewport
    }
}

impl Render for ControlsEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.open_error.is_some() {
            return div()
                .id("controls-editor")
                .size_full()
                .children(self.confirmation(window, cx));
        }
        let viewport = self.sync_viewport(window);
        self.inspector.sync(&self.model, window, cx);
        let colors = palette(cx);
        let area = viewport.area;
        let scale = f32::from(window.rem_size()) / 16.;
        let width = area.width / scale;
        let dragging = self.model.dragging();
        let dock = if self.hidden || self.model.testing || dragging {
            None
        } else {
            self.model
                .selected()
                .and_then(|t| self.model.bounds(t, area))
        };
        let reticle = row()
            .absolute()
            .inset_0()
            .justify_center()
            .text_color(colors.text_muted)
            .child(crate::design_system::icon(IconName::Plus));
        let board = self.board(viewport, cx);
        let toolbar = (!dragging).then(|| self.toolbar(area, scale, cx));
        let inspector = dock.map(|rect| {
            let span = (width * 0.4)
                .clamp(
                    logical::METRIC_SETTINGS_CHOICE_COMPACT_MAX,
                    logical::METRIC_SETTINGS_CHOICE_MAX,
                )
                .min(width - logical::SPACE_S4);
            let gap = ui_length(SPACE_S2);
            div()
                .absolute()
                .top(ui_length(BUTTON_MEDIUM + SPACE_S6))
                .bottom(gap)
                .when_else(
                    rect.center().0 > area.width * 0.5,
                    |d| d.left(gap),
                    |d| d.right(gap),
                )
                .child(self.inspector(span, window, cx))
        });
        let content = div()
            .absolute()
            .left(viewport.left)
            .top(viewport.top)
            .w(px(area.width))
            .h(px(area.height))
            .child(board)
            .children(toolbar)
            .children(inspector);
        let dialog = self.confirmation(window, cx);
        let label = self.inspector_dialog(window, cx);
        div()
            .id("controls-editor")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .when(!self.in_game(), |root| root.bg(colors.canvas))
            .text_color(colors.text)
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && !w.default_prevented() {
                    v.back(w, cx);
                    cx.stop_propagation();
                }
            }))
            // Render the game frame edge to edge. Only the interactive plane
            // and tools are inset by the cutout and mandatory gesture area.
            .when(!self.in_game(), |root| {
                root.child(backdrop::backdrop(self.model.testing, colors))
                    .child(reticle)
            })
            .child(content)
            .children(dialog)
            .children(label)
    }
}

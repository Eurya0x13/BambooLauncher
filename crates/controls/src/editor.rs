//! A detached layout draft shared by the activity and its inspector.
//! No filesystem or game input operations occur here. Only an explicit Save
//! in the host should persist the store.
use crate::touch_controls::*;
use std::{borrow::Cow, collections::VecDeque};

mod geometry;
mod preview;
#[cfg(test)]
mod tests;

use geometry::Drag;
pub use geometry::{Canvas, Rect};
use preview::Preview;

const HISTORY: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Widget(usize),
    Input,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Game,
    Menu,
}

#[derive(Clone)]
struct Draft {
    store: TouchControlsStore,
    layer: Layer,
    selected: Option<Target>,
}

pub struct Editor {
    original: TouchControlsStore,
    language: String,
    draft: Draft,
    undo: VecDeque<Draft>,
    redo: Vec<Draft>,
    pending: Option<Draft>,
    drag: Option<Drag>,
    preview: Preview,
    pub grid: bool,
    pub snap: bool,
    pub testing: bool,
}

impl Editor {
    pub fn new(mut store: TouchControlsStore, language: &str) -> Self {
        store.sanitize(language);
        Self {
            original: store.clone(),
            language: language.to_owned(),
            draft: Draft {
                store,
                layer: Layer::Game,
                selected: None,
            },
            undo: VecDeque::new(),
            redo: Vec::new(),
            pending: None,
            drag: None,
            preview: Preview::default(),
            grid: true,
            snap: true,
            testing: false,
        }
    }

    pub fn store(&self) -> &TouchControlsStore {
        &self.draft.store
    }

    pub fn profile(&self) -> &TouchProfile {
        self.store().active()
    }

    pub fn dirty(&self) -> bool {
        self.store() != &self.original
    }

    pub fn layer(&self) -> Layer {
        self.draft.layer
    }

    pub fn selected(&self) -> Option<Target> {
        self.draft.selected
    }

    fn prepare(&mut self) {
        self.end_drag(true);
        self.finish_edit();
        self.test_cancel();
    }

    pub fn set_layer(&mut self, layer: Layer) {
        if self.layer() != layer {
            self.prepare();
            self.draft.layer = layer;
            self.draft.selected = None;
        }
    }

    pub fn select(&mut self, target: Option<Target>) {
        if self.testing {
            return;
        }
        self.prepare();
        self.draft.selected = target.filter(|&t| self.widget(t).is_some());
        self.reveal_selection();
    }

    fn reveal_selection(&mut self) {
        if let Some(w) = self.selected_widget() {
            self.draft.layer = match w.visibility {
                WidgetVisibility::Menu => Layer::Menu,
                WidgetVisibility::InGame => Layer::Game,
                WidgetVisibility::Always => self.layer(),
            };
        }
    }

    pub fn visible(&self) -> Vec<Target> {
        let menu = !self.testing || self.profile().look.menu_assist_enabled;
        self.profile()
            .widgets
            .iter()
            .enumerate()
            .filter(|(_, w)| match w.visibility {
                WidgetVisibility::Always => true,
                WidgetVisibility::Menu => self.layer() == Layer::Menu && menu,
                WidgetVisibility::InGame => self.layer() == Layer::Game,
            })
            .map(|(index, _)| Target::Widget(index))
            .chain([Target::Input, Target::Settings])
            .collect()
    }

    pub fn selected_widget(&self) -> Option<TouchWidget> {
        self.widget(self.selected()?)
    }

    pub fn widget(&self, target: Target) -> Option<TouchWidget> {
        self.control(target).map(Cow::into_owned)
    }

    // Alignment and hit testing visit every visible item on each MOVE.
    // Borrow stored labels, descriptions and IDs instead of cloning them.
    fn control(&self, target: Target) -> Option<Cow<'_, TouchWidget>> {
        let profile = self.profile();
        let zh = self.language.starts_with("zh");
        let mut w = TouchWidget {
            visibility: WidgetVisibility::Always,
            shape: WidgetShape::Circle,
            hitbox_pad: 4.,
            ..Default::default()
        };
        match target {
            Target::Widget(index) => return profile.widgets.get(index).map(Cow::Borrowed),
            Target::Settings => {
                let position = profile.settings_button.unwrap_or(SettingsButtonPosition {
                    anchor: WidgetAnchor::TopRight,
                    x: 12.,
                    y: 8.,
                });
                w.id = "bamboo:settings".into();
                w.label = if zh { "游戏设置" } else { "Game settings" }.into();
                w.anchor = position.anchor;
                w.x = position.x;
                w.y = position.y;
                w.width = 40.;
                w.height = 40.;
            }
            Target::Input => {
                let input = profile.input_button.unwrap_or_default();
                w.id = "bamboo:input".into();
                w.label = if zh { "输入" } else { "Keyboard" }.into();
                w.anchor = input.anchor;
                w.x = input.x;
                w.y = input.y;
                w.width = input.size;
                w.height = input.size;
                w.shape = input.shape;
                w.opacity = input.opacity;
            }
        }
        Some(Cow::Owned(w))
    }

    pub fn can_undo(&self) -> bool {
        !self.testing
            && (!self.undo.is_empty()
                || self
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.store != self.draft.store))
    }

    pub fn can_redo(&self) -> bool {
        !self.testing
            && !self.redo.is_empty()
            && self
                .pending
                .as_ref()
                .is_none_or(|p| p.store == self.draft.store)
    }

    pub fn undo(&mut self) -> bool {
        if self.testing {
            return false;
        }
        self.prepare();
        let Some(previous) = self.undo.pop_back() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.draft, previous));
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.testing {
            return false;
        }
        self.prepare();
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo
            .push_back(std::mem::replace(&mut self.draft, next));
        true
    }

    /// Group successive slider samples into a single reversible change.
    pub fn begin_edit(&mut self) {
        if !self.testing && self.pending.is_none() {
            self.pending = Some(self.draft.clone());
        }
    }

    pub fn finish_edit(&mut self) {
        if let Some(before) = self.pending.take()
            && before.store != self.draft.store
        {
            if self.undo.len() == HISTORY {
                self.undo.pop_front();
            }
            self.undo.push_back(before);
            self.redo.clear();
        }
    }

    pub fn cancel_edit(&mut self) {
        self.drag = None;
        if let Some(before) = self.pending.take() {
            self.draft = before;
        }
    }

    pub fn edit(&mut self, change: impl FnOnce(&mut TouchWidget)) -> bool {
        if self.testing || self.drag.is_some() {
            return false;
        }
        let Some(target) = self.selected() else {
            return false;
        };
        let Some(before) = self.widget(target) else {
            return false;
        };
        let mut w = before.clone();
        change(&mut w);
        w.kind = before.kind;
        w.clamp();
        // Host commands are not user-supplied widgets. Never let an inspector
        // or imported label change the action, scope, identity or binding.
        match target {
            Target::Settings => {
                w = TouchWidget {
                    anchor: w.anchor,
                    x: w.x,
                    y: w.y,
                    ..before.clone()
                };
            }
            Target::Input => {
                let size = w.width.min(80.);
                w = TouchWidget {
                    anchor: w.anchor,
                    x: w.x,
                    y: w.y,
                    width: size,
                    height: size,
                    shape: w.shape,
                    opacity: w.opacity,
                    ..before.clone()
                };
            }
            Target::Widget(_) => {
                w.id.clone_from(&before.id);
            }
        }
        if w == before {
            return false;
        }
        let single = self.pending.is_none();
        self.begin_edit();
        let profile = self.draft.store.active_mut();
        match target {
            Target::Widget(i) => profile.widgets[i] = w,
            Target::Settings => {
                profile.settings_button = Some(SettingsButtonPosition {
                    anchor: w.anchor,
                    x: w.x,
                    y: w.y,
                })
            }
            Target::Input => {
                profile.input_button = Some(InputButtonStyle {
                    anchor: w.anchor,
                    x: w.x,
                    y: w.y,
                    size: w.width,
                    opacity: w.opacity,
                    shape: w.shape,
                })
            }
        }
        self.reveal_selection();
        if single {
            self.finish_edit();
        }
        true
    }

    fn command(&mut self, change: impl FnOnce(&mut Draft)) -> bool {
        if self.testing {
            return false;
        }
        self.prepare();
        self.begin_edit();
        change(&mut self.draft);
        let changed = self
            .pending
            .as_ref()
            .is_some_and(|p| p.store != self.draft.store);
        self.finish_edit();
        changed
    }

    pub fn reset_fixed(&mut self) -> bool {
        self.command(|draft| match draft.selected {
            Some(Target::Settings) => draft.store.active_mut().settings_button = None,
            Some(Target::Input) => draft.store.active_mut().input_button = None,
            _ => {}
        })
    }

    pub fn delete(&mut self) -> bool {
        let Some(Target::Widget(index)) = self.selected() else {
            return false;
        };
        self.command(|draft| {
            draft.store.active_mut().widgets.remove(index);
            draft.selected = None;
        })
    }

    fn insert(&mut self, mut w: TouchWidget, prefix: &str) -> bool {
        let widgets = &self.profile().widgets;
        if widgets.len() >= MAX_WIDGETS {
            return false;
        }
        w.id = (1..)
            .map(|id| format!("{prefix}-{id}"))
            .find(|id| widgets.iter().all(|v| v.id != *id))
            .expect("a bounded widget list cannot exhaust IDs");
        w.clamp();
        self.command(|draft| {
            let widgets = &mut draft.store.active_mut().widgets;
            draft.selected = Some(Target::Widget(widgets.len()));
            if w.kind == WidgetKind::Joystick {
                draft.layer = Layer::Game;
            }
            widgets.push(w);
        })
    }

    pub fn duplicate(&mut self) -> bool {
        let Some(Target::Widget(i)) = self.selected() else {
            return false;
        };
        let mut w = self.profile().widgets[i].clone();
        w.x += 18.;
        w.y += 18.;
        self.insert(w, "copy")
    }

    pub fn add(&mut self, kind: WidgetKind) -> bool {
        if kind == WidgetKind::Joystick {
            return self.insert(
                TouchWidget {
                    kind,
                    anchor: WidgetAnchor::BottomLeft,
                    width: 130.,
                    height: 130.,
                    shape: WidgetShape::Circle,
                    floating: true,
                    sprint_lock: true,
                    label: if self.language.starts_with("zh") {
                        "移动"
                    } else {
                        "Move"
                    }
                    .into(),
                    ..Default::default()
                },
                "joy",
            );
        }
        let game = self.layer() == Layer::Game;
        self.insert(
            TouchWidget {
                kind,
                anchor: WidgetAnchor::Center,
                x: 0.,
                y: 0.,
                width: 54.,
                height: 54.,
                shape: WidgetShape::Circle,
                visibility: if game {
                    WidgetVisibility::InGame
                } else {
                    WidgetVisibility::Menu
                },
                binding: i32::from(b'C'),
                label: "C".into(),
                drag_look: game && kind == WidgetKind::Button,
                swipe_through: kind == WidgetKind::Dpad,
                ..Default::default()
            },
            "btn",
        )
    }

    pub fn select_profile(&mut self, id: &str) -> bool {
        if self.store().active_profile_id == id || !self.store().profiles.iter().any(|p| p.id == id)
        {
            return false;
        }
        self.command(|draft| {
            draft.store.active_profile_id = id.into();
            draft.selected = None;
        })
    }

    pub fn load_preset(&mut self, preset: PresetKind) -> bool {
        let fresh = preset_profile(preset, self.language.starts_with("zh"));
        self.command(|draft| {
            let profile = draft.store.active_mut();
            // A template replaces controls, not the profile identity. Reclassifying
            // a custom layout would make it undeletable and shadow a built-in preset.
            profile.widgets = fresh.widgets;
            draft.selected = None;
        })
    }

    pub fn reset(&mut self) -> bool {
        let preset = match self.profile().preset {
            PresetKind::Custom => PresetKind::TwoFinger,
            other => other,
        };
        let fresh = preset_profile(preset, self.language.starts_with("zh"));
        self.command(|draft| {
            let profile = draft.store.active_mut();
            profile.widgets = fresh.widgets;
            profile.input_button = None;
            profile.settings_button = None;
            draft.selected = None;
        })
    }

    pub fn rename_profile(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        self.command(|draft| draft.store.active_mut().name = name.to_owned())
    }

    pub fn import_profile(&mut self, json: &str) -> anyhow::Result<()> {
        anyhow::ensure!(!self.testing, "Cannot import in test mode");
        // TouchProfile uses serde defaults for migrated data, and sanitize()
        // truncates long lists. An explicit import must reject both cases
        // rather than silently substituting a preset or dropping controls.
        #[derive(serde::Deserialize)]
        struct Layout {
            widgets: Vec<serde::de::IgnoredAny>,
        }
        let layout: Layout = serde_json::from_str(json)?;
        anyhow::ensure!(!layout.widgets.is_empty(), "布局中至少需要一个控件");
        anyhow::ensure!(layout.widgets.len() <= MAX_WIDGETS, "控件数量已达上限");
        let mut store = self.store().clone();
        store.import_profile_json(json, &self.language)?;
        self.command(|draft| {
            draft.store = store;
            draft.selected = None;
        });
        Ok(())
    }

    pub fn duplicate_profile(&mut self) -> bool {
        let language = self.language.clone();
        self.command(|draft| {
            if draft.store.duplicate_active(&language).is_ok() {
                draft.selected = None;
            }
        })
    }

    pub fn delete_profile(&mut self) -> bool {
        self.command(|draft| {
            let id = draft.store.active_profile_id.clone();
            if draft.store.delete_active(&id).is_ok() {
                draft.selected = None;
            }
        })
    }
}

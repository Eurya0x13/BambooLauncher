use super::*;
use bamboo_core::touch_controls::{MAX_PROFILES, MAX_WIDGETS};
use gpui_kit::SharedString;

#[derive(Clone, Copy)]
enum Action {
    Add(WidgetKind),
    Load(PresetKind),
    Choose(Target),
    Profile(usize),
    SwitchLayer,
    Test,
    Show,
    Close,
    Grid,
    Snap,
    Hide,
    Reset,
    Copy,
    Undo,
    Redo,
    #[cfg(target_os = "android")]
    Import,
    #[cfg(target_os = "android")]
    Export,
    #[cfg(target_os = "android")]
    Share,
}

// Find a single unobstructed top interval in safe-area coordinates. Include the
// game's touch padding so clicking an edge never activates a tool by accident.
fn toolbar_lane(editor: &Editor, area: Canvas, scale: f32) -> (f32, f32) {
    let height = f32::from(BUTTON_MEDIUM + SPACE_S4) * scale;
    let mut spans = editor
        .visible()
        .into_iter()
        .filter_map(|target| {
            let w = editor.widget(target)?;
            let rect = area.place(&w);
            let gap = w.hitbox_pad * area.scale + logical::SPACE_S1 * scale;
            (rect.y - gap <= height).then_some((rect.x - gap, rect.x + rect.width + gap))
        })
        .collect::<Vec<_>>();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best = (0., 0.);
    let mut left: f32 = 0.;
    for (start, end) in spans.into_iter().chain([(area.width, area.width)]) {
        if start - left > best.1 {
            best = (left, start - left);
        }
        left = left.max(end);
    }
    let min = if editor.testing {
        logical::METRIC_TOOLBAR_ACTION
    } else {
        7. * f32::from(BUTTON_MEDIUM + SPACE_S1) + logical::SPACE_S2
    };
    if best.1 < min * scale {
        // Custom layouts can occupy the whole top. Hidden tools and the control
        // list keep every widget reachable in this case.
        return (0., area.width);
    }
    best
}

impl ControlsEditor {
    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        use Action::*;
        // A second finger can activate a tool while the board still owns a press.
        // A dialog or trial mode can consume its UP before the editor sees it.
        self.cancel_touch();
        match action {
            SwitchLayer => self.model.set_layer(if self.model.layer() == Layer::Game {
                Layer::Menu
            } else {
                Layer::Game
            }),
            Test => self.model.set_testing(true),
            Show => {
                self.hidden = false;
                self.model.set_testing(false);
            }
            Close => return self.close(window, cx),
            Add(kind) => {
                if self.model.add(kind) {
                    self.inspector.open_details(&self.model);
                }
            }
            Load(p) => self.ask(Prompt::Replace(p), window, cx),
            Choose(t) => self.model.select(Some(t)),
            Profile(index) => {
                if let Some(profile) = self.model.store().profiles.get(index) {
                    self.model.select_profile(&profile.id.clone());
                }
            }
            Grid => self.model.grid = !self.model.grid,
            Snap => self.model.snap = !self.model.snap,
            Hide => self.hidden = true,
            Reset => self.ask(Prompt::Reset, window, cx),
            Copy => {
                self.model.duplicate_profile();
            }
            Undo => {
                self.model.undo();
            }
            Redo => {
                self.model.redo();
            }
            #[cfg(target_os = "android")]
            Import => crate::android::editor_import(),
            #[cfg(target_os = "android")]
            Export | Share => match self.model.store().export_active_json() {
                Ok(json) if matches!(action, Share) => crate::android::editor_share(&json),
                Ok(json) => crate::android::editor_export(&json),
                Err(e) => self.fail(e.to_string(), window, cx),
            },
        }
        cx.notify();
    }

    fn actions(
        &self,
        id: &'static str,
        label: &'static str,
        icon: IconName,
        entries: Vec<(Action, SharedString, IconName)>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let full = self.model.profile().widgets.len() >= MAX_WIDGETS;
        let max_profiles = self.model.store().profiles.len() >= MAX_PROFILES;
        let undo = self.model.can_undo();
        let redo = self.model.can_redo();
        menu::icon_dropdown(id, label, icon, move |popup, cx| {
            entries
                .into_iter()
                .enumerate()
                .map(|(i, (action, name, glyph))| {
                    let owner = owner.clone();
                    let kind = menu::Kind::Action {
                        glyph,
                        detail: None,
                        danger: matches!(action, Action::Reset),
                        divider: matches!(
                            action,
                            Action::Reset | Action::Load(PresetKind::TwoFinger)
                        ),
                    };
                    let disabled = match action {
                        Action::Undo => !undo,
                        Action::Redo => !redo,
                        Action::Add(_) => full,
                        Action::Copy => max_profiles,
                        #[cfg(target_os = "android")]
                        Action::Import => max_profiles,
                        _ => false,
                    };
                    menu::item(i, name, kind, popup.clone(), cx, move |w, cx| {
                        let _ = owner.update(cx, |v, cx| v.act(action, w, cx));
                    })
                    .disabled(disabled)
                })
                .collect()
        })
    }

    fn picker(&self, width: f32, cx: &Context<Self>) -> Div {
        let active = self.model.profile();
        let choices = self
            .model
            .store()
            .profiles
            .iter()
            .map(|p| Choice::new(p.id.clone(), p.name.clone()))
            .collect::<Vec<_>>();
        let control = Select::picker(
            None,
            "editor-profile",
            tr!("布局方案"),
            active.name.clone().into(),
            choices,
            active.id.clone(),
            cx.listener(|v, id: &String, w, cx| {
                if let Some(i) = v.model.store().profiles.iter().position(|p| p.id == *id) {
                    v.act(Action::Profile(i), w, cx);
                }
            }),
        )
        .full_width_in(width);
        div().w(units(width)).child(control)
    }

    fn add_menu(&self, cx: &Context<Self>) -> AnyElement {
        use Action::*;
        self.actions(
            "editor-add",
            tr!("添加控件"),
            IconName::Plus,
            vec![
                (
                    Add(WidgetKind::Button),
                    tr!("添加按键").into(),
                    IconName::Plus,
                ),
                (
                    Add(WidgetKind::Joystick),
                    tr!("添加摇杆").into(),
                    IconName::Orbit,
                ),
                (
                    Load(PresetKind::TwoFinger),
                    tr!("经典二指").into(),
                    IconName::Hand,
                ),
                (
                    Load(PresetKind::FourFinger),
                    tr!("四指爪").into(),
                    IconName::LayoutGrid,
                ),
                (
                    Load(PresetKind::ClassicDpad),
                    tr!("滑切十字键").into(),
                    IconName::Layers,
                ),
            ],
            cx,
        )
    }

    fn widgets(&self, cx: &Context<Self>) -> AnyElement {
        let entries = (0..self.model.profile().widgets.len())
            .map(Target::Widget)
            .chain([Target::Input, Target::Settings])
            .filter_map(|t| {
                let w = self.model.widget(t)?;
                let name = if w.label.is_empty() { w.id } else { w.label };
                let glyph = match t {
                    Target::Input => IconName::Keyboard,
                    Target::Settings => IconName::Settings,
                    _ if w.kind == WidgetKind::Joystick => IconName::Orbit,
                    _ => w.icon.map(icons::glyph).unwrap_or(IconName::Square),
                };
                Some((Action::Choose(t), name.into(), glyph))
            })
            .collect();
        self.actions(
            "editor-widgets",
            tr!("选择控件"),
            IconName::List,
            entries,
            cx,
        )
    }

    fn more(&self, compact: bool, profiles: bool, cx: &Context<Self>) -> AnyElement {
        use Action::*;
        let mut entries = vec![];
        if compact {
            entries.push((Undo, tr!("撤销").into(), IconName::Undo2));
            entries.push((Redo, tr!("重做").into(), IconName::Redo2));
        }
        if profiles {
            for (i, p) in self.model.store().profiles.iter().enumerate() {
                let icon = if p.id == self.model.profile().id {
                    IconName::Check
                } else {
                    IconName::Layers
                };
                entries.push((Profile(i), p.name.clone().into(), icon));
            }
        }
        let grid = if self.model.grid {
            tr!("隐藏网格")
        } else {
            tr!("显示网格")
        };
        let snap = if self.model.snap {
            tr!("关闭吸附")
        } else {
            tr!("对齐吸附")
        };
        entries.extend([
            (Grid, grid.into(), IconName::Grid2x2),
            (Snap, snap.into(), IconName::Magnet),
            (Hide, tr!("隐藏工具栏").into(), IconName::EyeOff),
            (Copy, tr!("复制当前方案").into(), IconName::Copy),
        ]);
        #[cfg(target_os = "android")]
        if !self.in_game() {
            entries.extend([
                (Import, tr!("导入方案").into(), IconName::Download),
                (Export, tr!("导出方案").into(), IconName::Upload),
                (Share, tr!("分享方案").into(), IconName::Share2),
            ]);
        }
        entries.push((Reset, tr!("重置当前布局").into(), IconName::RotateCcw));
        self.actions(
            "editor-more",
            tr!("布局工具"),
            IconName::Ellipsis,
            entries,
            cx,
        )
    }

    pub(super) fn toolbar(&self, area: Canvas, scale: f32, cx: &Context<Self>) -> Div {
        let (left, space) = toolbar_lane(&self.model, area, scale);
        let width = space / scale;
        let colors = palette(cx);
        let bar = row()
            .absolute()
            .top(ui_length(SPACE_S2))
            .left(px(left))
            .w(px(space))
            .justify_center();
        if self.model.testing || self.hidden {
            let label = if self.model.testing {
                tr!("结束试按")
            } else {
                tr!("显示工具栏")
            };
            return bar.child(
                div().occlude().child(
                    Button::labeled_icon("editor-show", label, IconName::Eye)
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|v, _, w, cx| v.act(Action::Show, w, cx))),
                ),
            );
        }
        let compact = width
            < 9. * f32::from(BUTTON_MEDIUM + SPACE_S1)
                + logical::METRIC_TOOLBAR_ACTION
                + logical::SPACE_S8;
        let close = Button::icon_only("editor-exit", tr!("关闭"), IconName::X)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|v, _, w, cx| v.act(Action::Close, w, cx)));
        let history = (!compact).then(|| {
            [
                (
                    "editor-undo",
                    tr!("撤销"),
                    IconName::Undo2,
                    Action::Undo,
                    self.model.can_undo(),
                ),
                (
                    "editor-redo",
                    tr!("重做"),
                    IconName::Redo2,
                    Action::Redo,
                    self.model.can_redo(),
                ),
            ]
            .map(|(id, title, icon, action, enabled)| {
                Button::icon_only(id, title, icon)
                    .variant(ButtonVariant::Ghost)
                    .state(ButtonState::disabled_if(!enabled))
                    .on_click(cx.listener(move |v, _, w, cx| v.act(action, w, cx)))
            })
        });
        let layer = self.model.layer();
        let switch = Button::icon_only("editor-layer", tr!("切换游戏与菜单图层"), IconName::Layers)
            .variant(ButtonVariant::Ghost)
            .selected(layer == Layer::Menu)
            .on_click(cx.listener(|v, _, w, cx| v.act(Action::SwitchLayer, w, cx)));
        let play = Button::icon_only("editor-test", tr!("试按"), IconName::Play)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|v, _, w, cx| v.act(Action::Test, w, cx)));
        let save = if compact {
            Button::icon_only("editor-save", tr!("保存"), IconName::Save)
        } else {
            Button::new("editor-save", tr!("保存"))
        };
        let save = save
            .variant(ButtonVariant::Primary)
            .on_click(cx.listener(|v, _, w, cx| v.save(w, cx)));
        let picker = (width - 7. * f32::from(BUTTON_MEDIUM + SPACE_S1) - f32::from(SPACE_S6))
            .min(logical::METRIC_TOOLBAR_ACTION);
        let tools = row()
            .p(ui_length(SPACE_S1))
            .gap(ui_length(SPACE_S1))
            .bg(colors.surface)
            .g2(Curve::Panel)
            .occlude()
            .child(close)
            .when(picker >= logical::METRIC_VIEWER_ACTION, |d| {
                d.child(self.picker(picker, cx))
            })
            .child(self.add_menu(cx))
            .children(history.into_iter().flatten())
            .child(switch)
            .child(self.widgets(cx))
            .child(play)
            .child(self.more(compact, picker < logical::METRIC_VIEWER_ACTION, cx))
            .child(save);
        bar.child(tools)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamboo_core::touch_controls::TouchControlsStore;

    #[test]
    fn default_lanes_leave_the_game_buttons_accessible() {
        let store = TouchControlsStore::default_for_language("zh-CN");
        for profile in &store.profiles {
            let mut model = Editor::new(store.clone(), "zh-CN");
            model.select_profile(&profile.id);
            for (w, h, scale) in [(772., 360., 0.875), (800., 360., 1.), (1200., 600., 1.2)] {
                let area = Canvas::new(w, h, 1.);
                let (left, width) = toolbar_lane(&model, area, scale);
                let bar_bottom = f32::from(BUTTON_MEDIUM + SPACE_S4) * scale;
                for target in model.visible() {
                    let r = model.bounds(target, area).unwrap();
                    assert!(
                        r.y > bar_bottom || r.x + r.width <= left || r.x >= left + width,
                        "toolbar covered {target:?} in {}",
                        profile.id
                    );
                }
            }
        }
    }
}

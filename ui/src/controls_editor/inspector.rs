//! The inspector edits only the host's draft. A slider draws from a detached
//! preview until release, so a cancelled gesture cannot add an undo entry.
mod label;
mod sliders;

use super::{ControlsEditor, icons};
use crate::control_binding as binding;
use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, Continuous as _, ControlSize, Curve, IconName,
    palette, scrollable, toggle, tokens::*,
};
use bamboo_core::{
    editor::{Canvas, Editor, Target},
    touch_controls::{
        MAX_WIDGETS, TouchWidget, TriggerMode, WidgetIcon, WidgetKind, WidgetShape,
        WidgetVisibility,
    },
};
use bamboo_ui_widgets::{
    column, row,
    settings::{Panel, Section, Select, SettingRow},
    staging::units,
};
use gpui_kit::{
    App, Context, Div, InteractiveElement as _, ParentElement as _, ScrollHandle, Styled as _,
    Window, div,
};
use sliders::Field;

#[derive(Default)]
pub(super) struct Inspector {
    selection: Option<(String, Target, String)>,
    details: bool,
    scroll: ScrollHandle,
    fields: Vec<Field>,
    preview: Option<sliders::Preview>,
    label: Option<label::Label>,
    generation: usize,
}

impl Inspector {
    fn identity(model: &Editor) -> Option<(String, Target, String)> {
        Some((
            model.profile().id.clone(),
            model.selected()?,
            model.selected_widget()?.id,
        ))
    }

    fn reset(&mut self, details: bool) {
        self.generation = self.generation.wrapping_add(1);
        self.details = details;
        self.fields.clear();
        self.scroll = ScrollHandle::new();
        self.preview = None;
        self.label = None;
    }

    pub(super) fn open_details(&mut self, model: &Editor) {
        self.selection = Self::identity(model);
        self.reset(matches!(model.selected(), Some(Target::Widget(_))));
    }

    pub(super) fn has_dialog(&self) -> bool {
        self.label.is_some()
    }

    pub(super) fn back(&mut self, window: &mut Window, cx: &mut App) -> bool {
        if let Some(label) = self.label.take() {
            if let Some(focus) = label.previous {
                focus.focus(window, cx);
            }
            return true;
        }
        if self.details {
            self.reset(false);
            return true;
        }
        false
    }

    pub(super) fn sync(
        &mut self,
        model: &Editor,
        window: &mut Window,
        cx: &mut Context<ControlsEditor>,
    ) {
        let selection = Self::identity(model);
        if self.selection != selection {
            self.selection = selection;
            self.reset(false);
        }
        if model.testing || model.dragging() {
            self.preview = None;
            return;
        }
        if let (Some(target), Some(widget)) = (model.selected(), model.selected_widget()) {
            self.sync_fields(target, &widget, window, cx);
        }
    }
}

impl ControlsEditor {
    // A picker callback can be deferred past a selection or profile change.
    fn accepts(&self, generation: usize) -> bool {
        self.inspector.generation == generation
            && self.inspector.selection.is_some()
            && self.inspector.selection == Inspector::identity(&self.model)
            && !self.model.testing
            && !self.model.dragging()
    }

    pub(super) fn inspector(&self, width: f32, _window: &mut Window, cx: &Context<Self>) -> Div {
        let (Some(target), Some(widget)) = (self.model.selected(), self.model.selected_widget())
        else {
            return div();
        };
        let title = match target {
            Target::Settings => tr!("游戏设置").to_owned(),
            Target::Input => tr!("输入").to_owned(),
            Target::Widget(_) if widget.kind == WidgetKind::Joystick => tr!("虚拟摇杆").to_owned(),
            Target::Widget(_) if widget.label.is_empty() => binding::name(widget.binding),
            Target::Widget(_) => widget.label.clone(),
        };
        let colors = palette(cx);
        let pane = Pane {
            room: Panel::new(true).inner_width(width),
            generation: self.inspector.generation,
            cx,
        };
        let mut header = row()
            .flex_none()
            .pl(ui_length(SPACE_S4))
            .pr(ui_length(SPACE_S2))
            .py(ui_length(SPACE_S1))
            .gap(ui_length(SPACE_S1))
            .child(TEXT_SETTINGS_TITLE.label(div().min_w_0().flex_1().truncate(), title));
        let details = self.inspector.details;
        if matches!(target, Target::Widget(_)) {
            let label = if details {
                tr!("基础")
            } else {
                tr!("属性")
            };
            header = header.child(
                Button::new("control-details", label)
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Tonal)
                    .on_click(pane.action(move |view, _, _| view.inspector.reset(!details))),
            );
        }
        header = header.child(
            Button::icon_only("control-deselect", tr!("取消选中"), IconName::Close)
                .variant(ButtonVariant::Ghost)
                .on_click(pane.action(|view, _, _| view.model.select(None))),
        );

        let mut section = Section::on(colors.surface);
        if target == Target::Settings {
            section = section.child(TEXT_SETTINGS_FOOTNOTE.label(
                div().text_color(colors.text_muted).py(ui_length(SPACE_S2)),
                tr!("常驻按钮，可拖动调整位置。"),
            ));
        }
        if target == Target::Input || (details && widget.kind != WidgetKind::Joystick) {
            if target != Target::Input {
                section = pane
                    .bindings(section, &widget)
                    .child(pane.icons(widget.icon));
            }
            section = section.child(pane.shape(widget.shape));
        }
        for field in &self.inspector.fields {
            section = section.child(field.row(&widget, cx));
        }
        if details {
            section = pane.behavior(section, &widget);
        } else {
            section = section.child(pane.nudge());
        }
        let mut content = column()
            .w_full()
            .gap(ui_length(SPACE_S2))
            .child(section.build());
        if details || !matches!(target, Target::Widget(_)) {
            content = content.child(pane.actions(target, self.model.profile().widgets.len()));
        }
        column()
            .w(units(width))
            .h_full()
            .min_h_0()
            .gap_0()
            .bg(colors.surface)
            .text_color(colors.text)
            .occlude()
            .g2(Curve::Panel)
            .child(header)
            .child(
                scrollable(
                    ("control-inspector", pane.generation),
                    &self.inspector.scroll,
                    content,
                )
                .flex_1()
                .min_h_0(),
            )
    }
}

struct Pane<'a, 'cx> {
    room: f32,
    generation: usize,
    cx: &'a Context<'cx, ControlsEditor>,
}

impl Pane<'_, '_> {
    fn action<F>(
        &self,
        apply: F,
    ) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static + use<F>
    where
        F: Fn(&mut ControlsEditor, &mut Window, &mut Context<ControlsEditor>) + 'static,
    {
        let generation = self.generation;
        let owner = self.cx.weak_entity();
        move |_, window, cx| {
            let _ = owner.update(cx, |view, cx| {
                if view.accepts(generation) {
                    apply(view, window, cx);
                    cx.notify();
                }
            });
        }
    }

    fn picker<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        title: &'static str,
        current: T,
        items: Vec<Choice<T>>,
        change: impl Fn(&mut Editor, T, Canvas) + 'static,
    ) -> Select {
        let generation = self.generation;
        let caption = items
            .iter()
            .find(|item| item.value == current)
            .map_or_else(|| tr!("无绑定").into(), Choice::text);
        Select::picker(
            self.room,
            id,
            title,
            caption,
            items,
            current,
            self.cx.listener(move |view, value, window, cx| {
                if view.accepts(generation) && *value != current {
                    let canvas = view.sync_viewport(window).area;
                    change(&mut view.model, *value, canvas);
                    cx.notify();
                }
            }),
        )
        .in_row(self.room, title, "")
    }

    fn bindings(&self, section: Section, widget: &TouchWidget) -> Section {
        let mut items = binding::choices();
        if !items.iter().any(|item| item.value == widget.binding) {
            items.push(Choice::new(widget.binding, binding::name(widget.binding)));
        }
        let picker = self.picker(
            "control-binding",
            tr!("按键绑定"),
            widget.binding,
            items,
            |model, code, _| {
                model.edit(|w| binding::bind(w, code));
            },
        );
        let edit = Button::icon_only("control-label", tr!("修改按钮文字"), IconName::Pencil)
            .variant(ButtonVariant::Ghost)
            .on_click(self.action(ControlsEditor::open_label));
        section.child(picker).child(SettingRow::control(
            tr!("按钮文字"),
            &widget.label,
            edit,
            self.cx,
        ))
    }

    fn icons(&self, current: Option<WidgetIcon>) -> Div {
        let choices = icons::choices();
        let active = choices
            .iter()
            .find(|(icon, _)| Some(*icon) == current)
            .map_or(tr!("未设置"), |(_, name)| *name);
        let text = Button::new("control-use-text", tr!("使用文字"))
            .size(ControlSize::Small)
            .variant(ButtonVariant::Ghost)
            .selected(current.is_none())
            .on_click(self.action(|view, _, _| {
                view.model.edit(|w| w.icon = None);
            }));
        let grid = row()
            .w_full()
            .flex_wrap()
            .gap_0()
            .justify_center()
            .children(
                choices
                    .into_iter()
                    .enumerate()
                    .map(|(index, (icon, name))| {
                        let button =
                            Button::icon_only(("control-icon", index), name, icons::glyph(icon))
                                .variant(ButtonVariant::Ghost)
                                .selected(Some(icon) == current)
                                .on_click(self.action(move |view, _, _| {
                                    view.model.edit(|w| w.icon = Some(icon));
                                }));
                        row()
                            .size(ui_length(CONTROL_TOUCH_MIN_TARGET))
                            .flex_none()
                            .justify_center()
                            .child(button)
                    }),
            );
        column()
            .w_full()
            .gap_0()
            .py(ui_length(SPACE_S2))
            .child(SettingRow::control(tr!("按钮图标"), active, text, self.cx))
            .child(grid)
    }

    fn shape(&self, shape: WidgetShape) -> Select {
        self.picker(
            "control-shape",
            tr!("形状"),
            shape,
            vec![
                Choice::new(WidgetShape::Circle, tr!("圆形")),
                Choice::new(WidgetShape::Rounded, tr!("圆角")),
            ],
            |editor, shape, canvas| {
                editor.begin_edit();
                if shape == WidgetShape::Circle
                    && let Some(w) = editor.selected_widget()
                {
                    let size = w.width.min(w.height);
                    editor.resize(size, size, canvas);
                }
                editor.edit(|w| w.shape = shape);
                editor.finish_edit();
            },
        )
    }

    fn switch(
        &self,
        id: &'static str,
        label: &'static str,
        value: bool,
        change: fn(&mut TouchWidget, bool),
    ) -> Div {
        let generation = self.generation;
        let control = toggle(
            id,
            label,
            value,
            false,
            self.cx.listener(move |view, next, _, cx| {
                if view.accepts(generation) {
                    view.model.edit(|w| change(w, *next));
                    cx.notify();
                }
            }),
        );
        SettingRow::control(label, "", control, self.cx)
    }

    fn behavior(&self, section: Section, widget: &TouchWidget) -> Section {
        if widget.kind == WidgetKind::Joystick {
            return section
                .child(self.switch(
                    "control-floating",
                    tr!("浮动摇杆（左半屏随落点出现）"),
                    widget.floating,
                    |w, v| w.floating = v,
                ))
                .child(self.switch(
                    "control-sprint",
                    tr!("上推锁定疾跑"),
                    widget.sprint_lock,
                    |w, v| w.sprint_lock = v,
                ));
        }
        let trigger = self.picker(
            "control-trigger",
            tr!("触发方式"),
            widget.trigger,
            vec![
                Choice::new(TriggerMode::Hold, tr!("按住")),
                Choice::new(TriggerMode::TapDown, tr!("点按")),
                Choice::new(TriggerMode::TapUp, tr!("松开触发")),
                Choice::new(TriggerMode::Toggle, tr!("切换")),
            ],
            |model, trigger, _| {
                model.edit(|w| w.trigger = trigger);
            },
        );
        let layer = self.picker(
            "control-layer",
            tr!("显示范围"),
            widget.visibility,
            vec![
                Choice::new(WidgetVisibility::InGame, tr!("游戏内")),
                Choice::new(WidgetVisibility::Menu, tr!("菜单")),
                Choice::new(WidgetVisibility::Always, tr!("始终")),
            ],
            |model, visibility, _| {
                model.edit(|w| w.visibility = visibility);
            },
        );
        section
            .child(trigger)
            .child(layer)
            .child(self.switch(
                "control-drag-look",
                tr!("拖动此键同时转视角"),
                widget.drag_look,
                |w, v| w.drag_look = v,
            ))
            .child(self.switch(
                "control-swipe",
                tr!("允许滑切（如十字键 WASD）"),
                widget.swipe_through,
                |w, v| w.swipe_through = v,
            ))
    }

    fn nudge(&self) -> Div {
        let mut arrows = row().w_full().justify_between().gap_0().flex_wrap();
        for (id, icon, label, dx, dy) in [
            ("move-left", IconName::ArrowLeft, tr!("左移"), -1., 0.),
            ("move-up", IconName::ArrowUp, tr!("上移"), 0., -1.),
            ("move-down", IconName::ArrowDown, tr!("下移"), 0., 1.),
            ("move-right", IconName::ArrowRight, tr!("右移"), 1., 0.),
        ] {
            arrows = arrows.child(
                Button::icon_only(id, label, icon)
                    .variant(ButtonVariant::Ghost)
                    .on_click(self.action(move |view, window, _| {
                        let canvas = view.sync_viewport(window).area;
                        view.model.nudge(dx, dy, canvas);
                    })),
            );
        }
        arrows
    }

    fn actions(&self, target: Target, count: usize) -> Div {
        let actions = row()
            .w_full()
            .justify_center()
            .flex_wrap()
            .gap(ui_length(SPACE_S2))
            .px(ui_length(SPACE_S2))
            .pb(ui_length(SPACE_S3));
        if matches!(target, Target::Widget(_)) {
            return actions
                .child(
                    Button::labeled_icon("copy-control", tr!("复制"), IconName::Copy)
                        .state(ButtonState::disabled_if(count >= MAX_WIDGETS))
                        .on_click(self.action(|view, _, _| {
                            view.model.duplicate();
                        })),
                )
                .child(
                    Button::labeled_icon("delete-control", tr!("删除"), IconName::Trash)
                        .variant(ButtonVariant::DangerOutline)
                        .on_click(self.action(|view, _, _| {
                            view.model.delete();
                        })),
                );
        }
        let title = if target == Target::Input {
            tr!("恢复默认样式和位置")
        } else {
            tr!("恢复右上角位置")
        };
        actions.child(
            Button::new("reset-control", title)
                .full_width()
                .on_click(self.action(|view, _, _| {
                    view.model.reset_fixed();
                })),
        )
    }
}

use bamboo_core::touch_controls::{
    BINDING_MOUSE_LEFT, BINDING_MOUSE_RIGHT, KEY_SPACE, LookAccelMode, TouchWidget, WidgetKind,
};
use gpui_kit::{
    App, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use bamboo_ui_widgets::settings::{Select, SettingRow};

use crate::{
    design_system::{
        Button, ButtonVariant, Choice, IconName, segmented, square_slider, toggle, tokens::*,
    },
    desktop::{app_shell::AppShell, widgets::row},
};

use super::{super::cards, ControlSettings, ControlSubTab, SliderField};

struct TouchChoice<const N: usize> {
    id: &'static str,
    title: &'static str,
    hint: &'static str,
    labels: [&'static str; N],
    selected: usize,
    inline: bool,
}

#[derive(Debug, PartialEq)]
enum Placement {
    Inline,
    Stacked,
    Picker,
}

impl<const N: usize> TouchChoice<N> {
    fn placement(&self, room: f32, title: f32, longest: f32) -> Placement {
        // The segmented control uses equal cells. Reserve both insets and the
        // widest selected label so switching never changes the layout.
        let padding = f32::from(SPACE_S3 + SPACE_MICRO);
        let cell = (longest + 2. * padding).max(f32::from(CONTROL_MIN_TARGET));
        let group = N as f32 * cell + 2. * f32::from(SPACE_MICRO);
        if group > room {
            Placement::Picker
        } else if self.inline && title + f32::from(SPACE_S4) + group <= room {
            Placement::Inline
        } else {
            Placement::Stacked
        }
    }

    fn row(
        &self,
        room: f32,
        window: &Window,
        cx: &App,
        select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Div {
        use bamboo_ui_widgets::staging::line_width;

        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::NORMAL;
        let title = line_width(self.title, TEXT_SETTINGS_BODY.size * scale, &style, window);
        style.font_weight = FontWeight::SEMIBOLD;
        let longest = self
            .labels
            .iter()
            .map(|label| line_width(label, TEXT_SETTINGS_FOOTNOTE.size * scale, &style, window))
            .fold(0., f32::max);
        let placement = self.placement(room, title.ceil() / scale, longest.ceil() / scale);
        if placement == Placement::Picker {
            let items = self
                .labels
                .iter()
                .enumerate()
                .map(|(index, label)| Choice::new(index, *label))
                .collect::<Vec<_>>();
            let selected = self.selected;
            let picker = Select::picker(
                room,
                self.id,
                self.title,
                self.labels[self.selected].into(),
                items,
                selected,
                move |index, window, cx| {
                    if *index != selected {
                        select(index, window, cx);
                    }
                },
            );
            return div()
                .w_full()
                .child(picker.in_row(room, self.title, self.hint));
        }

        let control = segmented(
            self.id,
            self.title,
            &self.labels.map(|label| (None, label)),
            self.selected,
            select,
            cx,
        );
        if placement == Placement::Inline {
            SettingRow::control(self.title, self.hint, control, cx)
        } else {
            SettingRow::stacked(self.title, self.hint, control, cx)
        }
    }
}

fn action_key(widget: &TouchWidget) -> bool {
    widget.kind == WidgetKind::Button
        && matches!(
            widget.binding,
            BINDING_MOUSE_LEFT | BINDING_MOUSE_RIGHT | KEY_SPACE
        )
}

impl ControlSettings {
    pub(in crate::desktop::settings) fn paired(&self, width: f32) -> bool {
        width >= BREAKPOINT_CONTROLS_COLUMNS
            && match self.sub_tab {
                ControlSubTab::Mode => false,
                ControlSubTab::Sensitivity => true,
                ControlSubTab::Interaction => self.store.active().joystick().is_some(),
            }
    }
}

impl AppShell {
    pub(in crate::desktop::settings) fn controls_toolbar(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        use bamboo_ui_widgets::staging::{line_width, scrollable_tab_width, segmented_tabs, units};

        let items = ControlSubTab::items();
        let natural = items
            .iter()
            .map(|(_, name)| scrollable_tab_width(name, window))
            .sum::<f32>();
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;
        let label = tr!("自定义按键布局");
        let text = line_width(label, TEXT_ACTION.size * scale, &style, window) / scale;
        let full = (text.ceil() + f32::from(ICON_MEDIUM + SPACE_S2 + SPACE_S4 * 2.))
            .max(f32::from(METRIC_SETTINGS_ACTION));
        let reserved = f32::from(BUTTON_MEDIUM + SPACE_COMPACT * 2.);
        let compact = width < natural + reserved + full;
        let button = if compact {
            Button::icon_only("controls-open-editor", label, IconName::Pencil)
        } else {
            Button::labeled_icon("controls-open-editor", label, IconName::Pencil)
        };
        let editor = button
            .variant(ButtonVariant::Primary)
            .full_width()
            .on_click(cx.listener(|view, _, window, cx| view.open_touch_layout_editor(window, cx)));
        let edit_width = if compact {
            f32::from(BUTTON_MEDIUM)
        } else {
            full
        };
        let refresh = Button::icon_only("controls-refresh", tr!("重新加载"), IconName::RefreshCw)
            .variant(ButtonVariant::Tonal)
            .on_click(cx.listener(|view, _, window, cx| view.reload_touch_controls(window, cx)));
        let available = (width - reserved - edit_width).max(0.);
        let strip_width = natural.min(available);
        let selected = self.controls.sub_tab;
        let title = tr!("操作与布局");
        let select =
            |view: &mut Self, tab: &ControlSubTab, _: &mut Window, cx: &mut Context<Self>| {
                if view.controls.sub_tab != *tab {
                    view.select_control_tab(*tab);
                    cx.notify();
                }
            };
        let strip = segmented_tabs(
            "controls-sub-tabs",
            items.map(|(tab, name)| (tab, name.into())),
            selected,
            strip_width,
            window,
            cx,
            cx.listener(select),
        );
        let navigation = match strip {
            Some(strip) => div().w(units(strip_width)).child(
                strip
                    .id("controls-sections")
                    .role(Role::Group)
                    .aria_label(title),
            ),
            None => {
                let picker = Select::picker(
                    None,
                    "controls-section-picker",
                    title,
                    items[self.controls.section()].1.into(),
                    items.map(|(tab, label)| Choice::new(tab, label)),
                    selected,
                    cx.listener(select),
                );
                div()
                    .w(units(available))
                    .child(picker.full_width_in(available))
            }
        };
        row()
            .w_full()
            .flex_none()
            .gap(ui_length(SPACE_COMPACT))
            .child(div().flex_1().min_w_0().child(navigation))
            .child(refresh)
            .child(div().flex_none().w(units(edit_width)).child(editor))
    }

    pub(in crate::desktop::settings) fn controls_groups(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> cards::Groups {
        let room = self.settings_layout().inner_width(width);
        let groups = match self.controls.sub_tab {
            ControlSubTab::Mode => vec![self.controls_mode_section(room, window, cx)],
            ControlSubTab::Sensitivity => self.controls_sensitivity_section(room, window, cx),
            ControlSubTab::Interaction => self.controls_interaction_section(room, window, cx),
        };
        groups
            .into_iter()
            .map(|group| (cards::Group::Controls, group))
            .collect()
    }

    fn touch_control_row(
        &self,
        title: &'static str,
        hint: &str,
        control: impl IntoElement,
        cx: &App,
    ) -> cards::TrackedRow {
        self.setting_row(title, SettingRow::control(title, hint, control, cx))
    }

    fn touch_slider_row(
        &self,
        title: &'static str,
        hint: &str,
        field: &SliderField,
        label: &'static str,
        cx: &App,
    ) -> cards::TrackedRow {
        let preview = field.state.read(cx).value().end();
        let value = match field.kind {
            super::ControlRange::Slop => format!("{preview:.1} dp"),
            super::ControlRange::EdgeGuard => format!("{preview:.0} dp"),
            _ => format!("{preview:.0}%"),
        };
        let slider = square_slider(&field.state, &field.focus, label)
            .commit_on_release(field.kind.value(self.controls.store.active()));
        self.setting_row(title, SettingRow::slider(title, hint, value, slider, cx))
    }

    fn controls_sensitivity_section(
        &self,
        room: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Div> {
        let look = &self.controls.store.active().look;
        let modes = [
            (LookAccelMode::Fixed, tr!("固定速度")),
            (LookAccelMode::Distance, tr!("距离加速")),
            (LookAccelMode::Speed, tr!("速度加速")),
        ];
        let acceleration = TouchChoice {
            id: "controls-acceleration",
            title: tr!("转向加速模式"),
            hint: tr!("固定速度保持匀速，也可按滑动距离或速度加速。"),
            labels: modes.map(|(_, label)| label),
            selected: modes
                .iter()
                .position(|(mode, _)| *mode == look.accel_mode)
                .unwrap_or(0),
            inline: false,
        };
        let accel_modes = acceleration.row(
            room,
            window,
            cx,
            cx.listener(move |view, index: &usize, _, cx| {
                view.controls.store.active_mut().look.accel_mode = modes[*index].0;
                view.save_touch_controls(cx);
            }),
        );

        let axes = self
            .settings_section(cx)
            .child(self.touch_slider_row(
                tr!("水平灵敏度（X 轴）"),
                tr!("调节左右转身的速度。"),
                &self.controls.sens_x,
                tr!("水平灵敏度"),
                cx,
            ))
            .child(self.touch_slider_row(
                tr!("垂直灵敏度（Y 轴）"),
                tr!("调节抬头和低头的速度。"),
                &self.controls.sens_y,
                tr!("垂直灵敏度"),
                cx,
            ))
            .child(self.touch_control_row(
                tr!("反转 Y 轴"),
                tr!("向上滑动向下看，向下滑动向上看。"),
                toggle(
                    "controls-invert-y",
                    tr!("反转 Y 轴"),
                    look.invert_y,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.controls.store.active_mut().look.invert_y = *checked;
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .build();
        let gestures = self
            .settings_section(cx)
            .child(self.setting_row(acceleration.title, accel_modes))
            .child(self.touch_slider_row(
                tr!("视角起滑死区"),
                tr!("忽略细微抖动，设为 0 时立即响应。"),
                &self.controls.slop,
                tr!("视角起滑死区"),
                cx,
            ))
            .child(self.touch_control_row(
                tr!("左半屏禁止抢占视角"),
                tr!("左手操作移动键时，右手仍可转动视角。"),
                toggle(
                    "controls-left-block-look",
                    tr!("左半屏禁止抢占视角"),
                    look.left_zone_blocks_look,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.controls.store.active_mut().look.left_zone_blocks_look = *checked;
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .child(self.touch_control_row(
                tr!("多指视角无缝接力"),
                tr!("抬手后可用另一根手指继续转向。"),
                toggle(
                    "controls-camera-handoff",
                    tr!("多指视角无缝接力"),
                    look.camera_handoff,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.controls.store.active_mut().look.camera_handoff = *checked;
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .build();
        vec![axes, gestures]
    }

    fn controls_interaction_section(
        &self,
        room: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Div> {
        let active = self.controls.store.active();
        let look = &active.look;
        let joystick = active.joystick();
        let mut actions = active.widgets.iter().filter(|w| action_key(w)).peekable();
        let has_actions = actions.peek().is_some();
        let any_drag_look = actions.any(|w| w.drag_look);

        let mut groups = Vec::new();

        if let Some(joy) = joystick {
            let floating = joy.floating;
            let sprint_lock = joy.sprint_lock;

            let position = TouchChoice {
                id: "controls-joystick",
                title: tr!("摇杆定位方式"),
                hint: tr!("浮动时跟随左手落点。"),
                labels: [tr!("浮动跟随"), tr!("固定圆心")],
                selected: usize::from(!floating),
                inline: true,
            };
            let placement = position.row(
                room,
                window,
                cx,
                cx.listener(|view, index: &usize, _, cx| {
                    if let Some(j) = view.controls.store.active_mut().joystick_mut() {
                        j.floating = *index == 0;
                    }

                    view.save_touch_controls(cx);
                }),
            );

            let panel = self
                .settings_section(cx)
                .child(self.setting_row(position.title, placement))
                .child(self.touch_control_row(
                    tr!("上推锁定疾跑"),
                    tr!("松手后持续疾跑，再碰摇杆解除。"),
                    toggle(
                        "controls-sprint-lock",
                        tr!("上推锁定疾跑"),
                        sprint_lock,
                        false,
                        cx.listener(|view, checked, _, cx| {
                            if let Some(j) = view.controls.store.active_mut().joystick_mut() {
                                j.sprint_lock = *checked;
                            }

                            view.save_touch_controls(cx);
                        }),
                    ),
                    cx,
                ))
                .child(self.touch_slider_row(
                    tr!("摇杆中心死区"),
                    tr!("死区以内不输出方向键，防止微漂移。"),
                    &self.controls.deadzone,
                    tr!("摇杆中心死区"),
                    cx,
                ));
            groups.push(panel.build());
        }

        let buttons = self
            .settings_section(cx)
            .child(self.touch_control_row(
                tr!("动作键拖动转视角"),
                tr!("按住挖掘、放置或跳跃键时滑动转向。"),
                toggle(
                    "controls-batch-drag-look",
                    tr!("动作键拖动转视角"),
                    any_drag_look,
                    !has_actions,
                    cx.listener(|view, checked, _, cx| {
                        for w in &mut view.controls.store.active_mut().widgets {
                            if action_key(w) {
                                w.drag_look = *checked;
                            }
                        }

                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .child(self.touch_control_row(
                tr!("菜单/背包辅助按键"),
                tr!("背包和箱子中显示 Shift、拆分和 Esc。"),
                toggle(
                    "controls-menu-assist",
                    tr!("菜单/背包辅助按键"),
                    look.menu_assist_enabled,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.controls.store.active_mut().look.menu_assist_enabled = *checked;
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .child(self.touch_slider_row(
                tr!("边缘防误触保护"),
                tr!("忽略两侧空白处的触碰，保留边缘按键。"),
                &self.controls.edge_guard,
                tr!("边缘防误触保护"),
                cx,
            ))
            .build();
        groups.push(buttons);
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_choices_keep_complete_labels_at_narrow_widths() {
        let joystick = TouchChoice {
            id: "test",
            title: "Joystick Positioning",
            hint: "",
            labels: ["Floating", "Fixed"],
            selected: 0,
            inline: true,
        };
        assert_eq!(joystick.placement(192., 142., 50.), Placement::Stacked);
        assert_eq!(joystick.placement(230., 142., 50.), Placement::Stacked);
        assert_eq!(joystick.placement(600., 142., 50.), Placement::Inline);

        let acceleration = TouchChoice {
            id: "test",
            title: "Look Acceleration",
            hint: "",
            labels: ["Fixed", "Distance", "Speed"],
            selected: 1,
            inline: false,
        };
        assert_eq!(acceleration.placement(192., 130., 56.), Placement::Picker);
        assert_eq!(acceleration.placement(600., 130., 56.), Placement::Stacked);
    }
}

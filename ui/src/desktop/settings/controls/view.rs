use bamboo_core::touch_controls::{LookAccelMode, PresetKind, WidgetKind};
use gpui_kit::{
    App, Context, Div, FontWeight, IntoElement, ParentElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use bamboo_ui_widgets::settings::{Select, SettingRow};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, ControlSize, IconName, icon, palette,
        segmented, square_slider, toggle, tokens::*,
    },
    desktop::{
        app_shell::AppShell,
        widgets::{column, muted, row},
    },
};

use super::{super::cards, ControlSubTab, SliderField, current_language, profile_choices};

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
            SettingRow::actions(self.title, self.hint, row().child(control), cx)
        }
    }
}

impl AppShell {
    /// Keep navigation and actions above the scroll view in every window.
    pub(in crate::desktop::settings) fn controls_toolbar(
        &self,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let sub_tabs = ControlSubTab::items();
        let labels = sub_tabs.map(|(_, label)| label);
        let selector = crate::design_system::tabs(
            "controls-sub-tabs",
            &labels,
            self.controls.section(),
            self.appearance.workspace_surface_opacity(),
            cx.listener(move |view, index: &usize, _, cx| {
                let tab = sub_tabs[*index].0;
                if view.controls.sub_tab != tab {
                    view.select_control_tab(tab);
                    cx.notify();
                }
            }),
            cx,
        );

        let refresh = Button::icon_only("controls-refresh", tr!("重新加载"), IconName::RefreshCw)
            .variant(ButtonVariant::Outline)
            .fill_height(BUTTON_MEDIUM)
            .on_click(cx.listener(|view, _, window, cx| view.reload_touch_controls(window, cx)));
        let editor = Button::new("controls-open-editor", tr!("自定义按键布局"))
            .variant(ButtonVariant::Primary)
            .min_width(METRIC_SETTINGS_ACTION)
            .fill_height(BUTTON_MEDIUM)
            .on_click(cx.listener(|view, _, _, cx| view.open_touch_layout_editor(cx)));
        let actions = row()
            .flex_none()
            .ml_auto()
            .gap(ui_length(SPACE_S2))
            .justify_end()
            .child(refresh)
            .child(editor);

        row()
            .flex_wrap()
            .justify_between()
            .w_full()
            .flex_none()
            .gap(ui_length(SPACE_S2))
            .child(selector)
            .child(actions)
    }

    pub(in crate::desktop::settings) fn controls_page(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let room = self.settings_layout().inner_width(width);
        match self.controls.sub_tab {
            ControlSubTab::Mode => self.controls_mode_section(width, cx).into_any_element(),
            ControlSubTab::Sensitivity => self
                .controls_sensitivity_section(room, window, cx)
                .into_any_element(),
            ControlSubTab::Interaction => self
                .controls_interaction_section(room, window, cx)
                .into_any_element(),
        }
    }

    fn controls_mode_section(&self, width: f32, cx: &Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let active = self.controls.store.active();
        let presets = [
            (
                PresetKind::TwoFinger,
                tr!("经典二指"),
                tr!("左半屏浮动摇杆（上推锁疾跑）+ 右手按键拖动转视角，上手最顺滑。"),
            ),
            (
                PresetKind::FourFinger,
                tr!("四指爪"),
                tr!("固定摇杆 + 左上挖/放 + 右上跳/蹲，右下整块留给纯瞄准。"),
            ),
            (
                PresetKind::ClassicDpad,
                tr!("滑切十字键"),
                tr!("传统 WASD 方块支持单指滑切不断触，兼顾旧操作习惯。"),
            ),
        ];

        let scale = self.appearance.ui_scale();
        let modes =
            self.settings_section(cx)
                .children(presets.into_iter().map(|(kind, title, desc)| {
                    let selected = active.preset == kind;
                    let id = match kind {
                        PresetKind::TwoFinger => "preset-two-finger",
                        PresetKind::FourFinger => "preset-four-finger",
                        PresetKind::ClassicDpad => "preset-classic-dpad",
                        PresetKind::Custom => "preset-custom",
                    };
                    let select = cx.listener(move |view, _, window, cx| {
                        if view.controls.store.active().preset != kind {
                            view.controls.store.select_preset(kind, current_language());
                            view.controls.sync_profiles(window, cx);
                            view.save_touch_controls(cx);
                        }
                    });

                    let content = row()
                        .w_full()
                        .when(width >= 440., |r| {
                            r.child(
                                div()
                                    .w(METRIC_PRESET_PREVIEW * scale)
                                    .flex_shrink_0()
                                    .child(preset_schematic(kind, selected, scale, cx)),
                            )
                        })
                        .child(
                            column()
                                .flex_1()
                                .gap(SPACE_S1)
                                .child(TEXT_LABEL.apply(div().child(title)))
                                .child(TEXT_CAPTION.apply(muted(desc, cx).whitespace_normal())),
                        )
                        .child(
                            div()
                                .w(SPACE_S4)
                                .flex_shrink_0()
                                .text_color(colors.accent_ink)
                                .children(selected.then(|| icon(IconName::Check))),
                        );

                    let preset = Button::with_content(id, format!("{title} - {desc}"), content)
                        .tile()
                        .full_width()
                        .variant(ButtonVariant::Ghost)
                        .padding(SPACE_S2, SPACE_S2)
                        .selected_row(selected)
                        .on_click(select);
                    self.setting_row(title, preset)
                }));

        let action_size = ControlSize::Medium;
        let profile_actions = [
            Button::new("controls-duplicate", tr!("复制当前方案"))
                .tile()
                .size(action_size)
                .variant(ButtonVariant::Outline)
                .on_click(cx.listener(|view, _, window, cx| {
                    match view.controls.store.duplicate_active(current_language()) {
                        Ok(_) => {
                            view.controls.sync_profiles(window, cx);
                            view.save_touch_controls(cx);
                        }
                        Err(error) => view.notify_error(error.to_string(), cx),
                    }
                })),
            Button::new("controls-share", tr!("分享方案"))
                .tile()
                .size(action_size)
                .variant(ButtonVariant::Outline)
                .on_click(cx.listener(|view, _, _, cx| view.share_touch_profile(cx))),
            Button::new("controls-reset", tr!("重置当前方案"))
                .tile()
                .size(action_size)
                .variant(ButtonVariant::DangerOutline)
                .on_click(cx.listener(|view, _, window, cx| view.reset_touch_profile(window, cx))),
            Button::new("controls-delete", tr!("删除方案"))
                .tile()
                .size(action_size)
                .variant(ButtonVariant::DangerOutline)
                .state(ButtonState::disabled_if(
                    !self.controls.store.can_delete_active(),
                ))
                .on_click(cx.listener(|view, _, window, cx| view.delete_touch_profile(window, cx))),
        ];

        let widget_summary = tr_format!(
            "当前包含 {count} 个自定义控件。游戏内点击齿轮，在「触控」中编辑布局。",
            count = active.widgets.len()
        );

        let profile_row = SettingRow::control(
            tr!("当前"),
            &widget_summary,
            Select::selection(
                "controls-profile",
                tr!("布局方案"),
                &self.controls.profile,
                profile_choices(&self.controls.store),
                cx,
            ),
            cx,
        );

        // Keep destructive actions together when the group wraps.
        let [duplicate, share, reset, delete] = profile_actions;
        let pair = |first, second| row().gap(ui_length(SPACE_S2)).child(first).child(second);
        let actions = row()
            .w_full()
            .gap(ui_length(SPACE_S2))
            .flex_wrap()
            .child(pair(duplicate, share))
            .child(pair(reset, delete));
        let profiles = self
            .settings_group(tr!("布局方案"), cx)
            .child(self.setting_row(tr!("布局方案"), profile_row))
            .child(self.setting_row(
                tr!("方案管理"),
                SettingRow::actions(tr!("方案管理"), "", actions, cx),
            ));

        cards::stack().child(modes.build()).child(profiles.build())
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
    ) -> impl IntoElement {
        let look = &self.controls.store.active().look;
        let modes = [
            (LookAccelMode::Fixed, tr!("固定速度")),
            (LookAccelMode::Distance, tr!("距离加速")),
            (LookAccelMode::Speed, tr!("速度加速")),
        ];
        let acceleration = TouchChoice {
            id: "controls-acceleration",
            title: tr!("转向加速模式"),
            hint: tr!("固定速度最跟手；速度加速适合小幅精瞄 + 快速 180° 转身。"),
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

        self.settings_section(cx)
            .child(self.touch_slider_row(
                tr!("水平灵敏度（X 轴）"),
                tr!("按屏幕物理 dp 归一化，换不同分辨率设备手感保持一致。"),
                &self.controls.sens_x,
                tr!("水平灵敏度"),
                cx,
            ))
            .child(self.touch_slider_row(
                tr!("垂直灵敏度（Y 轴）"),
                tr!("可独立调低垂直灵敏度以方便水平跟枪与建桥。"),
                &self.controls.sens_y,
                tr!("垂直灵敏度"),
                cx,
            ))
            .child(self.setting_row(acceleration.title, accel_modes))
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
            .child(self.touch_slider_row(
                tr!("视角起滑死区"),
                tr!("过滤轻触手指微颤，设为 0 则触屏即刻响应。"),
                &self.controls.slop,
                tr!("视角起滑死区"),
                cx,
            ))
            .child(self.touch_control_row(
                tr!("左半屏禁止抢占视角"),
                tr!("防止左手按偏摇杆或移动键时锁死右手划屏转视角。"),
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
                tr!("主视角手指抬起时，屏幕上的备用手指平滑接管转视角不断触。"),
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
            .build()
    }

    fn controls_interaction_section(
        &self,
        room: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self.controls.store.active();
        let look = &active.look;
        let joystick = active.joystick();
        let any_drag_look = active
            .widgets
            .iter()
            .any(|w| w.kind == WidgetKind::Button && w.drag_look);

        let mut panel = self.settings_section(cx);

        if let Some(joy) = joystick {
            let floating = joy.floating;
            let sprint_lock = joy.sprint_lock;

            let position = TouchChoice {
                id: "controls-joystick",
                title: tr!("摇杆定位方式"),
                hint: tr!("浮动模式在左半屏任意落点生成圆心，几乎不会按空。"),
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

            panel = panel
                .child(self.setting_row(position.title, placement))
                .child(self.touch_control_row(
                    tr!("上推锁定疾跑"),
                    tr!("将摇杆推过上方锁定区后松手保持自动奔跑，再次触碰摇杆解除。"),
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
        }

        panel
            .child(self.touch_control_row(
                tr!("动作键拖动转视角"),
                tr!("按住「挖」「放」「跳」时拖动同一根手指即可同步压枪/转头。"),
                toggle(
                    "controls-batch-drag-look",
                    tr!("动作键拖动转视角"),
                    any_drag_look,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        for w in &mut view.controls.store.active_mut().widgets {
                            if w.kind == WidgetKind::Button && matches!(w.binding, -1 | -2 | 32) {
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
                tr!("打开背包或箱子时自动显示 Shift（快捷转移）、拆分（右键）与 Esc。"),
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
                tr!("忽略贴近屏幕左右边缘空白区域的掌心误触（不影响边角按键）。"),
                &self.controls.edge_guard,
                tr!("边缘防误触保护"),
                cx,
            ))
            .build()
    }
}

/// Miniature FPS schematic preview for each control preset card.
fn preset_schematic(kind: PresetKind, selected: bool, scale: f32, cx: &App) -> impl IntoElement {
    use crate::design_system::{Continuous as _, Curve};

    let colors = palette(cx);
    let accent = if selected {
        colors.accent_ink
    } else {
        colors.text_muted
    };

    let unit = |value: f32| px(value * 0.48 * scale);
    let dot = |size: f32, circle: bool| {
        div()
            .w(unit(size))
            .h(unit(size))
            .border(STROKE_DIVIDER)
            .border_color(accent)
            .when(circle, |d| d.rounded_full())
            .when(size >= 32., |d| {
                d.flex().items_center().justify_center().child(
                    div()
                        .size(unit(11.))
                        .rounded_full()
                        .border(STROKE_DIVIDER)
                        .border_color(accent),
                )
            })
    };

    div()
        .relative()
        .w_full()
        .h(unit(86.))
        .bg(if selected {
            colors.surface
        } else {
            colors.surface_raised
        })
        .g2(Curve::Control)
        .overflow_hidden()
        .child(
            // Subtle center crosshair
            div()
                .absolute()
                .left(unit(0.))
                .right(unit(0.))
                .top(unit(39.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .relative()
                        .w(unit(11.))
                        .h(unit(2.))
                        .bg(colors.border)
                        .child(
                            div()
                                .absolute()
                                .left(unit(4.5))
                                .top(unit(-4.5))
                                .w(unit(2.))
                                .h(unit(11.))
                                .bg(colors.border),
                        ),
                ),
        )
        .when(kind == PresetKind::TwoFinger, |canvas| {
            canvas
                .child(
                    div()
                        .absolute()
                        .left(unit(12.))
                        .bottom(unit(10.))
                        .child(dot(34., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(36.))
                        .bottom(unit(10.))
                        .child(dot(18., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(10.))
                        .bottom(unit(14.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(12.))
                        .bottom(unit(36.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(36.))
                        .bottom(unit(34.))
                        .child(dot(14., true)),
                )
        })
        .when(kind == PresetKind::FourFinger, |canvas| {
            canvas
                .child(
                    div()
                        .absolute()
                        .left(unit(12.))
                        .bottom(unit(10.))
                        .child(dot(32., true)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(12.))
                        .top(unit(10.))
                        .child(dot(18., true)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(34.))
                        .top(unit(10.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(12.))
                        .top(unit(10.))
                        .child(dot(18., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(34.))
                        .top(unit(10.))
                        .child(dot(14., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(12.))
                        .bottom(unit(10.))
                        .child(dot(14., false)),
                )
        })
        .when(kind == PresetKind::ClassicDpad, |canvas| {
            canvas
                .child(
                    div()
                        .absolute()
                        .left(unit(26.))
                        .bottom(unit(28.))
                        .child(dot(14., false)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(10.))
                        .bottom(unit(12.))
                        .child(dot(14., false)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(26.))
                        .bottom(unit(12.))
                        .child(dot(14., false)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(42.))
                        .bottom(unit(12.))
                        .child(dot(14., false)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(32.))
                        .bottom(unit(10.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(10.))
                        .bottom(unit(10.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(10.))
                        .bottom(unit(32.))
                        .child(dot(16., true)),
                )
        })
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

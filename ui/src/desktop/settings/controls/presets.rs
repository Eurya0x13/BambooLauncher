//! Show the same in-game controls the Android host will lay out for each preset.
use super::{current_language, profile_choices};
use crate::{
    design_system::{Continuous as _, Curve, IconName, palette, tokens::*},
    desktop::app_shell::AppShell,
};
use bamboo_core::touch_controls::{
    PresetKind, TouchWidget, WidgetKind, WidgetShape, WidgetVisibility, preset_profile,
};
use bamboo_ui_widgets::{
    column, menu, row,
    settings::{Select, SettingRow, preview_choice},
    staging::{line_width, units},
};
use gpui_kit::{
    App, Context, Div, FontWeight, IntoElement, ParentElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, relative,
};

#[derive(Clone, Copy)]
enum ProfileAction {
    Duplicate,
    Share,
    Reset,
    Delete,
}

impl AppShell {
    fn profile_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        use ProfileAction::*;
        let owner = cx.weak_entity();
        let store = &self.controls.store;
        let active = store.active_profile_id.clone();
        let can_delete = store.can_delete_active();
        menu::icon_dropdown(
            "controls-actions",
            tr!("方案管理"),
            IconName::Ellipsis,
            move |popup, cx| {
                [
                    (Duplicate, tr!("复制当前方案"), IconName::Copy),
                    (Share, tr!("分享方案"), IconName::Upload),
                    (Reset, tr!("重置当前方案"), IconName::RotateCcw),
                    (Delete, tr!("删除方案"), IconName::Trash),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (action, label, glyph))| {
                    let owner = owner.clone();
                    let active = active.clone();
                    let kind = menu::Kind::Action {
                        glyph,
                        detail: None,
                        danger: matches!(action, Reset | Delete),
                        divider: matches!(action, Reset),
                    };
                    menu::item(
                        i,
                        label.into(),
                        kind,
                        popup.clone(),
                        cx,
                        move |window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                if active != view.controls.store.active_profile_id {
                                    return;
                                }
                                match action {
                                    Duplicate => match view
                                        .controls
                                        .store
                                        .duplicate_active(current_language())
                                    {
                                        Ok(_) => {
                                            view.controls.sync_profiles(window, cx);
                                            view.save_touch_controls(cx);
                                        }
                                        Err(error) => view.notify_error(error.to_string(), cx),
                                    },
                                    Share => view.share_touch_profile(cx),
                                    Reset => view.reset_touch_profile(window, cx),
                                    Delete => view.delete_touch_profile(window, cx),
                                }
                            });
                        },
                    )
                    .disabled(matches!(action, Delete) && !can_delete)
                })
                .collect()
            },
        )
    }

    pub(super) fn controls_mode_section(
        &self,
        room: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let store = &self.controls.store;
        let active = store.active();
        let presets = [
            (
                PresetKind::TwoFinger,
                tr!("经典二指"),
                IconName::Hand,
                tr!("左手移动，右手转动视角。"),
            ),
            (
                PresetKind::FourFinger,
                tr!("四指爪"),
                IconName::LayoutGrid,
                tr!("双手按键，右下留给瞄准。"),
            ),
            (
                PresetKind::ClassicDpad,
                tr!("滑切十字键"),
                IconName::Layers,
                tr!("滑过方向键即可转向。"),
            ),
        ];
        let colors = palette(cx);
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let longest = presets
            .iter()
            .map(|(_, name, _, _)| line_width(name, TEXT_BODY.size * scale, &style, window) / scale)
            .fold(0., f32::max);
        let gap = logical::SPACE_S3;
        let slot = (room - gap * 2.) / 3.;
        let minimum = (longest.ceil() + f32::from(ICON_INLINE + SPACE_S6))
            .max(logical::METRIC_PRESET_PREVIEW);
        let stacked = slot < minimum;
        let width = if stacked { room } else { slot };
        let screen = window.viewport_size();
        // GameActivity always uses sensorLandscape, even in a tall settings window.
        let viewport = [
            f32::from(screen.width.max(screen.height)),
            f32::from(screen.width.min(screen.height)),
        ];
        let cards = if stacked {
            column()
        } else {
            row().items_start()
        };
        let choices =
            cards
                .w_full()
                .py(ui_length(SPACE_S3))
                .children(
                    presets
                        .into_iter()
                        .enumerate()
                        .map(|(i, (kind, name, glyph, hint))| {
                            let selected = active.preset == kind;
                            let fallback;
                            let profile = match store.profiles.iter().find(|p| p.preset == kind) {
                                Some(saved) => saved,
                                None => {
                                    fallback = preset_profile(kind, false);
                                    &fallback
                                }
                            };
                            let sample = schematic(&profile.widgets, viewport, width, selected, cx);
                            let button = preview_choice(
                                ("control-preset", i),
                                name,
                                glyph,
                                selected,
                                width,
                                colors,
                                move |_| sample,
                            )
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    if view.controls.store.active().preset != kind {
                                        view.controls.store.select_preset(kind, current_language());
                                        view.controls.sync_profiles(window, cx);
                                        view.save_touch_controls(cx);
                                    }
                                },
                            ));
                            column()
                                .when_else(stacked, |c| c.w_full(), |c| c.flex_1())
                                .gap(ui_length(SPACE_S1))
                                .child(button)
                                .child(
                                    TEXT_SETTINGS_FOOTNOTE.label(
                                        div()
                                            .text_color(colors.text_muted)
                                            .whitespace_normal()
                                            .text_center(),
                                        hint,
                                    ),
                                )
                        }),
                );

        let label = tr!("布局方案");
        let picker = Select::selection(
            "controls-profile",
            label,
            &self.controls.profile,
            profile_choices(store),
            cx,
        );
        let picker = picker.trailing_in(room - f32::from(BUTTON_MEDIUM + SPACE_S4));
        let summary = tr_format!("{count} 个控件", count = active.widgets.len());
        let profile = SettingRow::entry(label, &summary, cx)
            .child(picker)
            .child(self.profile_menu(cx));
        self.settings_section(cx)
            .child(self.setting_row(tr!("操作模式"), choices))
            .child(self.setting_row(label, profile))
            .build()
    }
}

// Use the Android ControlProfile.computeRect convention in logical screen coordinates.
fn project(widget: &TouchWidget, [w, h]: [f32; 2]) -> [f32; 4] {
    let r = bamboo_core::editor::Canvas::new(w, h, 1.).place(widget);
    [r.x / w, r.y / h, r.width / w, r.height / h]
}

fn schematic(
    widgets: &[TouchWidget],
    viewport: [f32; 2],
    width: f32,
    selected: bool,
    cx: &App,
) -> Div {
    let colors = palette(cx);
    let ink = if selected {
        colors.accent_ink
    } else {
        colors.text_muted
    };
    let [w, h] = viewport.map(|side| side.max(1.));
    let height = ((width - logical::SPACE_S2).max(1.) * h / w).min(logical::METRIC_PRESET_PREVIEW);
    let controls = widgets
        .iter()
        .filter(|widget| widget.visibility != WidgetVisibility::Menu)
        .map(|widget| {
            let [left, top, width, height] = project(widget, [w, h]);
            let round = widget.shape == WidgetShape::Circle || widget.kind == WidgetKind::Joystick;
            div()
                .absolute()
                .left(relative(left))
                .top(relative(top))
                .w(relative(width))
                .h(relative(height))
                .bg(ink.opacity(if selected { 0.17 } else { 0.10 }))
                .border(STROKE_CONTROL)
                .border_color(ink)
                .when_else(round, |d| d.rounded_full(), |d| d.g2(Curve::Control))
                .when(widget.kind == WidgetKind::Joystick, |outer| {
                    outer
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(relative(0.36)).bg(ink).rounded_full())
                })
        });
    row().w_full().justify_center().child(
        div()
            .relative()
            .w(units(height * w / h))
            .h(units(height))
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.surface)
            .g2(Curve::Control)
            .child(crate::design_system::sized_icon(
                IconName::Plus,
                ICON_INLINE,
            ))
            .text_color(colors.text_muted)
            .children(controls),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamboo_core::touch_controls::WidgetAnchor;

    #[test]
    fn projection_matches_the_game_anchors_and_keeps_oversized_keys_inside() {
        let mut widget = TouchWidget {
            anchor: WidgetAnchor::BottomRight,
            width: 60.,
            height: 40.,
            x: 20.,
            y: 10.,
            ..TouchWidget::default()
        };
        assert_eq!(project(&widget, [800., 400.]), [0.9, 0.875, 0.075, 0.1]);
        widget.anchor = WidgetAnchor::Center;
        assert_eq!(project(&widget, [800., 400.]), [0.4875, 0.475, 0.075, 0.1]);
        assert_eq!(project(&widget, [40., 30.]), [0., 0., 1., 1.]);
    }
}

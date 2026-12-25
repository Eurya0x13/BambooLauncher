//! The appearance page previews the same scene stills and wallpaper as the launcher.
use gpui_kit::{
    App, Context, Div, FontWeight, IntoElement, ObjectFit, ParentElement as _, Styled as _,
    StyledImage as _, Window, div, img, prelude::FluentBuilder as _, px, relative, rgb,
};

use super::super::{cards, menus};
use super::page::{color_chip, swatch_tick};
use super::{AppShell, Background, PALETTES, RangeControl, ThemePreference};
use crate::design_system::{
    Appearance, Button, ButtonMotion, ButtonState, ButtonVariant, Continuous as _, Curve, IconName,
    action_glyph, loading_spinner, palette, square_slider, toggle, tokens::*,
};
use crate::desktop::{
    home::stage_palette,
    staging::{category_tabs, field_face, units},
    widgets::{column, menu, row},
};

impl AppShell {
    pub(in crate::desktop::settings) fn appearance_stage_body(
        &self,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> cards::Groups {
        let inner = width - 2. * cards::PANEL_INSET;
        let theme = self.theme_controls(inner, cx);
        let display = cards::panel(cx)
            .gap(ui_length(SPACE_S3))
            .child(self.setting_row(tr!("界面缩放"), self.scale_row(inner, cx)))
            .child(self.setting_row(
                tr!("减弱动画"),
                stage_row(
                    tr!("减弱动画"),
                    tr!("即时切换页面和控件，保留进度提示"),
                    toggle(
                        "stage-reduce-motion",
                        tr!("减弱动画"),
                        cx.reduce_motion(),
                        false,
                        cx.listener(|view, checked, _, cx| {
                            view.appearance.saved.reduce_motion = Some(*checked);
                            view.appearance.saved.apply_motion(cx);
                            view.save_appearance(cx);
                        }),
                    ),
                    cx,
                ),
            ));
        #[cfg(not(target_os = "android"))]
        let display = display.child(self.after_launch_stage_rows(window, cx));
        #[cfg(target_os = "android")]
        let display = display.child(self.setting_row(
            tr!("紧凑模式"),
            stage_row(
                tr!("紧凑模式"),
                tr!("缩小实例图标和行内间距。"),
                toggle(
                    "compact-instances",
                    tr!("紧凑模式"),
                    self.appearance.saved.compact,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.appearance.saved.compact = *checked;
                        view.save_appearance(cx);
                    }),
                ),
                cx,
            ),
        ));

        vec![
            (cards::Group::Theme, theme),
            (
                cards::Group::Wallpaper,
                self.wallpaper_controls(inner, window, cx),
            ),
            (cards::Group::Display, display),
        ]
    }

    fn theme_samples(&self, width: f32, cx: &Context<Self>) -> Div {
        let saved = self.appearance.saved;
        let world = self.home_world();
        let c = palette(cx);
        let items = [
            (ThemePreference::Light, tr!("浅色"), IconName::Sun),
            (ThemePreference::Dark, tr!("深色"), IconName::Moon),
            (ThemePreference::System, tr!("跟随系统"), IconName::Monitor),
        ];

        row()
            .w_full()
            .gap(ui_length(SPACE_COMPACT))
            .children(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(index, (mode, label, glyph))| {
                        let selected = saved.mode == mode;
                        let button =
                            Button::animated(("stage-theme-mode", index), label, 220, move |f| {
                                let (fill, ink) = if selected {
                                    (c.text, c.canvas)
                                } else {
                                    (c.state_layer(c.surface_raised, f.hover, f.depth), c.text)
                                };
                                let symbol = if selected { IconName::Check } else { glyph };
                                let preview =
                                    launcher_sample(mode, saved.accent, world, width < 468., f);

                                column()
                                    .relative()
                                    .top(px(f.icon_depth))
                                    .w_full()
                                    .gap_0()
                                    .p(ui_length(SPACE_S1))
                                    .pb_0()
                                    .bg(fill)
                                    .g2(Curve::Control)
                                    .child(preview)
                                    .child(
                                        row()
                                            .w_full()
                                            .justify_center()
                                            .h(ui_length(TOOLBAR_FIELD_HEIGHT))
                                            .gap(ui_length(SPACE_TIGHT))
                                            .text_size(ui_length(TEXT_BODY.size))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(ink)
                                            .when(width >= 354. || selected, |row| {
                                                row.child(action_glyph(
                                                    symbol,
                                                    ui_length(ICON_INLINE),
                                                    f,
                                                ))
                                            })
                                            .child(label),
                                    )
                            })
                            .full_width()
                            .focus_curve(Curve::Control)
                            .selected_in_content(selected)
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    if view.appearance.saved.mode != mode {
                                        view.set_theme(mode, window, cx);
                                    }
                                },
                            ));

                        div().flex_1().min_w_0().child(button)
                    }),
            )
    }

    fn accent_swatches(&self, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let accent = self.appearance.saved.accent;
        row().gap_0().children(
            PALETTES
                .into_iter()
                .enumerate()
                .map(|(index, (seed, name))| {
                    let selected = accent.unwrap_or(PALETTES[0].0) == seed;
                    Button::animated(("stage-swatch", index), tr!(name), 180, move |f| {
                        let size = 24. + 4. * f.icon_hover - 3. * f.icon_depth;
                        let chip = row()
                            .relative()
                            .size(units(if selected {
                                logical::METRIC_COLOR_SAMPLE
                            } else {
                                size
                            }))
                            .rounded_full()
                            .justify_center()
                            .bg(rgb(seed))
                            .text_color(swatch_tick(seed))
                            .when(selected, |row| {
                                row.child(action_glyph(IconName::Check, ui_length(ICON_COMPACT), f))
                            });

                        row()
                            .w(ui_length(METRIC_SHORTCUT_WIDTH))
                            .h(ui_length(TOOLBAR_FIELD_HEIGHT))
                            .justify_center()
                            .child(
                                row()
                                    .size(ui_length(METRIC_COLOR_PREVIEW))
                                    .rounded_full()
                                    .justify_center()
                                    .when(selected, |ring| {
                                        ring.border(ui_length(STROKE_FOCUS)).border_color(c.accent)
                                    })
                                    .child(chip),
                            )
                    })
                    .selected_in_content(selected)
                    .when(cfg!(target_os = "android"), |button| {
                        button.fill_height(CONTROL_ANDROID_MIN_TARGET_DP)
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if !selected {
                            view.appearance.saved.accent = (index != 0).then_some(seed);
                            view.apply_theme(window, cx);
                            view.save_appearance(cx);
                        }
                    }))
                }),
        )
    }

    fn theme_controls(&self, width: f32, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let accent = self.appearance.saved.accent;
        let custom = accent.filter(|seed| !PALETTES.iter().any(|(color, _)| color == seed));
        let custom_button = Button::animated(
            "stage-custom-accent",
            tr!("自定义颜色"),
            180,
            move |f| {
                let (fill, ink) = if custom.is_some() {
                    (c.text, c.canvas)
                } else {
                    (c.state_layer(c.surface_raised, f.hover, f.depth), c.text)
                };

                row()
                    .relative()
                    .top(px(f.icon_depth))
                    .h(ui_length(TOOLBAR_FIELD_HEIGHT))
                    .px(ui_length(BUTTON_DESKTOP_PADDING))
                    .gap(ui_length(SPACE_S2))
                    .bg(fill)
                    .g2(Curve::Control)
                    .text_size(ui_length(TEXT_ACTION.size))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .when_some(custom, |row, seed| {
                        row.child(color_chip(seed).size(ui_length(METRIC_COLOR_SAMPLE_SMALL)))
                    })
                    .when(custom.is_none(), |row| {
                        row.child(action_glyph(IconName::Plus, ui_length(ICON_SMALL), f))
                    })
                    .child(tr!("自定义"))
            },
        )
        .focus_curve(Curve::Control)
        .track_focus(&self.appearance.color_trigger)
        .selected_in_content(custom.is_some())
        .on_click(cx.listener(|view, _, window, cx| view.open_accent_dialog(window, cx)));

        let heading = cards::heading(tr!("界面主题"), cx);
        let swatches = self.accent_swatches(cx);
        let (title, colors) = if width < 416. {
            let title = row().justify_between().child(heading).child(custom_button);
            (title, swatches.w_full().justify_between().flex_wrap())
        } else {
            let colors = row()
                .w_full()
                .justify_between()
                .gap(ui_length(SPACE_S3))
                .when(width > 555., |r| {
                    r.child(label(tr!("主题配色"), cx).flex_1())
                })
                .child(swatches)
                .child(custom_button);
            (heading, colors)
        };

        cards::panel(cx)
            .gap(ui_length(SPACE_S4))
            .child(title)
            .child(self.setting_row(tr!("界面主题"), self.theme_samples(width, cx)))
            .child(self.setting_row(tr!("主题配色"), colors))
    }

    fn wallpaper_controls(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let state = &self.appearance;
        let saved = state.saved;
        let c = palette(cx);
        let active = saved.background != Background::Solid;
        let wide = width >= 548.;
        let options = if wide {
            let items = [
                (Background::Solid, tr!("纯色").into(), IconName::Palette),
                (Background::Builtin, tr!("内置壁纸").into(), IconName::Image),
                (
                    Background::Custom,
                    tr!("自定义图片").into(),
                    IconName::Folder,
                ),
            ];

            category_tabs(
                &state.background_marker,
                "stage-background",
                items,
                saved.background,
                c,
                [14., 10., 6.],
                window,
                cx,
                |source, button| {
                    button.on_click(cx.listener(move |view, _, window, cx| {
                        view.set_background(source, window, cx);
                    }))
                },
            )
            .into_any_element()
        } else {
            let (source, caption) = Background::OPTIONS
                .into_iter()
                .find(|(value, _)| *value == saved.background)
                .unwrap_or(Background::OPTIONS[0]);
            let title = tr!(caption);
            let options = menu::attach_choices(
                "stage-background-menu",
                field_face("stage-background-type", title, false, false, cx),
                tr!("背景来源"),
                Background::OPTIONS.map(|(value, key)| super::Choice::localized(value, key)),
                source,
                cx.listener(|view, source, window, cx| view.set_background(*source, window, cx)),
            );
            menus::frame(title.into(), options)
        };

        let title = row()
            .w_full()
            .justify_between()
            .child(cards::heading(tr!("背景"), cx))
            .child(options);
        let slider =
            |title, control: &RangeControl, value: String| {
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(ui_length(SPACE_S4))
                    .min_h(ui_length(BUTTON_MEDIUM))
                    .child(
                        label(title, cx)
                            .w(ui_length(METRIC_SETTING_LABEL))
                            .flex_shrink_0(),
                    )
                    .child(div().flex_1().min_w_0().child(
                        square_slider(&control.state, &control.focus, title).disabled(!active),
                    ))
                    .child(
                        label_value(value, cx)
                            .w(ui_length(METRIC_SLIDER_READOUT))
                            .text_right(),
                    )
            };
        let ranges = column()
            .gap(ui_length(SPACE_S3))
            .when(wide && !active, |ranges| {
                ranges.flex_row().gap(ui_length(SPACE_S7))
            })
            .when(wide && active, |ranges| ranges.flex_1())
            .child(slider(
                tr!("不透明度"),
                &state.opacity,
                format!("{}%", saved.opacity),
            ))
            .child(slider(
                tr!("模糊"),
                &state.blur,
                format!("{} px", saved.blur),
            ));

        let controls = column()
            .gap(ui_length(SPACE_S5))
            .when(wide && active, |row| row.flex_row().items_center())
            .when(active, |row| {
                let preview = div()
                    .relative()
                    .w_full()
                    .when(wide, |frame| frame.w(units((width * 0.34).min(280.))))
                    .h(ui_length(METRIC_WALLPAPER_PREVIEW))
                    .overflow_hidden()
                    .bg(c.canvas)
                    .g2(Curve::Control)
                    .when_some(state.backdrop(), |frame, (image, opacity)| {
                        frame.child(
                            img(image)
                                .absolute()
                                .top_0()
                                .left_0()
                                .w_full()
                                .h(ui_length(METRIC_WALLPAPER_PREVIEW))
                                .rounded(RADIUS_CONTROL)
                                .object_fit(ObjectFit::Cover)
                                .opacity(opacity),
                        )
                    })
                    .when(
                        state.wallpaper_task.is_some() || state.pick_in_progress,
                        |frame| {
                            frame.child(
                                div()
                                    .absolute()
                                    .top(units(8.))
                                    .right(units(8.))
                                    .p(ui_length(SPACE_TIGHT))
                                    .bg(c.surface)
                                    .rounded_full()
                                    .child(loading_spinner(ICON_INLINE, cx)),
                            )
                        },
                    );
                row.child(preview)
            })
            .child(ranges);

        cards::panel(cx)
            .gap(ui_length(SPACE_S3))
            .child(self.setting_row(tr!("背景与壁纸"), title))
            .child(self.setting_row(tr!("不透明度"), controls))
            .when(saved.background == Background::Custom, |panel| {
                panel.child(
                    row().justify_end().child(
                        Button::labeled_icon(
                            "stage-choose-wallpaper",
                            tr!("更换图片"),
                            IconName::Image,
                        )
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(state.pick_in_progress))
                        .on_click(
                            cx.listener(|view, _, window, cx| view.choose_wallpaper(window, cx)),
                        ),
                    ),
                )
            })
    }

    fn scale_row(&self, width: f32, cx: &Context<Self>) -> Div {
        let state = &self.appearance.scale;
        let current = state.state.read(cx).value().end().round() as u8;
        let trigger = field_face("stage-ui-scale", format!("{current}%"), false, false, cx);
        let options = menu::attach_choices(
            "stage-ui-scale-menu",
            trigger,
            tr!("界面缩放"),
            (80..=150)
                .step_by(5)
                .map(|value| super::Choice::new(value, format!("{value}%")))
                .collect::<Vec<_>>(),
            current,
            cx.listener(|view, value, window, cx| view.set_scale(*value, window, cx)),
        );
        let slider = square_slider(&state.state, &state.focus, tr!("界面缩放"));
        let compact = width < 356.;

        column()
            .gap(ui_length(SPACE_S2))
            .child(
                row()
                    .w_full()
                    .gap(ui_length(SPACE_S5))
                    .justify_between()
                    .child(label(tr!("界面缩放"), cx))
                    .when(!compact, |row| {
                        row.child(div().flex_1().min_w_0().child(slider))
                    })
                    .child(
                        div()
                            .w(ui_length(METRIC_SCALE_PICKER))
                            .flex_none()
                            .child(options),
                    ),
            )
            .when(compact, |row| {
                row.child(square_slider(&state.state, &state.focus, tr!("界面缩放")))
            })
    }

    #[cfg(not(target_os = "android"))]
    fn after_launch_stage_rows(&self, window: &Window, cx: &Context<Self>) -> Div {
        use super::LaunchAction;

        let state = &self.appearance;
        let saved = state.saved;
        let current = saved.after_launch.supported(window);
        let dropdown = menus::selection(
            "stage-after-launch",
            tr!("启动游戏后"),
            &state.after_launch,
            state.launch_choices.clone(),
            cx,
        );
        let detail = match current {
            LaunchAction::Exit => tr!("联机、下载或自动备份运行期间仍会保持打开"),
            LaunchAction::Hide => tr!("隐藏到最后一个游戏退出后自动恢复"),
            _ => "",
        };

        column()
            .w_full()
            .gap(ui_length(SPACE_S3))
            .child(self.setting_row(
                tr!("启动游戏后"),
                stage_row(tr!("启动游戏后"), detail, dropdown, cx),
            ))
            .when(current == LaunchAction::Minimize, |rows| {
                rows.child(
                    self.setting_row(
                        tr!("游戏结束后恢复窗口"),
                        stage_row(
                            tr!("游戏结束后恢复窗口"),
                            tr!("最后一个游戏结束时请求系统恢复启动器"),
                            toggle(
                                "stage-restore-after-game",
                                tr!("游戏结束后恢复窗口"),
                                saved.restore_window,
                                false,
                                cx.listener(|view, checked, _, cx| {
                                    view.appearance.saved.restore_window = *checked;
                                    view.save_appearance(cx);
                                }),
                            )
                            .into_any_element(),
                            cx,
                        ),
                    ),
                )
            })
    }
}

fn label(title: &'static str, cx: &App) -> Div {
    div()
        .text_size(ui_length(TEXT_ACTION.size))
        .line_height(ui_length(TEXT_BODY.line_height))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette(cx).text)
        .child(title)
}

fn label_value(value: String, cx: &App) -> Div {
    div()
        .text_size(ui_length(TEXT_BODY.size))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette(cx).text_muted)
        .child(value)
}

fn stage_row(
    title: &'static str,
    detail: &'static str,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    row()
        .w_full()
        .min_h(ui_length(BUTTON_MEDIUM))
        .justify_between()
        .gap(ui_length(SPACE_S4))
        .child(
            column()
                .flex_1()
                .gap(ui_length(SPACE_MICRO))
                .child(label(title, cx))
                .when(!detail.is_empty(), |col| {
                    col.child(
                        div()
                            .text_size(ui_length(TEXT_LABEL.size))
                            .line_height(ui_length(TEXT_COMPACT.line_height))
                            .text_color(palette(cx).text_muted)
                            .child(detail),
                    )
                }),
        )
        .child(control)
}

fn launcher_sample(
    mode: ThemePreference,
    accent: Option<u32>,
    world: bamboo_ui_home::terrain::World,
    compact: bool,
    f: ButtonMotion,
) -> Div {
    let split = mode == ThemePreference::System;
    let night = mode != ThemePreference::Light;
    let left = if mode == ThemePreference::Dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let colors = stage_palette(left, accent);
    let island = bamboo_ui_home::stage::still(world, night, true);
    let lift = f.icon_hover * 4. - f.icon_depth * 3.;
    let bar = |w, h, color: gpui_kit::Hsla| div().w(units(w)).h(units(h)).bg(color).rounded_full();
    let muted = colors.text.opacity(0.38);

    div()
        .relative()
        .w_full()
        .h(ui_length(if compact {
            METRIC_THEME_PREVIEW_COMPACT
        } else {
            METRIC_THEME_PREVIEW
        }))
        .bg(colors.canvas)
        .g2(Curve::Control)
        .when(split, |frame| {
            frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .left(relative(0.5))
                    .bg(stage_palette(Appearance::Dark, accent).canvas)
                    .g2(Curve::Right),
            )
        })
        .child(
            row()
                .absolute()
                .left(units(10.))
                .right(units(10.))
                .top(units(9.))
                .gap_0()
                .justify_between()
                .child(bar(15., 4., muted))
                .child(bar(30., 7., colors.text.opacity(0.15)))
                .child(bar(
                    12.,
                    4.,
                    if split {
                        colors.canvas.opacity(0.48)
                    } else {
                        muted
                    },
                )),
        )
        .child(
            img(island)
                .object_fit(ObjectFit::Contain)
                .absolute()
                .right(units(3.))
                .bottom(units(3. + lift))
                .w(relative(0.55))
                .h(relative(0.74)),
        )
        .child(
            column()
                .absolute()
                .left(units(10.))
                .top(units(if compact { 28. } else { 32. }))
                .gap(ui_length(SPACE_S1))
                .child(bar(if compact { 31. } else { 43. }, 6., colors.text))
                .child(bar(24., 3., muted))
                .child(
                    div()
                        .mt(ui_length(SPACE_S1))
                        .w(units(29. + lift))
                        .h(ui_length(SPACE_S3))
                        .bg(colors.accent)
                        .g2(Curve::Uniform(RADIUS_TRACK)),
                ),
        )
}

impl AppShell {
    pub(super) fn accent_preview(&self, dialog: &super::ColorDialog, cx: &App) -> Div {
        let parsed = super::page::parse_accent(&dialog.input.read(cx).value());
        let accent = match parsed {
            Some(seed) => (seed != PALETTES[0].0).then_some(seed),
            None => self.appearance.saved.accent,
        };
        let world = self.home_world();
        let items = [
            (ThemePreference::Light, tr!("浅色")),
            (ThemePreference::Dark, tr!("深色")),
        ];

        row()
            .w_full()
            .gap(ui_length(SPACE_S3))
            .opacity(if parsed.is_some() { 1. } else { 0.56 })
            .children(items.map(|(mode, text)| {
                column()
                    .flex_1()
                    .gap(ui_length(SPACE_TIGHT))
                    .items_center()
                    .child(launcher_sample(
                        mode,
                        accent,
                        world,
                        true,
                        ButtonMotion::default(),
                    ))
                    .child(label(text, cx))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::page::parse_accent;

    #[test]
    fn preview_and_apply_require_complete_rgb() {
        assert_eq!(parse_accent(" #A5e0F1 "), Some(0xa5e0f1));
        assert_eq!(parse_accent("#000000"), Some(0));
        assert_eq!(parse_accent("#ffffff"), Some(0xffffff));

        for invalid in ["123456", "#123", "#123456ff", "#aaaaaz", "#+12345", "#你好"] {
            assert_eq!(parse_accent(invalid), None);
        }
    }
}

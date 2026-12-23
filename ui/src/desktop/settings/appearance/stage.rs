//! Staged appearance panel aligned with the floating 3D settings layout.
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, Hsla, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, PathBuilder, Styled as _, StyledImage as _, Window, canvas, div, img,
    point, px, rgb,
};

use crate::design_system::{
    Appearance, Button, ButtonState, ButtonVariant, Continuous as _, Curve, IconName,
    accent_palette, control_glyph, palette, sized_icon, square_slider, toggle, tokens::*,
};
use crate::desktop::{
    home::stage_palette,
    staging::{filter_face, units},
    widgets::{column, menu, row},
};

use super::page::color_chip;
use super::{AppShell, Background, InstanceView, PALETTES, ThemePreference};

const SCALE_PRESETS: [u8; 10] = [80, 90, 95, 100, 105, 110, 120, 125, 135, 150];

impl AppShell {
    pub(in crate::desktop::settings) fn appearance_stage_body(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.appearance;
        let saved = state.saved;
        let colors = palette(cx);
        let wallpaper_enabled = saved.background != Background::Solid;

        let mut body = column()
            .w_full()
            .gap_0()
            .child(self.theme_preview_row(cx))
            .child(self.accent_swatch_row(cx))
            .child(self.background_stage_row(cx))
            .child(slider_stage_row(
                tr!("不透明度"),
                &state.opacity,
                format!("{}%", saved.opacity),
                wallpaper_enabled,
                cx,
            ))
            .child(slider_stage_row(
                tr!("模糊"),
                &state.blur,
                format!("{} px", saved.blur),
                wallpaper_enabled,
                cx,
            ))
            .child(self.scale_stage_row(cx))
            .child(self.instance_view_stage_row(cx))
            .child(stage_row(
                tr!("紧凑模式"),
                tr!("缩小实例图标和行内间距"),
                toggle(
                    "stage-compact-instances",
                    tr!("紧凑模式"),
                    saved.compact,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.appearance.saved.compact = *checked;
                        view.save_appearance(cx);
                    }),
                )
                .into_any_element(),
                cx,
            ));

        #[cfg(not(target_os = "android"))]
        {
            body = body.child(self.after_launch_stage_rows(window, cx));
        }

        #[cfg(target_os = "android")]
        let _ = window;

        body.child(stage_row(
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
                    #[cfg(target_os = "android")]
                    crate::design_system::Appearance::sync_native(cx);
                    view.save_appearance(cx);
                }),
            )
            .into_any_element(),
            cx,
        ))
        .border_color(colors.border)
    }

    fn theme_preview_row(&self, cx: &Context<Self>) -> Div {
        let saved = self.appearance.saved;
        let world = self.home_world();
        let accent = saved.accent;
        let items = [
            (ThemePreference::Light, tr!("浅色")),
            (ThemePreference::Dark, tr!("深色")),
            (ThemePreference::System, tr!("跟随系统")),
        ];

        row()
            .w_full()
            .gap(units(14.))
            .children(items.into_iter().enumerate().map(|(index, (mode, label))| {
                let selected = saved.mode == mode;
                let preview = match mode {
                    ThemePreference::Light => {
                        mini_launcher_preview(Appearance::Light, accent, world)
                    }
                    ThemePreference::Dark => mini_launcher_preview(Appearance::Dark, accent, world),
                    ThemePreference::System => system_split_preview(),
                };
                let c = palette(cx);

                div().flex_1().min_w_0().child(
                    Button::animated(("stage-theme-mode", index), label, 200, move |f| {
                        let ring = if selected {
                            c.accent
                        } else {
                            c.border.blend(c.text_muted.opacity(0.4 * f.hover))
                        };
                        let stroke = if selected {
                            STROKE_FOCUS
                        } else {
                            STROKE_DIVIDER
                        };

                        column()
                            .relative()
                            .top(px(f.depth))
                            .w_full()
                            .gap(units(8.))
                            .items_center()
                            .child(
                                div()
                                    .w_full()
                                    .h(units(90.))
                                    .overflow_hidden()
                                    .border(stroke)
                                    .border_color(ring)
                                    .g2_stroke(Curve::Panel, stroke)
                                    .child(preview),
                            )
                            .child(
                                row()
                                    .justify_center()
                                    .gap(units(5.))
                                    .text_size(units(13.))
                                    .font_weight(if selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if selected { c.accent } else { c.text_muted })
                                    .children(
                                        selected.then(|| sized_icon(IconName::Check, ICON_INLINE)),
                                    )
                                    .child(label),
                            )
                    })
                    .full_width()
                    .selected_in_content(selected)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.set_theme(mode, window, cx);
                    })),
                )
            }))
    }

    fn accent_swatch_row(&self, cx: &Context<Self>) -> Div {
        let saved = self.appearance.saved;
        let c = palette(cx);
        let custom = saved
            .accent
            .filter(|active| !PALETTES.iter().any(|(seed, _)| seed == active));

        let swatches =
            row()
                .gap(units(10.))
                .flex_wrap()
                .children(
                    PALETTES
                        .into_iter()
                        .enumerate()
                        .map(|(index, (seed, name))| {
                            let choice = (index != 0).then_some(seed);
                            let selected = saved.accent == choice;
                            let ring = c.text;

                            Button::animated(("stage-swatch", index), tr!(name), 180, move |f| {
                                stage_swatch(seed, selected, f.hover, f.depth, ring)
                            })
                            .selected_in_content(selected)
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.appearance.saved.accent = choice;
                                    view.apply_theme(window, cx);
                                    view.save_appearance(cx);
                                },
                            ))
                        }),
                );

        let custom_button =
            Button::animated("stage-custom-accent", tr!("自定义"), 180, move |f| {
                let rest = if custom.is_some() {
                    c.surface_selected
                } else {
                    c.surface_raised
                };
                let fill = rest.blend(c.surface_pressed.opacity(f.hover));

                row()
                    .relative()
                    .top(px(f.depth))
                    .h(units(34.))
                    .px(units(12.))
                    .gap(units(7.))
                    .bg(fill)
                    .g2(Curve::Control)
                    .text_size(units(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if custom.is_some() {
                        c.on_selected
                    } else {
                        c.text
                    })
                    .when_some(custom, |row, seed| {
                        row.child(color_chip(seed).size(units(14.)))
                    })
                    .children(
                        custom
                            .is_none()
                            .then(|| sized_icon(IconName::Plus, ICON_INLINE)),
                    )
                    .child(tr!("自定义"))
            })
            .selected_in_content(custom.is_some())
            .track_focus(&self.appearance.color_trigger)
            .on_click(cx.listener(|view, _, window, cx| view.open_accent_dialog(window, cx)));

        row()
            .w_full()
            .justify_between()
            .gap(units(12.))
            .pt(units(18.))
            .pb(units(16.))
            .child(swatches)
            .child(custom_button)
    }

    fn background_stage_row(&self, cx: &Context<Self>) -> Div {
        let state = &self.appearance;
        let saved = state.saved;
        let options = [
            (Background::Solid, tr!("纯色")),
            (Background::Builtin, tr!("内置壁纸")),
            (Background::Custom, tr!("自定义图片")),
        ];
        let active = options
            .iter()
            .position(|(value, _)| *value == saved.background)
            .unwrap_or(0);
        let segment = stage_segmented(
            "stage-background",
            &options.map(|(_, label)| label),
            active,
            cx.listener(move |view, index: &usize, window, cx| {
                view.set_background(options[*index].0, window, cx);
            }),
            cx,
        );

        let control = column().items_end().gap(units(8.)).child(segment).children(
            (saved.background == Background::Custom).then(|| {
                Button::new("stage-choose-wallpaper", tr!("更换图片"))
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .size(crate::design_system::ControlSize::Small)
                    .state(ButtonState::disabled_if(state.pick_in_progress))
                    .on_click(cx.listener(|view, _, window, cx| view.choose_wallpaper(window, cx)))
            }),
        );

        stage_row(
            tr!("背景"),
            tr!("用于首页、实例列表等常规页面"),
            control.into_any_element(),
            cx,
        )
    }

    fn scale_stage_row(&self, cx: &Context<Self>) -> Div {
        let current = self.appearance.saved.scale;
        let label = format!("{current}%");
        let owner = cx.weak_entity();
        let trigger = filter_face("stage-ui-scale", label, false, false, cx);
        let dropdown = menu::attach(
            "stage-ui-scale-menu",
            trigger,
            MouseButton::Left,
            tr!("界面缩放").to_owned(),
            move |popup, cx| {
                SCALE_PRESETS
                    .into_iter()
                    .enumerate()
                    .map(|(index, value)| {
                        let owner = owner.clone();

                        menu::option(
                            index,
                            format!("{value}%"),
                            value == current,
                            popup.clone(),
                            cx,
                            move |window, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.set_scale(value, window, cx);
                                });
                            },
                        )
                    })
                    .collect()
            },
        );

        stage_row(tr!("界面缩放"), "", dropdown, cx)
    }

    fn instance_view_stage_row(&self, cx: &Context<Self>) -> Div {
        let active = usize::from(self.appearance.saved.instance_view == InstanceView::List);
        let segment = stage_segmented(
            "stage-instance-view",
            &[tr!("网格"), tr!("列表")],
            active,
            cx.listener(|view, index: &usize, _, cx| {
                view.appearance.saved.instance_view = if *index == 0 {
                    InstanceView::Grid
                } else {
                    InstanceView::List
                };
                view.save_appearance(cx);
            }),
            cx,
        );

        stage_row(tr!("实例默认视图"), "", segment.into_any_element(), cx)
    }

    #[cfg(not(target_os = "android"))]
    fn after_launch_stage_rows(&self, window: &Window, cx: &Context<Self>) -> Div {
        use super::LaunchAction;

        let state = &self.appearance;
        let saved = state.saved;
        let current = saved.after_launch.supported(window);
        let actions: Vec<(LaunchAction, &'static str)> = [
            (LaunchAction::Keep, tr!("保持打开")),
            (LaunchAction::Minimize, tr!("最小化")),
            (LaunchAction::Hide, tr!("隐藏窗口")),
            (LaunchAction::Exit, tr!("退出启动器")),
        ]
        .into_iter()
        .filter(|(action, _)| action.supported(window) == *action)
        .collect();
        let current_label = actions
            .iter()
            .find(|(action, _)| *action == current)
            .map(|(_, label)| *label)
            .unwrap_or_else(|| tr!("保持打开"));
        let owner = cx.weak_entity();
        let trigger = filter_face("stage-after-launch", current_label, false, false, cx);
        let dropdown = menu::attach(
            "stage-after-launch-menu",
            trigger,
            MouseButton::Left,
            tr!("启动游戏后").to_owned(),
            move |popup, cx| {
                actions
                    .iter()
                    .enumerate()
                    .map(|(index, (action, label))| {
                        let owner = owner.clone();
                        let action = *action;

                        menu::option(
                            index,
                            *label,
                            action == current,
                            popup.clone(),
                            cx,
                            move |window, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.appearance.saved.after_launch = action;
                                    view.appearance.after_launch.update(cx, |field, cx| {
                                        field.set_selected_value(&action, window, cx);
                                    });
                                    view.save_appearance(cx);
                                });
                            },
                        )
                    })
                    .collect()
            },
        );
        let detail = match current {
            LaunchAction::Exit => tr!("联机、下载或自动备份运行期间仍会保持打开"),
            LaunchAction::Hide => tr!("隐藏到最后一个游戏退出后自动恢复"),
            _ => "",
        };

        column()
            .w_full()
            .gap_0()
            .child(stage_row(tr!("启动游戏后"), detail, dropdown, cx))
            .when(current == LaunchAction::Minimize, |rows| {
                rows.child(stage_row(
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
                ))
            })
    }
}

fn stage_row(title: &'static str, detail: &'static str, control: AnyElement, cx: &App) -> Div {
    let colors = palette(cx);

    row()
        .w_full()
        .min_h(units(56.))
        .py(units(12.))
        .gap(units(16.))
        .justify_between()
        .border_t(STROKE_DIVIDER)
        .border_color(colors.border)
        .child(
            column()
                .min_w_0()
                .flex_1()
                .gap(units(2.))
                .child(
                    div()
                        .text_size(units(14.))
                        .line_height(units(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.text)
                        .child(title),
                )
                .children((!detail.is_empty()).then(|| {
                    div()
                        .text_size(units(12.))
                        .line_height(units(17.))
                        .text_color(colors.text_muted)
                        .child(detail)
                })),
        )
        .child(div().flex_shrink_0().child(control))
}

fn slider_stage_row(
    title: &'static str,
    control: &super::RangeControl,
    value: String,
    enabled: bool,
    cx: &App,
) -> Div {
    let colors = palette(cx);

    row()
        .w_full()
        .min_h(units(52.))
        .py(units(10.))
        .gap(units(16.))
        .border_t(STROKE_DIVIDER)
        .border_color(colors.border)
        .when(!enabled, |row| row.opacity(0.48))
        .child(
            div()
                .w(units(84.))
                .flex_shrink_0()
                .text_size(units(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.text)
                .child(title),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(square_slider(&control.state, &control.focus, title).disabled(!enabled)),
        )
        .child(
            div()
                .w(units(48.))
                .flex_shrink_0()
                .text_right()
                .text_size(units(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.text_muted)
                .child(value),
        )
}

fn stage_segmented(
    id: &'static str,
    labels: &[&'static str],
    active: usize,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let c = palette(cx);
    let on_select = std::rc::Rc::new(on_select);

    row()
        .gap(units(2.))
        .p(units(3.))
        .bg(c.surface_raised)
        .g2(Curve::Control)
        .children(labels.iter().copied().enumerate().map(|(index, label)| {
            let selected = index == active;
            let on_select = std::rc::Rc::clone(&on_select);

            Button::animated((id, index), label, 180, move |f| {
                let fill = if selected {
                    c.text
                } else {
                    c.surface_hover.opacity(f.hover)
                };
                let ink = if selected {
                    c.canvas
                } else {
                    c.text_muted.blend(c.text.opacity(f.hover))
                };

                div()
                    .relative()
                    .top(px(f.depth))
                    .h(units(30.))
                    .px(units(12.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(fill)
                    .g2(Curve::Control)
                    .text_size(units(13.))
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(ink)
                    .child(label)
            })
            .selected_in_content(selected)
            .on_click(move |_, window, cx| on_select(&index, window, cx))
        }))
}

fn stage_swatch(seed: u32, selected: bool, hover: f32, depth: f32, ring: Hsla) -> Div {
    let fill = rgb(seed);
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = linear(fill.r) * 0.2126 + linear(fill.g) * 0.7152 + linear(fill.b) * 0.0722;
    let tick = rgb(if luminance > 0.179 {
        0x101612
    } else {
        0xffffff
    });

    if selected {
        div()
            .relative()
            .top(px(depth))
            .size(units(34.))
            .rounded_full()
            .border(STROKE_FOCUS)
            .border_color(ring)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(units(26.))
                    .rounded_full()
                    .bg(fill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(tick)
                    .child(control_glyph(IconName::Check, px(13.)).size(units(13.))),
            )
    } else {
        div()
            .relative()
            .top(px(depth))
            .size(units(32.))
            .bg(fill)
            .border(STROKE_DIVIDER)
            .border_color(ring.opacity(0.28 * hover))
            .g2_stroke(Curve::Control, STROKE_DIVIDER)
    }
}

fn mini_launcher_preview(
    mode: Appearance,
    accent: Option<u32>,
    world: bamboo_ui_home::terrain::World,
) -> Div {
    let night = matches!(mode, Appearance::Dark);
    let mut colors = stage_palette(mode);
    if let Some(seed) = accent {
        colors = accent_palette(mode, colors, seed);
    }

    let bg = if night {
        colors.canvas
    } else {
        rgb(0xf4f6f5).into()
    };
    let surface = if night {
        colors.surface
    } else {
        rgb(0xffffff).into()
    };
    let ink = if night {
        colors.text
    } else {
        rgb(0x16201c).into()
    };
    let muted_ink = ink.opacity(0.45);
    let island = bamboo_ui_home::stage::still(world, night, true);

    div()
        .relative()
        .size_full()
        .bg(bg)
        .overflow_hidden()
        .child(
            // Mini top header bar
            row()
                .w_full()
                .h(units(16.))
                .px(units(8.))
                .justify_between()
                .child(
                    div()
                        .w(units(22.))
                        .h(units(4.))
                        .rounded_full()
                        .bg(muted_ink),
                )
                .child(
                    div()
                        .w(units(38.))
                        .h(units(8.))
                        .rounded_full()
                        .bg(surface.opacity(0.9))
                        .border(px(0.5))
                        .border_color(ink.opacity(0.1)),
                )
                .child(
                    div()
                        .w(units(16.))
                        .h(units(4.))
                        .rounded_full()
                        .bg(muted_ink),
                ),
        )
        .child(
            // Left mini launcher info & play button
            column()
                .absolute()
                .left(units(10.))
                .top(units(24.))
                .gap(units(5.))
                .child(
                    div()
                        .text_size(units(8.5))
                        .line_height(units(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child("Bamboo"),
                )
                .child(
                    div()
                        .w(units(32.))
                        .h(units(3.))
                        .rounded_full()
                        .bg(muted_ink),
                )
                .child(
                    div()
                        .mt(units(2.))
                        .w(units(30.))
                        .h(units(11.))
                        .rounded(px(3.))
                        .bg(colors.accent),
                )
                .child(
                    row()
                        .mt(units(8.))
                        .gap(units(4.))
                        .child(
                            div()
                                .w(units(20.))
                                .h(units(10.))
                                .rounded(px(3.))
                                .bg(surface.opacity(0.85)),
                        )
                        .child(
                            div()
                                .w(units(20.))
                                .h(units(10.))
                                .rounded(px(3.))
                                .bg(surface.opacity(0.85)),
                        ),
                ),
        )
        .child(
            // Right mini 3D island thumbnail
            img(island)
                .object_fit(ObjectFit::Contain)
                .absolute()
                .right(units(2.))
                .bottom(units(4.))
                .w(units(84.))
                .h(units(68.)),
        )
}

fn system_split_preview() -> Div {
    let light: gpui_kit::Hsla = rgb(0xf2f4f2).into();
    let dark: gpui_kit::Hsla = rgb(0x111715).into();

    div().size_full().bg(dark).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let mut left = PathBuilder::fill();
                let top_cut = bounds.left() + bounds.size.width * 0.58;
                let bottom_cut = bounds.left() + bounds.size.width * 0.42;

                left.move_to(bounds.origin);
                left.line_to(point(top_cut, bounds.top()));
                left.line_to(point(bottom_cut, bounds.bottom()));
                left.line_to(point(bounds.left(), bounds.bottom()));
                left.close();

                if let Ok(path) = left.build() {
                    window.paint_path(path, light);
                }
            },
        )
        .size_full(),
    )
}

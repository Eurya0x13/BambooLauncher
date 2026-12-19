use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, IntoElement, ParentElement as _, Pixels,
    Styled as _, Window, div, px, rgb,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, ControlSize, FormDialog, IconName, control_glyph, icon,
    menu_field, palette, square_slider, text_field, toggle, tokens::*,
};
use crate::desktop::widgets::{column, focus_text_on_desktop, mark, muted, row};

use super::super::game::setting_row;
use super::{
    AppShell, Background, ColorDialog, InputState, InstanceView, PALETTES, RangeControl,
    ThemePreference,
};

const PREVIEW_INSTANCES: [(&str, &str, &str); 2] = [
    ("竹林生存", "1.21.4 - 原版", "desktop/version-release.png"),
    ("红石工坊", "1.20.1 - Fabric", "desktop/loader-fabric.png"),
];

impl AppShell {
    pub(crate) fn appearance_page(&self, width: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let state = &self.appearance;
        let saved = state.saved;
        let colors = palette(cx);
        let surface = state.workspace_surface(cx);
        let narrow = width < px(760.) * state.ui_scale();

        let modes = row().flex_wrap().children(
            [
                ThemePreference::Light,
                ThemePreference::Dark,
                ThemePreference::System,
            ]
            .map(|mode| {
                let (id, label, glyph) = match mode {
                    ThemePreference::Light => ("light", tr!("浅色"), IconName::Sun),
                    ThemePreference::Dark => ("dark", tr!("深色"), IconName::Moon),
                    ThemePreference::System => ("system", tr!("跟随系统"), IconName::Monitor),
                };

                Button::labeled_icon(id, label, glyph)
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .selected_on_panel(mode == saved.mode, surface)
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.set_theme(mode, window, cx)),
                    )
            }),
        );
        let swatches =
            row()
                .gap(SPACE_S1)
                .flex_wrap()
                .children(
                    PALETTES
                        .into_iter()
                        .enumerate()
                        .map(|(index, (seed, name))| {
                            let choice = (index != 0).then_some(seed);
                            let selected = saved.accent == choice;

                            Button::with_content(
                                ("appearance-swatch", index),
                                tr!(name),
                                swatch(seed, selected, cx),
                            )
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .padding(px(0.), px(0.))
                            .size(ControlSize::Small)
                            .selected_in_content(selected)
                            .when(cfg!(target_os = "android"), |button| {
                                button.fill_height(CONTROL_ANDROID_MIN_TARGET_DP)
                            })
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.appearance.saved.accent = choice;
                                    view.apply_theme(window, cx);
                                    view.save_appearance(cx);
                                },
                            ))
                        }),
                );
        let custom = saved
            .accent
            .filter(|active| !PALETTES.iter().any(|(seed, _)| seed == active));
        let custom_color = Button::with_content(
            "appearance-custom-color",
            tr!("自定义颜色"),
            row()
                .gap(SPACE_S2)
                .when_some(custom, |row, seed| row.child(color_chip(seed)))
                .children(custom.is_none().then(|| icon(IconName::Plus)))
                .child(tr!("自定义颜色")),
        )
        .tile()
        .variant(ButtonVariant::Outline)
        .selected_on_panel(custom.is_some(), surface)
        .track_focus(&state.color_trigger)
        .on_click(cx.listener(|view, _, window, cx| view.open_accent_dialog(window, cx)));
        let theme = column()
            .gap_0()
            .child(
                setting_row(
                    tr!("显示模式"),
                    tr!("跟随系统时，界面随设备外观自动切换。"),
                    modes,
                    cx,
                )
                .border_t(px(0.)),
            )
            .child(setting_row(
                tr!("主题配色"),
                tr!("8 款预设颜色"),
                row()
                    .flex_wrap()
                    .justify_end()
                    .gap(SPACE_S3)
                    .child(swatches)
                    .child(
                        row()
                            .border_l(STROKE_DIVIDER)
                            .border_color(colors.border)
                            .pl(SPACE_S3)
                            .child(custom_color),
                    ),
                cx,
            ));

        let display = column()
            .gap_0()
            .when(!narrow, |card| card.flex_row())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        setting_row(
                            tr!("界面缩放"),
                            "",
                            range_control(
                                &state.scale,
                                "界面缩放",
                                format!("{:.0}%", state.scale.state.read(cx).value().end()),
                                true,
                            ),
                            cx,
                        )
                        .border_t(px(0.)),
                    )
                    .child(setting_row(
                        tr!("实例默认视图"),
                        "",
                        row().gap(SPACE_S2).children(
                            [(InstanceView::Grid, "网格"), (InstanceView::List, "列表")].map(
                                |(value, label)| {
                                    Button::new(label, tr!(label))
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .selected_on_panel(value == saved.instance_view, surface)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.appearance.saved.instance_view = value;
                                            view.save_appearance(cx);
                                        }))
                                },
                            ),
                        ),
                        cx,
                    ))
                    .child(setting_row(
                        tr!("紧凑模式"),
                        tr!("缩小实例图标和行内间距。"),
                        toggle(
                            "compact-instances",
                            tr!("紧凑模式"),
                            saved.compact,
                            false,
                            cx.listener(|view, checked, _, cx| {
                                view.appearance.saved.compact = *checked;
                                view.save_appearance(cx);
                            }),
                        ),
                        cx,
                    )),
            )
            .child(
                column()
                    .gap(SPACE_S2)
                    .p(SPACE_S4)
                    .border_color(colors.border)
                    .when_else(
                        narrow,
                        |panel| panel.border_t(STROKE_DIVIDER),
                        |panel| panel.w(px(310.)).border_l(STROKE_DIVIDER),
                    )
                    .child(TEXT_LABEL.apply(div().child(tr!("实例预览"))))
                    .child(self.instance_view_preview(cx)),
            );

        let font_motion = column()
            .gap_0()
            .child(
                setting_row(
                    tr!("自定义字体"),
                    tr!("Google Sans - TTF 和 OTF 支持待接入。"),
                    Button::new("appearance-font", tr!("选择字体"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(true)),
                    cx,
                )
                .border_t(px(0.)),
            )
            .child(setting_row(
                tr!("减弱动画"),
                tr!("即时切换页面和控件，保留进度提示。首次使用时跟随系统。"),
                toggle(
                    "appearance-reduce-motion",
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
                ),
                cx,
            ));
        let material = column().gap_0().child(
            setting_row(
                tr!("窗口材质"),
                tr!("当前使用默认材质。亚克力和云母待接入，需系统支持。"),
                Button::with_content(
                    "appearance-window-material",
                    tr!("窗口材质"),
                    row()
                        .w_full()
                        .justify_between()
                        .child(tr!("默认"))
                        .child(icon(IconName::ChevronDown)),
                )
                .tile()
                .min_width(px(150.))
                .variant(ButtonVariant::Outline)
                .state(ButtonState::disabled_if(true)),
                cx,
            )
            .border_t(px(0.)),
        );
        #[cfg(not(target_os = "android"))]
        let material = {
            use super::LaunchAction;
            let current = state
                .after_launch
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or_default();

            material.child(setting_row(
                tr!("游戏启动后"),
                match current {
                    LaunchAction::Exit=>tr!("退出后不再记录时长和游戏结果。联机、下载或自动备份需要启动器时将保持打开。"),
                    LaunchAction::Hide=>tr!("隐藏到最后一个游戏退出，随后恢复启动器。"),
                    _=>tr!("游戏就绪后再处理窗口。启动失败时保持打开。"),
                },
                div().w(ui_length(px(150.))).child(menu_field(
                    "appearance-after-launch",
                    tr!("游戏启动后"),
                    &state.after_launch,
                    tr!("保持打开"),
                    None,
                    cx,
                )),
                cx,
            )).when(current==LaunchAction::Minimize, |card|card.child(setting_row(
                tr!("游戏结束后恢复窗口"),
                tr!("最后一个游戏结束时请求系统恢复启动器。"),
                toggle(
                    "restore-after-game",
                    tr!("游戏结束后恢复窗口"),
                    saved.restore_window,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.appearance.saved.restore_window = *checked;
                        view.save_appearance(cx);
                    }),
                ),
                cx,
            )))
        };

        column()
            .w_full()
            .gap(SPACE_S4)
            .child(self.settings_group("01", tr!("界面主题"), cx).child(theme))
            .child(self.wallpaper_section(cx))
            .child(
                self.settings_group("03", tr!("布局与显示"), cx)
                    .child(display),
            )
            .child(
                self.settings_group("04", tr!("字体与动效"), cx)
                    .child(font_motion),
            )
            .child(self.settings_group("05", tr!("窗口"), cx).child(material))
    }

    fn wallpaper_section(&self, cx: &Context<Self>) -> Div {
        let state = &self.appearance;
        let saved = state.saved;
        let enabled = saved.background != Background::Solid;
        let content = column()
            .gap_0()
            .child(
                setting_row(
                    tr!("背景来源"),
                    match saved.background {
                        Background::Solid => tr!("使用当前主题的背景色。"),
                        Background::Builtin => tr!("竹林烟岚"),
                        Background::Custom => tr!("使用本地图片。"),
                    },
                    row()
                        .flex_wrap()
                        .children((saved.background == Background::Custom).then(|| {
                            Button::new("choose-wallpaper", tr!("选择图片"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .state(ButtonState::disabled_if(state.pick_in_progress))
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.choose_wallpaper(window, cx)
                                }))
                        }))
                        .child(div().w(ui_length(px(150.))).child(menu_field(
                            "appearance-background-source",
                            tr!("背景来源"),
                            &state.source,
                            tr!("纯色"),
                            None,
                            cx,
                        ))),
                    cx,
                )
                .border_t(px(0.)),
            )
            .child(setting_row(
                tr!("背景不透明度"),
                "",
                range_control(
                    &state.opacity,
                    "背景不透明度",
                    format!("{}%", saved.opacity),
                    enabled,
                ),
                cx,
            ))
            .child(setting_row(
                tr!("背景模糊"),
                "",
                range_control(
                    &state.blur,
                    "背景模糊",
                    format!("{} px", saved.blur),
                    enabled,
                ),
                cx,
            ));

        self.settings_group("02", tr!("背景与壁纸"), cx)
            .child(content)
    }

    fn instance_view_preview(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.appearance;
        let compact = state.compact_instances();

        if state.instance_grid() {
            return row()
                .gap(SPACE_S2)
                .children((0..PREVIEW_INSTANCES.len()).map(|index| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .p(SPACE_S2)
                        .border(STROKE_DIVIDER)
                        .border_color(palette(cx).border)
                        .child(instance_sample(index, compact, true, cx))
                }))
                .into_any_element();
        }

        let row_height = if compact { px(44.) } else { px(52.) };

        let colors = palette(cx);

        column()
            .gap_0()
            .border(STROKE_CONTROL)
            .border_color(colors.border_control)
            .children((0..PREVIEW_INSTANCES.len()).map(|index| {
                row()
                    .min_h(ui_length(row_height))
                    .px(SPACE_S3)
                    .when(index > 0, |row| {
                        row.border_t(STROKE_DIVIDER).border_color(colors.border)
                    })
                    .child(instance_sample(index, compact, false, cx))
            }))
            .into_any_element()
    }

    #[cfg(target_os = "android")]
    pub(crate) fn layout_button(&self, cx: &Context<Self>) -> Button {
        Button::topbar_icon(
            "layout-management",
            tr!("布局管理"),
            IconName::PanelsTopLeft,
        )
        .track_focus(&self.appearance.layout_trigger)
        .on_click(cx.listener(|view, _, window, cx| {
            view.appearance.layout_dialog_open = true;
            view.appearance.layout_focus.focus(window, cx);
            cx.notify();
        }))
    }

    pub(crate) fn appearance_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.appearance;
        let owner = cx.weak_entity();

        if let Some(dialog) = state.color_dialog.as_ref() {
            let body =
                column()
                    .w_full()
                    .child(text_field(
                        "custom-accent-hex",
                        tr!("十六进制颜色"),
                        &dialog.input,
                        dialog.error.then(|| tr!("请输入 #RRGGBB 格式的颜色。")),
                        cx,
                    ))
                    .child(
                        row()
                            .justify_end()
                            .child(
                                Button::new("cancel-accent", tr!("取消"))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.close_accent_dialog(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("apply-accent", tr!("应用"))
                                    .tile()
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.apply_accent(window, cx)
                                    })),
                            ),
                    );
            return Some(
                FormDialog::new(tr!("自定义颜色"), &dialog.focus)
                    .render(
                        body,
                        move |window, cx| {
                            let _ =
                                owner.update(cx, |view, cx| view.close_accent_dialog(window, cx));
                        },
                        window,
                        cx,
                    )
                    .into_any_element(),
            );
        }

        if !state.layout_dialog_open {
            return None;
        }

        let close = Button::icon_only("close-layout-management", tr!("关闭"), IconName::Close)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, window, cx| view.close_layout_dialog(window, cx)));
        let colors = palette(cx);
        let current = row()
            .min_h(px(52.))
            .px(SPACE_S3)
            .border(STROKE_CONTROL)
            .border_color(colors.accent)
            .bg(colors.surface_selected)
            .text_color(colors.on_selected)
            .child(icon(IconName::PanelsTopLeft))
            .child(TEXT_LABEL.apply(div().flex_1().child(tr!("Bamboo 默认布局"))))
            .child(
                TEXT_CAPTION.apply(
                    row()
                        .gap(SPACE_S1)
                        .child(icon(IconName::Check))
                        .child(tr!("使用中")),
                ),
            );
        let actions = row()
            .justify_between()
            .child(
                Button::new("delete-layout", tr!("删除"))
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(true)),
            )
            .child(
                row()
                    .gap(SPACE_S2)
                    .child(
                        Button::new("import-layout", tr!("导入"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(true)),
                    )
                    .child(
                        Button::new("apply-layout", tr!("应用"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .state(ButtonState::disabled_if(true)),
                    ),
            );

        Some(
            FormDialog::new(tr!("布局管理"), &state.layout_focus)
                .trailing(close)
                .render(
                    column()
                        .child(current)
                        .child(muted(tr!("第三方布局导入待接入。"), cx))
                        .child(actions),
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| view.close_layout_dialog(window, cx));
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }

    pub(in crate::desktop) fn has_appearance_dialog(&self) -> bool {
        self.appearance.color_dialog.is_some() || self.appearance.layout_dialog_open
    }

    pub(in crate::desktop) fn close_appearance_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.appearance.color_dialog.is_some() {
            self.close_accent_dialog(window, cx);
            return true;
        }

        if self.appearance.layout_dialog_open {
            self.close_layout_dialog(window, cx);
            return true;
        }

        false
    }

    fn close_layout_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.appearance.layout_dialog_open = false;
        self.appearance.layout_trigger.focus(window, cx);
        cx.notify();
    }

    fn open_accent_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let seed = self.appearance.saved.accent.unwrap_or(PALETTES[0].0);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(format!("#{seed:06X}")));
        let focus = cx.focus_handle();

        focus_text_on_desktop(&input, &focus, window, cx);
        self.appearance.color_dialog = Some(ColorDialog {
            focus,
            input,
            error: false,
        });
        cx.notify();
    }

    fn close_accent_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.appearance.color_dialog = None;
        self.appearance.color_trigger.focus(window, cx);
        cx.notify();
    }

    fn apply_accent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.appearance.color_dialog.as_mut() else {
            return;
        };

        let value = dialog.input.read(cx).value();
        let parsed = value
            .trim()
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok());

        let Some(seed) = parsed else {
            dialog.error = true;
            cx.notify();
            return;
        };

        self.appearance.saved.accent = (seed != PALETTES[0].0).then_some(seed);
        self.apply_theme(window, cx);
        self.close_accent_dialog(window, cx);
        self.save_appearance(cx);
    }
}

fn color_chip(seed: u32) -> Div {
    div().size(ui_length(px(24.))).bg(rgb(seed))
}

fn swatch(seed: u32, selected: bool, cx: &App) -> Div {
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
    let colors = palette(cx);

    div()
        .size(ui_length(px(32.)))
        .flex()
        .items_center()
        .justify_center()
        .when(selected, |ring| {
            ring.border(STROKE_FOCUS).border_color(colors.accent)
        })
        .child(
            color_chip(seed)
                .flex()
                .items_center()
                .justify_center()
                .text_color(tick)
                .children(
                    selected
                        .then(|| control_glyph(IconName::Check, px(14.)).size(ui_length(px(14.)))),
                ),
        )
}

fn range_control(control: &RangeControl, label: &'static str, value: String, enabled: bool) -> Div {
    row()
        .w(px(224.))
        .max_w_full()
        .gap(SPACE_S2)
        .child(
            div().flex_1().min_w_0().child(
                square_slider(&control.state, &control.focus, tr!(label)).disabled(!enabled),
            ),
        )
        .child(TEXT_LABEL.apply(div().w(px(52.)).text_right().child(value)))
}

fn instance_sample(index: usize, compact: bool, grid: bool, cx: &App) -> Div {
    let (name, info, image) = PREVIEW_INSTANCES[index];

    row()
        .gap(if compact { SPACE_S1 } else { SPACE_S2 })
        .when(grid, |row| row.flex_col().items_start())
        .child(mark(
            Some(image),
            IconName::Package,
            if compact { px(22.) } else { px(30.) },
            cx,
        ))
        .child(
            column()
                .flex_1()
                .gap_0()
                .child(TEXT_LABEL.apply(div().text_ellipsis().child(tr!(name))))
                .child(TEXT_CAPTION.apply(
                    muted(crate::i18n::translation(info).unwrap_or(info), cx).text_ellipsis(),
                )),
        )
}

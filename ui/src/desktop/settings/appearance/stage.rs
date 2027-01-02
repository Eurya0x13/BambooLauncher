//! The appearance page previews the same scene stills and wallpaper as the launcher.
use gpui_kit::{
    App, Context, Div, IntoElement, ObjectFit, ParentElement as _, Styled as _, StyledImage as _,
    Window, div, img, prelude::FluentBuilder as _, relative,
};

use super::super::cards;
use super::{AppShell, Background, PALETTES, RangeControl, ThemePreference, theme_palette};
use crate::design_system::{
    Appearance, Button, ButtonMotion, ButtonState, ButtonVariant, Continuous as _, Curve, IconName,
    loading_spinner, palette, segmented, square_slider, toggle, tokens::*,
};
use crate::desktop::{
    staging::units,
    widgets::{column, row},
};
use bamboo_ui_widgets::settings::{Select, SettingRow, custom_color, preview_choice, swatch};

impl AppShell {
    pub(in crate::desktop::settings) fn appearance_stage_body(
        &self,
        width: f32,
        _window: &mut Window,
        cx: &Context<Self>,
    ) -> cards::Groups {
        let inner = self.settings_layout().inner_width(width);
        let scale_width = SettingRow::content_width(inner, Some(IconName::Maximize));
        let theme = self.theme_controls(inner, cx);
        let display = self
            .settings_group(tr!("显示与动效"), cx)
            .with_symbols()
            .child(
                self.setting_row(tr!("界面缩放"), self.scale_row(scale_width, cx))
                    .icon(IconName::Maximize),
            )
            .child(
                self.setting_row(
                    tr!("减弱动画"),
                    SettingRow::control(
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
                )
                .icon(IconName::Feather),
            );
        #[cfg(not(target_os = "android"))]
        let display = self.after_launch_stage_rows(display, inner, _window, cx);
        #[cfg(target_os = "android")]
        let display = {
            use bamboo_design::android::{HapticProfile, set_profile};
            let current = self.appearance.saved.haptics;
            let title = tr!("触觉反馈");
            let labels = [
                (HapticProfile::IosLike, "轻柔"),
                (HapticProfile::Rich, "丰富"),
                (HapticProfile::Off, "关闭振动"),
            ];
            let options = Select::picker(
                SettingRow::content_width(inner, Some(IconName::Hand)),
                "launcher-haptics",
                title,
                match current {
                    HapticProfile::IosLike => tr!("轻柔"),
                    HapticProfile::Rich => tr!("丰富"),
                    HapticProfile::Off => tr!("关闭振动"),
                }
                .into(),
                labels.map(|(value, key)| super::Choice::localized(value, key)),
                current,
                cx.listener(|view, value, _, cx| {
                    if view.appearance.saved.haptics != *value {
                        view.appearance.saved.haptics = *value;
                        set_profile(cx, *value);
                        view.save_appearance(cx);
                    }
                }),
            );
            let body = SettingRow::control(
                title,
                tr!("丰富模式增强滑动和确认反馈，打开菜单时也会振动。游戏内振动单独设置。"),
                options,
                cx,
            );
            display.child(self.setting_row(title, body).icon(IconName::Hand))
        };
        let display = display.child(
            self.setting_row(
                tr!("紧凑模式"),
                SettingRow::control(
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
            )
            .icon(IconName::LayoutGrid),
        );

        vec![
            (cards::Group::Theme, theme),
            (cards::Group::Wallpaper, self.wallpaper_controls(inner, cx)),
            (cards::Group::Display, display.build()),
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
                        let button = preview_choice(
                            ("stage-theme-mode", index),
                            label,
                            glyph,
                            selected,
                            width,
                            c,
                            move |f| launcher_sample(mode, saved.accent, world, width < 468., f),
                        )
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
                    swatch(
                        ("stage-swatch", index),
                        tr!(name),
                        seed,
                        selected,
                        self.appearance.compact,
                        c,
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        // MochiSeedSwatch ticks on activation, even for the current seed.
                        #[cfg(target_os = "android")]
                        if window.last_input_was_touch() && bamboo_design::android::launcher(cx) {
                            view.appearance.swatch_ticks[index].tick(cx);
                        }
                        if super::page::accent_changed(view.appearance.saved.accent, seed) {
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
        let custom_button = custom_color(
            "stage-custom-accent",
            tr!("自定义颜色"),
            tr!("自定义"),
            custom,
            c,
        )
        .track_focus(&self.appearance.color_trigger)
        .on_click(cx.listener(|view, _, window, cx| {
            #[cfg(target_os = "android")]
            if window.last_input_was_touch() && bamboo_design::android::launcher(cx) {
                view.appearance.custom_ticks.tick(cx);
            }
            view.open_accent_dialog(window, cx);
        }));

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
                    r.child(SettingRow::label(tr!("主题配色"), cx).flex_1())
                })
                .child(swatches)
                .child(custom_button);
            (heading, colors)
        };

        let choices = column()
            .py(ui_length(SPACE_S4))
            .gap(ui_length(SPACE_S4))
            .child(self.setting_row(tr!("界面主题"), self.theme_samples(width, cx)))
            .child(self.setting_row(tr!("主题配色"), colors));
        self.settings_section(cx)
            .header(title)
            .child(choices)
            .build()
    }

    fn wallpaper_controls(&self, width: f32, cx: &Context<Self>) -> Div {
        let state = &self.appearance;
        let saved = state.saved;
        let c = palette(cx);
        let active = saved.background != Background::Solid;
        let wide = width >= BREAKPOINT_WALLPAPER_TABS;
        let options = if wide {
            let labels = Background::OPTIONS.map(|(_, key)| (None, tr!(key)));
            let selected = Background::OPTIONS
                .iter()
                .position(|(value, _)| *value == saved.background)
                .unwrap_or_default();
            segmented(
                "stage-background",
                tr!("背景来源"),
                &labels,
                selected,
                cx.listener(|view, index: &usize, window, cx| {
                    let source = Background::OPTIONS[*index].0;
                    view.set_background(source, window, cx);
                }),
                cx,
            )
            .into_any_element()
        } else {
            let (source, caption) = Background::OPTIONS
                .into_iter()
                .find(|(value, _)| *value == saved.background)
                .unwrap_or(Background::OPTIONS[0]);
            Select::picker(
                width,
                "stage-background-type",
                tr!("背景来源"),
                tr!(caption).into(),
                Background::OPTIONS.map(|(value, key)| super::Choice::localized(value, key)),
                source,
                cx.listener(|view, source, window, cx| view.set_background(*source, window, cx)),
            )
            .into_any_element()
        };

        let title = SettingRow::line()
            .child(SettingRow::label(tr!("背景"), cx))
            .child(options);
        let slider = |title, control: &RangeControl, value: String| {
            SettingRow::slider(
                title,
                "",
                value,
                square_slider(&control.state, &control.focus, title).disabled(!active),
                cx,
            )
        };
        let ranges = [
            slider(
                tr!("不透明度"),
                &state.opacity,
                format!("{}%", saved.opacity),
            ),
            slider(tr!("模糊"), &state.blur, format!("{} px", saved.blur)),
        ];
        // The page switches to solid immediately. Only the outgoing preview uses the cache.
        let image = state.backdrop().or_else(|| {
            let (_, image) = state.wallpaper.as_ref()?.rendered.as_ref()?;
            Some((image.clone(), f32::from(saved.opacity) / 100.))
        });
        let preview = div()
            .relative()
            .w_full()
            .h(ui_length(METRIC_WALLPAPER_PREVIEW))
            .overflow_hidden()
            .bg(c.canvas)
            .g2(Curve::Control)
            .when_some(image, |frame, (image, opacity)| {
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
                            .top(ui_length(SPACE_S2))
                            .right(ui_length(SPACE_S2))
                            .p(ui_length(SPACE_TIGHT))
                            .bg(c.surface)
                            .rounded_full()
                            .child(loading_spinner(ICON_INLINE, cx)),
                    )
                },
            );
        let controls = WallpaperControls {
            width,
            active,
            preview,
            ranges,
        };
        let choose = active.then(|| {
            row().pt(ui_length(SPACE_S3)).justify_end().child(
                Button::labeled_icon("stage-choose-wallpaper", tr!("更换图片"), IconName::Image)
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(state.pick_in_progress))
                    .on_click(cx.listener(|view, _, window, cx| view.choose_wallpaper(window, cx))),
            )
        });

        let body = column()
            .gap_0()
            .child(controls)
            .child(crate::design_system::disclosure_body(
                "wallpaper-choose",
                choose,
            ));
        self.settings_panel(cx)
            .gap(ui_length(SPACE_S3))
            .child(self.setting_row(tr!("背景与壁纸"), title))
            .child(self.setting_row(tr!("不透明度"), body))
    }

    fn scale_row(&self, width: f32, cx: &Context<Self>) -> Div {
        let state = &self.appearance.scale;
        let current = state.state.read(cx).value().end().round() as u8;
        let options = Select::picker(
            width,
            "stage-ui-scale",
            tr!("界面缩放"),
            format!("{current}%").into(),
            (80..=150)
                .step_by(5)
                .map(|value| super::Choice::new(value, format!("{value}%")))
                .collect::<Vec<_>>(),
            current,
            cx.listener(|view, value, window, cx| view.set_scale(*value, window, cx)),
        );
        SettingRow::slider_with_control(
            tr!("界面缩放"),
            "",
            options,
            square_slider(&state.state, &state.focus, tr!("界面缩放"))
                .commit_on_release(f32::from(self.appearance.saved.scale)),
            cx,
        )
    }

    #[cfg(not(target_os = "android"))]
    fn after_launch_stage_rows(
        &self,
        rows: bamboo_ui_widgets::settings::Section,
        inner: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> bamboo_ui_widgets::settings::Section {
        use super::LaunchAction;

        let state = &self.appearance;
        let saved = state.saved;
        let current = saved.after_launch.supported(window);
        let detail = match current {
            LaunchAction::Exit => tr!("联机、下载或自动备份运行期间仍会保持打开"),
            LaunchAction::Hide => tr!("隐藏到最后一个游戏退出后自动恢复"),
            _ => "",
        };

        let title = tr!("启动游戏后");
        let option = Select::row(
            SettingRow::content_width(inner, Some(IconName::Play)),
            "stage-after-launch",
            title,
            detail,
            &state.after_launch,
            state.launch_choices.clone(),
            cx,
        );
        let restore = self
            .setting_row(
                tr!("游戏结束后恢复窗口"),
                SettingRow::control(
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
            )
            .icon(IconName::ArchiveRestore);
        rows.child_disclosure(
            "stage-restore-row",
            current == LaunchAction::Minimize,
            self.setting_row(title, option).icon(IconName::Play),
            vec![restore.into_any_element()],
        )
    }
}

#[derive(IntoElement)]
struct WallpaperControls {
    width: f32,
    active: bool,
    preview: Div,
    ranges: [Div; 2],
}

impl gpui_kit::RenderOnce for WallpaperControls {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::design_system::selection_amount(
            "wallpaper-preview".into(),
            self.active,
            window,
            cx,
        );
        let wide = self.width >= BREAKPOINT_WALLPAPER_TABS;
        let [opacity, blur] = self.ranges;
        if !wide {
            return column()
                .gap_0()
                .w_full()
                .when(t > 0., |body| {
                    body.child(
                        div()
                            .h(ui_length((METRIC_WALLPAPER_PREVIEW + SPACE_S5) * t))
                            .overflow_hidden()
                            .opacity(t)
                            .child(self.preview),
                    )
                })
                .child(column().gap_0().child(opacity).child(blur));
        }

        // Unstack only after the preview leaves, so neither slider crosses the other.
        let stack = (t * 2.).min(1.);
        let reveal = (t * 2. - 1.).max(0.);
        let rem = window.rem_size();
        let height = SettingRow::slider_height(window);
        let preview_height = ui_length(METRIC_WALLPAPER_PREVIEW).to_pixels(rem);
        let extra = (preview_height - height * 2.).max(gpui_kit::Pixels::ZERO);
        let side = (self.width + logical::SPACE_S7) * 0.5 * (1. - reveal);
        let preview = (self.width * 0.34).min(280.);
        let inset = (preview + logical::SPACE_S5) * reveal;
        let ranges = column()
            .gap_0()
            .ml(units(inset))
            .child(opacity.flex_none().mr(units(side)))
            .child(blur.flex_none().ml(units(side)).mt(height * (stack - 1.)));
        row()
            .relative()
            .gap_0()
            .py(extra * (0.5 * reveal))
            .when(reveal > 0., |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .w(units(preview * reveal))
                        .h(preview_height)
                        .overflow_hidden()
                        .opacity(reveal)
                        .child(self.preview.w(units(preview))),
                )
            })
            .child(ranges.flex_1())
    }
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
    let colors = theme_palette(left, accent);
    let island = bamboo_ui_home::stage::still(world, night, true);
    let lift = f.icon_hover * 4. - f.icon_depth * 3.;
    let bar = |w, h, color: gpui_kit::Hsla| div().w(units(w)).h(units(h)).bg(color).g2(Curve::Pill);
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
                    .bg(theme_palette(Appearance::Dark, accent).canvas)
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
                    .child(SettingRow::label(text, cx))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::page::{accent_changed, parse_accent};
    use super::PALETTES;

    #[test]
    fn reapplying_the_effective_accent_does_not_commit_a_change() {
        let default = PALETTES[0].0;
        let other = PALETTES[1].0;
        assert!(!accent_changed(None, default));
        assert!(!accent_changed(Some(default), default));
        assert!(!accent_changed(Some(other), other));
        assert!(accent_changed(None, other));
        assert!(accent_changed(Some(other), default));
    }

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

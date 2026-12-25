//! cargo run --profile fast -p bamboo-launcher --example gallery

use std::sync::Arc;

use bamboo_design::design_system::{tokens::*, *};
use bamboo_ui_assets::LauncherAssets;
use bamboo_ui_widgets::{column, detail_section, muted, panel_on, row};
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Div, Entity, FocusHandle, IntoElement, ObjectFit,
    ParentElement as _, Render, RenderImage, ScrollHandle, Styled as _, StyledImage as _,
    TitlebarOptions, Window, WindowBounds, WindowOptions, application, div, img, init, open_window,
    px, size, transparent_black,
};

fn main() {
    application().with_assets(LauncherAssets).run(|cx| {
        init(cx);
        register_fonts(cx);
        Appearance::Light.apply(cx);

        let bounds = Bounds::centered(None, size(px(1120.), px(760.)), cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Bamboo UI Gallery".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(420.), px(360.))),
            ..Default::default()
        };

        open_window(options, cx, |window, cx| {
            cx.new(|cx| Gallery::new(window, cx))
        })
        .expect("open component gallery");
        cx.activate(true);
    });
}

struct Gallery {
    name: Entity<InputState>,
    search: Entity<InputState>,
    loader: Entity<SelectFieldState<usize>>,
    slider: Entity<SliderState>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    wallpaper: Option<Arc<RenderImage>>,
    backdrop: bool,
    narrow: bool,
    accent: bool,
    checked: bool,
    enabled: bool,
    percent: f32,
    state: usize,
    last_action: &'static str,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(64.)
        });
        cx.subscribe(&slider, |view, _, event, cx| {
            if let SliderEvent::Change(value) = event {
                view.percent = value.end();
                cx.notify();
            }
        })
        .detach();

        let name = cx.new(|cx| InputState::new(window, cx).default_value("Bamboo"));
        cx.subscribe(&name, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let choices = ["原版", "Fabric", "NeoForge", "Quilt"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| Choice::new(index, name))
            .collect();

        Self {
            name,
            search: cx.new(|cx| InputState::new(window, cx).placeholder("输入实例名称")),
            loader: new_select(choices, 1, window, cx),
            slider,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            wallpaper: bamboo_ui_wallpaper::first_frame(None, 2),
            backdrop: false,
            narrow: false,
            accent: false,
            checked: true,
            enabled: true,
            percent: 64.,
            state: 0,
            last_action: "点击按钮可查看反馈",
        }
    }

    fn apply_theme(&self, mode: Appearance, cx: &mut App) {
        let mut colors = mode.default_palette();

        if self.accent {
            colors = accent_palette(mode, colors, 0xc94064);
        }

        mode.apply_palette(colors, cx);
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        let dark = matches!(Appearance::current(cx), Appearance::Dark);
        let actions = row()
            .gap(SPACE_S2)
            .flex_wrap()
            .child(
                Button::new("dark", "深色")
                    .tile()
                    .selected(dark)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let mode = if dark {
                            Appearance::Light
                        } else {
                            Appearance::Dark
                        };
                        view.apply_theme(mode, cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("accent", "莓红")
                    .tile()
                    .selected(self.accent)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.accent = !view.accent;
                        view.apply_theme(Appearance::current(cx), cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("wallpaper", "壁纸")
                    .tile()
                    .selected(self.backdrop)
                    .state(ButtonState::disabled_if(self.wallpaper.is_none()))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.backdrop = !view.backdrop;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("compact", "窄屏")
                    .tile()
                    .selected(self.narrow)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.narrow = !view.narrow;
                        cx.notify();
                    })),
            );

        row()
            .flex_wrap()
            .justify_between()
            .child(
                row()
                    .child(bamboo_mark(cx))
                    .child(TEXT_H1.apply(div().child("组件预览"))),
            )
            .child(actions)
    }

    fn section(&self, glyph: IconName, title: &'static str, cx: &App) -> Div {
        let opacity = if self.backdrop { 0.8 } else { 1. };

        panel_on(palette(cx).surface.opacity(opacity), cx)
            .flex_shrink_0()
            .child(detail_section(self.backdrop, glyph, title, cx))
    }

    fn buttons(&self, cx: &Context<Self>) -> Div {
        use ButtonVariant::*;

        let states = [
            ButtonState::Ready,
            ButtonState::Loading,
            ButtonState::Disabled,
        ];
        let samples = [
            ("启动游戏", Primary),
            ("复制实例", Secondary),
            ("查看详情", Outline),
            ("移除实例", DangerOutline),
            ("取消", Ghost),
            ("更多新闻", AccentGhost),
            ("继续安装", Warning),
            ("确认删除", Danger),
        ];
        let buttons = samples.into_iter().map(|(label, variant)| {
            Button::new(label, label)
                .tile()
                .variant(variant)
                .state(states[self.state])
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.last_action = label;
                    cx.notify();
                }))
        });

        self.section(IconName::Play, "按钮", cx)
            .child(tabs(
                "state",
                &["正常", "加载中", "禁用"],
                self.state,
                1.,
                cx.listener(|view, index, _, cx| {
                    view.state = *index;
                    cx.notify();
                }),
                cx,
            ))
            .child(row().flex_wrap().children(buttons))
            .child(TEXT_CAPTION.apply(muted(format!("操作反馈  /  {}", self.last_action), cx)))
    }

    fn fields(&self, cx: &App) -> Div {
        let clear = transparent_black();
        let error = self
            .name
            .read(cx)
            .value()
            .trim()
            .is_empty()
            .then_some("请输入实例名称");

        self.section(IconName::Pencil, "输入与选择", cx)
            .child(search_field_on(
                "search",
                "搜索",
                true,
                &self.search,
                clear,
                cx,
            ))
            .child(text_field_on(
                "name",
                "实例名称",
                &self.name,
                error,
                clear,
                cx,
            ))
            .child(select_field_on(
                "loader",
                "模组加载器",
                "选择加载器",
                &self.loader,
                clear,
                cx,
            ))
    }

    fn switches(&self, cx: &Context<Self>) -> Div {
        let checkbox = labeled_checkbox(
            "tags",
            "高亮标签",
            self.checked,
            false,
            cx.listener(|view, value, _, cx| {
                view.checked = *value;
                cx.notify();
            }),
        );
        let switch = toggle(
            "enabled",
            "启用滑块",
            self.enabled,
            false,
            cx.listener(|view, value, _, cx| {
                view.enabled = *value;
                cx.notify();
            }),
        );

        self.section(IconName::Check, "复选框与开关", cx)
            .child(row().flex_wrap().child(checkbox).child(labeled_checkbox(
                "locked",
                "已锁定",
                true,
                true,
                |_, _, _| {},
            )))
            .child(row().justify_between().child("启用滑块").child(switch))
            .child(
                row()
                    .child(div().flex_1().child(
                        square_slider(&self.slider, &self.focus, "进度").disabled(!self.enabled),
                    ))
                    .child(format!("{:.0}%", self.percent)),
            )
    }

    fn feedback(&self, cx: &App) -> Div {
        let statuses = [
            ("未安装", StatusTone::Neutral),
            ("下载中", StatusTone::Active),
            ("已安装", StatusTone::Success),
            ("有冲突", StatusTone::Warning),
            ("启动失败", StatusTone::Danger),
        ];

        let colors = palette(cx);
        let tag = |label: &'static str, selected: bool| {
            let (background, foreground) = if selected {
                (colors.accent_pressed, colors.on_accent)
            } else {
                (colors.surface_selected, colors.on_selected)
            };

            TEXT_CAPTION.apply(
                div()
                    .px(SPACE_S2)
                    .bg(background)
                    .g2(Curve::Chip)
                    .text_color(foreground)
                    .child(label),
            )
        };

        self.section(IconName::Activity, "状态与反馈", cx)
            .child(
                row()
                    .flex_wrap()
                    .children(statuses.map(|(label, tone)| status(label, tone, cx))),
            )
            .child(
                row()
                    .child(tag("Fabric", false))
                    .child(tag("轻量", self.checked))
                    .child(tag("多人", self.checked)),
            )
            .child(
                row()
                    .child(loading_spinner(ICON_SMALL, cx))
                    .child(format!("模拟下载  /  {:.0}%", self.percent)),
            )
            .child(progress("progress", "模拟下载", self.percent / 100., cx))
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(16.));

        let colors = palette(cx);
        let stacked = self.narrow || window.viewport_size().width < px(900.);
        let mut content = column().w_full().p(SPACE_S6).gap(SPACE_S4).mx_auto();

        if self.narrow {
            content = content.max_w(px(440.));
        }

        let pair = |first: Div, second: Div| {
            if stacked {
                column().child(first).child(second)
            } else {
                row()
                    .items_stretch()
                    .gap(SPACE_S4)
                    .child(first.flex_1())
                    .child(second.flex_1())
            }
        };

        let content = content
            .child(self.header(cx))
            .child(pair(self.buttons(cx), self.fields(cx)))
            .child(pair(self.switches(cx), self.feedback(cx)));

        let mut root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(colors.canvas)
            .text_color(colors.text);

        if self.backdrop
            && let Some(image) = &self.wallpaper
        {
            root = root.child(
                div().absolute().inset_0().overflow_hidden().child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.35),
                ),
            );
        }

        TEXT_BODY.apply(root.child(scrollable("gallery", &self.scroll, content).flex_1()))
    }
}

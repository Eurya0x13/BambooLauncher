//! cargo run --profile fast -p bamboo-launcher --features gallery --example gallery

#[path = "gallery/charts.rs"]
mod charts;
#[path = "gallery/effects.rs"]
mod effects;
#[path = "gallery/interactions.rs"]
mod interactions;
#[path = "gallery/pages.rs"]
mod pages;
#[path = "gallery/tasks.rs"]
mod tasks;
use std::sync::Arc;

use bamboo_design::design_system::{tokens::*, *};
use bamboo_ui_assets::LauncherAssets;
use bamboo_ui_widgets::{
    action::panel_action,
    card::Card,
    feedback::{self, EmptyLayout, EmptyState},
    list::ListRow,
    pagination::Pagination,
    settings::{Panel, Select, SettingRow, select_field},
    staging,
};
use bamboo_ui_widgets::{column, group_label, muted, panel_on, row};
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Div, Entity, FocusHandle, IntoElement, ObjectFit,
    ParentElement as _, Render, RenderImage, ScrollHandle, Styled as _, StyledImage as _,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, img, init, open_window, px, size,
    transparent_black,
};

fn main() {
    let platform = gpui_kit::platform::current_platform(false);
    let fonts = platform.text_system();
    let app = gpui_kit::Application::with_platform(platform);
    app.with_assets(LauncherAssets).run(move |cx| {
        bamboo_gpui_effects::install(cx, fonts);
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

        let opening = open_window(options, cx, |window, cx| {
            cx.new(|cx| Gallery::new(window, cx))
        });
        cx.spawn(async move |cx| {
            opening.await.expect("failed to open window");
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Demo {
    Effects,
    Charts,
    Tasks,
    Interactions,
}

struct Gallery {
    pages: Option<pages::PageDemo>,
    effects: effects::Effects,
    charts: charts::Charts,
    tasks: tasks::Tasks,
    interactions: interactions::Interactions,
    toasts: Entity<ToastHost>,
    marker: staging::TabViewport,
    scope: usize,
    page: usize,
    favorite: Option<usize>,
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
    tags: [bool; 3],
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

        let loader = new_select(choices, 1, window, cx);
        cx.subscribe(&loader, |_, _, _: &SelectEvent<_>, cx| cx.notify())
            .detach();

        Self {
            pages: pages::PageDemo::load(),
            effects: Default::default(),
            charts: charts::Charts::new(cx),
            tasks: tasks::Tasks::new(),
            interactions: interactions::Interactions::new(window, cx),
            toasts: cx.new(|_| ToastHost::default()),
            marker: staging::TabViewport::default(),
            scope: 0,
            page: 0,
            favorite: None,
            name,
            search: cx.new(|cx| InputState::new(window, cx).placeholder("输入实例名称")),
            loader,
            slider,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            wallpaper: std::env::args_os().nth(1).and_then(|path| {
                let image = bamboo_ui_wallpaper::open(std::path::Path::new(&path)).ok()?;
                Some(bamboo_ui_wallpaper::render(&image, 2))
            }),
            backdrop: false,
            narrow: false,
            accent: false,
            checked: true,
            tags: [false, true, true],
            enabled: true,
            percent: 64.,
            state: 0,
            last_action: "点击按钮可查看反馈",
        }
    }

    fn apply_theme(&self, mode: Appearance, cx: &mut App) {
        let colors = mode.palette_for(self.accent.then_some(0xc94064));
        mode.apply_palette(colors, cx);
    }

    fn header(&self, cx: &Context<Self>) -> Div {
        let dark = matches!(Appearance::current(cx), Appearance::Dark);
        let tabs = [
            (
                Demo::Effects,
                "show-effects",
                "内容变换",
                self.effects.visible,
            ),
            (
                Demo::Charts,
                "show-charts",
                "图表与仪表",
                self.charts.visible,
            ),
            (Demo::Tasks, "show-tasks", "任务与反馈", self.tasks.visible),
            (
                Demo::Interactions,
                "show-interactions",
                "交互",
                self.interactions.visible,
            ),
        ];
        let demos = row().gap(SPACE_S2).flex_wrap().min_w_0().children(tabs.map(
            |(demo, id, label, shown)| {
                Button::new(id, label).selected(shown).on_click(cx.listener(
                    move |view, _, _, cx| {
                        let next = (!shown).then_some(demo);
                        if view.effects.visible != (next == Some(Demo::Effects)) {
                            view.effects.toggle();
                        }
                        view.charts.visible = next == Some(Demo::Charts);
                        view.tasks.visible = next == Some(Demo::Tasks);
                        view.interactions.visible = next == Some(Demo::Interactions);
                        view.interactions.index.cancel();
                        view.scroll.set_offset(Default::default());
                        cx.notify();
                    },
                ))
            },
        ));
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
            .children(self.wallpaper.as_ref().map(|_| {
                Button::new("wallpaper", "壁纸")
                    .tile()
                    .selected(self.backdrop)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.backdrop = !view.backdrop;
                        cx.notify();
                    }))
            }))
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
            .child(demos)
            .child(actions)
    }

    fn section(&self, glyph: IconName, title: &'static str, cx: &App) -> Div {
        let opacity = if self.backdrop { 0.8 } else { 1. };

        panel_on(palette(cx).surface.opacity(opacity), cx)
            .flex_shrink_0()
            .child(group_label(glyph, title, cx))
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
            .child(staging::ToolbarSearch::new("search", "搜索", &self.search).render(false))
            .child(text_field_on(
                "name",
                "实例名称",
                &self.name,
                error,
                clear,
                cx,
            ))
            .child(select_field(
                "loader",
                "模组加载器",
                "选择加载器",
                &self.loader,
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

    fn preferences(&self, compact: bool, cx: &Context<Self>) -> Div {
        let choices = ["原版", "Fabric", "NeoForge", "Quilt"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| Choice::new(index, name))
            .collect::<Vec<_>>();
        let select = Select::selection(
            "gallery-setting-loader",
            "加载器",
            &self.loader,
            choices.clone(),
            cx,
        );
        let chips = staging::choice_chips(
            "gallery-loader-filter",
            "加载器",
            None,
            &choices,
            &self.loader,
            compact,
            cx,
        );
        let toggle = toggle(
            "gallery-sync",
            "启用滑块",
            self.enabled,
            false,
            cx.listener(|view, value, _, cx| {
                view.enabled = *value;
                cx.notify();
            }),
        )
        .with_thumb_check();

        Panel::new(compact)
            .group("设置与筛选", cx)
            .child(SettingRow::control(
                "加载器",
                "下拉菜单与筛选项同步",
                select,
                cx,
            ))
            .child(chips)
            .child(SettingRow::control(
                "启用滑块",
                "控制上方的进度滑块",
                toggle,
                cx,
            ))
            .build()
    }

    fn collection(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let tabs = self.marker.render(
            "gallery-scope",
            [(0, "全部".into()), (1, "已收藏".into())],
            self.scope,
            f32::MAX,
            window,
            cx,
            cx.listener(|view, index, _, cx| {
                view.scope = *index;
                view.page = 0;
                cx.notify();
            }),
        );
        let body = self.section(IconName::Layers, "卡片与列表", cx).child(tabs);
        if self.scope == 1 && self.favorite.is_none() {
            let reset = panel_action(
                "gallery-reset",
                "查看全部",
                None,
                ButtonVariant::Ghost,
                true,
            )
            .on_click(cx.listener(|view, _, _, cx| {
                view.scope = 0;
                cx.notify();
            }));
            return body.child(EmptyState::new(IconName::Star, "尚未收藏实例").render(
                EmptyLayout::Centered,
                Some("在全部列表中选择实例"),
                Some(reset),
                cx,
            ));
        }

        let index = if self.scope == 0 {
            self.page
        } else {
            self.favorite.unwrap_or_default()
        };
        let title = ["秋日工坊", "云杉山谷", "赤沙遗迹", "极昼雪原"][index];
        let selected = self.favorite == Some(index);
        let label = if selected {
            "取消收藏"
        } else {
            "收藏实例"
        };
        let scene = row()
            .size_full()
            .justify_center()
            .bg(colors.surface_selected)
            .g2(Curve::Panel)
            .child(icon(IconName::Package))
            .child(title);
        let card = Card::new(METRIC_MENU_WIDTH, BUTTON_LARGE, RADIUS_PANEL)
            .selectable("gallery-card", title, selected, scene, None, cx)
            .full_width()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.favorite = (!selected).then_some(index);
                cx.notify();
            }));
        let action = ListRow::navigation(
            "gallery-favorite",
            label,
            selected,
            Some(IconName::Star),
            ListRow::navigation_labels(label, "", cx),
            colors,
        )
        .full_width()
        .on_click(cx.listener(move |view, _, _, cx| {
            view.favorite = (!selected).then_some(index);
            cx.notify();
        }));
        let pages = if self.scope == 0 { 4 } else { 1 };
        let pager = Pagination::new(self.page, pages);
        let controls = pager.page_control("gallery-page", window, cx, |view, page, _, cx| {
            view.page = page;
            cx.notify();
        });

        let items = column()
            .child(card)
            .child(ListRow::group([action], cx).build());
        let items = controls.content(("gallery-items", self.scope), items);
        body.child(div().w_full().overflow_hidden().child(items))
            .child(row().justify_center().child(controls))
    }

    fn feedback(&self, cx: &Context<Self>) -> Div {
        let statuses = [
            ("未安装", StatusTone::Neutral),
            ("下载中", StatusTone::Active),
            ("已安装", StatusTone::Success),
            ("有冲突", StatusTone::Warning),
            ("启动失败", StatusTone::Danger),
        ];

        self.section(IconName::Activity, "状态与反馈", cx)
            .child(
                row()
                    .flex_wrap()
                    .children(statuses.map(|(label, tone)| status(label, tone, cx))),
            )
            .child(
                row()
                    .child(loading_spinner(ICON_SMALL, cx))
                    .child(format!("模拟下载  /  {:.0}%", self.percent)),
            )
            .child(
                row().flex_wrap().gap(ui_length(SPACE_S2)).children(
                    ["Fabric", "轻量", "多人"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, label)| {
                            feedback::tag(("gallery-tag", i), label, self.tags[i]).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.tags[i] = !view.tags[i];
                                    cx.notify();
                                }),
                            )
                        }),
                ),
            )
            .children((self.state == 1).then(|| {
                feedback::skeleton(
                    "gallery-loading",
                    "gallery-pulse",
                    "加载中",
                    div()
                        .w_full()
                        .h(TEXT_LABEL.line_height)
                        .bg(palette(cx).surface_selected)
                        .g2(Curve::Control),
                    cx,
                )
            }))
            .child(feedback::summary(
                "gallery-summary",
                self.last_action.into(),
                self.state == 1,
                cx,
            ))
            .child(progress("progress", "普通进度", self.percent / 100., cx))
            .child(transfer_progress(
                "transfer",
                "模拟下载",
                self.percent / 100.,
                self.state != 2,
                cx,
            ))
            .child(loading_indicator("activity", "正在加载资源", cx))
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(16.));
        if let Some(demo) = &self.pages {
            return demo.render(window, cx);
        }

        let colors = palette(cx);
        let stacked = self.narrow || window.viewport_size().width < px(900.);
        let mut content = column().w_full().p(SPACE_S6).gap(SPACE_S4).mx_auto();

        if self.narrow {
            content = content.max_w(px(MEASURE_CARD_WIDTH));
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

        let content = content.child(self.header(cx));
        let content = if self.interactions.visible {
            content.child(pair(
                column()
                    .child(self.suggestions(cx))
                    .child(self.hold_demo(cx))
                    .child(self.preview_demo(cx)),
                self.index_demo(window, cx),
            ))
        } else if self.tasks.visible {
            content
                .child(pair(self.task_buttons(cx), self.task_progress(window, cx)))
                .child(self.task_log(stacked, cx))
        } else if self.charts.visible {
            content
                .child(pair(self.bars(window, cx), self.temperatures(cx)))
                .child(pair(self.storage(cx), self.gauges(cx)))
        } else if self.effects.visible {
            content.child(self.effects_page(window, cx))
        } else {
            content
                .child(pair(self.buttons(cx), self.fields(cx)))
                .child(pair(self.switches(cx), self.feedback(cx)))
                .child(pair(
                    self.preferences(stacked, cx),
                    self.collection(window, cx),
                ))
        };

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

        let toast = div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .child(self.toasts.clone());
        TEXT_BODY.apply(
            root.child(scrollable("gallery", &self.scroll, content).flex_1())
                .child(toast),
        )
    }
}

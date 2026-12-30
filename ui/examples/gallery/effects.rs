// Adapted from mochi-compose ContentPage.kt, Apache-2.0.
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "android"))]
mod perspective;
use super::*;
use bamboo_design::design_system::content::{depth, icons, placement, reading, text};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Effects {
    pub visible: bool,
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "android"))]
    preview: perspective::Preview,
    icon: usize,
    erase: bool,
    taps: u64,
    status: usize,
    hidden: bool,
    order: bool,
    day: usize,
    forward: bool,
    number: i64,
    stream: usize,
    playback: Option<gpui_kit::Task<()>>,
    scene: usize,
}

impl Effects {
    pub(super) fn toggle(&mut self) {
        self.visible = !self.visible;
        #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "android"))]
        if self.visible {
            self.preview.restart();
        }
    }
}

impl Gallery {
    fn effect_action(
        id: &'static str,
        title: &'static str,
        cx: &Context<Self>,
        change: fn(&mut Effects),
    ) -> Button {
        Button::new(id, title).on_click(cx.listener(move |view, _, _, cx| {
            change(&mut view.effects);
            cx.notify();
        }))
    }

    pub(super) fn effects_page(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use IconName::*;
        let e = &self.effects;
        let c = palette(cx);
        let action = Self::effect_action;
        let icon = [Plus, X, Check][e.icon];
        let icon_set = self.section(Star, "图标", cx).child(
            row()
                .flex_wrap()
                .child(icons::morph("morph", icon, ICON_LARGE, c.accent))
                .child(action("morph-button", "变形", cx, |s| {
                    s.icon = (s.icon + 1) % 3
                }))
                .child(icons::draw("draw", Check, !e.erase, ICON_LARGE, c.accent))
                .child(action(
                    "draw-button",
                    if e.erase { "画出" } else { "擦掉" },
                    cx,
                    |s| s.erase = !s.erase,
                ))
                .child(icons::bounce("bounce", Star, e.taps, ICON_LARGE, c.accent))
                .child(action("bounce-button", "弹跳", cx, |s| s.taps += 1)),
        );
        let blur = self.section(RefreshCw, "文字模糊替换", cx).child(
            row()
                .child(text::blur_text(
                    "network",
                    ["未连接", "正在连接…", "已连接"][e.status],
                ))
                .child(div().flex_1())
                .child(action("next-status", "下一个", cx, |s| {
                    s.status = (s.status + 1) % 3
                })),
        );
        let room = self.section(Plus, "出现与消失", cx).child(
            row()
                .gap_0()
                .child("收件箱")
                .child(placement::room(
                    "badge",
                    !e.hidden,
                    placement::Axis::Horizontal,
                    div().pl(SPACE_S2).text_color(c.accent).child("3 条新消息"),
                ))
                .child(inline_icon(ChevronRight))
                .child(div().flex_1())
                .child(action(
                    "toggle-badge",
                    if e.hidden { "显示" } else { "隐藏" },
                    cx,
                    |s| s.hidden = !s.hidden,
                )),
        );
        let mut cities = [("札幌", 2), ("仙台", 9), ("东京", 14)];
        if e.order {
            cities.reverse();
        }
        let shift = self
            .section(ArrowUpRight, "换位置", cx)
            .children(cities.map(|(city, temperature)| {
                placement::shift(
                    city,
                    row()
                        .w_full()
                        .justify_between()
                        .child(city)
                        .child(format!("{temperature} °C")),
                )
            }))
            .child(action(
                "sort-cities",
                if e.order {
                    "从北到南"
                } else {
                    "从暖到冷"
                },
                cx,
                |s| s.order = !s.order,
            ));
        let roll = self.section(ChevronRight, "前后翻动", cx).child(
            row()
                .justify_between()
                .child(action("prev", "前一天", cx, |s| {
                    s.forward = false;
                    s.day = (s.day + 6) % 7;
                }))
                .child(text::roll_text(
                    "day",
                    ["周一", "周二", "周三", "周四", "周五", "周六", "周日"][e.day],
                    e.forward,
                ))
                .child(action("next", "后一天", cx, |s| {
                    s.forward = true;
                    s.day = (s.day + 1) % 7;
                })),
        );
        let counter = self.section(Plus, "数字计数器", cx).child(
            row()
                .child(action("minus", "−1", cx, |s| s.number -= 1))
                .child(TEXT_H2.apply(div().child(text::counter_text("count", e.number + 128))))
                .child(action("plus", "+1", cx, |s| s.number += 1))
                .child(action("jump", "+1000", cx, |s| s.number += 1000)),
        );
        let long = self.section(Info, "可展开的长文字", cx).child(
            reading::expandable_text("long", concat!(
                "清晨的第一班列车驶过山谷，停在竹林旁的小站。站台的另一头是一条通往海边的石板路。",
                "沿路走过风车和面包店，再穿过开满白花的小径，就能看见海面上的灯塔。",
                "傍晚潮水退去时，沿着露出水面的石阶还能走到另一座小岛。"
            ), "展开", "收起").lines(2));
        let stream = [
            "",
            "周四下午",
            "周四下午三点开会，",
            "周四下午三点开会，地点是二楼。",
            "周四下午三点开会，地点是三楼。",
        ];
        let live = self
            .section(ArrowUpRight, "流式文字", cx)
            .child(reading::streaming_text("stream", stream[e.stream]))
            .child(
                row()
                    .child(
                        Button::new("play", "播放").on_click(cx.listener(|view, _, _, cx| {
                            view.effects.stream = 1;
                            view.effects.playback = Some(cx.spawn(async move |view, cx| {
                                for step in 2..=3 {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(420))
                                        .await;
                                    let _ = view.update(cx, |view, cx| {
                                        view.effects.stream = step;
                                        cx.notify();
                                    });
                                }
                            }));
                            cx.notify();
                        })),
                    )
                    .child(action("correct", "更正", cx, |s| {
                        s.playback = None;
                        s.stream = if s.stream == 4 { 3 } else { 4 };
                    }))
                    .child(action("clear", "清空", cx, |s| {
                        s.playback = None;
                        s.stream = 0;
                    })),
            );
        let scene = depth("gallery-depth", e.scene, e.scene, window, cx).render(|index, _| {
            row()
                .size_full()
                .justify_center()
                .child(["竹林 · 清晨", "雪山 · 午后", "海港 · 傍晚"][*index])
        });
        let focus =
            self.section(Moon, "景深切换", cx)
                .child(row().h(BUTTON_LARGE).child(scene).child(action(
                    "scene",
                    "切换场景",
                    cx,
                    |s| s.scene = (s.scene + 1) % 3,
                )));
        let stacked = self.narrow || window.viewport_size().width < px(900.);
        let pair = |left: Div, right: Div| {
            if stacked {
                column().child(left).child(right)
            } else {
                row()
                    .items_stretch()
                    .child(left.flex_1().min_w_0())
                    .child(right.flex_1().min_w_0())
            }
        };
        let demos = column().w_full();
        #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "android"))]
        let demos = demos.child(self.perspective_panel(window, cx));
        demos
            .child(pair(icon_set, blur))
            .child(pair(room, roll))
            .child(pair(shift, column().child(counter).child(focus)))
            .child(pair(long, live))
    }
}

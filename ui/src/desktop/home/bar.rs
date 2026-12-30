use super::*;
use crate::design_system::status;
use crate::desktop::page_scaffold::PageTurn;
use bamboo_ui_widgets::action::primary;
use gpui_kit::{Decorations, WindowControls};
use std::cell::Cell;

/// The display face in the prototype tracks Latin glyphs at −0.048 em. Keep
/// shaped clusters intact and never mutate a layout held by GPUI's text cache.
fn headline(title: String, m: Layout, window: &Window, color: Hsla) -> impl IntoElement {
    use gpui_kit::{LineLayout, ShapedLine, TextAlign, canvas};
    use std::{cell::RefCell, sync::Arc};

    #[derive(Clone, PartialEq, Eq)]
    struct HeadlineKey {
        title: String,
        size: u32,
        track: u32,
        color: [u32; 4],
    }

    thread_local! {
        static TRACKED: RefCell<Option<(HeadlineKey, ShapedLine)>> = const { RefCell::new(None) };
    }

    let cjk = title.chars().any(|c| matches!(c, '\u{3040}'..='\u{9fff}'));
    let base = m.headline() * if cjk && !m.phone { 0.84 } else { 1. };
    let limit = (m.summary_width() - 6.).max(1.);
    let mut style = title_text_style(window, FontWeight::NORMAL);
    style.color = color;
    let measured = crate::desktop::staging::line_width(&title, px(base), &style, window);
    let tracked = !m.phone && title.is_ascii() && base >= 30.;
    let track = if tracked { base * 0.048 } else { 0. };
    let advance = measured - track * title.len().saturating_sub(1) as f32;
    let fit = (limit / advance.max(1.)).clamp(0.67, 1.);
    let size = base * fit;
    let label = div()
        .id("home-title")
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(title.clone())
        .w_full()
        .truncate()
        .line_height(px(m.headline() * 1.15))
        .text_size(px(size))
        .font(style.font());

    if !tracked || advance * fit > limit + 0.1 {
        return label.child(title);
    }

    let step = track * fit;
    let key = HeadlineKey {
        title: title.clone(),
        size: size.to_bits(),
        track: step.to_bits(),
        color: [
            color.h.to_bits(),
            color.s.to_bits(),
            color.l.to_bits(),
            color.a.to_bits(),
        ],
    };
    let line = TRACKED.with_borrow_mut(|slot| {
        if let Some((cached_key, cached_line)) = slot.as_ref()
            && *cached_key == key
        {
            return cached_line.clone();
        }

        let run = [style.to_run(title.len())];
        let mut shaped = window
            .text_system()
            .shape_line(title.into(), px(size), &run, None);
        let mut width = shaped.width;
        let mut runs = shaped.runs.clone();
        let mut last = None;
        let mut offset = px(0.);
        for run in &mut runs {
            run.glyphs = run
                .glyphs
                .iter()
                .cloned()
                .map(|mut glyph| {
                    if last.is_some_and(|index| index != glyph.index) {
                        width -= px(step);
                        offset += px(step);
                    }
                    last = Some(glyph.index);
                    glyph.position.x -= offset;
                    glyph
                })
                .collect();
        }
        *shaped = Arc::new(LineLayout {
            font_size: shaped.font_size,
            width,
            ascent: shaped.ascent,
            descent: shaped.descent,
            len: shaped.len,
            runs,
        });
        *slot = Some((key, shaped.clone()));
        shaped
    });

    label.h(px(m.headline() * 1.15)).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let _ = line.paint(
                    bounds.origin,
                    bounds.size.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            },
        )
        .size_full(),
    )
}

/// Server decorations already include any controls the host wants to expose.
/// GPUI defaults to all capabilities even for windows with no client title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowButtons {
    minimize: bool,
    fullscreen: bool,
}

impl WindowButtons {
    fn for_window(window: &Window) -> Option<Self> {
        Self::resolve(
            window.window_decorations(),
            window.window_controls(),
            window.is_minimizable(),
            window.is_resizable(),
        )
    }

    fn resolve(
        decorations: Decorations,
        controls: WindowControls,
        minimizable: bool,
        resizable: bool,
    ) -> Option<Self> {
        matches!(decorations, Decorations::Client { .. }).then_some(Self {
            minimize: controls.minimize && minimizable,
            fullscreen: controls.fullscreen && resizable,
        })
    }

    fn render(
        self,
        window: &Window,
        cx: &Context<AppShell>,
        icon: impl Fn(&'static str, &'static str, IconName) -> Button,
    ) -> [Option<Button>; 3] {
        let minimize = self.minimize.then(|| {
            icon("window-minimize", tr!("最小化"), IconName::Minus).on_click(|_, window, cx| {
                cx.stop_propagation();
                window.minimize_window();
            })
        });
        let fullscreen = self.fullscreen.then(|| {
            let (label, glyph) = if window.is_fullscreen() {
                (tr!("退出全屏"), IconName::Minimize)
            } else {
                (tr!("全屏"), IconName::Maximize)
            };
            icon("window-fullscreen", label, glyph).on_click(|_, window, cx| {
                cx.stop_propagation();
                window.toggle_fullscreen();
            })
        });
        let close = icon("window-close", tr!("关闭"), IconName::Close).on_click(cx.listener(
            |view, _, window, cx| {
                cx.stop_propagation();
                if view.can_close_window(window, cx) {
                    window.remove_window();
                }
            },
        ));
        [minimize, fullscreen, Some(close)]
    }
}

pub(in crate::desktop) use bamboo_ui_widgets::action::primary::LaunchSize;

impl AppShell {
    /// Window controls stand on the shell above the sheet, on hosts that draw no title bar.
    pub(in crate::desktop) fn window_strip(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let buttons = WindowButtons::for_window(window)?;
        let icon = |id, label, glyph| {
            let side = logical::METRIC_TOPBAR_WINDOW_COMPACT;
            tool(self.home.lighting.frame, id, label, glyph, side, false)
        };

        Some(
            row()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(METRIC_WINDOW_STRIP)
                .pr(METRIC_SHEET_GAP)
                .gap(SPACE_S1)
                .justify_end()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                    window.start_window_move();
                })
                .children(buttons.render(window, cx, icon).into_iter().flatten()),
        )
    }

    /// Names and versions arrive together on both pages. Instance IDs have no spatial order.
    pub(in crate::desktop) fn instance_caption_pose(
        key: &'static str,
        selected: Option<ItemId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (f32, f32) {
        let state = window.use_keyed_state(key, cx, |_, _| Cell::new((selected, None::<PageTurn>)));
        let state = state.read(cx);
        let (previous, mut turn) = state.get();
        let now = Instant::now();
        if cx.reduce_motion() {
            turn = None;
        } else if previous != selected {
            turn = Some(PageTurn::start(turn, 1., now, MOTION_FAST));
        }

        state.set((selected, turn));
        if let Some((lift, fade)) = turn.and_then(|turn| turn.pose(now)) {
            window.request_animation_frame();
            return (lift, 1. - 0.24 * fade);
        }
        (0., 1.)
    }

    pub(super) fn home_summary(
        &self,
        m: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = self.home_current();
        let colors = self.home.lighting.frame.colors;
        let small = m.stacked || m.pocket;
        let tiny = if m.phone {
            m.hero < 136. * m.scale
        } else {
            m.hero < 210. || m.stacked && m.hero - m.stage.height < 190.
        };
        let narrow = m.summary_width() < 324. * m.scale;
        let active = current.is_some_and(|item| self.launch_blocked(item.id));
        // The button below already says what to do.
        let welcome = if self.appearance.compact {
            tr!("新建实例")
        } else {
            tr!("开始你的冒险")
        };
        let title = current
            .map_or(welcome, |i| i.name.as_str())
            .replace(['\n', '\r'], " ");
        let (lift, opacity) =
            Self::instance_caption_pose("home-caption", current.map(|item| item.id), window, cx);
        let caption_line = || {
            div()
                .relative()
                .top(SPACE_S1 * m.scale * lift)
                .opacity(opacity)
                .w_full()
        };
        let caption = if small { TEXT_CAPTION } else { TEXT_BODY };
        let eyebrow = row()
            .gap(if small { SPACE_S2 } else { SPACE_S3 })
            .text_color(colors.text)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(caption.size * m.scale)
            .line_height(caption.line_height * m.scale)
            .child(
                row()
                    .items_end()
                    .gap(if m.phone {
                        SPACE_MICRO * m.scale
                    } else {
                        SPACE_S1
                    })
                    .children([10., 16., 13.].into_iter().map(|h| {
                        div()
                            .w(px(if m.phone {
                                2.5 * m.scale
                            } else if small {
                                3.
                            } else {
                                4.
                            }))
                            .h(px(h * if m.phone {
                                0.625 * m.scale
                            } else if small {
                                0.78
                            } else {
                                1.
                            }))
                            .when(m.phone, |el| el.rounded(px(m.scale)))
                            .bg(colors.accent_ink)
                    })),
            )
            .child(if active {
                tr!("启动状态")
            } else {
                tr!("继续游玩")
            });

        let line = row()
            .gap(if narrow {
                SPACE_S2
            } else if m.phone {
                SPACE_COMPACT * m.scale
            } else if small {
                SPACE_S3
            } else {
                SPACE_S4
            })
            .text_size(if small { TEXT_LABEL.size } else { TEXT_H3.size } * m.scale)
            .text_color(colors.text_muted)
            .line_height(
                (if small {
                    TEXT_BODY.line_height
                } else {
                    TEXT_H3.line_height
                }) * m.scale,
            )
            .whitespace_nowrap()
            .when_some(current, |line, item| {
                let version = if narrow {
                    item.version.clone()
                } else {
                    format!("Minecraft {}", item.version)
                };
                let (label, tone) = self.instance_status_info(item);
                let state = status(label, tone, cx).text_color(tone.color(colors));
                let rule = if m.phone { 10. * m.scale } else { 13. };

                line.child(div().min_w_0().truncate().child(version))
                    .child(divider(rule, colors.border))
                    .child(div().flex_none().child(item.loader.label()))
                    .child(divider(rule, colors.border))
                    .child(state)
            })
            .when(current.is_none(), |line| {
                line.child(tr!("创建或导入第一个实例"))
            });
        let actions = match current {
            Some(item) => self.home_actions(m, item, window, cx),
            None => row()
                .child(
                    self.new_instance_button("home-first-instance", ButtonVariant::Primary, cx)
                        .track_focus(&self.home_create_focus)
                        .min_width(METRIC_TOOLBAR_ACTION)
                        .padding(SPACE_S3, SPACE_COMPACT),
                )
                .child(self.import_home(cx)),
        };

        column()
            .gap_0()
            .items_start()
            .w_full()
            .when(m.phone && current.is_some(), |el| {
                let shift = ((m.hero - 146. * m.scale) * 0.5).clamp(0., 6. * m.scale);
                el.relative().top(px(shift))
            })
            .when(!tiny && current.is_some(), |el| el.child(eyebrow))
            .child(
                caption_line()
                    .mt(px(if m.phone && !tiny {
                        3. * m.scale
                    } else if tiny {
                        0.
                    } else if small {
                        8.
                    } else {
                        16.
                    }))
                    .child(headline(title, m, window, colors.text)),
            )
            .child(
                caption_line()
                    .mt(if m.phone {
                        SPACE_MICRO
                    } else if tiny {
                        SPACE_S1
                    } else if small {
                        SPACE_S2
                    } else {
                        SPACE_S4
                    })
                    .child(line),
            )
            .child(
                div()
                    .mt(px(if m.phone {
                        12. * m.scale
                    } else if tiny {
                        12.
                    } else if small {
                        20.
                    } else {
                        42.
                    }))
                    .child(actions),
            )
    }

    fn home_actions(
        &self,
        m: Layout,
        item: &Instance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut size = LaunchSize::standard(m.phone, m.scale);
        if !m.phone && (m.pocket || m.stacked) {
            size.small = true;
            size.tall = (m.height * 0.113).clamp(42., 50.);
            size.side = 44.;
            size.main = (m.width * 0.16).clamp(112., 152.);
            size.gap = logical::SPACE_S3;
        }

        self.launch_row(size, m.summary_width(), item.id, window, cx)
    }

    fn launch_row(
        &self,
        size: LaunchSize,
        width: f32,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let label = tr!("实例详情");
        let measured =
            crate::desktop::staging::line_width(label, size.detail_size(), &style, window);
        let size = size.fit(width, measured);
        let detail = size
            .detail(
                "home-instance-detail",
                label,
                self.home.lighting.frame.colors,
            )
            .track_focus(&self.home_details_focus)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.open_home_detail(id, window, cx);
            }));

        row()
            .gap(px(size.gap))
            .child(self.launch_control(size, id, cx))
            .child(detail)
    }

    /// The home summary and library strip share the entire launch control and its hit areas.
    pub(in crate::desktop) fn launch_control(
        &self,
        size: LaunchSize,
        id: ItemId,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.launch_state(id).1 {
            return row().flex_none().child(
                self.launch_button("home-busy", id, cx)
                    .padding(SPACE_S3, SPACE_COMPACT),
            );
        }

        let frame = self.home.lighting.frame;
        let launch = primary::SplitButton {
            size,
            colors: frame.colors,
            ink: frame.ink,
        };
        let start = cx.listener(move |view, _, window, cx| {
            view.launch_from(id, view.route, None, window, cx);
        });
        row().flex_none().child(self.dropdown(
            "launch-modes",
            popup::Menu::Launch(id, size.main + size.side),
            move |open| {
                launch
                    .button("home-launch", tr!("启动游戏"), None, open)
                    .on_click(start)
            },
            cx,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_titlebars_do_not_duplicate_gpui_default_controls() {
        let all = WindowControls::default();
        assert!(WindowButtons::resolve(Decorations::Server, all, true, true).is_none());
    }

    #[test]
    fn client_titlebar_offers_only_supported_actions() {
        let client = Decorations::Client {
            tiling: Default::default(),
        };
        let all = WindowControls::default();
        let controls = WindowButtons::resolve(client, all, true, true).unwrap();
        assert!(controls.minimize && controls.fullscreen);
        let fixed = WindowButtons::resolve(client, all, false, false).unwrap();
        assert!(!fixed.minimize && !fixed.fullscreen);

        for (minimize, fullscreen) in [(true, false), (false, true)] {
            let limited = WindowControls {
                minimize,
                fullscreen,
                ..all
            };
            let buttons = WindowButtons::resolve(client, limited, true, true).unwrap();
            assert_eq!(buttons.minimize, minimize);
            assert_eq!(buttons.fullscreen, fullscreen);
        }
    }
}

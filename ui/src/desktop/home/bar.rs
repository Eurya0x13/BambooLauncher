use super::*;
use crate::design_system::{Continuous, Curve};
use crate::{
    design_system::{motion_zone, scaled_bamboo_mark, status},
    desktop::{accounts::account_head, settings::ThemePreference},
};

/// The display face in the prototype tracks Latin glyphs at −0.048 em. Keep
/// shaped clusters intact and never mutate a layout held by GPUI's text cache.
fn headline(title: String, m: Layout, window: &Window, color: Hsla) -> impl IntoElement {
    use gpui_kit::{LineLayout, TextAlign, canvas};
    use std::sync::Arc;

    let cjk = title.chars().any(|c| matches!(c, '\u{3040}'..='\u{9fff}'));
    let base = m.headline() * if cjk { 0.84 } else { 1. };
    let limit = (m.summary_width() - 6.).max(1.);
    let mut style = window.text_style();
    style.font_weight = FontWeight::SEMIBOLD;
    style.color = color;
    style.font_family = "Google Sans".into();
    let run = [style.to_run(title.len())];
    let line = window
        .text_system()
        .layout_line(title.clone(), px(base), &run, None);
    let tracked = title.is_ascii() && base >= 30.;
    let track = if tracked { base * 0.048 } else { 0. };
    let advance = f32::from(line.width) - track * title.len().saturating_sub(1) as f32;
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
        .font_weight(FontWeight::SEMIBOLD);

    if !tracked || advance * fit > limit + 0.1 {
        return label.child(title);
    }

    let mut line = window
        .text_system()
        .shape_line(title.into(), px(size), &run, None);
    let mut width = line.width;
    let mut runs = line.runs.clone();
    let mut last = None;
    let mut offset = px(0.);
    for run in &mut runs {
        run.glyphs = run
            .glyphs
            .iter()
            .cloned()
            .map(|mut glyph| {
                if last.is_some_and(|index| index != glyph.index) {
                    width -= px(track * fit);
                    offset += px(track * fit);
                }
                last = Some(glyph.index);
                glyph.position.x -= offset;
                glyph
            })
            .collect();
    }
    *line = Arc::new(LineLayout {
        font_size: line.font_size,
        width,
        ascent: line.ascent,
        descent: line.descent,
        len: line.len,
        runs,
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

impl AppShell {
    pub(in crate::desktop) fn home_bar(
        &mut self,
        m: Layout,
        show_filters: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = self.home.lighting.frame.colors;
        let compact = m.width < 1140. * m.scale;
        let icons = m.width < (if show_filters { 800. } else { 680. }) * m.scale;
        let tight = m.width < 500. * m.scale;
        let (logo, sensor) = motion_zone("home-logo", 600, window, cx);
        let logo_size = if compact { 1.13 } else { 1.48 };
        let brand = row()
            .relative()
            .gap(px(8.))
            .child(
                row()
                    .size(px(32. * logo_size))
                    .justify_center()
                    .relative()
                    .top(px(-3. * logo.hover))
                    .child(scaled_bamboo_mark(
                        cx,
                        logo_size * (1. - 0.045 * logo.hover),
                    )),
            )
            .child(sensor)
            .when(!icons, |el| {
                el.child(
                    div()
                        .text_size(px(if compact { 16. } else { 19. } * m.scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Bamboo Launcher"),
                )
            });

        let (nav, nav_width) = self.navigation_strip(m, icons, compact, window, cx);
        let (mode, label, glyph) = if night(cx) {
            (ThemePreference::Light, tr!("切换至浅色主题"), IconName::Sun)
        } else {
            (ThemePreference::Dark, tr!("切换至深色主题"), IconName::Moon)
        };
        let face = self.library.selected_account();
        let name = face
            .map_or(tr!("账户管理"), |user| user.name.as_str())
            .to_owned();
        let account =
            row()
                .gap(px(10.))
                .px(px(4.))
                .h(px(36.))
                .children(face.map(|user| {
                    account_head(user, px(if compact { 24. } else { 28. }), window, cx)
                }))
                .when(face.is_none(), |el| {
                    el.child(scaled_icon(IconName::UserRound, 1.))
                })
                .when(!compact, |el| {
                    el.child(
                        div()
                            .max_w(px(102.))
                            .truncate()
                            .text_size(px(15.))
                            .child(name.clone()),
                    )
                });
        let account_menu = self.dropdown(
            "profile-picker",
            popup::Menu::Account,
            move |open| {
                Button::animated("manage-accounts", name, 280, move |f| {
                    let fill = if open { 1. } else { f.hover.max(f.depth) };
                    div()
                        .relative()
                        .top(px(f.depth))
                        .bg(colors.surface_hover.opacity(fill))
                        .g2(Curve::Control)
                        .child(account.when(!compact, |el| {
                            el.child(popup::Arrow {
                                id: "user-arrow",
                                open,
                                depth: f.depth,
                            })
                        }))
                })
            },
            cx,
        );
        let jobs = self.downloads.last().map(|job| job.id);
        let preparing = self.game_launch.preparing_ids().min();
        let side = if compact { 34. } else { 36. };
        let tools = row()
            .gap(px(if tight { 0. } else { 2. }))
            .when(self.route != Route::Home, |el| {
                el.child(self.header_filters(show_filters, cx))
            })
            .when_some(preparing, |el, id| {
                el.child(
                    tool(
                        self.home.lighting.frame,
                        "home-session",
                        tr!("正在启动"),
                        IconName::Activity,
                        side,
                        true,
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.navigate(Route::Launch(id), window, cx);
                    })),
                )
            })
            .when_some(jobs, |el, id| {
                el.child(
                    tool(
                        self.home.lighting.frame,
                        "home-download",
                        tr!("下载管理"),
                        IconName::Download,
                        side,
                        false,
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_download(id, window, cx);
                    })),
                )
            })
            .when(!tight, |el| {
                el.child(
                    tool(
                        self.home.lighting.frame,
                        "home-mode",
                        label,
                        glyph,
                        side,
                        false,
                    )
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.set_theme(mode, window, cx)),
                    ),
                )
            })
            .child(
                tool(
                    self.home.lighting.frame,
                    "home-settings",
                    tr!("设置"),
                    IconName::Settings,
                    side,
                    false,
                )
                .on_click(
                    cx.listener(|view, _, window, cx| view.navigate(Route::Settings, window, cx)),
                ),
            )
            .when(!compact, |el| {
                el.child(divider(20., colors.border).mx(px(12.)))
            })
            .child(account_menu);
        #[cfg(not(target_os = "android"))]
        let tools = tools.when(!tight, |el| {
            let icon = |id, label, glyph| {
                let side = if compact { 30. } else { 36. };
                tool(self.home.lighting.frame, id, label, glyph, side, false)
            };
            el.child(divider(20., colors.border).mx(px(if compact { 2. } else { 10. })))
                .children(Self::window_controls(window, icon))
        });
        #[cfg(target_os = "android")]
        let tools = tools.when(!tight, |el| el.child(self.layout_button(cx)));

        // Balance the two wings while there is room. Let them use intrinsic
        // widths first on narrow screens, especially with a filter or a job.
        let pad = if tight { 5. } else { m.inset };
        let room = (m.width - 2. * pad - nav_width - 8.) * 0.5;
        let min_side = if compact { 228. } else { 425. };
        let jobs = usize::from(preparing.is_some()) + usize::from(jobs.is_some());
        let actions = (jobs as f32 + f32::from(show_filters)) * (side + 2.);
        let center = !tight && room >= (min_side + actions).max(210. * m.scale);
        let brand = brand.when(center, |el| el.w(px(room)));
        let tools = tools.when(center, |el| el.w(px(room)).justify_end());

        row()
            .h(px(m.header))
            .w_full()
            .flex_none()
            .pl(px(pad))
            .pr(px(pad))
            .gap(px(4.))
            .justify_between()
            .border_b(px(1.))
            .border_color(if self.appearance.has_backdrop() {
                self.appearance.workspace_divider(cx)
            } else {
                colors.border
            })
            .when(!tight || !show_filters, |el| el.child(brand))
            .child(nav)
            .child(tools)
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
        let tiny = m.hero < 210. || m.stacked && m.hero - m.stage.height < 190.;
        let narrow = m.summary_width() < 324. * m.scale;
        let active = current.is_some_and(|item| self.launch_blocked(item.id));
        let title = current
            .map_or(tr!("新建实例"), |i| i.name.as_str())
            .replace(['\n', '\r'], " ");
        let started = Some(self.home.identity);
        let name = progress(started, 0., 420., window, cx);
        let meta = progress(started, 58., 420., window, cx);
        let eyebrow = row()
            .gap(px(if small { 7. } else { 11. }))
            .text_color(colors.accent)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(if small { 12. } else { 14. } * m.scale))
            .line_height(px(if small { 16. } else { 20. } * m.scale))
            .child(
                row()
                    .items_end()
                    .gap(px(3.))
                    .children([10., 16., 13.].into_iter().map(|h| {
                        div()
                            .w(px(if small { 3. } else { 4. }))
                            .h(px(h * if small { 0.78 } else { 1. }))
                            .bg(colors.accent)
                    })),
            )
            .child(if active {
                tr!("启动状态")
            } else {
                tr!("继续游玩")
            });

        let line = row()
            .gap(px(if narrow {
                7.
            } else if small {
                12.
            } else {
                16.
            }))
            .text_size(px(if small { 13. } else { 16. } * m.scale))
            .text_color(colors.text_muted)
            .line_height(px(if small { 19. } else { 23. } * m.scale))
            .whitespace_nowrap()
            .when_some(current, |line, item| {
                let version = if narrow {
                    item.version.clone()
                } else {
                    format!("Minecraft {}", item.version)
                };
                let (label, tone) = self.instance_status_info(item);
                let state = status(label, tone, cx).text_color(tone.color(colors));

                line.child(div().min_w_0().truncate().child(version))
                    .child(divider(13., colors.border))
                    .child(div().flex_none().child(item.loader.label()))
                    .child(divider(13., colors.border))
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
                        .min_width(px(134.))
                        .padding(px(12.), px(10.)),
                )
                .child(self.import_home(cx)),
        };

        column()
            .gap_0()
            .items_start()
            .w_full()
            .when(!tiny, |el| el.child(eyebrow))
            .child(
                lift(name)
                    .w_full()
                    .mt(px(if tiny {
                        0.
                    } else if small {
                        8.
                    } else {
                        16.
                    }))
                    .child(headline(title, m, window, colors.text)),
            )
            .child(
                lift(meta)
                    .w_full()
                    .mt(px(if tiny {
                        4.
                    } else if small {
                        8.
                    } else {
                        17.
                    }))
                    .child(line),
            )
            .child(
                div()
                    .mt(px(if tiny {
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
        let id = item.id;
        let small = m.pocket || m.stacked;
        let s = m.scale;
        let room = m.summary_width();
        let narrow = room < 320. * s;
        let tall = if small {
            (m.height * 0.113).clamp(42., 50.)
        } else {
            54. * s
        };
        let side = if small { 44. } else { 48. * s };
        let main = if small {
            (m.width * 0.16).clamp(112., 152.)
        } else {
            166. * s
        };
        let colors = self.home.lighting.frame.colors;
        let label = tr!("启动游戏");
        let busy = self.launch_blocked(id);
        let (group, sensor) = motion_zone("launch-group", 320, window, cx);
        let top = effects::offset(group);
        let ink = self.home.lighting.frame.ink;
        let start = Button::animated("home-launch", label, 420, move |f| {
            let cover = f.hover;
            row()
                .relative()
                .top(px(top))
                .overflow_hidden()
                .justify_center()
                .gap(px(if small { 9. } else { 13. }))
                .w(px(main))
                .h(px(tall))
                .text_size(px(if small { 15. } else { 16. } * s))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.on_accent)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .h_full()
                        .w(px(main * (1.02 * cover - 0.02).max(0.)))
                        .bg(colors.accent_pressed.opacity(0.58))
                        .g2(Curve::Left),
                )
                .child(effects::play(f, colors.accent))
                .when_else(
                    !label.is_ascii() && label.chars().count() < 8,
                    |el| {
                        el.child(
                            row()
                                .gap(px(0.96 * s))
                                .children(label.chars().map(|c| div().child(c.to_string()))),
                        )
                    },
                    |el| el.child(label),
                )
                .when_some(f.entered.filter(|ms| *ms < 730.), |el, ms| {
                    el.child(effects::shine(ms))
                })
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            view.launch_from(id, Route::Home, None, window, cx);
        }));
        let menu = self.dropdown(
            "launch-modes",
            popup::Menu::Launch(id, main + side),
            move |open| {
                Button::animated("home-options", tr!("启动选项"), 320, move |f| {
                    let fill = if open { 1. } else { f.hover.max(f.depth) };
                    let tint = ink.split.opacity(0.098 * (1. - fill));
                    row()
                        .justify_center()
                        .relative()
                        .top(px(top))
                        .bg(tint)
                        .g2(Curve::Right)
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(colors.accent_pressed.opacity(fill))
                                .g2(Curve::Right),
                        )
                        .text_color(colors.on_accent)
                        .w(px(side))
                        .h(px(tall))
                        .child(
                            divider(21., colors.on_accent.opacity(0.34))
                                .absolute()
                                .left_0(),
                        )
                        .child(popup::Arrow {
                            id: "launch-arrow",
                            open,
                            depth: f.depth,
                        })
                })
            },
            cx,
        );
        let start = row()
            .gap_0()
            .relative()
            .flex_none()
            .h(px(tall))
            .child(
                effects::primary(group, self.home.lighting.frame)
                    .absolute()
                    .left_0()
                    .w(px(main + side))
                    .h(px(tall)),
            )
            .child(sensor)
            .child(start)
            .child(menu);

        let detail = Button::animated("home-instance-detail", tr!("实例详情"), 340, move |f| {
            let t = f.hover;
            let icon = effects::glyph(IconName::ArrowUpRight, 19., 0., 1. - f.depth * 0.12);

            div().flex().px(px(if narrow { 4. } else { 11. })).child(
                row()
                    .relative()
                    .top(px(f.depth))
                    .h(px(if small { 40. } else { 48. }))
                    .gap(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.text.blend(colors.accent.opacity(f.tint)))
                    .text_size(px(if small { 14. } else { 15. } * s))
                    .when(!narrow, |e| e.child(tr!("实例详情")))
                    .child(
                        div()
                            .relative()
                            .left(px(2. * t))
                            .top(px(-2. * t))
                            .child(icon),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .bottom(px(8.))
                            .h(px(1.))
                            .w(gpui_kit::relative(t))
                            .bg(colors.accent),
                    ),
            )
        })
        .track_focus(&self.home_details_focus)
        .on_click(cx.listener(move |view, _, window, cx| view.inspect_home(id, window, cx)));

        row()
            .gap(px(if small { 12. } else { 20. }))
            .when_else(
                busy,
                |line| {
                    line.child(
                        self.launch_button("home-busy", id, cx)
                            .padding(px(12.), px(10.)),
                    )
                },
                |line| line.child(start),
            )
            .child(detail)
    }
}

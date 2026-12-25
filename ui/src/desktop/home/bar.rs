use super::*;
use crate::design_system::{Continuous, Curve};
use crate::{
    design_system::{motion_zone, scaled_bamboo_mark, status},
    desktop::{accounts::account_head, settings::ThemePreference},
};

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
    let mut style = window.text_style();
    style.font_weight = if m.phone {
        FontWeight::MEDIUM
    } else {
        FontWeight::SEMIBOLD
    };
    style.color = color;
    style.font_family = "Google Sans".into();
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
        .font_weight(style.font_weight);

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

/// Pages listed here give their heading or back action to the phone bar.
/// Others keep both in the body.
pub(super) fn bar_title(route: Route) -> Option<&'static str> {
    match route {
        Route::Instances
        | Route::Detail(_)
        | Route::Create
        | Route::Multiplayer
        | Route::Settings => Some(route.title()),
        _ => None,
    }
}

/// Fixed side lanes hold the navigation still when the label or a running task changes.
#[derive(Clone, Copy, Debug)]
pub(super) struct PhoneBar {
    brand: f32,
    tools: f32,
    label: f32,
}

impl PhoneBar {
    // Four 42 px cells, three 2 px gaps and the tray padding.
    const NAVIGATION: f32 = MEASURE_NAVIGATION;
    // Tasks, theme and settings at 34 px, the account at 32 px, and three 2 px gaps.
    // Always reserve the task button, so starting a download moves nothing.
    const TOOLS: f32 = 3. * 34. + 32. + 3. * 2.;
    const LOGO: f32 = 32. * 1.13;
    const GAP: f32 = logical::SPACE_S2;

    fn applies(m: Layout) -> bool {
        m.phone && m.width < 1140. * m.scale
    }

    /// Returns `None` when the page must show its own heading.
    pub(super) fn new(m: Layout) -> Option<Self> {
        if !Self::applies(m) {
            return None;
        }

        let free = m.width - 2. * m.inset - Self::NAVIGATION - Self::GAP;
        let tools = Self::TOOLS.max(free * 0.5);
        let brand = free - tools;
        let label = (brand - Self::LOGO - Self::GAP * 1.5).min(160. * m.scale);

        (label >= 96. * m.scale).then_some(Self {
            brand,
            tools,
            label,
        })
    }
}

impl AppShell {
    /// Text needs a surface when the wallpaper runs behind the bar.
    fn bar_plate(&self) -> bool {
        self.appearance.has_backdrop() && !self.appearance.staged
    }

    /// The arrow and its label share one target that fills the height of the bar.
    fn bar_back(
        &self,
        id: &'static str,
        name: String,
        title: &'static str,
        bar: PhoneBar,
        m: Layout,
    ) -> Button {
        let colors = self.home.lighting.frame.colors;
        let plate = self.bar_plate();
        let scale = m.scale;

        Button::animated(id, name, 180, move |f| {
            let press = colors
                .surface_hover
                .opacity(f.hover.max(f.depth).clamp(0., 1.));
            let fill = if plate {
                colors.surface.blend(press)
            } else {
                press
            };

            row()
                .h(px(m.header))
                .min_w(CONTROL_ANDROID_MIN_TARGET_DP * scale)
                .max_w(px(bar.label))
                .child(
                    row()
                        .relative()
                        .top(px(f.depth))
                        .min_w_0()
                        .h(BUTTON_MEDIUM * scale)
                        .px(SPACE_TIGHT * scale)
                        .gap(SPACE_S1 * scale)
                        .bg(fill)
                        .g2(Curve::Control)
                        .text_size(TEXT_H3.size * scale)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.text)
                        .child(
                            div()
                                .flex_none()
                                .child(scaled_icon(IconName::ArrowLeft, 1.)),
                        )
                        .child(div().min_w_0().truncate().child(title)),
                )
        })
        .focus_inside(Curve::Control)
    }

    /// Names the page beside the logo, or the launcher while the body keeps its heading.
    fn phone_label(
        &self,
        bar: PhoneBar,
        m: Layout,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        match self.route {
            Route::Detail(_) => {
                // The body shows the full instance name. The bar names the way out.
                let parent = self.detail_parent();
                return self
                    .bar_back("back-from-instance", parent.to_owned(), parent, bar, m)
                    .track_focus(&self.detail.back_focus)
                    .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)))
                    .into_any_element();
            }
            Route::Create => {
                // Changing a loader has its own heading and back action in the body.
                if let Some(parent) = self.create_parent() {
                    let name = tr_format!("返回{}", parent);
                    return self
                        .bar_back("create-back", name, self.route.title(), bar, m)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.step_back_create(window, cx)),
                        )
                        .into_any_element();
                }
            }
            _ => {}
        }

        let colors = self.home.lighting.frame.colors;
        let size = TEXT_H3.size * m.scale;
        let small = TEXT_LABEL.size * m.scale;
        let gap = 8. * m.scale;
        let plate = self.bar_plate();
        let pad = if plate { 8. } else { 0. };
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let measure = |text: &str, size: Pixels| {
            crate::desktop::staging::line_width(text, size, &style, window).ceil()
        };
        let room = bar.label - pad * 2.;
        let named = self.bar_names_page() && self.route != Route::Create;
        let page = bar_title(self.route).filter(|_| named);
        let title = page.unwrap_or_else(|| {
            let name = "Bamboo Launcher";
            if measure(name, size) <= room {
                name
            } else {
                "Bamboo"
            }
        });
        let count = (self.route == Route::Instances).then(|| self.instance_count_label(cx));
        let both = count
            .as_ref()
            .is_none_or(|count| measure(title, size) + gap + measure(count, small) <= room);
        // A selection count matters more than the heading. A plain total gives way to it.
        let selecting = self.has_instance_multi_select();
        let show_title = both || !selecting;
        let count = count.filter(|_| both || selecting);

        row()
            .min_w_0()
            .max_w(px(bar.label))
            .gap(px(gap))
            .px(px(pad))
            .line_height(TEXT_H2.line_height * m.scale)
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors.text)
            .when(plate, |el| el.bg(colors.surface).g2(Curve::Control))
            .children(show_title.then(|| {
                div()
                    .id("page-label")
                    .when(page.is_some(), |el| {
                        el.role(Role::Heading).aria_level(1).aria_label(title)
                    })
                    .min_w_0()
                    .truncate()
                    .text_size(size)
                    .child(title)
            }))
            .children(count.map(|count| {
                div()
                    .id("instance-result-count")
                    .role(Role::Status)
                    .min_w_0()
                    .truncate()
                    .text_size(small)
                    .text_color(colors.text_muted)
                    .child(count)
            }))
            .into_any_element()
    }

    pub(in crate::desktop) fn home_bar(
        &mut self,
        m: Layout,
        show_filters: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = self.home.lighting.frame.colors;
        let compact = m.width < 1140. * m.scale;
        // The label names the page, so wide phones use the same icon strip.
        let icons = PhoneBar::applies(m) || m.width < 900. * m.scale;
        let tight = m.width < 500. * m.scale;
        let phone_bar = PhoneBar::new(m).filter(|_| self.route != Route::Resources);
        let (logo, sensor) = motion_zone("home-logo", 600, window, cx);
        let logo_size = if compact { 1.13 } else { 1.48 };
        let brand = row()
            .relative()
            .gap(SPACE_S2)
            .child(
                row()
                    .size(METRIC_BRAND * logo_size)
                    .justify_center()
                    .relative()
                    .top(px(-3. * logo.hover))
                    .child(scaled_bamboo_mark(
                        cx,
                        logo_size * (1. - 0.045 * logo.hover),
                    )),
            )
            .child(sensor)
            .children(phone_bar.map(|bar| self.phone_label(bar, m, window, cx)))
            .when(!icons, |el| {
                el.child(
                    div()
                        .text_size((if compact { TEXT_H3.size } else { TEXT_H2.size }) * m.scale)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Bamboo Launcher"),
                )
            });

        let (nav, nav_width) = self.navigation_strip(m, icons, compact, window, cx);
        let (mode, label, glyph) = if self.appearance.night(window) {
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
                .gap(SPACE_COMPACT)
                .px(SPACE_S1)
                .h(BUTTON_MEDIUM)
                .children(face.map(|user| {
                    account_head(user, px(if compact { 24. } else { 28. }), window, cx)
                }))
                .when(face.is_none(), |el| {
                    el.child(scaled_icon(IconName::UserRound, 1.))
                })
                .when(!compact, |el| {
                    el.child(
                        div()
                            .max_w(METRIC_ACCOUNT_NAME)
                            .truncate()
                            .text_size(TEXT_ACTION.size)
                            .child(name.clone()),
                    )
                });
        let account_open = self.current_navigation() == Route::Accounts;
        let account_menu = self.dropdown(
            "profile-picker",
            popup::Menu::Account,
            move |open| {
                Button::animated("manage-accounts", name, 280, move |f| {
                    let fill = if open { 1. } else { f.hover.max(f.depth) };
                    div()
                        .relative()
                        .top(px(f.depth))
                        .bg(if account_open {
                            colors.surface_selected
                        } else {
                            colors.surface_hover.opacity(fill)
                        })
                        .when(account_open, |el| el.text_color(colors.accent))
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
        let side = if compact { 34. } else { 36. };
        let tasks = self.task_button(side, cx);
        let busy = tasks.is_some();
        let tools = row()
            .gap(if tight { SPACE_S0 } else { SPACE_MICRO })
            .when(
                self.route == Route::Resources
                    || (!cfg!(target_os = "android") && self.route != Route::Home),
                |el| el.child(self.header_filters(show_filters, cx)),
            )
            .children(tasks)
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
                    self.route == Route::Settings,
                )
                .on_click(
                    cx.listener(|view, _, window, cx| view.navigate(Route::Settings, window, cx)),
                ),
            )
            .when(!compact, |el| {
                el.child(divider(20., colors.border).mx(SPACE_S3))
            })
            .child(account_menu);
        #[cfg(not(target_os = "android"))]
        let tools = tools.when(!tight, |el| {
            let icon = |id, label, glyph| {
                let side = if compact { 30. } else { 36. };
                tool(self.home.lighting.frame, id, label, glyph, side, false)
            };
            el.child(divider(20., colors.border).mx(if compact {
                SPACE_MICRO
            } else {
                SPACE_COMPACT
            }))
            .children(Self::window_controls(window, cx, icon))
        });

        // Balance the two wings while there is room. Let them use intrinsic
        // widths first on narrow screens, especially with a filter or a job.
        let pad = if tight { 5. } else { m.inset };
        let room = (m.width - 2. * pad - nav_width - 8.) * 0.5;
        let min_side = if compact { 228. } else { 370. };
        let actions = (f32::from(busy) + f32::from(show_filters)) * (side + 2.);
        let center = !tight && room >= (min_side + actions).max(210. * m.scale);
        let lanes = match phone_bar {
            Some(bar) => Some((bar.brand, bar.tools)),
            None => center.then_some((room, room)),
        };
        let brand = brand.when_some(lanes, |el, (width, _)| el.w(px(width)));
        let tools = tools.when_some(lanes, |el, (_, width)| el.w(px(width)).justify_end());

        row()
            .h(px(m.header))
            .w_full()
            .flex_none()
            // Do not let the scene capture a touch before it becomes a navigation click.
            .occlude()
            .pl(px(pad))
            .pr(px(pad))
            .gap(SPACE_S1)
            .justify_between()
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
        let tiny = if m.phone {
            m.hero < 136. * m.scale
        } else {
            m.hero < 210. || m.stacked && m.hero - m.stage.height < 190.
        };
        let narrow = m.summary_width() < 324. * m.scale;
        let active = current.is_some_and(|item| self.launch_blocked(item.id));
        // The button below already says what to do.
        let welcome = if cfg!(target_os = "android") {
            tr!("新建实例")
        } else {
            tr!("开始你的冒险")
        };
        let title = current
            .map_or(welcome, |i| i.name.as_str())
            .replace(['\n', '\r'], " ");
        let started = Some(self.home.identity);
        let (duration, delay) = if cfg!(target_os = "android") {
            (420., 58.)
        } else {
            (180., 30.)
        };
        let name = progress(started, 0., duration, window, cx);
        let meta = progress(started, delay, duration, window, cx);
        let caption = if small { TEXT_CAPTION } else { TEXT_BODY };
        let eyebrow = row()
            .gap(if small { SPACE_S2 } else { SPACE_S3 })
            .text_color(colors.accent)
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
                            .bg(colors.accent)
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
                lift(name)
                    .w_full()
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
                lift(meta)
                    .w_full()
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
        let id = item.id;
        let small = m.pocket || m.stacked;
        let s = m.scale;
        let room = m.summary_width();
        let narrow = room < 320. * s;
        let tall = if m.phone {
            48. * s
        } else if small {
            (m.height * 0.113).clamp(42., 50.)
        } else {
            54. * s
        };
        let side = if m.phone {
            40. * s
        } else if small {
            44.
        } else {
            48. * s
        };
        let main = if m.phone {
            138. * s
        } else if small {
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
                .gap(if small { SPACE_S2 } else { SPACE_S3 })
                .when(m.phone, |el| el.gap(SPACE_COMPACT * s).pr(SPACE_S3 * s))
                .w(px(main))
                .h(px(tall))
                .text_size(
                    if small {
                        TEXT_ACTION.size
                    } else {
                        TEXT_H3.size
                    } * s,
                )
                .font_weight(if m.phone {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::SEMIBOLD
                })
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
                .child(effects::play(f, colors.accent, m.phone.then_some(s)))
                .when_else(
                    !label.is_ascii() && label.chars().count() < 8,
                    |el| {
                        el.child(
                            row()
                                .gap((if m.phone { SPACE_S0 } else { SPACE_MICRO }) * s)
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
                    let tint = ink
                        .split
                        .opacity(if m.phone { 0. } else { 0.098 * (1. - fill) });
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
                            divider(
                                if m.phone { 20. * s } else { 21. },
                                colors.on_accent.opacity(0.34),
                            )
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
        let face = if m.phone {
            use crate::design_system::tokens::RADIUS_CONTROL;
            use gpui_kit::{linear_color_stop, linear_gradient};

            let edge = (1.5 - group.depth) * s;
            div()
                .relative()
                .top(px(top))
                .bg(linear_gradient(
                    ink.angle,
                    linear_color_stop(ink.start, 0.),
                    linear_color_stop(ink.end, 1.),
                ))
                .g2(Curve::Control)
                .rounded(RADIUS_CONTROL)
                .shadow(vec![
                    shadow(ink.edge, edge, 0.5, 0.),
                    shadow(ink.shadow.opacity(0.12), 6. * s, 0.5, -2. * s),
                ])
        } else {
            effects::primary(group, self.home.lighting.frame)
        };
        let start = row()
            .gap_0()
            .relative()
            .flex_none()
            .h(px(tall))
            .child(face.absolute().left_0().w(px(main + side)).h(px(tall)))
            .child(sensor)
            .child(start)
            .child(menu);

        let detail = Button::animated(
            "home-instance-detail",
            tr!("实例详情"),
            effects::LINK_MS,
            move |f| {
                let label = (!narrow).then(|| tr!("实例详情").into());

                let pad = if narrow {
                    4.
                } else if m.phone {
                    8. * s
                } else {
                    11.
                };

                div().flex().px(px(pad)).child(
                    effects::link_face(f, colors, label, m.phone.then_some(s), px(8.))
                        .h(px(if m.phone {
                            tall
                        } else if small {
                            40.
                        } else {
                            48.
                        }))
                        .text_size(
                            if small {
                                TEXT_BODY.size
                            } else {
                                TEXT_ACTION.size
                            } * s,
                        ),
                )
            },
        )
        .track_focus(&self.home_details_focus)
        .on_click(cx.listener(move |view, _, window, cx| {
            if m.phone {
                view.open_detail(id, window, cx);
            } else {
                view.inspect_home(id, window, cx);
            }
        }));

        row()
            .gap(if small { SPACE_S3 } else { SPACE_S5 })
            .when_else(
                busy,
                |line| {
                    line.child(
                        self.launch_button("home-busy", id, cx)
                            .padding(SPACE_S3, SPACE_COMPACT),
                    )
                },
                |line| line.child(start),
            )
            .child(detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_label_never_displaces_the_navigation_or_the_tools() {
        for scale in [0.9, 1., 1.25] {
            for width in [560., 640., 773., 890., 1000.] {
                let m = Layout::new(width * scale, 360. * scale, scale, true);
                let bar = PhoneBar::new(m).expect("landscape phones have room for a label");
                let used = bar.brand + bar.tools + PhoneBar::NAVIGATION + PhoneBar::GAP;

                assert!((used + m.inset * 2. - m.width).abs() < 0.01);
                assert!(bar.tools >= PhoneBar::TOOLS);
                assert!(bar.label + PhoneBar::LOGO + PhoneBar::GAP <= bar.brand);
                assert!(bar.label <= 160. * scale + 0.01);
            }
        }
    }

    #[test]
    fn a_cramped_phone_drops_the_label_but_keeps_every_control() {
        // At 80% the controls keep their size while the window has only 448 px.
        let m = Layout::new(448., 288., 0.8, true);
        let used = PhoneBar::LOGO + PhoneBar::NAVIGATION + PhoneBar::TOOLS + PhoneBar::GAP;

        assert!(PhoneBar::applies(m));
        assert!(PhoneBar::new(m).is_none());
        assert!(used + m.inset * 2. <= m.width);
    }

    #[test]
    fn desktop_and_portrait_keep_their_page_headings() {
        assert!(PhoneBar::new(Layout::new(1280., 720., 1., false)).is_none());
        assert!(PhoneBar::new(Layout::new(360., 774., 1., true)).is_none());
    }
}

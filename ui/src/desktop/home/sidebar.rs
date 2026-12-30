//! The navigation beside the page. It stays on the shell while pages change in the sheet.
use super::*;
use crate::{
    design_system::{
        ButtonMotion, Curve, MarkerFrame, action_glyph,
        content::text::{InlineText, marquee_text},
        selection_amount,
    },
    desktop::{accounts::account_head, settings::ThemePreference},
};
use bamboo_ui_home::{brand::Brand, thumbnail::Thumbnail};
use gpui_kit::ElementId;

const RESIZE: Duration = Duration::from_millis(260);

/// How much of the window the navigation takes, before the frame is measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Presence {
    Hidden,
    Rail,
    Full,
}

impl Presence {
    /// `choice` is the saved preference. Without one the sidebar opens while the page
    /// beside it still has room for two columns.
    fn new(width: f32, height: f32, choice: Option<bool>) -> Self {
        let page = width - logical::METRIC_SIDEBAR - logical::METRIC_SHEET_GAP;
        if compact_layout(page, height) {
            return Self::Rail;
        }

        if choice.unwrap_or(page >= BREAKPOINT_SIDEBAR_PAGE) {
            Self::Full
        } else {
            Self::Rail
        }
    }

    fn width(self) -> f32 {
        match self {
            Self::Hidden => 0.,
            Self::Rail => logical::METRIC_SIDEBAR_RAIL,
            Self::Full => logical::METRIC_SIDEBAR,
        }
    }
}

/// The current width, and whether labels fit beside the icons.
#[derive(Clone, Copy)]
pub(in crate::desktop) struct Sidebar {
    pub width: f32,
    presence: Presence,
    touch: bool,
}

/// One row of the sidebar in window units.
#[derive(Clone, Copy)]
struct Row {
    top: f32,
    height: f32,
}

/// What a row shows before its label.
enum Lead {
    Glyph(IconName),
    /// The glyph of a running task keeps the color of its state.
    Status(IconName, Hsla, usize),
    Art(AnyElement),
    Island(Thumbnail),
}

struct Entry {
    id: ElementId,
    label: SharedString,
    rail_label: Option<&'static str>,
    detail: Option<SharedString>,
    lead: Lead,
    row: Row,
    active: bool,
}

/// MochiNavigationRail selectedLabelOnly. Only the two destinations changing state
/// reveal a label, even when the moving marker crosses other rows.
#[derive(Clone, Copy)]
struct RailLabel {
    lift: f32,
    top: f32,
    alpha: f32,
    side: f32,
}

impl RailLabel {
    fn layout(height: f32, side: f32, scale: f32, progress: f32) -> Self {
        let line = f32::from(TEXT_MICRO.line_height) * scale;
        let inset = logical::SPACE_MICRO * scale;
        let room = height - line - inset * 2.;
        let minimum = f32::from(ICON_SMALL) * scale;
        let t = if room < minimum {
            0.
        } else {
            progress.clamp(0., 1.)
        };
        let gap = (room - side).clamp(0., logical::SPACE_S1 * scale);
        let side = side + (room - side).min(0.) * t;
        let lift = (line + gap) * 0.5 * t;
        let top = (height + side + gap - line) * 0.5 + logical::SPACE_S2 * scale * (1. - t);
        let fade = ((t - 0.35) / 0.65).clamp(0., 1.);
        Self {
            lift,
            top,
            alpha: fade * fade * (3. - 2. * fade),
            side,
        }
    }
}

impl AppShell {
    /// Measure the sidebar for this frame. `width` and `height` are inside the system insets.
    pub(in crate::desktop) fn measure_sidebar(
        &mut self,
        width: f32,
        height: f32,
        window: &Window,
        cx: &App,
    ) -> Sidebar {
        let scale = self.appearance.ui_scale();
        let settled = Presence::new(width / scale, height / scale, self.appearance.sidebar());
        let immersed = self.route == Route::Home && self.home.full;
        let presence = if immersed || matches!(self.route, Route::Launch(_)) {
            Presence::Hidden
        } else {
            settled
        };

        let now = Instant::now();
        let target = presence.width();
        let duration = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            RESIZE
        };
        let spring = self.home.sidebar.get_or_insert(Spring::rest(target, now));
        *spring = spring.aim(target, now, duration);
        if spring.moving(now) {
            window.request_animation_frame();
        }

        Sidebar {
            width: spring.position(now).max(0.) * scale,
            presence: if presence == Presence::Hidden {
                settled
            } else {
                presence
            },
            touch: compact_layout(width / scale, height / scale),
        }
    }

    fn sidebar_entry(
        &self,
        entry: Entry,
        marker: &MarkerFrame,
        full: bool,
        scale: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Button {
        let Entry {
            id,
            label,
            rail_label,
            detail,
            lead,
            row: place,
            active,
        } = entry;
        let colors = self.home.lighting.frame.colors;
        let reduced = cx.reduce_motion();
        let cover = marker.coverage(place.top, place.height);
        let presence = if full { Presence::Full } else { Presence::Rail };
        let pad = if full {
            logical::SPACE_S3
        } else {
            logical::SPACE_S2
        };
        let width = (presence.width() - pad * 2.) * scale;
        let art_row = matches!(lead, Lead::Island(_));
        let side = match &lead {
            Lead::Island(_) => METRIC_SIDEBAR_ART,
            Lead::Art(_) => METRIC_TOPBAR_FACE_COMPACT,
            _ => ICON_MEDIUM,
        };
        let progress = if full || matches!(lead, Lead::Status(..)) {
            0.
        } else {
            selection_amount(id.clone(), active, window, cx)
        };
        let rail = RailLabel::layout(place.height, f32::from(side) * scale, scale, progress);
        let caption =
            (rail.alpha > 0.).then(|| rail_label.map_or_else(|| label.clone(), SharedString::from));
        let text = match &lead {
            Lead::Status(_, _, count) if *count > 1 => InlineText::new("task-count")
                .number_in("count", label.clone(), *count as u64)
                .into_any_element(),
            _ => label.clone().into_any_element(),
        };
        let task = matches!(lead, Lead::Status(..));
        let bounds = [place.top, place.height];
        let icon = ICON_MEDIUM * scale;

        marker
            .button(
                id,
                label,
                bounds,
                active,
                colors,
                move |mut motion: ButtonMotion| {
                    if reduced {
                        motion.icon_depth = 0.;
                        motion.icon_hover = 0.;
                    }

                    let glyph = |glyph, ink| {
                        div()
                            .flex_none()
                            .relative()
                            .top(px(motion.icon_depth))
                            .text_color(ink)
                            .child(action_glyph(glyph, px(rail.side), motion))
                            .into_any_element()
                    };
                    let rest = colors.text_muted;
                    let lead = match lead {
                        Lead::Glyph(name) => {
                            glyph(name, rest.blend(colors.accent_ink.opacity(cover)))
                        }
                        Lead::Status(name, ink, _) => glyph(name, ink),
                        Lead::Art(art) => art,
                        Lead::Island(island) => div()
                            .relative()
                            .flex_none()
                            .size(px(rail.side))
                            .child(island)
                            .into_any_element(),
                    };
                    // Pictures may be wider than a glyph. They keep the same center.
                    let lead = if art_row {
                        div().flex_none().child(lead)
                    } else {
                        row().flex_none().w(icon).justify_center().child(lead)
                    };
                    let content = row().w(px(width)).h(px(place.height)).gap(SPACE_S3 * scale);

                    if !full {
                        return content
                            .relative()
                            .overflow_hidden()
                            .justify_center()
                            .child(lead.relative().top(px(-rail.lift)))
                            .children(caption.map(|label| {
                                div()
                                    .absolute()
                                    .left(px(logical::SPACE_MICRO * scale))
                                    .right(px(logical::SPACE_MICRO * scale))
                                    .top(px(rail.top))
                                    .text_center()
                                    .text_size(TEXT_MICRO.size * scale)
                                    .line_height(TEXT_MICRO.line_height * scale)
                                    .font_weight(FontWeight::MEDIUM)
                                    .opacity(rail.alpha)
                                    .child(marquee_text("rail-caption", label))
                            }));
                    }

                    content.px(SPACE_S3 * scale).child(lead).child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .gap_0()
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(TEXT_ACTION.size * scale)
                                    .line_height(TEXT_ACTION.line_height * scale)
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .child(text),
                            )
                            .children(detail.map(|detail| {
                                let detail = if task {
                                    InlineText::new("task-progress")
                                        .counter_label(detail)
                                        .into_any_element()
                                } else {
                                    detail.into_any_element()
                                };
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(TEXT_CAPTION.size * scale)
                                    .line_height(TEXT_CAPTION.line_height * scale)
                                    .text_color(colors.text_muted)
                                    .child(detail)
                            })),
                    )
                },
            )
            .full_width()
    }

    pub(in crate::desktop) fn sidebar(
        &mut self,
        bar: Sidebar,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let scale = self.appearance.ui_scale();
        let full = bar.presence == Presence::Full;
        let colors = self.home.lighting.frame.colors;
        let pad = if full {
            logical::SPACE_S3
        } else {
            logical::SPACE_S2
        } * scale;
        let width = bar.presence.width() * scale;
        let gap = logical::SPACE_MICRO * scale;
        let summary = self.task_summary();

        // A short phone shares its height between every destination.
        let bottom_rows = 2. + f32::from(summary.is_some()) + f32::from(!bar.touch);
        let rows = 4. + bottom_rows;
        let ideal = if bar.touch {
            logical::METRIC_SIDEBAR_TOUCH_ROW
        } else {
            logical::METRIC_SIDEBAR_ROW
        } * scale;
        let slot = ideal.min((height - pad * 2. - gap * rows) / rows).max(1.);

        let head = if bar.touch {
            0.
        } else if full {
            logical::METRIC_SIDEBAR_HEAD * scale
        } else {
            (logical::METRIC_SIDEBAR_HEAD + logical::METRIC_SIDEBAR_ROW) * scale
        };
        let start = pad + head;
        let place = |index: usize| Row {
            top: start + index as f32 * (slot + gap),
            height: slot,
        };
        let from_end = |index: usize| Row {
            top: height - pad - (index + 1) as f32 * slot - index as f32 * gap,
            height: slot,
        };

        // Instances take only the room between the pages and the tools.
        let nav_end = start + 4. * (slot + gap);
        let tools_top = height - pad - bottom_rows * (slot + gap);
        let caption = if full {
            logical::METRIC_SIDEBAR_CAPTION
        } else {
            logical::SPACE_S4
        } * scale;
        let art_row = logical::METRIC_SIDEBAR_INSTANCE * scale;
        let list_top = nav_end + caption;
        let room = tools_top - logical::SPACE_S3 * scale - list_top;
        let limit = if bar.touch {
            0
        } else {
            ((room / (art_row + gap)).max(0.) as usize).min(5)
        };
        let entries = &self.instance_list.organizer.entries;
        let (favorites, instances) = shelf_items(self.playable(), limit, |id| {
            entries
                .get(&id)
                .map_or((false, None), |entry| (entry.tags.favorite, entry.played))
        });
        let night = self.appearance.night(window);
        let instances: Vec<_> = instances
            .into_iter()
            .map(|item| {
                let playing = self.instance_busy(item.id);
                let detail = if playing {
                    self.instance_status_info(item).0.to_owned()
                } else {
                    Self::library_played(entries.get(&item.id).and_then(|entry| entry.played))
                };
                (item.id, item.name.clone(), detail, landscape(item))
            })
            .collect();
        let instance_row = |index: usize| Row {
            top: list_top + index as f32 * (art_row + gap),
            height: art_row,
        };

        let current = self.current_navigation();
        let opened = match self.route {
            Route::Detail(id) => instances.iter().position(|item| item.0 == id),
            _ => None,
        };
        let pages = [
            (Route::Home, "nav-home", IconName::House),
            (Route::Instances, "nav-instances", IconName::Package),
            (Route::Resources, "nav-resources", IconName::Search),
            (Route::Multiplayer, "nav-multiplayer", IconName::Server),
        ];
        let goal = match (opened, current) {
            (Some(index), _) => Some(instance_row(index)),
            (None, Route::Settings) => Some(from_end(1)),
            (None, Route::Accounts) => Some(from_end(0)),
            (None, route) => pages.iter().position(|item| item.0 == route).map(place),
        };
        let marker = self.home.nav.frame(
            goal.map(|row| [row.top, row.height]),
            Curve::Control,
            window,
            cx,
        );
        let hold = |row: Row, child: AnyElement| {
            div()
                .absolute()
                .left(px(pad))
                .w(px(width - pad * 2.))
                .top(px(row.top))
                .h(px(row.height))
                .child(child)
        };
        let mut children = Vec::new();

        for (index, (route, id, glyph)) in pages.into_iter().enumerate() {
            let active = route == current && opened.is_none();
            let entry = Entry {
                id: id.into(),
                label: route.title().into(),
                rail_label: (route == Route::Multiplayer).then(|| tr!("联机")),
                detail: None,
                lead: Lead::Glyph(glyph),
                row: place(index),
                active,
            };
            let button = self
                .sidebar_entry(entry, &marker, full, scale, window, cx)
                .on_click(cx.listener(move |view, _, window, cx| {
                    if route == Route::Resources {
                        view.open_resources(window, cx);
                    } else {
                        view.navigate(route, window, cx);
                    }
                }));
            children.push(hold(place(index), button.into_any_element()));
        }

        if !instances.is_empty() && full {
            children.push(
                div()
                    .absolute()
                    .left(px(pad) + SPACE_S3 * scale)
                    .top(px(list_top) - (TEXT_CAPTION.line_height + SPACE_S1) * scale)
                    .text_size(TEXT_CAPTION.size * scale)
                    .line_height(TEXT_CAPTION.line_height * scale)
                    .text_color(colors.text_muted)
                    .child(if favorites {
                        tr!("已收藏")
                    } else {
                        tr!("最近游玩")
                    }),
            );
        }
        for (index, (id, name, detail, world)) in instances.into_iter().enumerate() {
            let art = Thumbnail {
                card_shadow: false,
                id: ("sidebar-island", id).into(),
                world,
                night,
                scale: 1.,
                shift: 0.,
            };
            let entry = Entry {
                id: ("sidebar-instance", id).into(),
                label: name.into(),
                rail_label: None,
                detail: Some(detail.into()),
                lead: Lead::Island(art),
                row: instance_row(index),
                active: opened == Some(index),
            };
            let button = self
                .sidebar_entry(entry, &marker, full, scale, window, cx)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_detail(id, window, cx);
                }));
            children.push(hold(instance_row(index), button.into_any_element()));
        }

        // Tools stack upwards from the account.
        let account = self.sidebar_account(from_end(0), &marker, full, scale, window, cx);
        children.push(hold(from_end(0), account));
        let settings = Entry {
            id: "home-settings".into(),
            label: tr!("设置").into(),
            rail_label: None,
            detail: None,
            lead: Lead::Glyph(IconName::Settings),
            row: from_end(1),
            active: current == Route::Settings,
        };
        let settings = self
            .sidebar_entry(settings, &marker, full, scale, window, cx)
            .on_click(
                cx.listener(|view, _, window, cx| view.navigate(Route::Settings, window, cx)),
            );
        children.push(hold(from_end(1), settings.into_any_element()));

        let mut next = 2;
        if !bar.touch {
            let (mode, label, glyph) = if night {
                (ThemePreference::Light, tr!("浅色模式"), IconName::Sun)
            } else {
                (ThemePreference::Dark, tr!("深色模式"), IconName::Moon)
            };
            let entry = Entry {
                id: "home-mode".into(),
                label: label.into(),
                rail_label: None,
                detail: None,
                lead: Lead::Glyph(glyph),
                row: from_end(next),
                active: false,
            };
            let button = self
                .sidebar_entry(entry, &marker, full, scale, window, cx)
                .on_click(cx.listener(move |view, _, window, cx| view.set_theme(mode, window, cx)));
            children.push(hold(from_end(next), button.into_any_element()));
            next += 1;
        }
        if let Some(summary) = summary {
            let row = from_end(next);
            children.push(hold(
                row,
                self.sidebar_task(row, summary, &marker, full, window, cx),
            ));
        }
        if !bar.touch {
            children.push(self.sidebar_head(bar, pad, window, cx));
        }

        let backing = div()
            .absolute()
            .left(px(pad))
            .w(px(width - pad * 2.))
            .top_0()
            .h_full()
            .child(marker.sidebar_bar(colors.surface_selected));

        div()
            .absolute()
            .left_0()
            .top_0()
            .h(px(height))
            .w(px(bar.width))
            .overflow_hidden()
            .id("sidebar")
            .role(Role::Navigation)
            .aria_label(tr!("主导航"))
            .occlude()
            .child(
                div()
                    .absolute()
                    // The panel leaves as one piece. Its rows never squeeze.
                    .right_0()
                    .w(px(width))
                    .h_full()
                    .opacity((bar.width / width).clamp(0., 1.))
                    .child(backing)
                    .children(children),
            )
    }

    fn sidebar_head(&self, bar: Sidebar, pad: f32, window: &Window, cx: &Context<Self>) -> Div {
        use chrono::Datelike as _;

        let scale = self.appearance.ui_scale();
        let full = bar.presence == Presence::Full;
        let side = logical::METRIC_SIDEBAR_ROW * scale;
        let height = logical::METRIC_SIDEBAR_HEAD * scale;
        let date = chrono::Local::now().date_naive();
        let brand = Brand {
            width: if full {
                logical::METRIC_BRAND_WORD_COMPACT * scale - side
            } else {
                logical::METRIC_BRAND_MARK * scale
            },
            height,
            night: self.appearance.night(window),
            mark: !full,
            month: date.month(),
            day: date.day(),
        };
        let (label, glyph) = if full {
            (tr!("收起侧栏"), IconName::PanelLeftClose)
        } else {
            (tr!("展开侧栏"), IconName::PanelLeftOpen)
        };
        let toggle = tool(
            self.home.lighting.frame,
            "sidebar-toggle",
            label,
            glyph,
            side,
            false,
        )
        .on_click(cx.listener(move |view, _, _, cx| view.set_sidebar(!full, cx)));
        let head = div()
            .absolute()
            .left(px(pad))
            .right(px(pad))
            .top(px(pad * 0.5))
            .flex()
            .items_center();

        if full {
            head.h(px(height))
                .justify_between()
                .pl(SPACE_S2 * scale)
                .child(brand)
                .child(toggle)
        } else {
            head.flex_col().child(brand).child(toggle)
        }
    }

    fn sidebar_account(
        &self,
        place: Row,
        marker: &MarkerFrame,
        full: bool,
        scale: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let user = self.library.selected_account();
        let label: SharedString = user
            .map_or(tr!("账户管理"), |user| user.name.as_str())
            .to_owned()
            .into();
        let lead = match user {
            Some(user) => {
                let head = account_head(user, METRIC_TOPBAR_FACE_COMPACT * scale, window, cx);
                Lead::Art(div().flex_none().child(head).into_any_element())
            }
            None => Lead::Glyph(IconName::UserRound),
        };
        let entry = Entry {
            id: "manage-accounts".into(),
            label,
            rail_label: Some(tr!("账户")),
            detail: None,
            lead,
            row: place,
            active: self.current_navigation() == Route::Accounts,
        };
        self.sidebar_entry(entry, marker, full, scale, window, cx)
            .on_click(cx.listener(|view, _, window, cx| view.navigate(Route::Accounts, window, cx)))
            .into_any_element()
    }

    /// One row covers every launch and download. Several of them open a menu.
    fn sidebar_task(
        &self,
        place: Row,
        (task, count): (tasks::Task, usize),
        marker: &MarkerFrame,
        full: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scale = self.appearance.ui_scale();
        let ink = task.ink(self.home.lighting.frame.colors);
        let (label, detail) = if count > 1 {
            let label = tr_format!("进行中的任务，共 {count} 项", count = count);
            (label, None)
        } else {
            (task.title, Some(task.state.into()))
        };
        let entry = Entry {
            id: "active-tasks".into(),
            label: label.into(),
            rail_label: None,
            detail,
            lead: Lead::Status(task.glyph, ink, count),
            row: place,
            active: false,
        };
        let button = self.sidebar_entry(entry, marker, full, scale, window, cx);
        if count > 1 {
            return self.dropdown("task-picker", popup::Menu::Tasks, move |_| button, cx);
        }

        let target = task.target;
        button
            .on_click(cx.listener(move |view, _, window, cx| match target {
                tasks::Target::Launch(id) => view.navigate(Route::Launch(id), window, cx),
                tasks::Target::Download(id) => view.open_download(id, window, cx),
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_caption_fits_without_resizing_the_hit_area() {
        for scale in [0.875, 1., 1.2] {
            for (height, side) in [(40., 20.), (48., 36.), (40., 24.)] {
                let h = height * scale;
                let side = side * scale;
                let off = RailLabel::layout(h, side, scale, 0.);
                assert_eq!((off.lift, off.alpha, off.side), (0., 0., side));
                let on = RailLabel::layout(h, side, scale, 1.);
                let bottom = on.top + f32::from(TEXT_MICRO.line_height) * scale;
                let top = (h - on.side) * 0.5 - on.lift;
                assert!((top - (h - bottom)).abs() < 0.001);
                assert!(top >= 0. && top + on.side <= on.top + 0.001);
                assert_eq!(on.alpha, 1.);
            }
        }
        assert_eq!(RailLabel::layout(26., 20., 1., 1.).alpha, 0.);
    }

    #[test]
    fn the_sidebar_opens_while_the_page_keeps_two_columns() {
        assert_eq!(Presence::new(1440., 900., None), Presence::Full);
        assert_eq!(Presence::new(1280., 680., None), Presence::Full);
        assert_eq!(Presence::new(1180., 680., None), Presence::Rail);
        assert_eq!(Presence::new(1280., 800., Some(true)), Presence::Full);
        assert_eq!(Presence::new(1920., 1080., Some(false)), Presence::Rail);
    }

    #[test]
    fn compact_windows_always_use_the_rail() {
        for choice in [None, Some(true), Some(false)] {
            assert_eq!(Presence::new(800., 360., choice), Presence::Rail);
            assert_eq!(Presence::new(1280., 480., choice), Presence::Rail);
        }
    }
}

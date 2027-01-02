//! The navigation beside the page. It stays on the shell while pages change in the sheet.
use super::*;
use crate::{
    design_system::{
        Curve, MarkerFrame, SidebarLayout, SidebarRow, action_glyph, content::text::InlineText,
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

    fn width(self, scale: f32) -> f32 {
        match self {
            Self::Hidden => 0.,
            Self::Rail => {
                logical::METRIC_SIDEBAR_RAIL.max(logical::CONTROL_TOUCH_MIN_TARGET / scale)
            }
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

impl Sidebar {
    /// Only fade the frame when hiding navigation, never when folding it into the rail.
    pub(in crate::desktop) fn exposure(self, scale: f32) -> f32 {
        (self.width / (Presence::Rail.width(scale) * scale)).clamp(0., 1.)
    }
}

/// One row of the sidebar in window units.
#[derive(Clone, Copy)]
struct Row {
    top: f32,
    height: f32,
}

/// What a row shows before its label.
enum Lead {
    Page(IconName),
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
        let target = presence.width(scale);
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
        layout: SidebarLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> Button {
        let Entry {
            id,
            label,
            rail_label,
            detail,
            lead,
            row,
            active,
        } = entry;
        let icon_size = match &lead {
            Lead::Island(_) => logical::METRIC_SIDEBAR_ART,
            Lead::Art(_) => logical::METRIC_TOPBAR_FACE_COMPACT,
            _ => logical::ICON_LARGE,
        };
        let title = match &lead {
            Lead::Status(_, _, count) if *count > 1 => Some(
                InlineText::new("task-count")
                    .number_in("count", label.clone(), *count as u64)
                    .into_any_element(),
            ),
            _ => None,
        };
        let detail = detail.map(|text| {
            if matches!(lead, Lead::Status(..)) {
                InlineText::new("task-progress")
                    .counter_label(text)
                    .into_any_element()
            } else {
                text.into_any_element()
            }
        });
        SidebarRow {
            id,
            label,
            short_label: rail_label.map(SharedString::from),
            title,
            detail,
            bounds: [row.top, row.height],
            selected: active,
            rail_page: matches!(lead, Lead::Page(_)),
            icon_size,
        }
        .button(
            layout,
            marker,
            self.home.lighting.sidebar,
            window,
            cx,
            move |motion, ink, side| {
                let glyph = |name, color| {
                    div()
                        .relative()
                        .top(px(motion.icon_depth))
                        .text_color(color)
                        .child(action_glyph(name, px(side), motion))
                        .into_any_element()
                };
                match lead {
                    Lead::Page(name) | Lead::Glyph(name) => glyph(name, ink),
                    Lead::Status(name, color, _) => glyph(name, color),
                    Lead::Art(art) => art,
                    Lead::Island(island) => div()
                        .relative()
                        .size(px(side))
                        .child(island)
                        .into_any_element(),
                }
            },
        )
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
        let colors = self.home.lighting.sidebar;
        let width = bar.presence.width(scale) * scale;
        let summary = self.task_summary();
        let tools = 2 + usize::from(summary.is_some()) + usize::from(!bar.touch);
        let line = f32::from(STROKE_DIVIDER) * scale;
        let divider = 2. * logical::SPACE_S2 * scale + line;
        let available = (height - divider).max(0.);
        let layout = SidebarLayout::new(full, bar.touch, scale, available, 4 + tools);
        let pad = layout.inset;
        let gap = layout.gap;
        let slot = layout.row;
        let start = layout.margin + layout.header;
        let end = tools as f32 * (slot + gap);
        let tools_top = layout.height - layout.margin - end;
        let footer = end + layout.margin;
        let upper = (available - footer).max(slot.min(available));
        let lower = available - upper;
        // Fractional UI scales can leave a subpixel remainder on an exact fit.
        let scrollable = tools_top - upper > 0.01;
        let place = |index: usize| Row {
            top: start + index as f32 * (slot + gap),
            height: slot,
        };
        let from_end = |index: usize| Row {
            top: end - (index + 1) as f32 * slot - index as f32 * gap,
            height: slot,
        };

        // Instances take only the room between the pages and the tools.
        let nav_end = start + 4. * (slot + gap);

        let caption = if full {
            logical::METRIC_SIDEBAR_CAPTION
        } else {
            logical::SPACE_S4
        } * scale;
        let art_row =
            (logical::METRIC_SIDEBAR_INSTANCE * scale).max(logical::CONTROL_TOUCH_MIN_TARGET);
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
        let selected = pages.iter().position(|item| item.0 == current);
        let select = cx.listener(move |view, index: &usize, window, cx| {
            view.select_page(pages[*index].0, window, cx);
        });
        let (finger, sensor) =
            layout.rail_input(pages.len(), selected, scrollable, window, cx, select);
        let goal = if let Some(position) = finger {
            Some(Row {
                top: start + position * (slot + gap),
                height: slot,
            })
        } else {
            opened.map(instance_row).or_else(|| selected.map(place))
        };
        let marker = self.home.nav.rail_frame(
            goal.map(|row| layout.face([row.top, row.height])),
            finger.is_some(),
            layout,
            pages.len(),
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
                lead: Lead::Page(glyph),
                row: place(index),
                active,
            };
            let button = self
                .sidebar_entry(entry, &marker, layout, window, cx)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.select_page(route, window, cx);
                }));
            children.push(hold(place(index), button.into_any_element()));
        }

        if !instances.is_empty() && full {
            children.push(
                div()
                    .absolute()
                    .left(px(pad) + METRIC_SIDEBAR_PADDING * scale)
                    .top(px(list_top) - (TEXT_CAPTION.line_height + SPACE_S1) * scale)
                    .text_size(TEXT_CAPTION.size * scale)
                    .line_height(TEXT_CAPTION.line_height * scale)
                    .text_color(colors.text_muted)
                    .font_weight(FontWeight::SEMIBOLD)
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
                .sidebar_entry(entry, &marker, layout, window, cx)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_detail(id, window, cx);
                }));
            children.push(hold(instance_row(index), button.into_any_element()));
        }

        if !bar.touch {
            children.push(self.sidebar_head(bar, layout, window, cx));
        }
        let backing = |marker: MarkerFrame| {
            div()
                .absolute()
                .left(px(pad))
                .w(px(width - pad * 2.))
                .top_0()
                .h_full()
                .child(marker.sidebar_bar(colors.surface_selected))
        };
        let navigation = div()
            .id("sidebar-pages")
            .h(px(upper))
            .flex_none()
            .overflow_hidden()
            .when(scrollable, |bar| bar.overflow_y_scroll())
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(tools_top))
                    .child(backing(marker))
                    .children(children)
                    .child(sensor),
            );

        let goal = match current {
            Route::Settings => Some(from_end(1)),
            Route::Accounts => Some(from_end(0)),
            _ => None,
        };
        let marker = self.home.tools.frame(
            goal.map(|row| layout.face([row.top, row.height])),
            Curve::Control,
            window,
            cx,
        );
        let mut children = Vec::new();
        // Tools stack upwards from the account.
        let account = self.sidebar_account(from_end(0), &marker, layout, window, cx);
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
            .sidebar_entry(settings, &marker, layout, window, cx)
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
                .sidebar_entry(entry, &marker, layout, window, cx)
                .on_click(cx.listener(move |view, _, window, cx| view.set_theme(mode, window, cx)));
            children.push(hold(from_end(next), button.into_any_element()));
            next += 1;
        }
        if let Some(summary) = summary {
            let row = from_end(next);
            children.push(hold(
                row,
                self.sidebar_task(row, summary, &marker, layout, window, cx),
            ));
        }

        let actions = div()
            .id("sidebar-tools")
            .flex_none()
            .h(px(lower))
            .overflow_hidden()
            .when(footer - lower > 0.01, |bar| bar.overflow_y_scroll())
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(footer))
                    .child(backing(marker))
                    .children(children),
            );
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
                    .flex()
                    .flex_col()
                    .relative()
                    .flex_none()
                    .left(px(bar.width - width))
                    .w(px(width))
                    .h_full()
                    .opacity((bar.width / width).clamp(0., 1.))
                    .child(navigation)
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(divider))
                            .child(
                                div()
                                    .w(px(if full {
                                        width - 2. * pad
                                    } else {
                                        logical::SPACE_S8 * scale
                                    }))
                                    .h(px(line))
                                    .bg(colors.divider()),
                            ),
                    )
                    .child(actions),
            )
    }

    fn select_page(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if route == Route::Resources {
            self.open_resources(window, cx);
        } else {
            self.navigate(route, window, cx);
        }
    }

    fn sidebar_head(
        &self,
        bar: Sidebar,
        layout: SidebarLayout,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        use chrono::Datelike as _;

        let scale = self.appearance.ui_scale();
        let full = bar.presence == Presence::Full;
        let pad = layout.inset;
        let side = layout.toggle;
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
            .top(px(layout.margin))
            .flex()
            .items_center();

        if full {
            head.h(px(layout.header))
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
        layout: SidebarLayout,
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
                let side = layout.artwork_size(logical::METRIC_TOPBAR_FACE_COMPACT);
                let head = account_head(user, px(side), window, cx);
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
        self.sidebar_entry(entry, marker, layout, window, cx)
            .on_click(cx.listener(|view, _, window, cx| view.navigate(Route::Accounts, window, cx)))
            .into_any_element()
    }

    /// One row covers every launch and download. Several of them open a menu.
    fn sidebar_task(
        &self,
        place: Row,
        (task, count): (tasks::Task, usize),
        marker: &MarkerFrame,
        layout: SidebarLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = task.ink(self.home.lighting.sidebar);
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
        let button = self.sidebar_entry(entry, marker, layout, window, cx);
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
    fn only_hiding_the_rail_reveals_the_canvas_at_the_window_edges() {
        for scale in [0.7, 1., 1.5] {
            let rail = Presence::Rail.width(scale) * scale;
            let exposure = |width| {
                Sidebar {
                    width,
                    presence: Presence::Rail,
                    touch: true,
                }
                .exposure(scale)
            };
            assert_eq!(exposure(0.), 0.);
            assert_eq!(exposure(rail * 0.5), 0.5);
            assert_eq!(exposure(rail), 1.);
            assert_eq!(exposure(Presence::Full.width(scale) * scale), 1.);
        }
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

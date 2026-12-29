mod backdrop;
mod bar;
pub(super) mod effects;
mod material;
mod popup;
mod shelf;
mod sidebar;
mod tasks;
pub(super) use backdrop::Wings;
pub(super) use bar::LaunchSize;
pub(super) use material::palette;
pub(super) use shelf::IslandTile;
pub(super) use sidebar::Sidebar;
mod viewer;

use super::{
    app_shell::{AppShell, Route},
    create::Composer,
    model::{Instance, ItemId, Library},
    widgets::{column, menu, row},
};
use crate::design_system::Spring;
use crate::design_system::tokens::*;
use crate::design_system::{Button, ButtonState, ButtonVariant, IconName, StatusTone};
use bamboo_ui_home::{
    active_tile_press,
    layout::Layout,
    motion::Slot,
    stage::{Command, Placement, Signal, Stage},
    terrain::{Shot, World},
};
pub(super) use bamboo_ui_widgets::motion::{lift, night, progress, shadow};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, base::GlobalState, div, point,
    prelude::FluentBuilder as _, px,
};
use std::time::{Duration, Instant};

pub(super) struct Home {
    pub(super) scene: Entity<Stage>,
    zoom: Entity<gpui_kit::base::slider::SliderState>,
    zoom_focus: gpui_kit::FocusHandle,
    pub(super) composer: Option<Composer>,
    full: bool,
    nav: crate::design_system::NavigationMarker,
    /// The animated width of the sidebar in layout units.
    sidebar: Option<Spring>,
    lens: Option<viewer::Highlight>,
    scroll: gpui_kit::ScrollHandle,
    grid_size: Option<(f32, f32, usize)>,
    save: Option<gpui_kit::Task<()>>,
    saved: Option<ItemId>,

    pressed: Option<(ItemId, Instant)>,
    identity: Instant,
    shelf: Instant,
    switched: Option<Instant>,
    selection: bamboo_ui_home::recent::Selection,
    pan: Option<Spring>,
    lighting: material::Lighting,
    /// The landscape and subject already framed behind a page.
    framed: Option<(World, Shot)>,
    tide: backdrop::Tide,
}

impl Home {
    pub fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let zoom = viewer::zoom_slider(cx);
        let dark = night(cx);
        cx.background_executor()
            .spawn(async move {
                bamboo_ui_home::thumbnail::warm(dark);
                bamboo_ui_home::thumbnail::warm(!dark);
            })
            .detach();
        cx.on_app_quit(|view, _| {
            let last = view.home.save.take();
            async move {
                if let Some(task) = last {
                    task.await;
                }
            }
        })
        .detach();

        let scene = cx.new(|cx| Stage::new(window, cx));
        cx.subscribe_in(&scene, window, |view, _, signal, window, cx| match signal {
            Signal::Expand => {
                view.expand_home(true, window, cx);
                cx.notify();
            }
            Signal::Camera => {
                if view.route == Route::Home && view.home.full {
                    cx.notify();
                }
            }
            Signal::Changed => cx.notify(),
        })
        .detach();

        Self {
            zoom,
            zoom_focus: cx.focus_handle(),
            scene,
            composer: None,
            full: false,
            nav: Default::default(),
            sidebar: None,
            lens: None,
            scroll: gpui_kit::ScrollHandle::new(),
            grid_size: None,
            save: None,
            saved: None,
            pressed: None,
            identity: Instant::now(),
            shelf: Instant::now(),
            switched: None,
            selection: Default::default(),
            pan: None,
            lighting: material::Lighting::new(cx),
            framed: None,
            tide: Default::default(),
        }
    }

    /// The plain area around the sheet, blended with the rest of a theme change.
    pub(super) fn shell_color(&self) -> Hsla {
        self.lighting.frame.colors.shell
    }

    pub fn enter(&mut self) {
        self.identity = Instant::now();
        self.shelf = self.identity;
        self.switched = None;
        self.pressed = None;
        self.selection = Default::default();
        self.pan = None;
        self.scroll.set_offset(Default::default());
    }

    #[cfg(target_os = "android")]
    pub fn can_go_back(&self) -> bool {
        self.composer.is_some() || self.full
    }

    pub(super) fn update_lighting(&mut self, night: bool, window: &Window, cx: &App) {
        self.lighting.update(night, window, cx);
    }
}

pub(super) fn landscape(item: &Instance) -> World {
    World::for_instance(item.home_scene.as_deref(), item.directory.as_deref())
}

pub(super) fn is_playable(library: &Library, item: &Instance) -> bool {
    item.directory.is_some() && library.local_game_versions.contains(&item.version)
}

fn form(seed: u32) -> u32 {
    (seed >> 21) & 7
}

pub(super) fn scene_name(world: World) -> String {
    match world {
        World::Spruce => tr!("云杉山谷"),
        World::Frost => tr!("冰封山巅"),
        World::Mesa => tr!("赤砂峡谷"),
        World::Sakura => tr!("樱花溪谷"),
        World::Autumn => tr!("金秋山林"),
        World::Island { seed, biome } => {
            let region = match biome {
                0 => tr!("青野"),
                1 => tr!("雪岭"),
                2 => tr!("沙海"),
                3 => tr!("樱谷"),
                4 => tr!("秋林"),
                _ => tr!("玄岩"),
            };
            let place = match form(seed) {
                0 => tr!("梯田"),
                1 => tr!("庭院"),
                2 => tr!("海岬"),
                3 => tr!("瀑谷"),
                4 => tr!("遗迹"),
                5 => tr!("湖畔"),
                6 if biome == 5 && seed & (1 << 24) != 0 => tr!("火山"),
                6 => tr!("营地"),
                _ => tr!("石拱"),
            };
            return format!("{region} · {place}");
        }
    }
    .to_owned()
}

/// Prefer favorites in library order, falling back to the most recent games in a single pass.
fn shelf_items<'a>(
    items: impl Iterator<Item = &'a Instance>,
    limit: usize,
    metadata: impl Fn(ItemId) -> (bool, Option<i64>),
) -> (bool, Vec<&'a Instance>) {
    if limit == 0 {
        return (false, Vec::new());
    }

    let mut favorites = Vec::new();
    let mut latest = Vec::with_capacity(limit);
    for item in items {
        let (favorite, played) = metadata(item.id);
        if favorite {
            favorites.push(item);
            if favorites.len() == limit {
                break;
            }
        }
        if !favorites.is_empty() {
            continue;
        }

        let Some(time) = played else {
            continue;
        };
        let index = latest.partition_point(|(other, _)| *other >= time);
        if index < limit {
            if latest.len() == limit {
                latest.pop();
            }
            latest.insert(index, (time, item));
        }
    }
    if favorites.is_empty() {
        (false, latest.into_iter().map(|(_, item)| item).collect())
    } else {
        (true, favorites)
    }
}

fn tool(
    light: material::LightFrame,
    id: &'static str,
    label: &'static str,
    glyph: IconName,
    side: f32,
    active: bool,
) -> Button {
    use bamboo_ui_widgets::action::Tool;

    let tool = match id {
        "home-settings" => Tool::Settings,
        "home-mode" => Tool::Theme { turn: light.turn },
        _ if id.starts_with("scene-") => Tool::Scene,
        _ => Tool::Standard,
    };

    tool.button(id, label, glyph, side, active, light.colors)
}

fn divider(height: f32, color: Hsla) -> Div {
    div().flex_none().w(STROKE_DIVIDER).h(px(height)).bg(color)
}

impl AppShell {
    pub(super) fn draft_island(&self) -> World {
        loop {
            let candidate = World::random();
            let World::Island { seed, .. } = candidate else {
                unreachable!("random terrain must be an island")
            };
            if self
                .library
                .instances
                .iter()
                .any(|item| matches!(landscape(item), World::Island { seed: n, .. } if n == seed))
            {
                continue;
            }
            return candidate;
        }
    }

    pub(super) fn playable(&self) -> impl Iterator<Item = &Instance> {
        self.library
            .instances
            .iter()
            .filter(|entry| is_playable(&self.library, entry))
    }

    pub(super) fn home_current(&self) -> Option<&Instance> {
        self.playable()
            .find(|i| Some(i.id) == self.library.home)
            .or_else(|| self.playable().next())
    }

    pub(super) fn home_world(&self) -> World {
        self.home_current().map(landscape).unwrap_or(World::Spruce)
    }

    fn recent_instances(&self) -> Vec<&Instance> {
        let entries = &self.instance_list.organizer.entries;
        shelf_items(self.playable(), HOME_RECENT_TILE_LIMIT, |id| {
            (false, entries.get(&id).and_then(|entry| entry.played))
        })
        .1
    }

    fn open_home_detail(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.route, Route::Home | Route::Instances) || self.home.composer.is_some() {
            return;
        }

        // Context menus can target a different instance from the active landscape.
        self.open_detail(id, window, cx);
    }

    pub(super) fn leave_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home.full = false;
        self.home.lens = None;
        self.dismiss_composer(window, cx);
    }

    pub(super) fn home_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.dismiss_composer(window, cx) {
            return true;
        }
        if self.home.full {
            self.expand_home(false, window, cx);
            return true;
        }
        false
    }

    pub(super) fn home_keys(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route != Route::Home
            || self.home.composer.is_some()
            || self.overlay.is_some()
            || GlobalState::is_in_deferred_context(cx)
        {
            return;
        }
        let key = e.keystroke.key.as_str();
        if key == "escape" && self.home_back(window, cx) {
            cx.stop_propagation();
            return;
        }
        let mods = e.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform {
            return;
        }

        match key {
            "left" => self.home_next(-1, cx),
            "right" => self.home_next(1, cx),
            "/" if !self.home.full && !self.library.instances.is_empty() => {
                self.navigate(Route::Instances, window, cx);
                if !self.instance_list.multi_select {
                    self.open_instance_search(window, cx);
                }
            }
            "enter" if self.page_focus.is_focused(window) && !self.home.full => {
                if let Some(item) = self.home_current() {
                    self.launch_from(item.id, Route::Home, None, window, cx);
                }
            }
            "0" if self.home.full => self.camera(Command::View(Shot::Panorama), cx),
            "+" | "=" if self.home.full => self.camera(Command::Zoom(1.2), cx),
            "-" if self.home.full => self.camera(Command::Zoom(1. / 1.2), cx),
            "space" if self.home.full && self.page_focus.is_focused(window) => {
                self.camera(Command::Freeze, cx)
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn home_next(&mut self, delta: isize, cx: &mut Context<Self>) {
        let items = self.recent_instances();
        if items.is_empty() {
            return;
        }
        let current = self.home_current().map(|entry| entry.id);
        let chosen = items.iter().position(|item| Some(item.id) == current);
        let fallback = if delta < 0 { items.len() - 1 } else { 0 };
        let i = chosen.map_or(fallback, |i| {
            (i as isize + delta).rem_euclid(items.len() as isize) as usize
        });
        self.select_home_instance(items[i].id, cx);
    }

    pub(super) fn select_home_instance(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.library.home == Some(id) {
            return;
        }
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(path) = instance.directory.clone() else {
            self.notify_error(tr!("实例还未安装完成"), cx);
            return;
        };

        // Persist in click order, outside the animation frame. When several keys
        // arrive during a disk flush, only the last pending choice needs writing.
        let previous = self.home.save.take();
        if previous.is_none() {
            self.home.saved = self.library.home;
        }

        self.library.home = Some(id);
        // Both pages show the chosen island at once, so neither needs a notice.
        let on_page = matches!(self.route, Route::Home | Route::Instances);
        if on_page {
            self.home.identity = Instant::now();
            self.home.pressed = Some((id, self.home.identity));
        }
        cx.notify();

        self.home.save = Some(cx.spawn(async move |view, cx| {
            if let Some(task) = previous {
                task.await;
            }
            let current = view.read_with(cx, |view, _| view.library.home == Some(id));
            if matches!(current, Ok(false)) {
                return;
            }

            let result = cx
                .background_executor()
                .spawn(async move { super::store::save_home_directory(&path) })
                .await;

            let _ = view.update(cx, |view, cx| {
                if result.is_ok() {
                    view.home.saved = Some(id);
                }
                if view.library.home != Some(id) {
                    return;
                }

                if let Err(error) = result {
                    view.library.home = view
                        .home
                        .saved
                        .filter(|last| view.library.instance(*last).is_some());
                    cx.notify();
                    view.notify_error(tr_format!("保存首页实例失败：{error:#}", error = error), cx);
                } else if !on_page {
                    view.notify_success(tr!("已设为首页实例"), cx);
                }
            });
        }));
    }

    pub(super) fn new_instance_button(
        &self,
        id: &'static str,
        variant: ButtonVariant,
        cx: &Context<Self>,
    ) -> Button {
        Button::labeled_icon(id, tr!("新建实例"), IconName::Plus)
            .tile()
            .variant(variant)
            .on_click(cx.listener(|view, _, window: &mut Window, cx| {
                view.open_create(window, cx);
            }))
    }

    // The home hero and the library's left island travel as one live preview.
    fn island_preview(&self, slot: Slot, world: World, phone_home: bool) -> Placement {
        Placement {
            home: slot,
            wide: slot,
            flight: self.flight_slot(slot, phone_home),
            phone_home,
            night: self.home.lighting.frame.thumbnail,
            world,
            paused: self.home.composer.is_some() || self.overlay.is_some(),
            ..Placement::default()
        }
    }

    pub(super) fn home_page(
        &mut self,
        transition: super::page_scaffold::PageTransition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let size = page_viewport(window);
        let m = Layout::with_shelf_scale(
            size.width.into(),
            size.height.into(),
            self.appearance.ui_scale(),
            self.appearance.preferred_scale(),
        );
        let m = if !self.appearance.compact && self.library.instances.is_empty() {
            m.without_shelf()
        } else if m.phone && !self.library.instances.is_empty() {
            m.with_recent_actions(shelf::create_width(m.scale, window))
        } else {
            m
        };
        let world = self.home_current().map(landscape).unwrap_or_default();
        let full = self.home.full;
        let desktop = !self.appearance.compact;
        let hero =
            if desktop && !self.library.instances.is_empty() && !self.appearance.has_backdrop() {
                backdrop::home_slot(m)
            } else {
                let mut slot = m.stage;
                slot.y += m.header;
                slot
            };
        let mut wide = m.wide;
        wide.y += m.header;
        let mut placement = self.island_preview(hero, world, m.phone);
        placement.wide = wide;
        placement.full = full;
        if full {
            placement.flight = self.flight_slot(wide, false);
        }
        self.home.scene.update(cx, |scene, cx| {
            let pending = scene.opening_shot().is_some_and(|s| s != Shot::Panorama);
            if scene.visible() && (pending || scene.world() != world && placement.flight.is_some())
            {
                scene.open(Shot::Panorama, window, cx);
            }
            scene.place(placement, window, cx);
        });

        let visibility = if cx.reduce_motion() {
            1.
        } else if desktop {
            let ui = self.home.switched.map_or(1., |at| {
                let travel = bamboo_ui_home::motion::SCENE_DURATION;
                let delay = if full { Duration::ZERO } else { travel * 3 / 4 };
                let elapsed = at.elapsed().saturating_sub(delay);
                crate::design_system::spring_phase(
                    elapsed.as_secs_f32() / backdrop::ENTRY.as_secs_f32(),
                )
            });
            let clear = if full {
                1.
            } else {
                self.home.scene.read(cx).home_visibility()
            };
            ui * clear * self.island_content()
        } else {
            self.home.scene.read(cx).home_visibility() * self.island_content()
        };
        if visibility < 1. {
            window.request_animation_frame();
        }

        let mut body = div()
            .relative()
            .w(px(m.width))
            .h(px(m.height - m.header))
            .overflow_hidden()
            .when(desktop, |body| {
                body.child(
                    div()
                        .relative()
                        .top(px(-m.header))
                        .w_full()
                        .h(px(m.height))
                        .overflow_hidden()
                        .child(self.home.scene.clone()),
                )
            });

        if !full && visibility > 0. {
            let (summary_in, library_in) = if desktop || self.home.switched.is_none() {
                (visibility, visibility)
            } else {
                (
                    progress(self.home.switched, 240., 420., window, cx).min(visibility),
                    progress(self.home.switched, 300., 420., window, cx).min(visibility),
                )
            };
            let lift = |t: f32, distance: f32| {
                if desktop {
                    super::page_scaffold::PageTurn::landing(t) * distance * m.scale
                } else {
                    (1. - t) * 11.
                }
            };
            let summary = self.home_summary(m, window, cx);
            let shelf = (m.shelf > 0.).then(|| self.home_shelf(m, window, cx));
            let overlay = transition
                .apply(div().size_full())
                .child(
                    div()
                        .absolute()
                        .left(px(m.inset))
                        .top(px(
                            if m.stacked { m.stage.height } else { 0. } + lift(summary_in, 12.)
                        ))
                        .w(px(m.summary_width()))
                        .h(px(if m.stacked {
                            m.hero - m.stage.height
                        } else {
                            m.hero
                        }))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .opacity(summary_in)
                        .child(summary),
                )
                .children(shelf.map(|shelf| {
                    div()
                        .absolute()
                        .left(px(m.inset))
                        .top(px(m.hero + lift(library_in, 18.)))
                        .w(px(m.inner()))
                        .opacity(library_in)
                        .child(shelf)
                }));
            body = body.child(overlay.absolute().top_0());
        }
        if visibility > 0. && self.home.scene.read(cx).available() {
            body = body.child(self.scene_controls(m, world, visibility, window, cx));
        }

        div()
            .size_full()
            .relative()
            .when(!self.appearance.has_backdrop(), |d| {
                d.bg(self.home.lighting.frame.colors.canvas)
            })
            .text_color(self.home.lighting.frame.colors.text)
            .when(!desktop, |page| page.child(self.home.scene.clone()))
            .child(
                column()
                    .gap_0()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(m.width))
                    .h(px(m.height))
                    .id("landscape-home")
                    .role(Role::Main)
                    .child(div().flex_none().h(px(m.header)))
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::catalog::Loader;

    #[test]
    fn recent_play_keeps_five_latest_in_stable_order_and_ignores_unplayed() {
        let items: Vec<_> = (0..8)
            .map(|id| {
                Instance::new(
                    id,
                    format!("Test {id}"),
                    "1.21".into(),
                    Loader::Vanilla,
                    None,
                )
            })
            .collect();
        let times = [
            None,
            Some(5),
            Some(2),
            Some(7),
            Some(1),
            Some(4),
            Some(6),
            Some(6),
        ];
        let (_, latest) = shelf_items(items.iter(), HOME_RECENT_TILE_LIMIT, |id| {
            (false, times[id as usize])
        });
        let ids = latest.into_iter().map(|item| item.id).collect::<Vec<_>>();
        assert_eq!(ids, [3, 6, 7, 1, 5]);

        let (_, unplayed) = shelf_items(items.iter(), HOME_RECENT_TILE_LIMIT, |_| (false, None));
        assert!(unplayed.is_empty());
    }

    #[test]
    fn sidebar_skips_hidden_games_and_stops_at_the_favorite_limit() {
        let items: Vec<_> = (0..5)
            .map(|id| Instance::new(id, id.to_string(), "1.21".into(), Loader::Vanilla, None))
            .collect();
        let hidden = items
            .iter()
            .inspect(|_| panic!("hidden sidebar scanned a game"));
        assert!(shelf_items(hidden, 0, |_| unreachable!()).1.is_empty());

        let (favorites, visible) = shelf_items(items.iter(), 2, |id| {
            assert!(id <= 3);
            (id == 1 || id == 3, Some(id as i64))
        });
        assert!(favorites);
        assert_eq!(
            visible.iter().map(|item| item.id).collect::<Vec<_>>(),
            [1, 3]
        );
    }
}

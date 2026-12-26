mod backdrop;
mod bar;
pub(super) mod effects;
mod material;
mod navigation;
mod popup;
mod shelf;
mod tasks;
pub(super) use backdrop::Wings;
pub(super) use material::{palette, stage_palette};
mod viewer;

use super::{
    app_shell::{AppShell, Route},
    create::Composer,
    model::{Instance, ItemId},
    widgets::{column, menu, row},
};
use crate::design_system::Spring;
use crate::design_system::tokens::*;
use crate::design_system::{
    Appearance, Button, ButtonState, ButtonVariant, Continuous as _, IconName, StatusTone,
    scaled_icon,
};
use bamboo_ui_home::{
    active_tile_press,
    layout::Layout,
    motion::{Slot, rise},
    stage::{Command, Placement, Signal, Stage},
    terrain::{Shot, World},
};
use gpui_kit::{
    AnyElement, App, AppContext as _, BoxShadow, Context, Div, Edges, Entity, Focusable as _,
    FontWeight, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Pixels, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    base::GlobalState, div, point, prelude::FluentBuilder as _, px,
};
use std::time::{Duration, Instant};

pub(super) struct Home {
    pub(super) scene: Entity<Stage>,
    zoom: Entity<gpui_kit::base::slider::SliderState>,
    zoom_focus: gpui_kit::FocusHandle,
    #[cfg(target_os = "android")]
    tablet: Option<Box<shelf::Tablet>>,
    pub(super) composer: Option<Composer>,
    full: bool,
    nav: crate::design_system::NavigationMarker,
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
            #[cfg(target_os = "android")]
            tablet: None,
            composer: None,
            full: false,
            nav: Default::default(),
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

    pub fn enter(&mut self) {
        self.identity = Instant::now();
        self.shelf = self.identity;
        self.switched = None;
        self.pressed = None;
        self.selection = Default::default();
        self.pan = None;
        self.scroll.set_offset(Default::default());
        #[cfg(target_os = "android")]
        if let Some(tablet) = &mut self.tablet {
            tablet.reset_rows();
        }
    }

    #[cfg(target_os = "android")]
    pub fn can_go_back(&self, cx: &App) -> bool {
        self.composer.is_some()
            || self.full
            || self
                .recent_search()
                .is_some_and(|query| !query.read(cx).value().is_empty())
    }

    pub(super) fn update_lighting(&mut self, night: bool, window: &Window, cx: &App) {
        self.lighting.update(night, window, cx);
    }
}

pub(super) fn landscape(item: &Instance) -> World {
    World::for_instance(item.home_scene.as_deref(), item.directory.as_deref())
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

fn recent<'a>(
    items: impl Iterator<Item = &'a Instance>,
    played: impl Fn(ItemId) -> Option<i64>,
) -> Vec<&'a Instance> {
    // Keep the shelf bounded even when a library has thousands of entries.
    let mut latest = Vec::with_capacity(HOME_RECENT_TILE_LIMIT);
    for item in items {
        let Some(time) = played(item.id) else {
            continue;
        };
        let index = latest.partition_point(|(other, _)| *other >= time);
        if index < HOME_RECENT_TILE_LIMIT {
            if latest.len() == HOME_RECENT_TILE_LIMIT {
                latest.pop();
            }
            latest.insert(index, (time, item));
        }
    }
    latest.into_iter().map(|(_, item)| item).collect()
}

#[cfg(any(test, target_os = "android"))]
fn filter_recent(items: &mut Vec<&Instance>, search: &str) {
    let query = search.trim().to_lowercase();
    if !query.is_empty() {
        items.retain(|item| {
            item.name.to_lowercase().contains(&query)
                || item.version.to_lowercase().contains(&query)
                || item.loader.label().to_lowercase().contains(&query)
        });
    }
}

pub(super) fn night(cx: &App) -> bool {
    matches!(Appearance::current(cx), Appearance::Dark)
}

/// Only request frames for the lifetime of a transition. Delays share one clock.
pub(super) fn progress(
    start: Option<Instant>,
    delay: f32,
    duration: f32,
    window: &Window,
    cx: &App,
) -> f32 {
    let Some(start) = start else { return 1. };
    let t = (start.elapsed().as_secs_f32() * 1000. - delay) / duration;
    if t >= 1. || cx.reduce_motion() {
        return 1.;
    }

    window.request_animation_frame();
    rise(t)
}

pub(super) fn lift(t: f32) -> Div {
    div().relative().top(px((1. - t) * 11.)).opacity(t)
}

pub(super) fn shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        // CSS specifies the blur diameter. GPUI's shadow shader takes sigma.
        blur_radius: px(blur * 0.5),
        spread_radius: px(spread),
        inset: false,
    }
}

/// Header tools and recent-instance links share the same press and release feedback.
fn tool_surface(c: Palette, f: crate::design_system::ButtonMotion, active: bool) -> Div {
    let color = if active { c.accent } else { c.text };
    let base = if active {
        c.surface_selected
    } else {
        c.surface_hover.opacity(f.hover)
    };

    div()
        .flex()
        .relative()
        .justify_center()
        .items_center()
        .text_color(color.blend(c.accent.opacity(f.hover)))
        .bg(base.blend(c.surface_pressed.opacity(f.depth.max(0.))))
        .g2(crate::design_system::Curve::Control)
}

fn tool(
    light: material::LightFrame,
    id: &'static str,
    label: &'static str,
    glyph: IconName,
    side: f32,
    active: bool,
) -> Button {
    use crate::design_system::{ICON_HOVER_DEGREES, ICON_HOVER_MS};

    let c = light.colors;
    let (rotation, ms) = match id {
        "home-settings" => (50., 400),
        "home-reset" => (-45., 400),
        "home-mode" => (ICON_HOVER_DEGREES, ICON_HOVER_MS),
        _ if cfg!(target_os = "android") => (0., 400),
        _ => (ICON_HOVER_DEGREES, ICON_HOVER_MS),
    };
    let glyph_size = if id.starts_with("scene-") {
        16.
    } else if id == "home-orbit" || id == "home-reset" {
        17.
    } else {
        19.
    };

    Button::animated(id, label, ms, move |f| {
        let turn = if id == "home-mode" { light.turn } else { 1. };
        let depth = f.icon_depth;

        tool_surface(c, f, active)
            .size(px(side))
            .child(div().relative().top(px(depth)).child(effects::glyph(
                glyph,
                glyph_size,
                rotation * f.icon_hover * turn - 68. * (1. - turn),
                (0.5 + 0.5 * turn) * f.icon_scale(),
            )))
    })
    .selected_in_content(active)
    .layout_scale((side / 38.).min(1.))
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

    fn playable(&self) -> impl Iterator<Item = &Instance> {
        self.library.instances.iter().filter(|entry| {
            entry.directory.is_some() && self.library.local_game_versions.contains(&entry.version)
        })
    }

    fn home_current(&self) -> Option<&Instance> {
        self.playable()
            .find(|i| Some(i.id) == self.library.home)
            .or_else(|| self.playable().next())
    }

    pub(super) fn home_world(&self) -> World {
        self.home_current().map(landscape).unwrap_or(World::Spruce)
    }

    fn recent_instances(&self) -> Vec<&Instance> {
        let entries = &self.instance_list.organizer.entries;
        recent(self.playable(), |id| entries.get(&id)?.played)
    }

    fn matched(&self, _cx: &App) -> Vec<&Instance> {
        let items = self.recent_instances();
        #[cfg(target_os = "android")]
        if let Some(query) = self.home.recent_search() {
            let mut items = items;
            filter_recent(&mut items, &query.read(_cx).value());
            return items;
        }
        items
    }

    fn open_home_detail(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::Home || self.home.composer.is_some() {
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
        #[cfg(target_os = "android")]
        if let Some(query) = self.home.recent_search()
            && (!query.read(cx).value().is_empty() || query.focus_handle(cx).is_focused(window))
        {
            query.update(cx, |q, cx| q.set_value("", window, cx));
            self.page_focus.focus(window, cx);
            cx.notify();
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
        #[cfg(target_os = "android")]
        if let Some(query) = self.home.recent_search() {
            let focus = query.focus_handle(cx);
            if focus.is_focused(window) {
                return;
            }
            if key == "/" && !self.home.full {
                focus.focus(window, cx);
                cx.stop_propagation();
                return;
            }
        }

        match key {
            "left" => self.home_next(-1, cx),
            "right" => self.home_next(1, cx),
            "/" if !self.home.full && !self.library.instances.is_empty() => {
                self.navigate(Route::Instances, window, cx);
                self.instance_list.query.focus_handle(cx).focus(window, cx);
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
        let items = self.matched(cx);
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
        let on_page = self.route == Route::Home;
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
        window: &mut Window,
        safe: Edges<Pixels>,
        bar: Edges<Pixels>,
        cx: &mut Context<Self>,
    ) -> Div {
        let size = window.viewport_size();
        let left = safe.left.max(bar.left);
        let right = safe.right.max(bar.right);
        let top = safe.top.max(bar.top);
        let m = Layout::with_shelf_scale(
            f32::from(size.width - left - right).max(1.),
            f32::from(size.height - top - safe.bottom).max(1.),
            self.appearance.ui_scale(),
            cfg!(target_os = "android"),
            self.appearance.preferred_scale(),
        );
        let m = if !cfg!(target_os = "android") && self.library.instances.is_empty() {
            m.without_shelf()
        } else {
            m
        };
        let world = self.home_current().map(landscape).unwrap_or_default();
        let full = self.home.full;
        let desktop = !cfg!(target_os = "android");
        // Use the same window coordinates as the library, including the safe insets.
        let origin_x = if desktop { 0. } else { f32::from(left) };
        let origin_y = m.header + if desktop { 0. } else { f32::from(top) };
        let mut hero = m.stage;
        hero.x += origin_x;
        hero.y += origin_y;
        if desktop && !self.library.instances.is_empty() && !self.appearance.has_backdrop() {
            hero = backdrop::island_slots(m).0;
        }
        let mut wide = m.wide;
        wide.x += origin_x;
        wide.y += origin_y;
        let clearance = if desktop {
            Pixels::ZERO
        } else {
            indicator_clearance(safe.bottom)
        };
        wide.height = (wide.height - f32::from(clearance)).max(1.);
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
            self.island_content()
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
        #[cfg(target_os = "android")]
        self.sync_tablet(m, !full && visibility > 0., window, cx);

        if !full && visibility > 0. {
            let (summary_in, library_in) = if desktop || self.home.switched.is_none() {
                (visibility, visibility)
            } else {
                (
                    progress(self.home.switched, 240., 420., window, cx),
                    progress(self.home.switched, 300., 420., window, cx),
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
            body = body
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
        }
        if visibility > 0. && self.home.scene.read(cx).available() {
            body = body.child(self.scene_controls(m, world, visibility, clearance, window, cx));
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
                    .top(top)
                    .left(left)
                    .w(px(m.width))
                    .h(px(m.height))
                    .id("landscape-home")
                    .role(Role::Main)
                    .child(self.home_bar(m, window, cx))
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::catalog::Loader;

    #[test]
    fn recent_play_limits_before_search_and_ignores_unplayed() {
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
        let find = |query| {
            let mut recent = recent(items.iter(), |id| times[id as usize]);
            filter_recent(&mut recent, query);
            recent.into_iter().map(|item| item.id).collect::<Vec<_>>()
        };

        assert_eq!(find(""), [3, 6, 7, 1, 5]);
        assert_eq!(find("test 6"), [6]);
        assert!(find("test 2").is_empty());
        assert!(find("test 0").is_empty());
    }
}

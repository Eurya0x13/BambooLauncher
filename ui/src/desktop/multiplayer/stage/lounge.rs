//! Occupants use the projection of the porch. Reserving a spot by name keeps
//! existing guests still when the room reports its players in a different order.
mod arrival;

use super::*;
use crate::desktop::model::AccountKind;
use crate::minecraft::account::{OfflineProfile, head::default_skin, skin};
use arrival::{Arrival, Origin};
use bamboo_ui_home::terrain::lodge::{self, PLACES};
use gpui_kit::{RenderImage, Task, base::ElementExt as _, img};
use std::{collections::HashSet, sync::Arc, time::Instant};

type Identity = (uuid::Uuid, AccountKind);
type Places = [Option<String>; PLACES];

#[derive(Default)]
pub(in crate::desktop) struct Lounge {
    people: HashMap<String, Player>,
    places: Places,
    next_guest: usize,
    seated: bool,
    populated: bool,
}

struct Player {
    account: Option<Identity>,
    slot: Option<usize>,
    loading: Task<()>,
    origin: Origin,
    arrival: Arrival,
    ready: Option<(Character, Instant)>,
}

struct Character {
    bodies: [Option<Body>; PLACES],
    face: Arc<RenderImage>,
}

struct Body {
    image: Arc<RenderImage>,
    anchor: f32,
}

fn character(
    account: Option<Identity>,
    name: &str,
    place: Option<usize>,
    portrait: Option<Arc<RenderImage>>,
) -> Option<Character> {
    let own = account.and_then(|(uuid, kind)| match kind {
        AccountKind::Offline => skin::offline_profile(uuid).ok()?.skin,
        AccountKind::Microsoft => skin::cached_wardrobe(uuid)?.cached_skin(),
        AccountKind::External => None,
    });
    let id = match account {
        Some((uuid, _)) => uuid,
        None => OfflineProfile::new(name)
            .map(|p| p.uuid)
            .unwrap_or_default(),
    };
    let skin = own.or_else(|| default_skin(id).ok())?;
    let atlas = skin.rgba().ok()?;
    let render = |pixels| Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));

    // Only the two places that can swap need both poses. Generate the pair on
    // the same worker so standing up never has to wait for a replacement image.
    let mut bodies = std::array::from_fn(|_| None);
    if let Some(place) = place {
        for (slot, body) in bodies.iter_mut().enumerate() {
            if place != slot && !(place < 2 && slot < 2) {
                continue;
            }
            let yaw = [0.23, 0.34, -0.47, 0.57, -0.61][slot];
            let (pixels, anchor) = bamboo_ui_player::model::figure(
                &atlas,
                skin.model,
                yaw,
                lodge::PITCH,
                lodge::seated(slot),
            );
            *body = Some(Body {
                image: render(pixels),
                anchor,
            });
        }
    }

    Some(Character {
        bodies,
        face: portrait.unwrap_or_else(|| render(face(&atlas))),
    })
}

impl Character {
    fn clear_bodies(&mut self, window: &mut Window, cx: &mut App) {
        for body in self.bodies.iter_mut().filter_map(Option::take) {
            cx.drop_image(body.image, Some(window));
        }
    }
}

/// The front of the head with its outer layer, enlarged with hard edges.
fn face(atlas: &image::RgbaImage) -> image::RgbaImage {
    let hat = skin::has_hat(atlas);

    image::RgbaImage::from_fn(64, 64, |x, y| {
        let (x, y) = (x / 8, y / 8);
        let mut pixel = *atlas.get_pixel(8 + x, 8 + y);
        pixel[3] = 255;

        if hat {
            let overlay = atlas[(40 + x, 8 + y)].0;
            let a = overlay[3] as u32;
            for (c, top) in pixel.0[..3].iter_mut().zip(overlay) {
                *c = ((top as u32 * a + *c as u32 * (255 - a) + 127) / 255) as u8;
            }
        }

        // GPUI uploads BGRA pixels.
        pixel.0.swap(0, 2);
        pixel
    })
}

fn reserve(places: &mut Places, names: &[&str], local: Option<&str>, seated: bool) {
    for slot in &mut *places {
        if slot.as_deref().is_some_and(|name| !names.contains(&name)) {
            *slot = None;
        }
    }

    // When I switch posture, the person in the destination takes my old place.
    if let Some(name) = local {
        let to = usize::from(seated);
        if let Some(from) = places.iter().position(|p| p.as_deref() == Some(name)) {
            places.swap(from, to);
        } else {
            let displaced = places[to].replace(name.to_owned());
            if let Some(empty) = places.iter_mut().find(|p| p.is_none()) {
                *empty = displaced;
            }
        }
    }
    for &name in names {
        if places.iter().any(|p| p.as_deref() == Some(name)) {
            continue;
        }
        let Some(empty) = places.iter_mut().find(|p| p.is_none()) else {
            break;
        };
        *empty = Some(name.to_owned());
    }
}

impl Player {
    fn release(self, window: &mut Window, cx: &mut App) {
        drop(self.loading);
        if let Some((mut player, _)) = self.ready {
            player.clear_bodies(window, cx);
            cx.drop_image(player.face, Some(window));
        }
    }
}

impl Lounge {
    fn show(&mut self, name: &str, local: Option<&str>) -> bool {
        if self.places.iter().any(|p| p.as_deref() == Some(name)) {
            return false;
        }
        // Rotate the guests at the edges first. Never take the local player's place.
        for _ in 0..PLACES {
            let index = PLACES - 1 - self.next_guest;
            self.next_guest = (self.next_guest + 1) % PLACES;
            if local.is_none() || self.places[index].as_deref() != local {
                self.places[index] = Some(name.to_owned());
                return true;
            }
        }
        false
    }

    pub(in crate::desktop) fn leave(&mut self, window: &mut Window, cx: &mut App) {
        // The window may have lost its scene layout since we loaded the characters.
        if !self.populated && self.people.is_empty() {
            return;
        }
        for (_, person) in self.people.drain() {
            person.release(window, cx);
        }
        self.places = Places::default();
        self.next_guest = 0;
        self.populated = false;
    }
}

impl AppShell {
    pub(super) fn member_visible(&self, name: &str) -> bool {
        self.lounge
            .places
            .iter()
            .any(|p| p.as_deref() == Some(name))
    }

    pub(super) fn show_member(&mut self, name: &str, cx: &mut Context<Self>) {
        let local = self.library.selected_account().map(|a| a.name.as_str());
        if self.lounge.people.contains_key(name) && self.lounge.show(name, local) {
            cx.notify();
        }
    }

    pub(in crate::desktop) fn sync_company(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = self.library.selected_account();
        let local = own.map(|a| a.name.as_str());
        let members = match &self.multiplayer.room.state {
            Some(RoomState::HostOk { profiles, .. } | RoomState::GuestOk { profiles, .. }) => {
                profiles.as_slice()
            }
            _ => &[],
        };
        let lounge = &mut self.lounge;
        let mut seen = HashSet::new();
        let names: Vec<_> = local
            .into_iter()
            .chain(members.iter().map(|m| m.name.as_str()))
            .filter(|name| !name.is_empty() && seen.insert(*name))
            .collect();
        reserve(&mut lounge.places, &names, local, lounge.seated);
        let gone = lounge
            .people
            .extract_if(|name, _| !seen.contains(name.as_str()));
        for (_, player) in gone {
            player.release(window, cx);
        }

        let mut delay = 0.;
        let now = Instant::now();
        for name in names {
            let account = own.filter(|a| a.name == name).map(|a| (a.uuid, a.kind));
            let slot = lounge
                .places
                .iter()
                .position(|p| p.as_deref() == Some(name));
            let mut ready = None;
            let origin = if let Some(player) = lounge.people.get_mut(name)
                && player.account == account
            {
                if player.slot == slot {
                    continue;
                }
                if let Some((images, since)) = &mut player.ready {
                    match (player.slot, slot) {
                        (Some(from), Some(to)) if images.bodies[to].is_some() => {
                            *since = player.arrival.switch_start(to, *since, now);
                            player.arrival = Arrival::Switch(from);
                            player.slot = slot;
                            continue;
                        }
                        (_, None) => {
                            images.clear_bodies(window, cx);
                            player.slot = None;
                            continue;
                        }
                        _ => images.clear_bodies(window, cx),
                    }
                    // The roster must keep its portrait while the selected guest loads.
                    ready = player.ready.take();
                }
                player.origin.clone()
            } else {
                Origin::default()
            };

            // Everyone gets a face for the roster. Only the visible five need bodies.
            let portrait = ready.as_ref().map(|(p, _)| p.face.clone());
            let key = name.to_owned();
            let loading = cx.spawn(async move |view, cx| {
                let id = key.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { character(account, &id, slot, portrait) })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    if let Some(images) = result
                        && let Some(player) = view.lounge.people.get_mut(&key)
                        && player.slot == slot
                        && player.account == account
                    {
                        player.ready = Some((images, Instant::now()));
                        cx.notify();
                    }
                });
            });

            let arrival = if lounge.populated && slot.is_some() && account.is_none() {
                let flight = Arrival::Join(delay);
                delay += 0.09;
                flight
            } else {
                Arrival::Present
            };
            let player = Player {
                arrival,
                origin,
                account,
                slot,
                loading,
                ready,
            };
            if let Some(previous) = lounge.people.insert(name.to_owned(), player) {
                previous.release(window, cx);
            }
        }
        lounge.populated = true;
    }

    pub(super) fn member_face(&self, name: &str, cx: &App) -> Div {
        let face = self.lounge.people.get(name).and_then(|player| {
            let (images, _) = player.ready.as_ref()?;
            let origin = player.origin.clone();
            Some(
                div()
                    .size_full()
                    .child(
                        img(images.face.clone())
                            .size_full()
                            .rounded(ui_length(RADIUS_SM)),
                    )
                    .on_prepaint(move |b, _, _| origin.set(Some(b.center()))),
            )
        });

        div()
            .flex_shrink_0()
            .size(ui_length(METRIC_AVATAR_SMALL))
            .overflow_hidden()
            .bg(palette(cx).surface_pressed)
            .rounded(ui_length(RADIUS_SM))
            .children(face)
    }

    pub(super) fn company_figures(
        &self,
        slot: Slot,
        scale: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        use crate::desktop::home::shadow;

        let w = slot.width / scale;
        let h = slot.height / scale;
        let landscape = &self.home.scene;
        let field = div()
            .relative()
            .flex_shrink_0()
            .w(px(slot.width))
            .h(px(slot.height));
        let (field, portrait) = if self.route == Route::Multiplayer {
            (
                field.child(landscape.clone()),
                landscape.read(cx).portrait(),
            )
        } else if let Some(still) = self.relay.still(Route::Multiplayer) {
            (field.child(still.paint()), still.portrait())
        } else {
            return field;
        };
        let Some((portrait, reveal)) = portrait else {
            return field;
        };
        if reveal < 1. {
            window.request_animation_frame();
        }
        let unit = portrait.spacing / scale / 20.;
        let mut scene = div().absolute().inset_0().opacity(reveal);
        let compact = unit < 3.;
        let labels = ((portrait.spacing / scale - 40.) / 6.).clamp(0., 1.);
        let mut flights = Vec::new();
        let mut front = None;
        let now = Instant::now();
        for (i, occupant) in self.lounge.places.iter().enumerate() {
            let Some(player) = occupant.as_ref().and_then(|n| self.lounge.people.get(n)) else {
                continue;
            };
            let Some((images, since)) = player.ready.as_ref() else {
                continue;
            };
            let Some(body) = &images.bodies[i] else {
                continue;
            };
            let elapsed = now.saturating_duration_since(*since).as_secs_f32();
            let (t, flight) = player.arrival.sample(elapsed, cx.reduce_motion());
            if t < 1. || flight.is_some() {
                window.request_animation_frame();
            }
            let [sx, sy] = portrait.places[i];
            let size = 37. * unit;
            let (mut x, mut y) = (sx / scale, sy / scale);
            if let Some(flight) = flight {
                let head = [x / w, (y + size * (0.23 - body.anchor)) / h];
                flights.push(flight.draw(
                    player.origin.clone(),
                    head,
                    images.face.clone(),
                    palette(cx).accent_ink,
                    i,
                ));
            }

            let opacity = match player.arrival {
                Arrival::Join(_) => t,
                _ => 1.,
            };
            if opacity <= 0. {
                continue;
            }
            let mut anchor = body.anchor;
            let mut seat = f32::from(lodge::seated(i));
            let mut lift = unit * (1. - opacity) * 5.;
            let mut label_alpha = 1.;
            let mut previous = None;
            if let Arrival::Switch(from) = player.arrival
                && t < 1.
                && let Some(old) = &images.bodies[from]
            {
                let [ox, oy] = portrait.places[from];
                x += (ox - sx) / scale * (1. - t);
                y += (oy - sy) / scale * (1. - t);
                anchor += (old.anchor - anchor) * (1. - t);
                seat += (f32::from(lodge::seated(from)) - seat) * (1. - t);
                let arc = 4. * t * (1. - t);
                lift = unit * 1.8 * arc;
                if self.lounge.places[from].is_some() {
                    // Pass on opposite sides of the bench instead of merging at its center.
                    let lane = if player.account.is_some() { 4. } else { -4. };
                    y += unit * lane * arc;
                    label_alpha = ((t - 0.5).abs() * 4. - 0.5).clamp(0., 1.);
                }
                previous = Some(old);
            }
            let top = y - anchor * size - lift;
            let figure = |body: &Body| {
                img(body.image.clone())
                    .absolute()
                    .top(units(top))
                    .left(units(x - size * 0.5))
                    .size(units(size))
            };
            // Always keep one layer opaque. Two half-opacity sprites would show
            // the bright door through the player halfway through a switch.
            let shown = if previous.is_some() {
                ((t - 0.34) / 0.16).clamp(0., 1.)
            } else {
                1.
            };
            let dim = hsla(0.61, 0.25, 0.08, 0.30 + 0.12 * seat);
            let radius = unit * (5.2 - 0.6 * seat);
            let depth = unit * (1.30 - 0.35 * seat);
            let name = occupant.as_deref().unwrap_or_default();
            let tag_width = portrait
                .places
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i && self.lounge.places[*j].is_some())
                .map(|(_, p)| (sx - p[0]).abs() / scale - 3.)
                .fold(20. * unit, f32::min)
                .max(0.);
            let tag = div()
                .absolute()
                .opacity(label_alpha * labels)
                .top(units(top + size * 0.06 - if compact { 19. } else { 23. }))
                .left(units(x - tag_width * 0.5))
                .flex()
                .justify_center()
                .w(units(tag_width))
                .child(
                    div()
                        .min_w_0()
                        .px(ui_length(if compact { SPACE_S1 } else { SPACE_S2 }))
                        .py(ui_length(SPACE_MICRO))
                        .bg(hsla(0.54, 0.20, 0.05, 0.78))
                        .text_color(gpui_kit::white())
                        .g2(Curve::Chip)
                        .text_size(ui_length(if compact {
                            TEXT_MICRO.size
                        } else {
                            TEXT_CAPTION.size
                        }))
                        .line_height(ui_length(if compact {
                            TEXT_MICRO.line_height
                        } else {
                            TEXT_COMPACT.line_height
                        }))
                        .truncate()
                        .child(name.to_owned()),
                );
            let person = div()
                .absolute()
                .inset_0()
                .opacity(opacity)
                .child(
                    div()
                        .absolute()
                        .left(units(x - radius))
                        .top(units(y - depth * 0.82))
                        .w(units(radius * 2.))
                        .h(units(depth * 2.))
                        .rounded_full()
                        .bg(dim)
                        .shadow(vec![shadow(dim, 0., unit * 2.2, 0.)]),
                )
                .children(
                    previous
                        .filter(|_| t < 0.66)
                        .map(|old| figure(old).opacity(((0.66 - t) / 0.16).min(1.))),
                )
                .child(figure(body).opacity(shown))
                .children((labels > 0. && tag_width >= 29.).then_some(tag));
            if previous.is_some() && player.account.is_some() {
                front = Some(person);
            } else {
                scene = scene.child(person);
            }
        }

        field.child(scene.children(front).children(flights))
    }

    pub(super) fn pose_button(&self, width: f32, window: &Window, cx: &Context<Self>) -> Button {
        let icon_only = width < 330.;
        let pose = |id: &'static str, label: &'static str| {
            if icon_only {
                Button::icon_only(id, label, IconName::UserRound)
            } else {
                Button::labeled_icon(id, label, IconName::UserRound)
            }
        };
        let Some(_) = self.library.selected_account() else {
            return pose("lobby-account", tr!("选择联机账户"))
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.navigate(Route::Accounts, window, cx);
                }));
        };
        let sit = tr!("坐下");
        let stand = tr!("站起来");
        let label = if self.lounge.seated { stand } else { sit };

        let mut button = pose("lobby-pose", label);
        if !icon_only {
            // Keep the adjacent instance selector still when the pose changes.
            let scale = f32::from(window.rem_size()) / 16.;
            let mut style = window.text_style();
            style.font_weight = FontWeight::MEDIUM;
            let measure = |label| {
                crate::desktop::staging::line_width(label, TEXT_ACTION.size * scale, &style, window)
            };
            let longest = (measure(sit).max(measure(stand)) / scale).ceil();
            button = button
                .roll_label(self.lounge.seated, px(longest))
                .min_width(px(longest) + ICON_INLINE + SPACE_S2 + BUTTON_PADDING * 2.);
        }

        button
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, _, cx| {
                view.lounge.seated = !view.lounge.seated;
                cx.notify();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roster_ignores_legacy_filler_and_blends_the_modern_hat() {
        let mut old = image::RgbaImage::from_pixel(64, 32, image::Rgba([0, 0, 0, 255]));
        old[(8, 8)] = image::Rgba([200, 50, 20, 255]);
        assert_eq!(face(&old)[(0, 0)].0, [20, 50, 200, 255]);

        let mut modern = image::RgbaImage::new(64, 64);
        modern[(8, 8)] = image::Rgba([0, 0, 200, 255]);
        for a in [127, 128] {
            modern[(40, 8)] = image::Rgba([200, 0, 0, a]);
            assert_eq!(face(&modern)[(0, 0)].0, [100, 0, 100, 255]);
        }
    }

    #[test]
    fn viewing_another_guest_preserves_the_local_seat_and_survives_refresh() {
        let names = ["A", "B", "C", "D", "E", "F", "G"];
        for seated in [false, true] {
            let mut lounge = Lounge::default();
            reserve(&mut lounge.places, &names, Some("A"), seated);
            for name in ["F", "G", "E", "D", "C", "B"] {
                assert!(lounge.show(name, Some("A")));
                reserve(&mut lounge.places, &names, Some("A"), seated);
                assert_eq!(lounge.places[usize::from(seated)].as_deref(), Some("A"));
                assert!(!lounge.show(name, Some("A")));
                assert_eq!(
                    lounge.places.iter().flatten().collect::<HashSet<_>>().len(),
                    PLACES
                );
            }
        }
    }

    #[test]
    fn changing_pose_or_roster_order_does_not_shuffle_the_group() {
        let mut spots = Places::default();
        let names = ["A", "B", "C", "D", "E", "F"];
        reserve(&mut spots, &names, Some("A"), false);
        assert_eq!(
            spots.each_ref().map(|s| s.as_deref().unwrap()),
            ["A", "B", "C", "D", "E"]
        );
        reserve(&mut spots, &["D", "F", "C", "A", "B"], Some("A"), true);
        assert_eq!(
            spots.each_ref().map(|s| s.as_deref().unwrap()),
            ["B", "A", "C", "D", "F"]
        );
        reserve(&mut spots, &["A", "A", "D"], Some("A"), false);
        assert_eq!(
            spots,
            [Some("A".into()), None, None, Some("D".into()), None]
        );
        reserve(&mut spots, &[], None, false);
        assert_eq!(spots, Places::default());
    }
}

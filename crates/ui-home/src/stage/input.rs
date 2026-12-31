use std::time::{Duration, Instant};

use bamboo_design::{design_system::gesture_tuning, pointer::Transform2d};
use gpui_kit::{Context, Pixels, Point, TouchPhase, Window, px};

use crate::{
    motion::Slot,
    terrain::{Shot, World},
};

use super::{Command, Drag, Signal, Stage, panorama_anchor};

impl Drag {
    pub(super) fn sample(
        &mut self,
        p: Point<Pixels>,
        now: Instant,
        slop: Pixels,
    ) -> Option<(Point<Pixels>, f32)> {
        // Android often repeats the last move on lift. Neither zero the camera
        // velocity nor restart the release timeout on a stationary sample.
        if self.last == p {
            return None;
        }
        self.moved |= (p - self.start).magnitude() > f64::from(slop);
        if !self.moved {
            return None;
        }

        let delta = p - self.last;
        let elapsed = now.duration_since(self.stamp).as_secs_f32();
        self.last = p;
        self.stamp = now;
        Some((delta, elapsed))
    }
}

impl Stage {
    fn local(&self, p: Point<Pixels>) -> [f32; 2] {
        [
            f32::from(p.x - self.bounds.origin.x),
            f32::from(p.y - self.bounds.origin.y),
        ]
    }

    pub fn slot(&self) -> Slot {
        if let Some(flight) = self.placement.flight {
            flight.slot
        } else if self.placement.full {
            self.placement.wide
        } else {
            self.placement.home
        }
    }

    pub(super) fn transform(&mut self, step: Transform2d, window: &Window, cx: &mut Context<Self>) {
        use TouchPhase::*;
        match step {
            Transform2d::Drag {
                phase,
                position,
                time,
                touch,
                secondary,
                resumed,
                ..
            } => match phase {
                Started => {
                    let pan = (self.placement.full || self.placement.overview_only)
                        && !touch
                        && (secondary || window.modifiers().shift);
                    self.begin(position, pan, touch, resumed, time, cx);
                }
                Moved | Ended => {
                    let slop = if touch {
                        gesture_tuning(window).touch_slop
                    } else {
                        px(5.)
                    };
                    self.drag_to(position, time, slop, cx);
                    if phase == Ended {
                        self.end(
                            self.bounds.contains(&position).then_some(position),
                            time,
                            cx,
                        );
                    }
                }
                Cancelled => self.end(None, time, cx),
            },
            Transform2d::Pinch(e) => match e.phase {
                Started => {
                    self.drag = None;
                    self.hot = None;
                    self.rig.stop();
                    if !self.placement.full && !self.placement.overview_only {
                        cx.emit(Signal::Expand);
                    }
                    self.pinch = Some(e.position);
                    cx.notify();
                }
                Moved => {
                    self.zoom(e.position, 1. + e.delta, true, cx);
                    self.pinch = Some(e.position);
                }
                Ended | Cancelled => {
                    self.pinch = None;
                    cx.notify();
                }
            },
        }
    }

    fn begin(
        &mut self,
        position: Point<Pixels>,
        pan: bool,
        touch: bool,
        resumed: bool,
        time: Instant,
        cx: &mut Context<Self>,
    ) {
        let shot = (!resumed).then(|| self.hit(position, touch)).flatten();
        self.rig.stop();
        self.hot = if pan { None } else { shot };
        self.interrupt();
        self.drag = Some(Drag {
            shot,
            start: position,
            last: position,
            stamp: time,
            pan,
            moved: resumed,
        });
        cx.emit(Signal::Camera);
        cx.notify();
    }

    fn drag_to(&mut self, p: Point<Pixels>, time: Instant, slop: Pixels, cx: &mut Context<Self>) {
        let slot = self.slot();
        let Some(drag) = &mut self.drag else { return };
        let Some((delta, elapsed)) = drag.sample(p, time, slop) else {
            return;
        };
        let speed = self
            .rig
            .drag(delta.x.into(), delta.y.into(), drag.pan, slot, elapsed);
        if drag.pan && self.placement.overview_only {
            self.rig.constrain_overview(slot, self.placement.phone_home);
        }

        if speed > 2. {
            let impulse = ((speed - 2.) * 0.5).min(1.);
            self.swirl_impulse = self.swirl_impulse.max(impulse);
        }

        self.interrupt();
        self.dirty = true;
        self.hot = None;
        cx.notify();
    }

    pub(super) fn hit(&self, p: Point<Pixels>, touch: bool) -> Option<Shot> {
        if self.placement.overview_only
            || self.intro < 0.7
            || self.transition.moving() && self.rig.shot == Shot::Panorama
        {
            return None;
        }
        let projection = &self.frame.as_ref()?.projection;
        if projection.world != self.placement.world {
            return None;
        }
        projection.hit_subject(self.local(p), self.rig.shot == Shot::Panorama, touch)
    }

    pub(super) fn has_animal(&self, shot: Shot) -> bool {
        match shot {
            Shot::Fox | Shot::Pond => true,
            Shot::Cabin => !matches!(self.placement.world, World::Island { .. }),
            Shot::Panorama => false,
        }
    }

    fn end(&mut self, p: Option<Point<Pixels>>, time: Instant, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        if time.saturating_duration_since(drag.stamp) > Duration::from_millis(80) || p.is_none() {
            self.rig.stop();
        }
        self.hot = None;
        cx.notify();

        // The fox and ducks keep moving while a finger is held. Resolve a tap
        // against the target under the finger at contact, never at release.
        if drag.pan || drag.moved || p.is_none() {
            return;
        }

        let shot = drag.shot.unwrap_or(Shot::Panorama);
        // During expansion accept a second tap on the moving subject, but
        // never mistake an incomplete transition for a tap on empty space.
        if self.transition.moving() && self.rig.shot != shot {
            return;
        }

        if self.has_animal(shot) {
            self.pet(shot, cx);
        }

        if self.rig.shot != shot {
            if !self.placement.full && shot != Shot::Panorama {
                cx.emit(Signal::Expand);
            }
            self.command(Command::View(shot), cx);
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn island_pan(&self, slot: Slot, camera: crate::terrain::Camera) -> [f32; 2] {
        if self.placement.gathering {
            return [0.; 2];
        }

        let mut pan = self.tilt.pan(slot.span(), slot.width, slot.height);
        if self.placement.overview_only {
            // The library rail may be narrower than the render target. Give
            // manual panning first use of the margin around the fitted island.
            let rail = slot.left_rail();
            for (i, size) in [slot.width, slot.height].into_iter().enumerate() {
                let extent = crate::terrain::PHONE_EXTENT[i] * slot.span() * camera.zoom;
                let free = ([rail.width, rail.height][i] - extent) * 0.5 / size.max(1.);
                let margin = (free - camera.pan[i].abs()).max(0.);
                pan[i] = pan[i].clamp(-margin, margin);
            }
        }

        pan
    }

    pub(super) fn zoom(
        &mut self,
        at: Point<Pixels>,
        scale: f32,
        direct: bool,
        cx: &mut Context<Self>,
    ) {
        let slot = self.slot();
        let mut local = self.local(at);
        if self.placement.overview_only {
            local[0] += slot.left_rail().x - slot.x;
        }

        let mut anchor = slot.anchor(local);
        #[cfg(target_os = "android")]
        if let Some(frame) = &self.frame {
            // Match the displayed pose even if a newer frame is in flight.
            anchor[0] -= frame.island_pan[0];
            anchor[1] -= frame.island_pan[1];
        }

        let mut shift = [0.; 2];
        if !self.placement.full && !self.placement.overview_only {
            if scale <= 1. {
                return;
            }
            if self.rig.shot == Shot::Panorama {
                if self.placement.phone_home {
                    if let Some(frame) = &self.frame {
                        let [ratio, dx, dy] = frame.projection.home_transform;
                        anchor = [(anchor[0] - dx) / ratio, (anchor[1] - dy) / ratio];
                    }
                } else {
                    anchor = panorama_anchor(anchor, slot, self.transition.compact);
                }
            }
            let wide = self.placement.wide;
            let ratio = wide.span() / slot.span();
            anchor[0] *= slot.width * ratio / wide.width;
            anchor[1] *= slot.height * ratio / wide.height;
            cx.emit(Signal::Expand);
        } else if direct && let Some(prev) = self.pinch {
            shift = [
                f32::from(at.x - prev.x) / slot.width,
                f32::from(at.y - prev.y) / slot.height,
            ];
            anchor[0] -= shift[0];
            anchor[1] -= shift[1];
        }

        if self.placement.full && !self.placement.backdrop {
            anchor = anchor.map(|v| v / self.transition.preview_gain());
            shift = shift.map(|v| v / self.transition.preview_gain());
        }

        let prev_zoom = self.rig.zoom();
        self.drag = None;
        self.rig.stop();
        self.rig.magnify(prev_zoom * scale, anchor, shift, direct);
        if self.placement.overview_only {
            self.rig.constrain_overview(slot, self.placement.phone_home);
        }

        if self.rig.zoom() == prev_zoom && shift == [0.; 2] {
            return;
        }
        self.interrupt();
        self.dirty = true;
        cx.emit(Signal::Camera);
        cx.notify();
    }
}

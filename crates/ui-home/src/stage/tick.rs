use std::time::{Duration, Instant};

use gpui_kit::{Context, Window};

use crate::{
    motion::Slot,
    terrain::{Framing, Interaction, Projection, Request, Shot},
};

use super::{
    Cue, PendingFrame, Signal, Stage, panorama_fit, scene_preset,
    worker::{Frame, FrameRequest, Rendered, Worker, WorkerCommand},
};

const GESTURE_TAIL: Duration = Duration::from_millis(100);

impl Stage {
    fn retry_frame(&mut self, window: &Window, cx: &Context<Self>) {
        self.dirty = true;
        // A cooldown timer can call tick outside a render pass, with no current view.
        let owner = cx.entity_id();
        window.on_next_frame(move |_, cx| cx.notify(owner));
    }

    pub(super) fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.placement;
        #[cfg(target_os = "android")]
        self.sync_tilt(window, cx);

        if !self.visible
            || layout.paused
            || self.pending.is_some()
            || self.failed
            || !window.is_visible()
        {
            return;
        }

        // Losing focus mid-switch must not leave the outgoing island under
        // the new name. Settle once, without starting a background render loop.
        let inactive = !window.is_window_active();
        if inactive && (self.worker.is_none() || self.intro >= 1. && !self.transition.moving()) {
            return;
        }

        let reduced = inactive || cx.reduce_motion();
        let moving = self.transition.moving()
            || self.rig.moving(layout.full || reduced)
            || self.intro < 1.
            || (layout.night > 0. && layout.night < 1.);
        let manipulating = self.drag.is_some() || self.pinch.is_some();
        if reduced || self.rig.frozen || !self.interacting() {
            self.poke = None;
        }
        let active = moving || manipulating || self.poke.is_some();
        let now = Instant::now();
        if active {
            self.cooldown = None;
        }

        if manipulating {
            self.last_gesture = Some(now);
        }

        // A preset zoom is a close-up, just like the home viewer. Only a live
        // gesture may trade resolution for latency, including a brief release tail.
        let interactive = if cfg!(target_os = "android") {
            // Keep the readback small while the camera moves across the whole window.
            !reduced && layout.flight.is_some()
        } else {
            layout.backdrop
                && !reduced
                && (manipulating
                    || self
                        .last_gesture
                        .is_some_and(|t| now.duration_since(t) < GESTURE_TAIL))
        };
        let needs_settle = self.interactive_res && !interactive;
        if self.cooldown.is_some() && !self.dirty && !active && !needs_settle {
            return;
        }
        if !self.dirty && !needs_settle && (reduced || self.rig.frozen && !moving) {
            return;
        }
        if self.worker.is_none() {
            match Worker::start(layout.world) {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => return self.error(error, cx),
            }
        }
        // Do not let a quick return put new attachments ahead of an older trim.
        #[cfg(target_os = "android")]
        if self.worker.as_ref().is_some_and(Worker::trim_pending) {
            self.retry_frame(window, cx);
            return;
        }

        let elapsed = now
            .duration_since(self.last.replace(now).unwrap_or(now))
            .as_secs_f32();
        let dt = elapsed.min(0.066);
        let step = if reduced { 2. } else { dt };
        if !self.rig.frozen && !reduced {
            self.clock += elapsed.min(0.1);
        }
        self.intro = advance_intro(self.intro, step, layout.backdrop || layout.overview_only);

        let target = if layout.full {
            layout.wide
        } else {
            layout.home
        };
        let (slot, gain, offset) = match layout.flight.map(|travel| travel.slot) {
            Some(frame) if frame.width == target.width && frame.height == target.height => {
                (frame, 1., [0.; 2])
            }
            Some(frame) => {
                // Project into a stable render target while changing camera distance.
                let size = window.viewport_size();
                let area = Slot {
                    width: size.width.into(),
                    height: size.height.into(),
                    ..Slot::default()
                };
                frame.project_into(area)
            }
            None if layout.backdrop => (layout.wide, 1., [0.; 2]),
            None => self.transition.advance(step, layout.home, layout.wide),
        };
        let home_visibility = self.transition.home_visibility();
        let camera_step = layout.flight.map_or(step, |flight| {
            self.rig.camera_step(flight.phase, step, layout.full)
        });
        #[cfg(target_os = "android")]
        if self.tilt.enabled() {
            self.rig.look_angles(self.tilt.sample(dt));
        }
        let mut camera = self.rig.advance(
            camera_step,
            self.clock,
            layout.full,
            reduced,
            self.drag.is_some() || self.pinch.is_some(),
        );
        #[cfg(target_os = "android")]
        let island_pan = if self.tilt.enabled() {
            let pan = self.island_pan(slot, camera);
            camera.pan[0] += pan[0];
            camera.pan[1] += pan[1];
            pan.map(|v| v * gain)
        } else {
            [0.; 2]
        };
        if !layout.full && !layout.phone_home && self.rig.shot == Shot::Panorama {
            let fit = panorama_fit(layout.home, self.transition.compact);
            camera.zoom *= fit;
            camera.pan[1] -= (1. - fit) * 0.12;
        }
        let visible = layout.viewport.map_or(slot, |vp| slot.clip(vp));
        let clip = [
            (visible.x - slot.x) / slot.width.max(1.),
            (visible.y - slot.y) / slot.height.max(1.),
            visible.width / slot.width.max(1.),
            visible.height / slot.height.max(1.),
        ];
        let scale = window.scale_factor();
        let size = if interactive {
            visible.buffer_pingpong(scale)
        } else {
            visible.buffer(scale)
        };
        // Capture a complete backing image before reusing covered pixels.
        // Moving cameras, page fades and changes in layout always start fresh.
        let can_partial = !active
            && !interactive
            && !self.interactive_res
            && !self.dirty
            && self.cue.is_none()
            && self
                .frame
                .as_ref()
                .is_some_and(|frame| frame.slot == visible)
            && self
                .arrived
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(520));
        let mut panels = if can_partial {
            layout.panels
        } else {
            [None; 2]
        };
        if can_partial && let Some(frame) = &self.frame {
            let [left, right] = frame.projection.static_margins;
            match panels {
                [None, None] => {
                    if left > 0. {
                        panels[0] = Some(Slot {
                            x: 0.,
                            y: 0.,
                            width: left,
                            height: 1.,
                        });
                    }
                    if right > 0. {
                        panels[1] = Some(Slot {
                            x: 1. - right,
                            y: 0.,
                            width: right,
                            height: 1.,
                        });
                    }
                }
                [Some(p0), None] if right > 0. && 1. - right > p0.x + p0.width => {
                    panels[1] = Some(Slot {
                        x: 1. - right,
                        y: p0.y,
                        width: right,
                        height: p0.height,
                    });
                }
                [None, Some(p1)] if left > 0. && left < p1.x => {
                    panels[0] = Some(Slot {
                        x: 0.,
                        y: p1.y,
                        width: left,
                        height: p1.height,
                    });
                }
                _ => {}
            }
        }
        let enter = bamboo_design::design_system::spring_phase(self.intro);
        let shot = self.rig.shot;
        let attention = self.hot.or_else(|| self.has_animal(shot).then_some(shot));
        let request = Request {
            interaction: Interaction {
                attention,
                poke: self.poke.map(|(shot, seq, _)| (shot, seq)),
                swirl_impulse: self.swirl_impulse,
                viewer_dir: camera.viewer_dir(enter),
            },
            panels,
            size,
            logical: [slot.width, slot.height],
            clip,
            interactive,
            framing: if layout.market {
                Framing::Market(self.poke.map(|(_, _, at)| at.elapsed().as_secs_f32()))
            } else if layout.gathering {
                Framing::Gathering
            } else if let Some(flight) = layout.flight {
                if flight.phone_fit > 0. {
                    Framing::PhoneHome(flight.phone_fit)
                } else {
                    Framing::Landscape
                }
            } else if layout.phone_home && layout.overview_only {
                Framing::PhoneHome(1.)
            } else if layout.phone_home && shot == Shot::Panorama {
                // The reveal interpolates the projected span from home to the full viewer.
                let range = (layout.wide.span() - layout.home.span()).max(1.);
                let weight = (layout.wide.span() - slot.span() * gain) / range;
                Framing::PhoneHome(weight.clamp(0., 1.))
            } else {
                Framing::Landscape
            },
            world: layout.world,
            camera,
            time: self.clock,
            night: layout.night,
            enter,
            gain,
            offset,
        };
        self.swirl_impulse *= (-6. * dt).exp();
        if reduced || self.rig.frozen || self.swirl_impulse < 0.001 {
            self.swirl_impulse = 0.;
        }

        let frame = FrameRequest {
            scene: request,
            #[cfg(not(target_os = "android"))]
            viewport: {
                let size = window.viewport_size().to_device_pixels(scale);
                [size.width.0, size.height.0]
            },
        };
        let worker = self.worker.as_ref().unwrap();
        match worker.requests.try_send(WorkerCommand::Render(frame)) {
            Ok(()) => {}
            Err(async_channel::TrySendError::Full(_)) => {
                // A full queue can still be draining previous page requests.
                self.retry_frame(window, cx);
                return;
            }
            Err(async_channel::TrySendError::Closed(_)) => return self.error("worker stopped", cx),
        }
        self.pending = Some(PendingFrame::Current);
        self.dirty = false;
        self.interactive_res = interactive;
        let frames = worker.frames.clone();
        // Close-ups amplify animal and water motion. Keep the home cadence even
        // after the camera settles. The budget includes time spent on the worker.
        let idle_period = if cfg!(target_os = "android") { 29 } else { 26 };

        cx.spawn_in(window, async move |stage, cx| {
            let result = frames.recv().await;

            let _ = stage.update_in(cx, |stage, window, cx| {
                if stage
                    .worker
                    .as_ref()
                    .is_none_or(|w| !w.frames.same_channel(&frames))
                {
                    return;
                }

                let discard = matches!(stage.pending.take(), Some(PendingFrame::Discard));
                if !stage.visible || stage.placement.paused && stage.frame.is_some() {
                    return;
                }

                if let Ok(Ok(rendered)) = &result
                    && (discard
                        || rendered.projection.world != stage.placement.world
                        || layout.backdrop != stage.placement.backdrop
                        || layout.overview_only != stage.placement.overview_only
                        || layout.gathering != stage.placement.gathering
                        || layout.market != stage.placement.market
                        || (!rendered.hidden.is_empty()
                            && (stage.placement != layout
                                || stage.frame.is_none()
                                || stage.cue.is_some())))
                {
                    stage.cooldown = None;
                    stage.dirty = true;
                    cx.notify();
                    return;
                }

                match result {
                    Ok(Ok(Rendered {
                        mut images,
                        hidden,
                        projection,
                    })) => {
                        let opening = stage.cue.take();
                        if let Some(Cue::Wait(shot)) = opening {
                            let view = projection.views.map(|v| v[shot as usize]);
                            stage
                                .rig
                                .arrive(shot, scene_preset(shot, view, stage.transition.compact));
                            stage.cue = Some(Cue::Aimed(shot));
                            stage.dirty = true;
                        }

                        let first = stage.frame.is_none() || matches!(opening, Some(Cue::Aimed(_)));
                        let replacing = (layout.gathering || layout.market)
                            && stage
                                .frame
                                .as_ref()
                                .is_some_and(|old| old.projection.world != projection.world);
                        let fade_first = first && stage.entry != super::Entry::Direct;
                        if (fade_first || replacing) && !cx.reduce_motion() {
                            if replacing {
                                stage.clear_ghost(window, cx);
                                stage.ghost = stage.frame.take();
                            }
                            stage.arrived = Some(Instant::now());
                        }
                        let subject = |p: &Projection| (p.world, p.names, p.portrait);
                        let switched = stage.frame.as_ref().map(|f| subject(&f.projection))
                            != Some(subject(&projection));
                        if hidden.is_empty() {
                            stage.clear(window, cx);
                            let (_, image) = images.pop().expect("complete frame");
                            stage.frame = Some(Frame {
                                image,
                                projection,
                                #[cfg(target_os = "android")]
                                island_pan,
                                slot: visible,
                                market: layout.market,
                                home_visibility,
                                live: Vec::new(),
                                hidden,
                            });
                        } else if let Some(frame) = &mut stage.frame {
                            if frame.live.is_empty() {
                                log::debug!("Landscape {size:?}, cached panels {hidden:?}");
                            }
                            frame.clear_live(window, cx);
                            frame.live = images;
                            frame.hidden = hidden;
                            frame.projection = projection;
                            #[cfg(target_os = "android")]
                            {
                                frame.island_pan = island_pan;
                            }
                        }

                        if switched {
                            cx.emit(Signal::Changed);
                        }

                        let reduced = !window.is_window_active() || cx.reduce_motion();
                        let still_moving = stage.transition.moving()
                            || stage.rig.moving(stage.placement.full || reduced)
                            || stage.intro < 1.
                            || (stage.placement.night > 0. && stage.placement.night < 1.);
                        let still_active = still_moving
                            || stage.drag.is_some()
                            || stage.pinch.is_some()
                            || stage.interacting();

                        // A frozen scene needs no timer unless the gesture tail still
                        // owes a full-resolution frame.
                        let needs_timer = cfg!(target_os = "android")
                            || stage.interactive_res
                            || !reduced && !stage.rig.frozen && !stage.placement.paused;

                        if needs_timer && !still_active && !stage.dirty {
                            let delay = if stage.interactive_res && (reduced || stage.rig.frozen) {
                                GESTURE_TAIL
                            } else {
                                Duration::from_millis(idle_period)
                            };
                            let wait = delay.saturating_sub(now.elapsed());
                            if !wait.is_zero() {
                                stage.cooldown =
                                    Some(cx.spawn_in(window, async move |stage, cx| {
                                        cx.background_executor().timer(wait).await;
                                        let _ = stage.update_in(cx, |stage, window, cx| {
                                            stage.cooldown = None;
                                            // A timer is not a new frame. Submit directly to
                                            // the worker and repaint only when pixels arrive.
                                            stage.tick(window, cx);
                                        });
                                    }));
                            }
                        } else {
                            stage.cooldown = None;
                        }
                        cx.notify();
                    }
                    Ok(Err(error)) => stage.error(error, cx),
                    Err(error) => stage.error(error, cx),
                }
            });
        })
        .detach();
    }
}

// A new home landscape unfolds on the same clock as the desktop camera.
pub(super) fn advance_intro(intro: f32, step: f32, backdrop: bool) -> f32 {
    let seconds = if backdrop {
        0.76
    } else {
        crate::motion::SCENE_DURATION.as_secs_f32()
    };
    (intro + step / seconds).min(1.)
}

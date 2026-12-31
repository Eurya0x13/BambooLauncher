use super::{
    model::{self, Pose},
    skin::{self, Model},
};
use bamboo_design::design_system::{gesture_tuning, spring_phase, tokens::*};
use bamboo_design::pointer::{Transform2d, transform_2d};
use bamboo_ui_widgets::column;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Styled as _, Window,
    div, img, px,
};
use gpui_kit::{
    HitboxBehavior, MouseExitEvent, MouseMoveEvent, Point, Render, RenderImage, TouchPhase, canvas,
};
use std::{
    f32::consts::{FRAC_PI_2, PI, TAU},
    sync::Arc,
    time::{Duration, Instant},
};

pub const DEFAULT_VIEW: (f32, f32) = (0., 0.);

const BACK: (f32, f32) = (PI, 0.);

struct Turn {
    start: Instant,
    seconds: f32,
    from: (f32, f32),
    delta: (f32, f32),
    previous: Option<(Arc<image::RgbaImage>, Model)>,
    swap_at: Option<f32>,
    skin: bool,
}

// A missing crossing means the current turn is landing. Keep the visible
// atlas until the next turn, with only one pending selection however many taps.
fn next_crossing(progress: f32, swap_at: Option<f32>, yaw: f32) -> Option<f32> {
    let at = swap_at?;
    if progress < at {
        return Some(at);
    }

    let next = at + PI / yaw;
    (next <= 1. && progress < next).then_some(next)
}

impl Turn {
    fn elapsed(&self, now: Instant) -> f32 {
        (now.duration_since(self.start).as_secs_f32() / self.seconds).min(1.)
    }
}

fn shortest(angle: f32) -> f32 {
    if angle.abs() <= PI {
        angle
    } else {
        angle.sin().atan2(angle.cos())
    }
}

// Keep turning forward. A short retarget which misses both side views
// needs one more lap to conceal the texture change.
fn skin_arc(from: f32, target: f32) -> (f32, f32) {
    let remaining = (target - from).rem_euclid(TAU);
    let side = (FRAC_PI_2 - from).rem_euclid(PI);
    let yaw = if remaining < 0.01 || remaining < side {
        remaining + TAU
    } else {
        remaining
    };

    (yaw, side / yaw)
}

fn blink_at(seconds: f32) -> f32 {
    let close = seconds / 0.065;
    let open = (0.18 - seconds) / 0.09;

    spring_phase(close.min(open))
}

const GAZE_DEADZONE: f32 = 0.006;

fn portrait_resolution(side: f32, rem: f32, scale: f32, moving: bool) -> u32 {
    let physical = side * (rem / 16.) * scale;
    if physical <= 420. {
        384
    } else if moving || physical <= 580. {
        512
    } else {
        768
    }
}

struct Rotation {
    last: Point<Pixels>,
    slop: Pixels,
}

impl Rotation {
    // The canvas also reports a tap's exact UP position. Ignore finger jitter
    // there, but keep a coalesced first step and every subsequent small delta.
    fn delta(&mut self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        let delta = position - self.last;
        if position == self.last
            || (self.slop > px(0.) && delta.magnitude() <= f64::from(self.slop))
        {
            return None;
        }
        self.slop = px(0.);
        self.last = position;
        Some(delta)
    }
}

pub struct Player {
    atlas: Arc<image::RgbaImage>,
    model: Model,
    cape: Option<Arc<skin::CapeTexture>>,
    turn: Option<Turn>,
    target: (f32, f32),
    eyes: bool,
    blink: Option<Instant>,
    wake: Option<gpui_kit::Task<()>>,
    render_task: Option<gpui_kit::Task<()>>,
    view: (f32, f32),
    gaze: (f32, f32),
    drag: Option<Rotation>,
    frame: Option<Arc<RenderImage>>,
    dirty: bool,
    portrait: f32,
    rendered_size: u32,
}

impl Player {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_release_in(window, |this, window, cx| {
            if let Some(old) = this.frame.take() {
                cx.drop_image(old, Some(window));
            }
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.drag = None;
                this.finish_motion();
                this.look((0., 0.), cx);
            }

            this.dirty = true;
            cx.notify();
        })
        .detach();

        Self {
            atlas: Arc::default(),
            model: Model::Classic,
            cape: None,
            turn: None,
            target: DEFAULT_VIEW,
            eyes: false,
            blink: None,
            wake: None,
            render_task: None,
            view: DEFAULT_VIEW,
            gaze: (0., 0.),
            drag: None,
            frame: None,
            dirty: true,
            portrait: 0.,
            rendered_size: 0,
        }
    }

    pub fn set_portrait(&mut self, side: f32, cx: &mut Context<Self>) {
        if self.portrait == side {
            return;
        }

        // The paint pass checks the physical tier. Resizing inside it
        // only changes layout, not the pixels of the portrait.
        self.portrait = side;
        cx.notify();
    }

    pub fn reset_view(&mut self, cx: &mut Context<Self>) {
        self.turn_to(DEFAULT_VIEW, false, MOTION_NORMAL.as_secs_f32(), cx);
    }

    pub fn select(
        &mut self,
        preview: Option<(&Arc<image::RgbaImage>, Model)>,
        cape: Option<Arc<skin::CapeTexture>>,
        cx: &mut Context<Self>,
    ) {
        let model = preview.map(|(_, model)| model).unwrap_or(Model::Classic);
        let same_skin = preview.map_or(self.atlas.is_empty(), |(atlas, _)| {
            Arc::ptr_eq(&self.atlas, atlas)
        });
        let same_cape = match (&self.cape, &cape) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same_skin && self.model == model && same_cape {
            return;
        }

        // A completion carrying the old skin or cape must not replace this choice.
        self.render_task = None;
        if !same_skin {
            self.atlas = preview.map(|(atlas, _)| atlas.clone()).unwrap_or_default();
            self.eyes = model::has_eyes(&self.atlas);
            self.blink = None;
            self.wake = None;
        }

        self.model = model;
        self.cape = cape;
        self.dirty = true;
        cx.notify();
    }

    fn finish_motion(&mut self) {
        if self.turn.take().is_some() {
            self.view = self.target;
            self.dirty = true;
        }

        if self.blink.take().is_some() {
            self.dirty = true;
        }

        self.wake = None;
    }

    fn turn_to(&mut self, target: (f32, f32), skin: bool, seconds: f32, cx: &mut Context<Self>) {
        let (yaw, swap_at) = if skin {
            skin_arc(self.view.0, target.0)
        } else {
            (shortest(target.0 - self.view.0), 0.)
        };

        // On rapid selection carry forward the visible skin, never an unseen intermediate.
        let previous = if skin && !self.atlas.is_empty() {
            Some(
                self.turn
                    .as_mut()
                    .and_then(|turn| turn.previous.take())
                    .unwrap_or_else(|| (self.atlas.clone(), self.model)),
            )
        } else {
            None
        };

        // Keep the existing jump and its landing on rapid skin changes.
        // Only replace the pending texture, without restarting the body motion.
        if skin
            && !cx.reduce_motion()
            && let Some(turn) = self.turn.as_mut().filter(|t| t.skin)
        {
            let progress = spring_phase(turn.elapsed(Instant::now()));
            turn.swap_at = next_crossing(progress, turn.swap_at, turn.delta.0);
            turn.previous = previous;
            self.blink = None;
            self.dirty = true;
            cx.notify();
            return;
        }

        self.target = target;
        self.drag = None;
        self.gaze = (0., 0.);
        self.blink = None;
        self.wake = None;
        self.turn = None;

        if cx.reduce_motion()
            || (!skin && yaw.abs() < 0.001 && (target.1 - self.view.1).abs() < 0.001)
        {
            self.view = target;
        } else {
            self.turn = Some(Turn {
                previous,
                swap_at: Some(swap_at),
                skin,
                start: Instant::now(),
                seconds,
                from: self.view,
                delta: (yaw, target.1 - self.view.1),
            });
        }

        self.dirty = true;
        cx.notify();
    }

    pub fn try_skin(&mut self, cx: &mut Context<Self>) {
        let target = if self.target == BACK {
            DEFAULT_VIEW
        } else {
            self.target
        };

        self.turn_to(target, true, 0.82, cx);
    }

    pub fn show_back(&mut self, cx: &mut Context<Self>) {
        self.turn_to(BACK, false, 0.48, cx);
    }

    fn begin_rotation(&mut self, position: Point<Pixels>, slop: Pixels, cx: &mut Context<Self>) {
        self.target = self.view;
        self.finish_motion();
        cx.notify();
        self.look((0., 0.), cx);
        self.drag = Some(Rotation {
            last: position,
            slop,
        });
    }

    fn rotate_to(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(delta) = self.drag.as_mut().and_then(|drag| drag.delta(position)) else {
            return;
        };

        let scale = 16. / f32::from(window.rem_size());
        self.view.0 += f32::from(delta.x) * 0.023 * scale;
        self.view.1 = (self.view.1 + f32::from(delta.y) * 0.012 * scale).clamp(-0.85, 0.85);
        self.target = self.view;
        self.dirty = true;
        cx.notify();
    }

    fn end_rotation(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            // A large portrait can now settle at its full resolution.
            cx.notify();
        }
    }

    fn look(&mut self, gaze: (f32, f32), cx: &mut Context<Self>) {
        let reset = gaze == (0., 0.);
        let delta = (self.gaze.0 - gaze.0)
            .abs()
            .max((self.gaze.1 - gaze.1).abs());
        if self.gaze == gaze || (!reset && delta < GAZE_DEADZONE) {
            return;
        }

        self.gaze = gaze;
        self.dirty = true;
        cx.notify();
    }

    fn schedule_blink(&mut self, animate: bool, cx: &mut Context<Self>) {
        if self.turn.is_some() || self.blink.is_some() {
            return;
        }

        if animate && self.eyes && self.wake.is_none() && self.view.0.cos() > 0. {
            // No frame loop between blinks. Dropping the player cancels the timer.
            self.wake = Some(cx.spawn(async move |player, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(3650))
                    .await;
                let _ = player.update(cx, |p, cx| {
                    p.wake = None;

                    if p.drag.is_none() && p.view.0.cos() > 0. {
                        p.blink = Some(Instant::now());
                        cx.notify();
                    }
                });
            }));
        }
    }

    // Coalesce input into the next paint. Small previews render synchronously;
    // large stage portraits rasterize off the UI thread so pointer motion stays smooth.
    fn update_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.atlas.is_empty() {
            return;
        }

        let animate = window.is_window_active() && !cx.reduce_motion();
        if !animate {
            self.finish_motion();
        }

        let target_size = portrait_resolution(
            self.portrait,
            f32::from(window.rem_size()),
            window.scale_factor(),
            self.turn.is_some() || self.drag.is_some(),
        );
        let needs_upgrade = self.frame.is_some() && self.rendered_size != target_size;

        // Cancel even if the initial 384px frame already matches the new size.
        // Otherwise a late upgrade would replace it after the early return.
        if target_size == 384 && self.render_task.take().is_some() {
            self.dirty = true;
        }

        if !self.dirty && !needs_upgrade && self.turn.is_none() && self.blink.is_none() {
            return;
        }

        if self.render_task.is_some() {
            self.dirty = true;
            return;
        }

        self.dirty = false;
        let now = Instant::now();
        let mut swing = 0.;
        let mut flourish = model::Flourish::default();

        if let Some(turn) = &mut self.turn {
            let t = turn.elapsed(now);
            let p = spring_phase(t);
            self.view = (
                turn.from.0 + turn.delta.0 * p,
                turn.from.1 + turn.delta.1 * p,
            );
            swing = (PI * t).sin().powi(2) * (turn.delta.0.abs() / PI).min(1.);

            if turn.skin {
                flourish = model::Flourish::spin(t, (turn.delta.0.abs() / TAU).min(1.));
            }

            if turn.swap_at.is_some_and(|at| p >= at) {
                turn.previous = None;
            }

            if t >= 1. {
                self.view = self.target;
                swing = 0.;

                if turn.swap_at.is_none() {
                    // Start from rest, preserving the manual view and the last rendered skin.
                    let (yaw, at) = skin_arc(self.view.0, self.view.0);
                    turn.from = self.view;
                    turn.delta = (yaw, 0.);
                    turn.start = now;
                    turn.swap_at = Some(at);
                } else {
                    self.turn = None;
                }
            }
        }

        let mut blink = 0.;
        if let Some(start) = self.blink {
            let elapsed = now.duration_since(start).as_secs_f32();
            blink = blink_at(elapsed);

            if elapsed >= 0.18 {
                self.blink = None;
            }
        }

        let head_swing = if self.target == BACK { 0. } else { swing };

        let pose = Pose {
            seated: false,
            yaw: self.view.0,
            pitch: self.view.1,
            gaze: (
                self.gaze.0 + head_swing * 0.15,
                self.gaze.1 + head_swing * 0.08,
            ),
            turn: swing,
            flourish,
            blink,
        };
        let (atlas, model) = self
            .turn
            .as_ref()
            .and_then(|turn| turn.previous.as_ref())
            .map_or((&self.atlas, self.model), |(atlas, model)| (atlas, *model));

        if target_size > 384 && self.frame.is_some() {
            let atlas = atlas.clone();
            let cape = self.cape.clone();
            let work = cx.background_executor().spawn(async move {
                let cape_rgba = cape.as_deref().map(skin::CapeTexture::rgba);
                let image = if target_size >= 768 {
                    model::portrait(&atlas, model, cape_rgba, pose)
                } else {
                    model::portrait_medium(&atlas, model, cape_rgba, pose)
                };

                Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
            });
            self.render_task = Some(cx.spawn_in(window, async move |player, cx| {
                let frame = work.await;
                let _ = player.update_in(cx, |this, window, cx| {
                    this.render_task = None;
                    this.rendered_size = target_size;
                    if let Some(old) = this.frame.replace(frame) {
                        cx.drop_image(old, Some(window));
                    }

                    let animate = window.is_window_active() && !cx.reduce_motion();
                    this.schedule_blink(animate, cx);

                    // Raster completion runs outside paint. Notify the player directly so
                    // the next render advances any active turn or blink.
                    cx.notify();
                });
            }));
            return;
        }

        // First portrait frame renders quickly at 384px for zero blank flash, then upgrades async.
        let image = model::render(
            atlas,
            model,
            self.cape.as_deref().map(skin::CapeTexture::rgba),
            pose,
        );
        let frame = Arc::new(RenderImage::new(vec![image::Frame::new(image)]));
        self.rendered_size = 384;

        if let Some(old) = self.frame.replace(frame) {
            cx.drop_image(old, Some(window));
        }

        if target_size > 384 {
            self.dirty = true;
            window.request_animation_frame();
        } else if self.turn.is_some() || self.blink.is_some() {
            window.request_animation_frame();
        } else {
            self.schedule_blink(animate, cx);
        }
    }
}
impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if cx.reduce_motion() && self.gaze != (0., 0.) {
            self.gaze = (0., 0.);
            self.dirty = true;
        }

        self.update_frame(window, cx);
        let player = cx.weak_entity();
        let side = ui_length(px(self.portrait));
        let stage = div()
            .id("player-stage")
            .w_full()
            .h(side)
            .flex()
            .justify_center()
            .items_center()
            .overflow_hidden()
            .relative()
            .cursor_pointer()
            // Listen during window capture, even over siblings. The listener
            // lives only for frames where the preview is actually painted.
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, cx| {
                        let motion = player.clone();
                        transform_2d(
                            "player-transform",
                            &hitbox,
                            false,
                            window,
                            cx,
                            move |step, window, cx| {
                                let (phase, position, first_touch) = match step {
                                    Transform2d::Drag {
                                        phase,
                                        position,
                                        touch,
                                        resumed,
                                        ..
                                    } => (phase, position, touch && !resumed),
                                    // The portrait has a fixed camera distance. Follow the
                                    // centroid without changing the scale of the model.
                                    Transform2d::Pinch(e) => (e.phase, e.position, false),
                                };
                                let _ = motion.update(cx, |this, cx| match phase {
                                    TouchPhase::Started => {
                                        let slop = if first_touch {
                                            gesture_tuning(window).touch_slop
                                        } else {
                                            px(0.)
                                        };
                                        this.begin_rotation(position, slop, cx);
                                    }
                                    TouchPhase::Moved => this.rotate_to(position, window, cx),
                                    TouchPhase::Ended => {
                                        this.rotate_to(position, window, cx);
                                        this.end_rotation(cx);
                                    }
                                    TouchPhase::Cancelled => this.end_rotation(cx),
                                });
                            },
                        );
                        let exit = player.clone();
                        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                            if phase.capture() {
                                let _ = exit.update(cx, |this, cx| this.look((0., 0.), cx));
                            }
                        });
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if !phase.capture() || !window.is_window_active() {
                                return;
                            }

                            let _ = player.update(cx, |this, cx| {
                                if e.pressed_button.is_some() {
                                    return;
                                }
                                if this.turn.is_some()
                                    || this.drag.is_some()
                                    || this.view.0.cos() <= 0.
                                    || cx.reduce_motion()
                                {
                                    return;
                                }

                                let center = bounds.center();
                                let unit = f32::from(bounds.size.height).max(1.);
                                let x = f32::from(e.position.x - center.x) / unit;
                                let y = f32::from(e.position.y - center.y) / unit + 0.29;

                                this.look((x.atan() * 0.31, -y.atan() * 0.20), cx);
                            });
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(self.frame.clone().map(|frame| img(frame).size(side)));

        column().w_full().child(stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_filters_tap_jitter_but_keeps_coalesced_and_final_motion() {
        let at = |x| gpui_kit::point(px(x), px(0.));
        let mut drag = Rotation {
            last: at(20.),
            slop: px(8.),
        };
        assert_eq!(drag.delta(at(26.)), None);
        assert_eq!(drag.delta(at(28.)), None);
        assert_eq!(drag.delta(at(32.)), Some(at(12.)));
        assert_eq!(drag.delta(at(31.5)), Some(at(-0.5)));
        assert_eq!(drag.delta(at(31.5)), None);

        // Mouse, pinch and the finger surviving a pinch have no new threshold.
        let mut direct = Rotation {
            last: at(20.),
            slop: px(0.),
        };
        assert_eq!(direct.delta(at(21.)), Some(at(1.)));
    }

    #[test]
    fn skin_turn_completes_a_revolution_and_retargets_without_reversing() {
        assert_eq!(skin_arc(0., 0.), (TAU, 0.25));
        assert_eq!(skin_arc(-1.1, -1.1).0, TAU);
        assert_eq!(skin_arc(PI, 0.).0, PI);

        for from in [0.2, -1.5, 1.59, 3.2, 5.9, PI] {
            for target in [0., from] {
                let (yaw, swap) = skin_arc(from, target);
                assert!(yaw > 0.);
                assert!(shortest(from + yaw - target).abs() < 0.00001);
                assert!((0.0..=1.).contains(&swap));
                assert!((from + yaw * swap).cos().abs() < 0.00001);
            }
        }
    }

    #[test]
    fn retarget_never_uses_a_crossing_that_has_passed() {
        assert_eq!(next_crossing(0.1, Some(0.25), TAU), Some(0.25));
        assert_eq!(next_crossing(0.25, Some(0.25), TAU), Some(0.75));
        assert_eq!(next_crossing(0.60, Some(0.75), TAU), Some(0.75));

        for p in [0.75, 0.99, 1.] {
            assert_eq!(next_crossing(p, Some(0.25), TAU), None);
            assert_eq!(next_crossing(p, None, TAU), None);
        }

        assert_eq!(next_crossing(0.7, Some(1. / 3.), PI), None);
    }

    #[test]
    fn blink_opens_again_and_angles_take_the_short_path() {
        assert_eq!(blink_at(0.), 0.);
        assert_eq!(blink_at(0.08), 1.);
        assert_eq!(blink_at(0.18), 0.);
        assert!((shortest(PI * 6. - 0.2) + 0.2).abs() < 0.00001);
    }

    #[test]
    fn portrait_resolution_scales_with_physical_side() {
        assert_eq!(portrait_resolution(320., 16., 1., false), 384);
        assert_eq!(portrait_resolution(520., 16., 1., false), 512);
        assert_eq!(portrait_resolution(520., 16., 1.5, false), 768);
        assert_eq!(portrait_resolution(400., 24., 1., false), 768);
        assert_eq!(portrait_resolution(600., 14.08, 1., false), 512);
        assert_eq!(portrait_resolution(680., 16., 1., true), 512);
        assert_eq!(portrait_resolution(680., 16., 1., false), 768);
    }
}

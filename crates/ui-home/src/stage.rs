use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use crate::{
    motion::{Reveal, Rig, Slot},
    terrain::{Interaction, Projection, Renderer, Request, Shot, World},
};
use async_channel::{Receiver, Sender};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Context, EventEmitter, HitboxBehavior, Image, ImageFormat, InteractiveElement,
    IntoElement, MouseButton, MouseMoveEvent, ObjectFit, ParentElement, Pixels, Point, Render,
    RenderImage, ScrollSource, Styled, StyledImage, Task, TouchDragEvent, TouchPhase, Window,
    canvas, div, img, px,
};

pub fn still(world: World, night: bool, small: bool) -> Arc<Image> {
    static CACHE: [OnceLock<Arc<Image>>; 20] = [const { OnceLock::new() }; 20];
    let slot = world.index() * 4 + usize::from(night) * 2 + usize::from(small);
    CACHE[slot]
        .get_or_init(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Webp,
                world.still(night, small).to_vec(),
            ))
        })
        .clone()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub home: Slot,
    pub wide: Slot,
    pub full: bool,
    pub backdrop: bool,
    pub panels: [Option<Slot>; 2],
    pub viewport: Option<[f32; 2]>,
    pub night: f32,
    pub world: World,
    pub paused: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    View(Shot),
    Spin,
    Freeze,
    Zoom(f32),
    Scale(f32),
}

pub enum Signal {
    Expand,
    Camera,
    Changed,
}

struct Drag {
    start: Point<Pixels>,
    last: Point<Pixels>,
    stamp: Instant,
    pan: bool,
    moved: bool,
    shot: Option<Shot>,
}

type Piece = (Slot, Arc<RenderImage>);

struct Frame {
    image: Arc<RenderImage>,
    live: Vec<Piece>,
    hidden: Vec<Slot>,
    projection: Projection,
    slot: Slot,
}

impl Frame {
    fn clear_live(&mut self, window: &mut Window, cx: &mut App) {
        for (_, image) in self.live.drain(..) {
            cx.drop_image(image, Some(window));
        }
    }
}

struct Rendered {
    images: Vec<Piece>,
    hidden: Vec<Slot>,
    projection: Projection,
}

type Output = anyhow::Result<Rendered>;

const GESTURE_TAIL: Duration = Duration::from_millis(100);

fn panorama_fit(slot: Slot) -> f32 {
    ((slot.height / slot.width - 0.4) / 0.45).clamp(0.48, 1.)
}

fn panorama_anchor(anchor: [f32; 2], slot: Slot) -> [f32; 2] {
    let fit = panorama_fit(slot);
    [anchor[0] / fit, (anchor[1] + (1. - fit) * 0.12) / fit]
}

struct Worker {
    requests: Sender<Request>,
    frames: Receiver<Output>,
}

impl Worker {
    fn start() -> std::io::Result<Self> {
        let (requests, rx) = async_channel::bounded::<Request>(1);
        let (tx, frames) = async_channel::bounded(1);

        // The consumer owns the GPU context. Dropping the request channel shuts it
        // down on this thread, including when a page is closed during device setup.
        std::thread::Builder::new()
            .name("bamboo-landscape".into())
            .spawn(move || {
                let mut renderer = match Renderer::new() {
                    Ok(renderer) => renderer,
                    Err(error) => {
                        let _ = tx.send_blocking(Err(error));
                        return;
                    }
                };

                while let Ok(request) = rx.recv_blocking() {
                    let [width, height] = request.size;
                    let result = renderer.render(request).map(|output| {
                        let slot = |[x, y, w, h]: [u32; 4]| Slot {
                            x: x as f32 / width as f32,
                            y: y as f32 / height as f32,
                            width: w as f32 / width as f32,
                            height: h as f32 / height as f32,
                        };
                        let images = output
                            .images
                            .into_iter()
                            .map(|(rect, pixels)| {
                                let rgba = image::RgbaImage::from_raw(rect[2], rect[3], pixels)
                                    .expect("terrain buffer dimensions");
                                let image = RenderImage::new(vec![image::Frame::new(rgba)]);
                                (slot(rect), Arc::new(image))
                            })
                            .collect();

                        Rendered {
                            images,
                            hidden: output.hidden.into_iter().map(slot).collect(),
                            projection: output.projection,
                        }
                    });

                    let failed = result.is_err();
                    if tx.send_blocking(result).is_err() || failed {
                        break;
                    }
                }
            })?;
        Ok(Self { requests, frames })
    }
}

pub struct Stage {
    placement: Placement,
    worker: Option<Worker>,
    retire: Option<Task<()>>,
    cooldown: Option<Task<()>>,
    blur: Option<Task<()>>,
    blurred: Option<Arc<RenderImage>>,
    arrived: Option<Instant>,
    frame: Option<Frame>,
    /// The previous landscape stays until the next one can cover it.
    ghost: Option<Frame>,
    pending: bool,
    visible: bool,
    failed: bool,
    dirty: bool,
    interactive_res: bool,
    last: Option<Instant>,
    last_gesture: Option<Instant>,
    clock: f32,
    intro: f32,
    transition: Reveal,
    rig: Rig,
    bounds: Bounds<Pixels>,
    drag: Option<Drag>,
    pinch: Option<Point<Pixels>>,
    hot: Option<Shot>,
    hot_at: Option<Instant>,
    poke: Option<(Shot, u32, Instant)>,
    poke_seq: u32,
    swirl_impulse: f32,
    cue: Option<Cue>,
    /// The scene opened on a subject, so its panorama poster would not match.
    bare: bool,
}

/// Island presets arrive with the first frame. Keep that frame off screen.
enum Cue {
    Wait(Shot),
    Aimed,
}

impl EventEmitter<Signal> for Stage {}

impl Stage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_release_in(window, |stage, window, cx| {
            stage.clear(window, cx);
            stage.clear_ghost(window, cx);
            stage.clear_blur(window, cx);
        })
        .detach();
        cx.observe_window_activation(window, |stage, _, cx| stage.wake(cx))
            .detach();
        cx.observe_window_visibility(window, |stage, _, _, cx| stage.wake(cx))
            .detach();

        Self {
            placement: Placement::default(),
            worker: None,
            retire: None,
            cooldown: None,
            blur: None,
            blurred: None,
            arrived: None,
            frame: None,
            ghost: None,
            pending: false,
            visible: false,
            failed: false,
            dirty: true,
            interactive_res: false,
            last: None,
            last_gesture: None,
            clock: 0.,
            intro: 1.,
            transition: Reveal::default(),
            rig: Rig::default(),
            bounds: Default::default(),
            drag: None,
            pinch: None,
            hot: None,
            hot_at: None,
            poke: None,
            poke_seq: 0,
            swirl_impulse: 0.,
            cue: None,
            bare: false,
        }
    }

    fn interrupt(&mut self) {
        if self.cooldown.take().is_some() {
            self.last = Some(Instant::now());
        }
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        self.pinch = None;
        self.cooldown = None;
        self.last = None;
        self.dirty = true;
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(mut old) = self.frame.take() {
            old.clear_live(window, cx);
            cx.drop_image(old.image, Some(window));
        }
    }

    fn clear_ghost(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(mut old) = self.ghost.take() {
            old.clear_live(window, cx);
            cx.drop_image(old.image, Some(window));
        }
    }

    fn clear_blur(&mut self, window: &mut Window, cx: &mut App) {
        self.blur = None;
        if let Some(old) = self.blurred.take() {
            cx.drop_image(old, Some(window));
        }
    }

    // One small blurred copy per open sheet. Nothing is rendered continuously
    // behind it and canceling the sheet also cancels delivery of a late result.
    fn defocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.placement.paused {
            self.clear_blur(window, cx);
            return;
        }
        if self.blur.is_some() || self.blurred.is_some() {
            return;
        }

        let Some(frame) = &self.frame else { return };
        let source = frame.image.clone();
        let size = frame.slot;
        let work = cx.background_executor().spawn(async move {
            let pixels = source.as_bytes(0)?;
            let bounds = source.size(0);
            let width = bounds.width.0 as u32;
            let height = bounds.height.0 as u32;
            let w = (size.width / 3.).clamp(1., 420.) as u32;
            let h = (size.height / 3.).clamp(1., 320.) as u32;
            let thumb = image::RgbaImage::from_fn(w, h, |x, y| {
                let pos = (y * height / h * width + x * width / w) as usize * 4;
                let a = u16::from(pixels[pos + 3]);
                let channel = |c| (u16::from(pixels[pos + c]) * a / 255) as u8;
                image::Rgba([channel(0), channel(1), channel(2), a as u8])
            });

            let mut soft = image::imageops::fast_blur(&thumb, 1.65);
            for p in soft.pixels_mut() {
                let a = u16::from(p[3]).max(1);
                for c in &mut p.0[..3] {
                    *c = (u16::from(*c) * 255 / a).min(255) as u8;
                }
            }
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(soft)])))
        });

        self.blur = Some(cx.spawn(async move |stage, cx| {
            let result = work.await;
            let _ = stage.update(cx, |stage, cx| {
                stage.blurred = result;
                cx.notify();
            });
        }));
    }

    pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = false;
        self.clear(window, cx);
        self.clear_ghost(window, cx);
        self.clear_blur(window, cx);
        self.arrived = None;
        // A brief visit to the instance details must not recreate the GPU device.
        // No frames are requested while hidden. Release VRAM after a longer absence.
        if self.worker.is_some() {
            self.retire = Some(cx.spawn(async move |stage, cx| {
                cx.background_executor().timer(Duration::from_secs(8)).await;
                let _ = stage.update(cx, |stage, _| {
                    if !stage.visible {
                        stage.worker = None;
                        stage.pending = false;
                    }
                });
            }));
        }
        self.rig = Rig::default();
        self.transition = Reveal::default();
        self.cooldown = None;
        self.last = None;
        self.last_gesture = None;
        self.drag = None;
        self.hot = None;
        self.hot_at = None;
        self.poke = None;
        self.swirl_impulse = 0.;
        self.cue = None;
        self.bare = false;
        self.interactive_res = false;
    }

    /// Open directly on a subject. Call before placing a hidden scene or another world.
    pub fn open(&mut self, shot: Shot, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible {
            if let Some(frame) = self.frame.take() {
                self.clear_ghost(window, cx);
                self.ghost = Some(frame);
            }
            self.drag = None;
            self.pinch = None;
            self.hot = None;
        } else {
            self.transition = Reveal::settled(true);
        }

        self.arrived = None;
        self.intro = 1.;
        self.cue = Some(Cue::Wait(shot));
        self.bare = true;
    }

    pub fn available(&self) -> bool {
        !self.failed
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    /// Generated islands publish their camera presets with the first frame.
    pub fn world(&self) -> World {
        self.placement.world
    }

    pub fn ready(&self, world: World) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|frame| frame.projection.world == world)
    }

    pub fn shot_names(&self, world: World) -> Option<[&'static str; 3]> {
        let p = &self.frame.as_ref()?.projection;
        p.names.filter(|_| p.world == world)
    }

    pub fn rig(&self) -> &Rig {
        &self.rig
    }

    pub fn place(&mut self, next: Placement, cx: &mut Context<Self>) {
        if next == self.placement && self.visible {
            return;
        }

        if next.world != self.placement.world || next.paused {
            self.poke = None;
            self.swirl_impulse = 0.;
        }

        if !self.visible {
            self.retire = None;
            self.intro = 1.;
        } else if self.placement.world != next.world && self.cue.is_none() {
            self.intro = 0.;
            self.rig.view(Shot::Panorama);
            self.drag = None;
            self.pinch = None;
            self.hot = None;
        }
        if self.placement.paused != next.paused {
            self.drag = None;
            self.pinch = None;
            self.hot = None;
            self.wake(cx);
        }
        self.transition.change(next.full);
        self.visible = true;
        self.placement = next;
        self.interrupt();
        self.dirty = true;
        cx.notify();
    }

    pub fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        self.interrupt();
        let signal = match command {
            Command::Spin => {
                self.rig.spin = !self.rig.spin;
                Signal::Camera
            }
            Command::Freeze => {
                self.rig.frozen = !self.rig.frozen;
                Signal::Camera
            }
            Command::View(shot) => {
                let view = self
                    .frame
                    .as_ref()
                    .filter(|f| f.projection.world == self.placement.world)
                    .and_then(|f| f.projection.views)
                    .map(|v| v[shot as usize]);
                self.rig.view_with(shot, view);
                self.hot = None;
                Signal::Changed
            }
            Command::Zoom(factor) => {
                self.rig
                    .magnify(self.rig.zoom() * factor, [0.; 2], [0.; 2], false);
                Signal::Camera
            }
            Command::Scale(level) => {
                self.rig.magnify(level, [0.; 2], [0.; 2], true);
                Signal::Camera
            }
        };
        self.dirty = true;
        cx.emit(signal);
        cx.notify();
    }

    fn error(&mut self, message: impl std::fmt::Display, cx: &mut Context<Self>) {
        log::warn!("Using static home landscape: {message}");
        self.failed = true;
        self.worker = None;
        cx.emit(Signal::Changed);
        cx.notify();
    }

    fn interacting(&self) -> bool {
        self.poke
            .is_some_and(|(_, _, at)| at.elapsed() < Duration::from_millis(2200))
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.placement;
        if !self.visible || layout.paused || self.pending || self.failed || !window.is_visible() {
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
        let interactive = layout.backdrop
            && !cfg!(target_os = "android")
            && !reduced
            && (manipulating
                || self
                    .last_gesture
                    .is_some_and(|t| now.duration_since(t) < GESTURE_TAIL));
        let needs_settle = self.interactive_res && !interactive;
        if self.cooldown.is_some() && !self.dirty && !active && !needs_settle {
            return;
        }
        if !self.dirty && !needs_settle && (reduced || self.rig.frozen && !moving) {
            return;
        }
        if self.worker.is_none() {
            match Worker::start() {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => return self.error(error, cx),
            }
        }
        let elapsed = now
            .duration_since(self.last.replace(now).unwrap_or(now))
            .as_secs_f32();
        let dt = elapsed.min(0.066);
        let step = if reduced { 2. } else { dt };
        if !self.rig.frozen && !reduced {
            self.clock += elapsed.min(0.1);
        }
        self.intro = (self.intro + step / 0.76).min(1.);

        let (slot, gain, offset) = self.transition.advance(step, layout.home, layout.wide);
        let mut camera = self.rig.advance(
            step,
            self.clock,
            layout.full,
            reduced,
            self.drag.is_some() || self.pinch.is_some(),
        );
        if !layout.full && self.rig.shot == Shot::Panorama {
            let fit = panorama_fit(layout.home);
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
        let partial = !active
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
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(520))
            && layout.panels.iter().any(Option::is_some);
        let panels = if partial { layout.panels } else { [None; 2] };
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

        let worker = self.worker.as_ref().unwrap();
        if worker.requests.try_send(request).is_err() {
            return self.error("worker stopped", cx);
        }
        self.pending = true;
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
                stage.pending = false;
                if let Ok(Ok(rendered)) = &result
                    && (rendered.projection.world != stage.placement.world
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
                if !stage.visible || stage.placement.paused && stage.frame.is_some() {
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
                            stage.rig.arrive(shot, view);
                            stage.cue = Some(Cue::Aimed);
                            stage.dirty = true;
                        }

                        let first = stage.frame.is_none() || matches!(opening, Some(Cue::Aimed));
                        if first && !cx.reduce_motion() {
                            stage.arrived = Some(Instant::now());
                        }
                        let subject = |p: &Projection| (p.world, p.names);
                        let switched = stage.frame.as_ref().map(|f| subject(&f.projection))
                            != Some(subject(&projection));
                        if hidden.is_empty() {
                            stage.clear(window, cx);
                            let (_, image) = images.pop().expect("complete frame");
                            stage.frame = Some(Frame {
                                image,
                                projection,
                                slot: visible,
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
                        if !still_active && !stage.dirty {
                            let delay = if stage.interactive_res && (reduced || stage.rig.frozen) {
                                GESTURE_TAIL
                            } else {
                                Duration::from_millis(idle_period)
                            };
                            let wait = delay.saturating_sub(now.elapsed());
                            if !wait.is_zero() {
                                stage.cooldown = Some(cx.spawn(async move |stage, cx| {
                                    cx.background_executor().timer(wait).await;
                                    let _ = stage.update(cx, |stage, cx| {
                                        stage.cooldown = None;
                                        cx.notify();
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

    fn local(&self, p: Point<Pixels>) -> [f32; 2] {
        [
            f32::from(p.x - self.bounds.origin.x),
            f32::from(p.y - self.bounds.origin.y),
        ]
    }

    fn slot(&self) -> Slot {
        if self.placement.full {
            self.placement.wide
        } else {
            self.placement.home
        }
    }

    fn begin(&mut self, position: Point<Pixels>, pan: bool, cx: &mut Context<Self>) {
        let shot = self.hit(position);
        self.rig.stop();
        self.hot = if pan { None } else { shot };
        self.interrupt();
        self.drag = Some(Drag {
            shot,
            start: position,
            last: position,
            stamp: Instant::now(),
            pan,
            moved: false,
        });
        cx.emit(Signal::Camera);
        cx.notify();
    }

    fn drag_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let slot = self.slot();
        let Some(drag) = &mut self.drag else { return };
        let distance = f32::from(p.x - drag.start.x).hypot(f32::from(p.y - drag.start.y));
        drag.moved |= distance > 5.;
        if !drag.moved {
            return;
        }
        let delta = p - drag.last;
        let speed = self.rig.drag(
            delta.x.into(),
            delta.y.into(),
            drag.pan,
            slot,
            drag.stamp.elapsed().as_secs_f32(),
        );
        if speed > 2. {
            let impulse = ((speed - 2.) * 0.5).min(1.);
            self.swirl_impulse = self.swirl_impulse.max(impulse);
        }

        drag.last = p;
        drag.stamp = Instant::now();
        self.interrupt();
        self.dirty = true;
        self.hot = None;
        cx.notify();
    }

    fn hit(&self, p: Point<Pixels>) -> Option<Shot> {
        if self.intro < 0.7 || self.transition.moving() && self.rig.shot == Shot::Panorama {
            return None;
        }
        let projection = &self.frame.as_ref()?.projection;
        if projection.world != self.placement.world {
            return None;
        }
        if self.rig.shot == Shot::Panorama {
            projection.hit(self.local(p))
        } else {
            projection.hit_subject(self.local(p), false)
        }
    }

    fn has_animal(&self, shot: Shot) -> bool {
        match shot {
            Shot::Fox | Shot::Pond => true,
            Shot::Cabin => !matches!(self.placement.world, World::Island { .. }),
            Shot::Panorama => false,
        }
    }

    fn end(&mut self, p: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        if drag.stamp.elapsed() > Duration::from_millis(80) || p.is_none() {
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

        if self.has_animal(shot) && !self.rig.frozen && !cx.reduce_motion() {
            self.poke_seq = self.poke_seq.wrapping_add(1);
            self.poke = Some((shot, self.poke_seq, Instant::now()));
            self.interrupt();
            self.dirty = true;
        }

        if self.rig.shot != shot {
            if !self.placement.full && shot != Shot::Panorama {
                cx.emit(Signal::Expand);
            }
            self.command(Command::View(shot), cx);
        }
    }

    fn zoom(&mut self, at: Point<Pixels>, scale: f32, direct: bool, cx: &mut Context<Self>) {
        let slot = self.slot();
        let mut anchor = slot.anchor(self.local(at));
        let mut shift = [0.; 2];
        if !self.placement.full {
            if scale <= 1. {
                return;
            }
            if self.rig.shot == Shot::Panorama {
                anchor = panorama_anchor(anchor, slot);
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

        let prev_zoom = self.rig.zoom();
        self.drag = None;
        self.rig.stop();
        self.rig.magnify(prev_zoom * scale, anchor, shift, direct);
        if self.rig.zoom() == prev_zoom && shift == [0.; 2] {
            return;
        }
        self.interrupt();
        self.dirty = true;
        cx.emit(Signal::Camera);
        cx.notify();
    }
}

fn picture(dest: Slot, image: Arc<RenderImage>, opacity: f32) -> gpui_kit::Img {
    img(image)
        .absolute()
        .left(px(dest.x))
        .top(px(dest.y))
        .w(px(dest.width))
        .h(px(dest.height))
        .opacity(opacity)
        .object_fit(ObjectFit::Fill)
}

impl Render for Stage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tick(window, cx);
        if self.failed && self.frame.is_some() {
            self.clear(window, cx);
            self.clear_blur(window, cx);
        }

        self.defocus(window, cx);
        let slot = self.slot();
        let mut layer = div().absolute().inset_0().overflow_hidden();
        let fade = self.arrived.map_or(1., |time| {
            let duration = if self.bare { 0.52 } else { 0.34 };
            crate::motion::rise(time.elapsed().as_secs_f32() / duration)
        });
        let covered = self.cue.is_none() && fade >= 1.;
        if covered || self.failed {
            self.clear_ghost(window, cx);
        }

        if let Some(ghost) = &self.ghost {
            let rest = if self.cue.is_some() { 1. } else { 1. - fade };
            layer = layer.child(picture(ghost.slot, ghost.image.clone(), rest));
        }

        if self.cue.is_some() && !self.failed {
            return layer;
        }

        if self.bare && fade < 1. {
            window.request_animation_frame();
        }

        if (self.frame.is_none() || fade < 1.) && (!self.bare || self.failed) {
            let world = self.placement.world;
            let night = self.placement.night >= 0.5;
            let art = div()
                .relative()
                .size_full()
                .child(if matches!(world, World::Island { .. }) {
                    crate::thumbnail::Thumbnail {
                        card_shadow: false,
                        id: "stage-poster".into(),
                        world,
                        night,
                        scale: 0.88,
                        shift: 0.,
                    }
                    .into_any_element()
                } else {
                    let height = slot.height.min(slot.width * 15. / 16.) * 0.96;
                    let width = height * 16. / 15.;
                    img(still(world, night, false))
                        .absolute()
                        .left(px((slot.width - width) * 0.5))
                        .top(px((slot.height - height) * 0.5))
                        .w(px(width))
                        .h(px(height))
                        .object_fit(ObjectFit::Fill)
                        .into_any_element()
                })
                .absolute()
                .left(px(slot.x))
                .top(px(slot.y))
                .w(px(slot.width))
                .h(px(slot.height))
                .opacity(1. - fade * fade * f32::from(self.frame.is_some()));
            layer = layer.child(art);
            if self.frame.is_some() {
                window.request_animation_frame();
            }
        }
        if let Some(frame) = &self.frame {
            if frame.live.is_empty() || self.blurred.is_some() {
                let image = self.blurred.as_ref().unwrap_or(&frame.image);
                layer = layer.child(picture(frame.slot, image.clone(), fade));
            } else {
                let dest = frame.slot;
                let region = |r: Slot| Slot {
                    x: dest.x + r.x * dest.width,
                    y: dest.y + r.y * dest.height,
                    width: r.width * dest.width,
                    height: r.height * dest.height,
                };

                // Clip the backing image to panel interiors. Drawing it under
                // live transparent pixels would leave trails in the sky.
                for rect in &frame.hidden {
                    let r = region(*rect);
                    let local = Slot {
                        x: dest.x - r.x,
                        y: dest.y - r.y,
                        ..dest
                    };
                    layer = layer.child(
                        div()
                            .absolute()
                            .overflow_hidden()
                            .left(px(r.x))
                            .top(px(r.y))
                            .w(px(r.width))
                            .h(px(r.height))
                            .child(picture(local, frame.image.clone(), fade)),
                    );
                }
                for (rect, image) in &frame.live {
                    layer = layer.child(picture(region(*rect), image.clone(), fade));
                }
            }
        }

        if self.failed || self.placement.paused {
            return layer;
        }
        if self.rig.shot == Shot::Panorama
            && let (Some(shot), Some(frame)) = (self.hot, &self.frame)
            && let Some([x, y]) = frame.projection.anchor(shot)
        {
            use bamboo_design::{
                design_system::{Continuous as _, Curve, palette},
                i18n::text,
            };
            let tone = palette(cx);
            let label = match shot {
                Shot::Fox => text("近看小狐"),
                Shot::Pond => text("近看野鸭"),
                Shot::Cabin => text("走近山顶"),
                Shot::Panorama => "",
            };
            let label = if let Some(names) = frame.projection.names
                && shot != Shot::Panorama
            {
                text(names[shot as usize - 1])
            } else {
                label
            };
            let width = if label.is_ascii() { 124. } else { 76. };
            let appear = match self.hot_at {
                Some(at) if !cx.reduce_motion() => {
                    let t = (at.elapsed().as_secs_f32() / 0.18).min(1.);
                    if t < 1. {
                        window.request_animation_frame();
                    }
                    crate::motion::rise(t)
                }
                _ => 1.,
            };

            layer = layer.child(
                div()
                    .absolute()
                    .left(px(
                        slot.x + (x - width * 0.5).clamp(0., (slot.width - width).max(0.))
                    ))
                    .top(px(slot.y + (y - 51.).max(0.) + (1. - appear) * 6.))
                    .w(px(width))
                    .text_center()
                    .py(px(5.))
                    .line_height(px(17.))
                    .text_size(px(12.))
                    .opacity(appear)
                    .bg(tone.text)
                    .g2(Curve::Chip)
                    .text_color(tone.canvas)
                    .shadow_md()
                    .child(label),
            );
        }

        let stage = cx.weak_entity();
        let surface = div()
            .id("home-terrain")
            .absolute()
            .left(px(slot.x))
            .top(px(slot.y))
            .w(px(slot.width))
            .h(px(slot.height))
            .cursor(gpui_kit::CursorStyle::OpenHand)
            .when(self.hot.is_some(), |el| el.cursor_pointer())
            .when(self.drag.is_some(), |el| {
                el.cursor(gpui_kit::CursorStyle::ClosedHand)
            })
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, cx| {
                        let _ = stage.update(cx, |this, _| this.bounds = bounds);
                        let touch = stage.clone();
                        let mouse_hit = hitbox.clone();
                        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                            if !phase.bubble() {
                                return;
                            }

                            let _ = touch.update(cx, |this, cx| {
                                if e.phase == TouchPhase::Started {
                                    if window.default_prevented() || !hitbox.is_hovered(window) {
                                        return;
                                    }
                                    this.begin(e.start_position, false, cx);
                                }
                                if this.drag.is_none() {
                                    return;
                                }
                                window.prevent_default();
                                cx.stop_propagation();
                                if e.phase != TouchPhase::Cancelled {
                                    this.drag_to(e.position, cx);
                                }
                                match e.phase {
                                    TouchPhase::Ended => this.end(Some(e.position), cx),
                                    TouchPhase::Cancelled => this.end(None, cx),
                                    _ => {}
                                }
                            });
                        });

                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if !phase.capture() || !window.is_window_active() {
                                return;
                            }
                            let _ = stage.update(cx, |this, cx| {
                                if e.pressed_button.is_some() {
                                    this.drag_to(e.position, cx);
                                    return;
                                }

                                let hot = mouse_hit
                                    .is_hovered(window)
                                    .then(|| this.hit(e.position))
                                    .flatten();
                                if this.hot != hot {
                                    this.hot = hot;
                                    this.interrupt();
                                    this.dirty = true;
                                    this.hot_at = hot.map(|_| Instant::now());
                                    cx.notify();
                                }
                                if !cx.reduce_motion() && !this.placement.full {
                                    let size = window.viewport_size();
                                    this.rig.look([
                                        e.position.x / size.width - 0.5,
                                        e.position.y / size.height - 0.5,
                                    ]);
                                }
                            });
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_scroll(cx.listener(|this, e: &gpui_kit::ScrollEvent, _, cx| {
                if e.source == ScrollSource::Pointer {
                    let d = f32::from(e.delta.pixel_delta(px(42.)).y);
                    this.zoom(
                        e.position,
                        (d.clamp(-180., 180.) * 0.00236).exp(),
                        false,
                        cx,
                    );
                    cx.stop_propagation();
                }
            }))
            .on_pinch(cx.listener(|this, e: &gpui_kit::PinchEvent, _, cx| {
                match e.phase {
                    TouchPhase::Started => {
                        this.drag = None;
                        this.hot = None;
                        this.rig.stop();
                        if !this.placement.full {
                            cx.emit(Signal::Expand);
                        }
                        this.pinch = Some(e.position);
                        cx.notify();
                    }
                    TouchPhase::Moved => {
                        this.zoom(e.position, 1. + e.delta, true, cx);
                        this.pinch = Some(e.position);
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => this.pinch = None,
                }
                cx.stop_propagation();
            }));

        let mut surface = surface;
        for button in [MouseButton::Left, MouseButton::Right] {
            surface = surface
                .on_mouse_down(
                    button,
                    cx.listener(move |this, e: &gpui_kit::MouseDownEvent, _, cx| {
                        let pan = this.placement.full
                            && (button == MouseButton::Right || e.modifiers.shift);
                        this.begin(e.position, pan, cx);
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(|this, e: &gpui_kit::MouseUpEvent, _, cx| {
                        this.end(Some(e.position), cx);
                    }),
                )
                .on_mouse_up_out(button, cx.listener(|this, _, _, cx| this.end(None, cx)));
        }

        layer.child(surface)
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn panorama_fits_short_home_without_shrinking_tall_home() {
        assert!(
            panorama_fit(Slot {
                width: 616.,
                height: 350.,
                ..Default::default()
            }) < 0.5
        );
        assert_eq!(
            panorama_fit(Slot {
                width: 616.,
                height: 540.,
                ..Default::default()
            }),
            1.
        );
        let short = Slot {
            width: 616.,
            height: 350.,
            ..Default::default()
        };
        let fit = panorama_fit(short);
        let anchor = panorama_anchor([0.24, 0.], short);
        assert!((anchor[0] - 0.24 / fit).abs() < 1e-6);
        assert!((anchor[1] - (1. - fit) * 0.12 / fit).abs() < 1e-6);
    }
}

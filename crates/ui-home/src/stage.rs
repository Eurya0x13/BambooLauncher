use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use crate::{
    motion::{Reveal, Rig, Slot},
    terrain::{Projection, Renderer, Request, Shot, World},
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

struct Frame {
    image: Arc<RenderImage>,
    projection: Projection,
    slot: Slot,
}

type Output = anyhow::Result<(Arc<RenderImage>, Projection)>;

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
                    let result = renderer.render(request).map(|(pixels, projection)| {
                        let rgba = image::RgbaImage::from_raw(width, height, pixels)
                            .expect("terrain buffer dimensions");
                        let image = RenderImage::new(vec![image::Frame::new(rgba)]);
                        (Arc::new(image), projection)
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
    last: Option<Instant>,
    clock: f32,
    intro: f32,
    transition: Reveal,
    rig: Rig,
    bounds: Bounds<Pixels>,
    drag: Option<Drag>,
    pinch: Option<Point<Pixels>>,
    hot: Option<Shot>,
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
            blur: None,
            blurred: None,
            arrived: None,
            frame: None,
            ghost: None,
            pending: false,
            visible: false,
            failed: false,
            dirty: true,
            last: None,
            clock: 0.,
            intro: 1.,
            transition: Reveal::default(),
            rig: Rig::default(),
            bounds: Default::default(),
            drag: None,
            pinch: None,
            hot: None,
            cue: None,
            bare: false,
        }
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        self.pinch = None;
        self.last = None;
        self.dirty = true;
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(old) = self.frame.take() {
            cx.drop_image(old.image, Some(window));
        }
    }

    fn clear_ghost(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(old) = self.ghost.take() {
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
        self.last = None;
        self.drag = None;
        self.hot = None;
        self.cue = None;
        self.bare = false;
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
        self.dirty = true;
        cx.notify();
    }

    pub fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::Spin => self.rig.spin = !self.rig.spin,
            Command::Freeze => self.rig.frozen = !self.rig.frozen,
            Command::View(shot) => {
                let view = self
                    .frame
                    .as_ref()
                    .filter(|f| f.projection.world == self.placement.world)
                    .and_then(|f| f.projection.views)
                    .map(|v| v[shot as usize]);
                self.rig.view_with(shot, view);
                self.hot = None;
            }
            Command::Zoom(factor) => {
                self.rig
                    .magnify(self.rig.zoom() * factor, [0.; 2], [0.; 2], false);
            }
            Command::Scale(level) => self.rig.magnify(level, [0.; 2], [0.; 2], true),
        }
        self.dirty = true;
        cx.emit(Signal::Changed);
        cx.notify();
    }

    fn error(&mut self, message: impl std::fmt::Display, cx: &mut Context<Self>) {
        log::warn!("Using static home landscape: {message}");
        self.failed = true;
        self.worker = None;
        cx.emit(Signal::Changed);
        cx.notify();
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
        if !self.dirty && (reduced || self.rig.frozen && !moving) {
            return;
        }
        if self.worker.is_none() {
            match Worker::start() {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => return self.error(error, cx),
            }
        }
        let now = Instant::now();
        let dt = now
            .duration_since(self.last.replace(now).unwrap_or(now))
            .as_secs_f32()
            .min(0.066);
        let step = if reduced { 2. } else { dt };
        if !self.rig.frozen && !reduced {
            self.clock += dt;
        }
        self.intro = (self.intro + step / 0.76).min(1.);

        let (slot, gain, offset) = self.transition.advance(step, layout.home, layout.wide);
        let camera = self.rig.advance(
            step,
            self.clock,
            layout.full,
            reduced,
            self.drag.is_some() || self.pinch.is_some(),
        );
        let size = slot.buffer(window.scale_factor());
        let request = Request {
            size,
            logical: [slot.width, slot.height],
            world: layout.world,
            camera,
            time: self.clock,
            night: layout.night,
            enter: bamboo_design::design_system::spring_phase(self.intro),
            gain,
            offset,
        };
        let worker = self.worker.as_ref().unwrap();
        if worker.requests.try_send(request).is_err() {
            return self.error("worker stopped", cx);
        }
        self.pending = true;
        self.dirty = false;
        let frames = worker.frames.clone();
        // Capping at 32ms after the result is ready can miss the second 60Hz
        // refresh. Leave time for GPUI to prepare the frame ahead of vblank.
        let period = if moving || self.drag.is_some() || self.pinch.is_some() {
            0
        } else if cfg!(target_os = "android") {
            29
        } else {
            26
        };
        cx.spawn_in(window, async move |stage, cx| {
            let result = frames.recv().await;
            let wait = Duration::from_millis(period).saturating_sub(now.elapsed());
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }

            let _ = stage.update_in(cx, |stage, window, cx| {
                if stage
                    .worker
                    .as_ref()
                    .is_none_or(|w| !w.frames.same_channel(&frames))
                {
                    return;
                }
                stage.pending = false;
                if let Ok(Ok((image, projection))) = &result
                    && projection.world != stage.placement.world
                {
                    let _ = window.drop_image(image.clone());
                    stage.dirty = true;
                    cx.notify();
                    return;
                }
                if !stage.visible || stage.placement.paused && stage.frame.is_some() {
                    return;
                }

                match result {
                    Ok(Ok((image, projection))) => {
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
                        stage.clear(window, cx);
                        stage.frame = Some(Frame {
                            image,
                            projection,
                            slot,
                        });
                        if switched {
                            cx.emit(Signal::Changed);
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
        self.drag = Some(Drag {
            shot,
            start: position,
            last: position,
            stamp: Instant::now(),
            pan,
            moved: false,
        });
        cx.emit(Signal::Changed);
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
        self.rig.drag(
            delta.x.into(),
            delta.y.into(),
            drag.pan,
            slot,
            drag.stamp.elapsed().as_secs_f32(),
        );
        drag.last = p;
        drag.stamp = Instant::now();
        self.dirty = true;
        self.hot = None;
        cx.notify();
    }

    fn hit(&self, p: Point<Pixels>) -> Option<Shot> {
        if self.transition.moving() || self.rig.shot != Shot::Panorama || self.intro < 0.7 {
            return None;
        }
        let projection = &self.frame.as_ref()?.projection;
        if projection.world != self.placement.world {
            return None;
        }
        projection.hit(self.local(p))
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
        if !drag.pan
            && !drag.moved
            && p.is_some()
            && let Some(shot) = drag.shot
        {
            if !self.placement.full {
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

        self.drag = None;
        self.rig.stop();
        self.rig
            .magnify(self.rig.zoom() * scale, anchor, shift, direct);
        self.dirty = true;
        cx.emit(Signal::Changed);
        cx.notify();
    }
}

fn picture(frame: &Frame, image: Arc<RenderImage>, opacity: f32) -> gpui_kit::Img {
    let dest = frame.slot;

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
            layer = layer.child(picture(ghost, ghost.image.clone(), rest));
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
                        scale: 1.,
                        shift: 0.,
                    }
                    .into_any_element()
                } else {
                    img(still(world, night, false))
                        .size_full()
                        .object_fit(ObjectFit::Contain)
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
            let image = self.blurred.as_ref().unwrap_or(&frame.image);
            layer = layer.child(picture(frame, image.clone(), fade));
        }

        if self.failed || self.placement.paused {
            return layer;
        }
        if let (Some(shot), Some(frame)) = (self.hot, &self.frame)
            && let Some([x, y]) = frame.projection.anchor(shot)
        {
            use bamboo_design::{design_system::palette, i18n::text};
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
            let width = if label.is_ascii() { 124. } else { 72. };

            layer = layer.child(
                div()
                    .absolute()
                    .left(px(
                        slot.x + (x - width * 0.5).clamp(0., (slot.width - width).max(0.))
                    ))
                    .top(px(slot.y + (y - 51.).max(0.)))
                    .w(px(width))
                    .text_center()
                    .py(px(5.))
                    .line_height(px(17.))
                    .text_size(px(12.))
                    .bg(tone.text)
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

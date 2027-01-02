mod input;
#[cfg(any(target_os = "android", test))]
pub mod island;
mod render;
#[cfg(test)]
mod tests;
mod tick;
mod worker;

use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use crate::{
    motion::{Reveal, Rig, Slot},
    terrain::{Shot, World},
};
use gpui_kit::{
    App, Bounds, Context, EventEmitter, Image, ImageFormat, Pixels, Point, RenderImage, Task,
    Window, px,
};

#[cfg(test)]
use tick::advance_intro;
#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
use worker::WorkerCommand;
use worker::{Frame, Worker};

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub slot: Slot,
    pub phase: f32,
    /// Interpolate between the fitted phone island and the regular camera.
    pub phone_fit: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub home: Slot,
    pub wide: Slot,
    pub full: bool,
    /// Current viewport-space framing during a page transition.
    pub flight: Option<Flight>,
    pub backdrop: bool,
    /// Keep gestures inside the left rail without opening a close-up or the full viewer.
    pub overview_only: bool,
    pub phone_home: bool,
    /// Frame the active island's actual porch and publish its projected contacts.
    pub gathering: bool,
    /// Lock the market camera to the resource controls projected over the stall.
    pub market: bool,
    pub panels: [Option<Slot>; 2],
    pub viewport: Option<[f32; 2]>,
    pub night: f32,
    pub world: World,
    pub paused: bool,
}

impl Placement {
    fn accepts_input(&self) -> bool {
        !self.paused && !self.gathering && !self.market && self.flight.is_none()
    }

    fn accepts_look(&self, rig: &Rig) -> bool {
        self.accepts_input() && !self.full && rig.can_look()
    }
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

fn pointer_look(position: Point<Pixels>, size: gpui_kit::Size<Pixels>) -> Option<[f32; 2]> {
    if size.width <= px(0.) || size.height <= px(0.) {
        return None;
    }

    Some([
        (position.x / size.width).clamp(0., 1.) - 0.5,
        (position.y / size.height).clamp(0., 1.) - 0.5,
    ])
}

fn scene_preset(shot: Shot, preset: Option<[f32; 3]>, compact: bool) -> Option<[f32; 3]> {
    if compact || shot == Shot::Panorama {
        return preset;
    }

    let camera = shot.camera();
    let [yaw, tilt, zoom] = preset.unwrap_or([camera.yaw, camera.tilt, camera.zoom]);
    Some([yaw, tilt, zoom * 0.78])
}

fn panorama_fit(slot: Slot, compact: bool) -> f32 {
    // Compact controls can overlap the landscape.
    if compact {
        ((slot.height / slot.width - 0.4) / 0.45).clamp(0.48, 1.)
    } else {
        1.
    }
}

fn wheel_scale(delta: f32) -> f32 {
    // Desktop wheel events can report several lines in one notch. Keep the first
    // zoom inside the panorama's headroom and preserve fine touchpad movement.
    let limit = 36.;
    (delta.clamp(-limit, limit) * 0.00236).exp()
}

fn panorama_anchor(anchor: [f32; 2], slot: Slot, compact: bool) -> [f32; 2] {
    let fit = panorama_fit(slot, compact);
    [anchor[0] / fit, (anchor[1] + (1. - fit) * 0.12) / fit]
}

enum PendingFrame {
    Current,
    Discard,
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
    /// Keeps the current large WgpuAtlas texture alive across frame swaps so
    /// GPUI reuses the existing GPU image instead of recreating it every tick.
    atlas_pin: Option<([i32; 2], Arc<RenderImage>)>,
    /// The previous landscape stays until the next one can cover it.
    ghost: Option<Frame>,
    pending: Option<PendingFrame>,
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
    #[cfg(target_os = "android")]
    tilt: island::Tilt,
    #[cfg(target_os = "android")]
    covered: bool,
    bounds: Bounds<Pixels>,
    drag: Option<Drag>,
    pinch: Option<Point<Pixels>>,
    hot: Option<Shot>,
    hot_at: Option<Instant>,
    poke: Option<(Shot, u32, Instant)>,
    poke_seq: u32,
    swirl_impulse: f32,
    cue: Option<Cue>,
    entry: Entry,
}

/// A fixed camera must never show the previous page or a panorama poster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Poster,
    Dissolve,
    Direct,
}

impl Entry {
    fn for_surface(previous: Placement, next: Placement, visible: bool, opening: bool) -> Self {
        if next.gathering || opening {
            Self::Dissolve
        } else if next.market || previous.market && visible {
            Self::Direct
        } else {
            Self::Poster
        }
    }
}

/// Island presets arrive with the first frame. Keep that frame off screen.
enum Cue {
    Wait(Shot),
    Aimed(Shot),
}

impl EventEmitter<Signal> for Stage {}

/// A single displayed frame, without the stage's worker, event handlers or animation clock.
pub struct ParkedScene {
    frame: Frame,
    elapsed: Option<Duration>,
    alpha: f32,
}

impl ParkedScene {
    pub fn portrait(&self) -> Option<(crate::terrain::lodge::Portrait, f32)> {
        Some((self.frame.projection.portrait?, self.alpha))
    }

    pub fn release(mut self, window: &mut Window, cx: &mut App) {
        self.frame.clear_live(window, cx);
        self.frame.image.drop_from(window, cx);
    }
}

pub fn purge_heap() {
    worker::purge_heap();
}

impl Stage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_release_in(window, |stage, window, cx| {
            stage.shutdown();
            stage.clear(window, cx);
            stage.clear_pin(window, cx);
            stage.clear_ghost(window, cx);
            stage.clear_blur(window, cx);
        })
        .detach();
        cx.on_app_quit(|stage, _| {
            stage.shutdown();
            async {}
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
            atlas_pin: None,
            ghost: None,
            pending: None,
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
            #[cfg(target_os = "android")]
            tilt: island::Tilt::default(),
            #[cfg(target_os = "android")]
            covered: false,
            bounds: Default::default(),
            drag: None,
            pinch: None,
            hot: None,
            hot_at: None,
            poke: None,
            poke_seq: 0,
            swirl_impulse: 0.,
            cue: None,
            entry: Entry::Poster,
        }
    }

    fn interrupt(&mut self) {
        if self.cooldown.take().is_some() {
            self.last = Some(Instant::now());
        }
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }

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
            old.image.drop_from(window, cx);
        }
    }

    fn clear_ghost(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(mut old) = self.ghost.take() {
            old.clear_live(window, cx);
            old.image.drop_from(window, cx);
        }
    }

    fn clear_blur(&mut self, window: &mut Window, cx: &mut App) {
        self.blur = None;
        if let Some(old) = self.blurred.take() {
            cx.drop_image(old, Some(window));
        }
    }

    fn clear_pin(&mut self, window: &mut Window, cx: &mut App) {
        if let Some((_, pin)) = self.atlas_pin.take() {
            cx.drop_image(pin, Some(window));
        }
    }

    fn pin_for(
        &mut self,
        size: gpui_kit::Size<gpui_kit::DevicePixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        let key = [size.width.0, size.height.0];
        if key[0] >= 1024 && key[1] >= 1024 {
            self.clear_pin(window, cx);
            return None;
        }
        if self.atlas_pin.as_ref().is_some_and(|(k, _)| *k == key) {
            return self.atlas_pin.as_ref().map(|(_, pin)| pin.clone());
        }
        self.clear_pin(window, cx);
        let pixel = image::RgbaImage::from_raw(1, 1, vec![0; 4]).expect("1x1 pin");
        let pin = Arc::new(RenderImage::new(vec![image::Frame::new(pixel)]));
        self.atlas_pin = Some((key, pin.clone()));
        Some(pin)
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
        let size = frame.slot;
        let w = (size.width / 3.).clamp(1., 420.) as u32;
        let h = (size.height / 3.).clamp(1., 320.) as u32;

        #[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
        if let Some((_, surface)) = &frame.image.gpu {
            let Some(worker) = &self.worker else { return };
            let requests = worker.requests.clone();
            let surface = Arc::clone(surface);
            self.blur = Some(cx.spawn(async move |stage, cx| {
                let (reply_tx, reply_rx) = async_channel::bounded(1);
                if requests
                    .send(WorkerCommand::Blur {
                        surface,
                        width: w,
                        height: h,
                        reply: reply_tx,
                    })
                    .await
                    .is_err()
                {
                    return;
                }
                let result = reply_rx.recv().await.ok().flatten();
                let _ = stage.update(cx, |stage, cx| {
                    stage.blurred = result;
                    cx.notify();
                });
            }));
            return;
        }

        let source = frame.image.image.clone();
        let work = cx.background_executor().spawn(async move {
            let pixels = source.as_bytes(0)?;
            let bounds = source.size(0);
            let width = bounds.width.0 as u32;
            let height = bounds.height.0 as u32;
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

    /// Transfer a local camera to the outgoing page before placing the next camera.
    pub fn park(&mut self) -> Option<ParkedScene> {
        if !self.visible || !(self.placement.gathering || self.placement.market) {
            return None;
        }
        Some(ParkedScene {
            alpha: self.arrival(),
            elapsed: self.arrived.map(|at| at.elapsed()),
            frame: self.frame.take()?,
        })
    }

    /// A quick reversal can reuse the still while the worker renders the next frame.
    pub fn resume(&mut self, still: ParkedScene, window: &mut Window, cx: &mut Context<Self>) {
        if self.frame.is_some()
            || still.frame.market != self.placement.market
            || still.frame.projection.world != self.placement.world
        {
            still.release(window, cx);
            return;
        }
        self.frame = Some(still.frame);
        self.arrived = still.elapsed.map(|age| Instant::now() - age);
        self.dirty = true;
        cx.notify();
    }

    /// Release shared GPU handles before GPUI tears down the native window.
    /// Unlike temporarily hiding the stage, final close has no idle grace period.
    pub fn shutdown(&mut self) {
        self.visible = false;
        self.retire = None;
        self.worker = None;
        self.pending = None;
    }

    pub fn trim_memory(&self, cx: &App) {
        crate::thumbnail::clear();
        if let Some(worker) = &self.worker
            && worker.request_trim(true)
        {
            return;
        }

        cx.background_executor()
            .spawn(async { worker::purge_heap() })
            .detach();
    }

    pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        self.tilt.enable(false);
        // Drain the old reply even if the same world reopens before it arrives.
        if cfg!(target_os = "android") && self.pending.is_some() {
            self.pending = Some(PendingFrame::Discard);
        }

        self.visible = false;
        self.clear(window, cx);
        self.clear_pin(window, cx);
        self.clear_ghost(window, cx);
        self.clear_blur(window, cx);
        self.arrived = None;
        crate::thumbnail::clear();
        // Release attachments immediately, keeping the device warm for a quick return.
        if let Some(worker) = &self.worker {
            worker.request_trim(cfg!(any(
                windows,
                all(target_os = "linux", target_env = "gnu")
            )));
            self.retire = Some(cx.spawn(async move |stage, cx| {
                cx.background_executor().timer(Duration::from_secs(8)).await;
                let _ = stage.update(cx, |stage, _| {
                    if !stage.visible {
                        stage.worker = None;
                        stage.pending = None;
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
        self.pinch = None;
        self.hot = None;
        self.hot_at = None;
        self.poke = None;
        self.swirl_impulse = 0.;
        self.cue = None;
        self.entry = Entry::Poster;
        self.interactive_res = false;
    }

    /// Open directly on a subject. Call before placing a hidden scene or another world.
    pub fn open(&mut self, shot: Shot, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible {
            if self.cue.is_some() {
                // The first pass only discovered the preset. If navigation
                // interrupts it, keep showing the last frame the user saw.
                self.clear(window, cx);
            } else if let Some(frame) = self.frame.take() {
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
        self.entry = Entry::Dissolve;
    }

    pub fn available(&self) -> bool {
        !self.failed
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    /// The requested shot can still differ from the rig during both GPU passes.
    pub fn opening_shot(&self) -> Option<Shot> {
        match self.cue {
            Some(Cue::Wait(shot) | Cue::Aimed(shot)) => Some(shot),
            None => None,
        }
    }

    /// Generated islands publish their camera presets with the first frame.
    pub fn world(&self) -> World {
        self.placement.world
    }

    pub fn phone_fit(&self) -> f32 {
        let layout = self.placement;
        layout.flight.map_or_else(
            || f32::from(layout.phone_home && !layout.full),
            |flight| flight.phone_fit,
        )
    }

    pub fn ready(&self, world: World) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|frame| frame.projection.world == world)
    }

    fn arrival(&self) -> f32 {
        self.arrived.map_or(1., |time| {
            let duration = if self.entry != Entry::Poster {
                crate::motion::SCENE_DURATION.as_secs_f32()
            } else {
                0.34
            };
            let progress = time.elapsed().as_secs_f32() / duration;
            crate::motion::rise(progress)
        })
    }

    /// Hold the displayed seats until the next landscape is ready. In a dissolve,
    /// the figures follow the same movement as the surfaces below their feet.
    pub fn portrait(&self) -> Option<(crate::terrain::lodge::Portrait, f32)> {
        let mut next = self.frame.as_ref()?.projection.portrait?;
        let fade = self.arrival();
        if let Some(previous) = self.ghost.as_ref().and_then(|f| f.projection.portrait) {
            let blend = |a: f32, b: f32| a + (b - a) * fade;
            next.spacing = blend(previous.spacing, next.spacing);
            for (pose, old) in next.places.iter_mut().zip(previous.places) {
                *pose = std::array::from_fn(|i| blend(old[i], pose[i]));
            }
            return Some((next, 1.));
        }

        Some((next, fade))
    }

    pub fn shot_names(&self, world: World) -> Option<[&'static str; 3]> {
        let p = &self.frame.as_ref()?.projection;
        p.names.filter(|_| p.world == world)
    }

    pub fn rig(&self) -> &Rig {
        &self.rig
    }

    /// Use the displayed GPU frame, not a timer that can run ahead of a slow render.
    pub fn home_visibility(&self) -> f32 {
        if self.failed || self.placement.paused {
            return 1.;
        }
        if self.transition.compact {
            return 1.;
        }

        self.frame
            .as_ref()
            .map_or(1., |frame| frame.home_visibility)
    }

    pub fn place(&mut self, next: Placement, window: &mut Window, cx: &mut Context<Self>) {
        let compact = bamboo_design::design_system::tokens::compact_window(window);
        if next == self.placement && self.visible && compact == self.transition.compact {
            return;
        }

        let entering_gathering = next.gathering && (!self.visible || !self.placement.gathering);
        let market = next.market;
        let changing_market = self.placement.market != market;
        if entering_gathering || changing_market || market && !self.visible {
            // The shell owns cross-page transitions. Only changes inside the same
            // view can retain a frame for a dissolve.
            self.clear(window, cx);
            self.clear_ghost(window, cx);
            self.arrived = None;
            if market || next.gathering {
                self.cue = None;
            }
            self.entry = Entry::for_surface(self.placement, next, self.visible, self.cue.is_some());
            if entering_gathering {
                self.rig.arrive(Shot::Cabin, None);
            }
        }

        if changing_market || next.world != self.placement.world || next.paused {
            self.poke = None;
            self.swirl_impulse = 0.;
        }

        if !self.visible || next.gathering || market || changing_market {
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
        // All desktop scenes share window coordinates. Keep the last complete
        // frame until the new camera renders, even when the viewport clip changes.
        let changed_surface = changing_market
            || self.placement.gathering != next.gathering
            || self.placement.backdrop != next.backdrop
            || self.placement.overview_only != next.overview_only;
        if changed_surface || next.flight.is_some() {
            self.transition = Reveal::settled(next.full);
            if changed_surface {
                self.clear_blur(window, cx);
            }

            // A page flight removes the input surface, so a gesture may never send its end.
            self.drag = None;
            self.pinch = None;
            self.last_gesture = None;
            self.hot = None;
        } else {
            self.transition.change(next.full);
        }

        self.transition.compact = compact;
        self.rig.compact = compact;
        if next.overview_only && next.flight.is_none() {
            self.rig.constrain_overview(next.home, next.phone_home);
        }

        self.visible = true;
        #[cfg(target_os = "android")]
        if !next.accepts_look(&self.rig) {
            self.stop_tilt();
        }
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
                self.rig
                    .view_with(shot, scene_preset(shot, view, self.transition.compact));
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
        #[cfg(target_os = "android")]
        self.tilt.enable(false);
        self.failed = true;
        self.worker = None;
        cx.emit(Signal::Changed);
        cx.notify();
    }

    /// Only the keeper is interactive in the fixed market camera.
    pub fn pet_keeper(&mut self, cx: &mut Context<Self>) {
        if self.visible
            && self.placement.market
            && !self.placement.paused
            && self.ready(self.world())
        {
            self.pet(Shot::Fox, cx);
        }
    }

    fn pet(&mut self, shot: Shot, cx: &mut Context<Self>) {
        if self.rig.frozen || cx.reduce_motion() {
            return;
        }
        self.poke_seq = self.poke_seq.wrapping_add(1);
        self.poke = Some((shot, self.poke_seq, Instant::now()));
        self.interrupt();
        self.dirty = true;
        cx.notify();
    }

    fn interacting(&self) -> bool {
        self.poke
            .is_some_and(|(_, _, at)| at.elapsed() < Duration::from_millis(2200))
    }

    fn accepts_look(&self, window: &Window, cx: &App) -> bool {
        self.visible
            && !self.failed
            && self.placement.accepts_look(&self.rig)
            && !cx.reduce_motion()
            && window.is_visible()
            && window.is_window_active()
    }

    #[cfg(target_os = "android")]
    pub fn set_covered(&mut self, covered: bool, cx: &mut Context<Self>) {
        if self.covered == covered {
            return;
        }

        self.covered = covered;
        if covered {
            self.stop_tilt();
        }
        self.wake(cx);
    }

    #[cfg(target_os = "android")]
    fn sync_tilt(&mut self, window: &Window, cx: &App) {
        let input = island::Input {
            accepts_look: self.accepts_look(window, cx),
            settled: self.ready(self.placement.world)
                && self.cue.is_none()
                && self.intro >= 1.
                && self.arrival() >= 1.
                && !self.transition.moving(),
            covered: self.covered || gpui_kit::base::GlobalState::is_in_deferred_context(cx),
            manipulating: self.drag.is_some() || self.pinch.is_some(),
        };
        if input.allowed() {
            self.tilt.enable(true);
        } else {
            self.stop_tilt();
        }
    }

    #[cfg(target_os = "android")]
    fn stop_tilt(&mut self) {
        if self.tilt.enabled() {
            self.tilt.enable(false);
            self.rig.clear_look();
            self.dirty = true;
        }
    }
}

//! The top bar's shared wordmark. A clip is sampled at the original 25 fps on both platforms.
mod clip;

use clip::{Clip, FRAMES, Source};
use gpui_kit::{
    App, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, RenderImage,
    RenderOnce, StatefulInteractiveElement as _, Styled as _, Task, Window, canvas, div, point, px,
    size,
};
use std::{
    hash::{BuildHasher, RandomState},
    sync::Arc,
    time::{Duration, Instant},
};

const STEP: Duration = Duration::from_millis(40);
// Just before the panda lifts its head from the letters.
const REST: usize = 108;
// Once the landing has finished, a pointer can interrupt the breathing loop.
const LANDED: usize = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Wave,
    Sleep,
    Walk,
    Snack,
    Butterfly,
    Water,
    Roll,
    Read,
    Tea,
    Snow,
    Spooky,
}

impl Action {
    const DAILY: [Self; 8] = [
        Self::Wave,
        Self::Walk,
        Self::Snack,
        Self::Butterfly,
        Self::Water,
        Self::Roll,
        Self::Read,
        Self::Tea,
    ];

    fn greeting(month: u32, day: u32) -> Self {
        match (month, day) {
            (10, 31) => Self::Spooky,
            (12, 25) => Self::Snow,
            _ => Self::Wave,
        }
    }

    fn another(self) -> Self {
        let pos = Self::DAILY.iter().position(|&a| a == self).unwrap_or(0);
        let count = Self::DAILY.len();
        let offset = RandomState::new().hash_one(pos) as usize % (count - 1);
        Self::DAILY[(pos + 1 + offset) % count]
    }
}

#[derive(Clone, Copy)]
struct Pose {
    action: Action,
    index: usize,
    last: Action,
}

impl Pose {
    fn start(action: Action) -> Self {
        Self {
            action,
            index: 0,
            last: action,
        }
    }

    fn resting(self) -> bool {
        match self.action {
            Action::Sleep => self.index == REST,
            Action::Snow | Action::Spooky => self.index == FRAMES - 1,
            _ => false,
        }
    }

    fn advance(self, waking: bool, lateness: Duration) -> (Self, Duration) {
        // A slow renderer may miss a deadline. Sample the authored time without ever
        // skipping a resting pose or jumping through an entire action after suspension.
        let mut next = self.next();
        if waking && self.action == Action::Sleep && (LANDED..=REST).contains(&self.index) {
            next.index = REST + 1;
        }

        let mut elapsed = Duration::ZERO;
        while elapsed + STEP <= lateness && !next.resting() && next.index != 0 {
            next = next.next();
            elapsed += STEP;
        }
        (next, elapsed)
    }

    fn next(self) -> Self {
        if self.index + 1 < FRAMES {
            return Self {
                index: self.index + 1,
                ..self
            };
        }

        match self.action {
            Action::Snow | Action::Spooky => Self::start(self.action),
            Action::Sleep => Self::start(self.last.another()),
            _ => Self {
                action: Action::Sleep,
                index: 0,
                last: self.action,
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Style {
    width: u32,
    greeting: Action,
    night: bool,
    mark: bool,
    reduced: bool,
}

impl Style {
    fn animated(self) -> bool {
        !self.mark && !self.reduced
    }

    fn source(self, action: Action) -> Source {
        Source {
            action,
            night: self.night,
            mark: self.mark,
        }
    }
}

struct Player {
    style: Style,
    pose: Pose,
    clip: Arc<Clip>,
    image: Arc<RenderImage>,
    due: Instant,
    waking: bool,
    task: Option<Task<()>>,
}

impl Player {
    fn new(style: Style) -> Self {
        let pose = Pose::start(style.greeting);
        let source = style.source(pose.action);
        let clip = Arc::new(source.load());
        let image = clip.render(0, style.width, source.height(style.width));

        Self {
            style,
            pose,
            clip,
            image,
            due: Instant::now() + STEP,
            waking: false,
            task: None,
        }
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        let sleeping = self.pose.action == Action::Sleep && self.pose.index <= REST;
        if self.style.animated() && !self.waking && (sleeping || self.pose.resting()) {
            self.waking = true;
            self.task = None;
            self.due = Instant::now();
            cx.notify();
        }
    }

    // Prepare only the next image. The work stops when the element disappears or is hidden.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        if !self.style.animated() || self.task.is_some() {
            return;
        }

        let now = Instant::now();
        let late = now.saturating_duration_since(self.due);
        let (next, skipped) = self.pose.advance(self.waking, late);
        let due = self.due + skipped;
        let width = self.style.width;
        let source = self.style.source(next.action);
        let current = (next.action == self.pose.action).then(|| self.clip.clone());
        self.task = Some(cx.spawn(async move |player, cx| {
            let executor = cx.background_executor().clone();
            if due > Instant::now() + STEP {
                executor
                    .timer((due - STEP).saturating_duration_since(Instant::now()))
                    .await;
            }

            let (clip, image) = executor
                .spawn(async move {
                    let clip = current.unwrap_or_else(|| Arc::new(source.load()));
                    let image = clip.render(next.index, width, source.height(width));
                    (clip, image)
                })
                .await;
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                executor.timer(wait).await;
            }

            let _ = player.update(cx, |state, cx| {
                state.task = None;
                state.pose = next;
                state.clip = clip;
                state.waking &= next.action == Action::Sleep && next.index <= REST;
                state.due = if next.resting() && !state.waking {
                    let pause = 28 + RandomState::new().hash_one(next.index) % 32;
                    Instant::now() + Duration::from_secs(pause)
                } else {
                    due + STEP
                };
                let old = std::mem::replace(&mut state.image, image);
                cx.drop_image(old, None);
                cx.notify();
            });
        }));
    }
}

#[derive(IntoElement)]
pub struct Brand {
    pub width: f32,
    pub height: f32,
    pub night: bool,
    pub mark: bool,
    pub month: u32,
    pub day: u32,
}

impl RenderOnce for Brand {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = window.scale_factor();
        // The visible part of the original 632 × 148 canvas ends at row 124.
        let ratio = if self.mark { 1. } else { 632. / 126. };
        let art_width = self.width.min(self.height * ratio);
        let width = (art_width * scale).round().max(1.) as u32;
        let style = Style {
            width,
            greeting: Action::greeting(self.month, self.day),
            night: self.night,
            mark: self.mark,
            reduced: cx.reduce_motion(),
        };
        let player = window.use_keyed_state("bamboo-player", cx, |window, cx| {
            cx.on_release_in(window, |player: &mut Player, window, cx| {
                cx.drop_image(player.image.clone(), Some(window));
            })
            .detach();
            Player::new(style)
        });

        let image = player.update(cx, |state, cx| {
            if state.style != style {
                let old = std::mem::replace(state, Player::new(style));
                let _ = window.drop_image(old.image);
            }
            if window.is_visible() {
                state.schedule(cx);
            } else {
                state.task = None;
            }
            state.image.clone()
        });
        let height = style.source(style.greeting).height(width);
        let hover = player.clone();

        div()
            .id("bamboo-wordmark")
            .aria_label("Bamboo Launcher")
            .relative()
            .flex_none()
            .overflow_hidden()
            .w(px(self.width))
            .h(px(self.height))
            .on_hover(move |over, _, cx| {
                if *over {
                    hover.update(cx, Player::wake);
                }
            })
            .on_click(move |_, _, cx| player.update(cx, Player::wake))
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, _| {
                        // The wordmark has extra room above the type for the mascot and props.
                        let factor = art_width / 632.;
                        let offset = if self.mark {
                            (self.height - art_width) * 0.5
                        } else {
                            (self.height * 0.5 - 92. * factor).max(1. - 9. * factor)
                        };
                        let snap = |p: gpui_kit::Pixels| (p * scale).round() / scale;
                        let x = b.left() + px((self.width - art_width) * 0.5);
                        let origin = point(snap(x), snap(b.top() + px(offset)));
                        let size = size(px(width as f32 / scale), px(height as f32 / scale));
                        let bounds = Bounds::new(origin, size);
                        let _ =
                            window.paint_image(bounds, bounds, Default::default(), image, 0, false);
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panda_sleeps_then_finishes_its_exit_before_the_next_activity() {
        let mut pose = Pose::start(Action::Wave);
        for index in 0..FRAMES {
            assert_eq!(pose.index, index);
            assert_eq!(pose.action, Action::Wave);
            assert!(!pose.resting());
            pose = pose.next();
        }
        for index in 0..FRAMES {
            assert_eq!(pose.index, index);
            assert_eq!(pose.action, Action::Sleep);
            assert_eq!(pose.resting(), index == REST);
            pose = pose.next();
        }

        assert!(Action::DAILY.contains(&pose.action));
        assert_ne!(pose.action, Action::Wave);
        assert_eq!(pose.index, 0);
    }

    #[test]
    fn wake_during_breathing_uses_the_exit_and_late_frames_stop_at_rest() {
        let mut pose = Pose::start(Action::Sleep);
        pose.index = LANDED - 1;
        assert_eq!(pose.advance(true, Duration::ZERO).0.index, LANDED);
        for index in LANDED..=REST {
            pose.index = index;
            assert_eq!(pose.advance(true, Duration::ZERO).0.index, REST + 1);
        }

        pose.index = REST - 3;
        assert_eq!(pose.advance(false, STEP * 40).0.index, REST);
        let (late, skipped) = Pose::start(Action::Walk).advance(false, STEP * 3);
        assert_eq!((late.index, skipped), (4, STEP * 3));
    }

    #[test]
    fn a_mark_or_reduced_motion_never_starts_a_timer() {
        let normal = Style {
            night: false,
            mark: false,
            reduced: false,
            width: 240,
            greeting: Action::Wave,
        };
        assert!(normal.animated());
        assert!(
            !Style {
                reduced: true,
                ..normal
            }
            .animated()
        );
        assert!(
            !Style {
                mark: true,
                ..normal
            }
            .animated()
        );
    }

    #[test]
    fn festive_greetings_keep_their_props_at_rest() {
        assert_eq!(Action::greeting(12, 26), Action::Wave);
        for (month, day, action) in [(10, 31, Action::Spooky), (12, 25, Action::Snow)] {
            let mut pose = Pose::start(Action::greeting(month, day));
            for _ in 1..FRAMES {
                pose = pose.next();
            }
            assert!(pose.resting());
            assert_eq!(pose.next().action, action);
        }
    }
}

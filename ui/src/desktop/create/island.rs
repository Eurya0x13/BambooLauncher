//! The wizard assembles one landscape in place as each choice is made.
use super::*;
use crate::desktop::home::night;
use bamboo_ui_home::thumbnail::{
    assembly::{Layer, Pieces, prepare},
    fitted,
};
use gpui_kit::Pixels;
use gpui_kit::{App, Bounds, Div, RenderOnce, Task, canvas, point, size};
use std::time::Instant;

pub(super) fn artwork(world: World, step: Step, height: Pixels, cx: &App) -> Div {
    landscape(world, step, cx).h(height)
}

pub(super) fn landscape(world: World, step: Step, cx: &App) -> Div {
    div().relative().w_full().child(assembly(world, step, cx))
}

fn assembly(world: World, step: Step, cx: &App) -> impl IntoElement {
    Artwork {
        world,
        step,
        night: night(cx),
    }
}

#[derive(IntoElement)]
struct Artwork {
    world: World,
    step: Step,
    night: bool,
}

struct Assembly {
    key: (World, bool),
    task: Option<Task<()>>,
    pieces: Option<Pieces>,
    from: f32,
    to: f32,
    start: Instant,
}

impl Assembly {
    fn position(&self) -> f32 {
        // Each layer retains its own spring. Limit the total time on a jump
        // across multiple steps, and keep partial reversals proportional.
        let distance = self.to - self.from;
        let duration = (distance.abs() * 0.32).min(0.46);
        let elapsed = self.start.elapsed().as_secs_f32();
        if elapsed >= duration {
            self.to
        } else {
            self.from + distance * (elapsed / duration)
        }
    }

    fn clear(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(pieces) = self.pieces.take() {
            for piece in pieces.layers {
                cx.drop_image(piece.image, Some(window));
            }

            for image in pieces.stages {
                cx.drop_image(image, Some(window));
            }
        }
    }
}

impl RenderOnce for Artwork {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = (self.world, self.night);
        let goal = self.step as usize as f32 + 1.;
        let state = window.use_keyed_state("create-island", cx, |window, cx| {
            cx.on_release_in(window, |state: &mut Assembly, window, cx| {
                state.clear(window, cx)
            })
            .detach();

            Assembly {
                key,
                pieces: None,
                task: None,
                from: 0.,
                to: goal,
                start: Instant::now(),
            }
        });

        #[cfg(not(target_os = "android"))]
        let owner = window.current_view();
        state.update(cx, |state, cx| {
            if state.key != key || state.task.is_none() && state.pieces.is_none() {
                let changed_world = state.key.0 != key.0;
                if state.key != key {
                    state.from = if changed_world { goal - 1. } else { goal };
                    state.to = goal;
                }
                state.key = key;

                let work = cx
                    .background_executor()
                    .spawn(async move { prepare(key.0, key.1) });
                state.task = Some(cx.spawn_in(window, async move |state, cx| {
                    let pieces = work.await;
                    let _ = state.update_in(cx, |state, window, cx| {
                        if state.key == key {
                            state.clear(window, cx);
                            state.pieces = Some(pieces);
                            state.start = Instant::now();
                            state.task = None;
                            #[cfg(not(target_os = "android"))]
                            App::notify(cx, owner);
                            #[cfg(target_os = "android")]
                            window.refresh();
                        }
                    });
                }));
            }

            if state.to != goal || cx.reduce_motion() {
                state.from = if cx.reduce_motion() {
                    goal
                } else {
                    state.position()
                };
                state.to = goal;
                state.start = Instant::now();
            }
        });

        let state = state.read(cx);
        let art = div().absolute().inset_0();
        let Some(pieces) = &state.pieces else {
            return art;
        };
        if state.task.is_some() {
            return art.child(fitted(pieces.stages[goal as usize].clone()));
        }

        let position = state.position();
        if position != state.to {
            window.request_animation_frame();
        }

        let base = position.floor() as usize;
        let mut art = art.child(fitted(pieces.stages[base].clone()));
        if position.fract() == 0. {
            return art;
        }

        for layer in &pieces.layers {
            if layer.phase as usize != base {
                continue;
            }

            let t = ((position - layer.phase) / 0.62).clamp(0., 1.);
            if t > 0. {
                art = art.child(piece(layer, t));
            }
        }

        art
    }
}

fn piece(layer: &Layer, t: f32) -> Div {
    let image = layer.image.clone();
    let [x, y, w, h] = layer.bounds;
    let drop = (1. - crate::design_system::spring_phase(t)) * 0.12;

    div().absolute().inset_0().opacity((t * 4.).min(1.)).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let width = bounds.size.width.min(bounds.size.height * (16. / 15.));
                let height = width * (15. / 16.);
                let origin = bounds.center() - point(width * 0.5, height * 0.5);
                let dest = Bounds::new(
                    origin + point(width * x, height * (y - drop)),
                    size(width * w, height * h),
                );
                let _ = window.paint_image(dest, dest, Default::default(), image, 0, false);
            },
        )
        .absolute()
        .inset_0(),
    )
}

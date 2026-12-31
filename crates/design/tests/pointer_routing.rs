//! Exercise the real Linux GPUI window, including its compatibility tap recognizer.
//! The headless backend performs layout and input dispatch without a display server.
#![cfg(target_os = "linux")]

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, HitboxBehavior, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, PlatformInput, PointerKind, PointerPass, QuitMode,
    Render, StatefulInteractiveElement as _, Styled as _, TouchEvent, TouchId, TouchPhase, Window,
    WindowOptions, canvas, div, platform, point, px,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Node {
    Panel,
    Button,
}

#[derive(Debug)]
struct Visit {
    node: Node,
    pass: PointerPass,
    phase: TouchPhase,
    id: TouchId,
    generation: usize,
    left: Pixels,
    inside: bool,
    expanded: bool,
    down: bool,
    moved: bool,
}

#[derive(Default)]
struct Trace {
    visits: RefCell<Vec<Visit>>,
    scroll: RefCell<Vec<(TouchPhase, f32)>>,
    generation: Cell<usize>,
    intercept: Cell<bool>,
    clicks: Cell<usize>,
}

struct Panel(Rc<Trace>);

fn sensor(node: Node, trace: Rc<Trace>) -> impl IntoElement {
    let generation = trace.generation.get();
    canvas(
        move |bounds, window, _| match node {
            Node::Panel => window.insert_hitbox(bounds, HitboxBehavior::Normal),
            Node::Button => window.insert_touch_observer(bounds),
        },
        move |_, hit, window, _| {
            if node == Node::Panel {
                let trace = trace.clone();
                window.on_mouse_event(move |event: &gpui_kit::ScrollEvent, pass, window, _| {
                    if pass.capture() {
                        let dy = f32::from(event.delta.pixel_delta(window.line_height()).y);
                        trace.scroll.borrow_mut().push((event.touch_phase, dy));
                    }
                });
            }
            window.on_pointer(&hit, move |event, pass, _, _| {
                assert_eq!(event.kind == PointerKind::Mouse, event.button.is_some());
                if trace.intercept.get() && pass == PointerPass::Initial && node == Node::Panel {
                    event.consume_down();
                }
                if node == Node::Button
                    && pass == PointerPass::Main
                    && event.phase == TouchPhase::Moved
                {
                    event.consume_move();
                }
                trace.visits.borrow_mut().push(Visit {
                    node,
                    pass,
                    phase: event.phase,
                    id: event.id,
                    generation,
                    left: event.bounds().left(),
                    inside: event.inside_bounds(),
                    expanded: event.has_expanded_target(),
                    down: event.down_consumed(),
                    moved: event.move_consumed(),
                });
            });
        },
    )
    .absolute()
    .inset_0()
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let trace = self.0.clone();
        let left = if trace.generation.get() == 0 {
            24.
        } else {
            72.
        };
        div()
            .id("panel")
            .relative()
            .size(px(128.))
            .occlude()
            .child(sensor(Node::Panel, trace.clone()))
            .child(
                div()
                    .id("action")
                    .absolute()
                    .left(px(left))
                    .top(px(24.))
                    .size(px(32.))
                    .touch_target_min(px(48.))
                    .child(sensor(Node::Button, trace.clone()))
                    .on_click(move |_, _, _| trace.clicks.set(trace.clicks.get() + 1)),
            )
    }
}

fn touch(window: &mut Window, cx: &mut App, id: u64, phase: TouchPhase, x: f32) {
    let event = TouchEvent {
        id: TouchId(id),
        phase,
        position: point(px(x), px(40.)),
        ..Default::default()
    };
    window.dispatch_event(PlatformInput::Touch(event), cx);
}

impl Trace {
    fn take(&self, id: u64, phase: TouchPhase) -> Vec<Visit> {
        use Node::*;
        use PointerPass::*;
        let visits = self.visits.take();
        let order: Vec<_> = visits.iter().map(|v| (v.node, v.pass)).collect();
        assert_eq!(
            order,
            [
                (Panel, Initial),
                (Button, Initial),
                (Button, Main),
                (Panel, Main),
                (Panel, Final),
                (Button, Final),
            ],
            "{visits:?}"
        );
        assert!(
            visits
                .iter()
                .all(|v| v.id == TouchId(id) && v.phase == phase)
        );
        visits
    }
}

fn consumed_mouse_drag(window: &mut Window, cx: &mut App, trace: &Trace) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    let position = point(px(40.), px(40.));
    let button = MouseButton::Left;
    let mouse_up = || {
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        })
    };
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(button),
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(mouse_up(), cx);
    assert_eq!(trace.clicks.get(), 0);
    window.dispatch_event(mouse_up(), cx);
    assert_eq!(
        trace.clicks.get(),
        0,
        "orphan release activated a consumed drag"
    );
    trace.visits.take();

    // A different button's up cannot complete a pending primary click.
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Right,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    assert_eq!(trace.clicks.get(), 0);
    window.dispatch_event(mouse_up(), cx);
    assert_eq!(trace.clicks.replace(0), 1);
    trace.visits.take();
}

fn pan_handoff(window: &mut Window, cx: &mut App, trace: &Trace) {
    use TouchPhase::*;
    // The fingers share only the panel. Its second finger moves less than slop
    // after takeover, so the exact delta distinguishes continuity from a new pan.
    for (terminal, continued) in [(Ended, true), (Cancelled, true), (Cancelled, false)] {
        let mut send = |id, phase, y| {
            let event = TouchEvent {
                id: TouchId(id),
                phase,
                position: point(px(6.), px(y)),
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::Touch(event), cx);
        };
        send(0, Started, 20.);
        send(0, Moved, 60.);
        send(1, Started, 90.);
        send(0, terminal, 60.);
        if continued {
            send(1, Moved, 94.);
            send(1, Cancelled, 94.);
            assert_eq!(
                trace.scroll.take(),
                [(Started, 40.), (Moved, 4.), (Cancelled, 0.)]
            );
        } else {
            // Android ACTION_CANCEL is expanded into one cancellation per pointer.
            send(1, Cancelled, 90.);
            assert_eq!(trace.scroll.take(), [(Started, 40.), (Cancelled, 0.)]);
        }
        assert_eq!(window.active_touch_count(), 0);
        assert_eq!(trace.clicks.get(), 0);
        trace.visits.take();
    }
}

fn exercise(window: &mut Window, cx: &mut App, trace: &Trace) {
    use TouchPhase::*;
    consumed_mouse_drag(window, cx, trace);
    pan_handoff(window, cx, trace);

    // Four pixels outside the chip, still inside its extended target and the panel.
    touch(window, cx, 1, Started, 20.);
    let start = trace.take(1, Started);
    assert!(start.iter().all(|v| v.inside && v.expanded));
    assert_eq!(start[1].left, px(24.));

    trace.generation.set(1);
    window.refresh();
    window.draw(cx).clear(cx);
    touch(window, cx, 1, Moved, 160.);
    let moved = trace.take(1, Moved);
    assert!(moved.iter().all(|v| v.generation == 0 && !v.inside));
    assert_eq!(moved[1].left, px(72.));
    assert!(moved.iter().all(|v| v.expanded));
    assert!(!moved[1].moved);
    assert!(moved[2..].iter().all(|v| v.down && v.moved));
    touch(window, cx, 1, Ended, 160.);
    assert!(trace.take(1, Ended).iter().all(|v| v.moved));
    assert_eq!(trace.clicks.get(), 0);

    // A real, unconsumed tap is the positive control for the legacy click path.
    touch(window, cx, 2, Started, 80.);
    let start = trace.take(2, Started);
    assert!(
        start
            .iter()
            .all(|v| v.generation == 1 && !v.down && !v.expanded)
    );
    touch(window, cx, 2, Ended, 80.);
    trace.take(2, Ended);
    assert_eq!(trace.clicks.get(), 1);

    trace.intercept.set(true);
    touch(window, cx, 3, Started, 80.);
    assert!(trace.take(3, Started).iter().all(|v| v.down && !v.moved));
    touch(window, cx, 3, Ended, 80.);
    trace.take(3, Ended);
    assert_eq!(trace.clicks.get(), 1);
    trace.intercept.set(false);

    // A consumed sub-slop move cannot turn back into a tap on release.
    touch(window, cx, 4, Started, 80.);
    trace.take(4, Started);
    touch(window, cx, 4, Moved, 81.);
    trace.take(4, Moved);
    touch(window, cx, 4, Ended, 80.);
    trace.take(4, Ended);
    assert_eq!(trace.clicks.get(), 1);

    touch(window, cx, 5, Started, 80.);
    trace.take(5, Started);
    touch(window, cx, 5, Cancelled, 80.);
    trace.take(5, Cancelled);
    touch(window, cx, 5, Ended, 80.);
    assert!(trace.visits.borrow().is_empty());
    assert_eq!(trace.clicks.get(), 1);

    // The headless platform has no activation notifications. Invoke the exact
    // cleanup used on focus loss with two independent contacts still bound.
    for id in [6, 7] {
        touch(window, cx, id, Started, 80.);
        trace.take(id, Started);
    }
    window.cancel_all_pointers(cx);
    let cancelled = trace.visits.take();
    for id in [6, 7] {
        let mut visits = cancelled.iter().filter(|v| v.id == TouchId(id));
        assert_eq!(visits.clone().count(), 6);
        assert!(visits.all(|v| v.phase == Cancelled));
        touch(window, cx, id, Ended, 80.);
    }
    window.cancel_all_pointers(cx);
    assert!(trace.visits.borrow().is_empty());
    assert_eq!(trace.clicks.get(), 1);
}

#[test]
fn bound_pointer_chain_survives_redraw_and_prevents_duplicate_taps() {
    let done = Rc::new(Cell::new(false));
    let complete = done.clone();
    platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            let trace = Rc::new(Trace::default());
            let root = trace.clone();
            let pending = cx.open_window(WindowOptions::default(), move |_, cx| {
                cx.new(|_| Panel(root))
            });
            cx.spawn(async move |cx| {
                let result = pending.await;
                // The platform loop must also terminate if an assertion fails.
                cx.update(|cx| cx.quit());
                let handle: AnyWindowHandle = result.unwrap().into();
                handle
                    .update(cx, |_, window, cx| exercise(window, cx, &trace))
                    .unwrap();
                complete.set(true);
            })
            .detach();
        });
    assert!(done.get());
}

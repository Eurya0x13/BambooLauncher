//! Multiple samples from an Android MOVE can arrive before the next paint.
#![cfg(target_os = "linux")]

use bamboo_design::design_system::elastic_scroll;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ListAlignment, ListState, ParentElement as _, PlatformInput, QuitMode, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, TouchEvent, TouchId, TouchPhase,
    UniformListScrollHandle, Window, WindowOptions, div, list, platform, point, px, uniform_list,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
struct Columns {
    grouped: ScrollHandle,
    uniform: UniformListScrollHandle,
    list: ListState,
    outer: ScrollHandle,
    inner: ScrollHandle,
}

impl Render for Columns {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rows = |id, scroll: &ScrollHandle| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .w(px(100.))
                .h(px(180.))
                .flex_none()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .children((0..70).map(|_| div().h(px(34.)).flex_none().w_full()))
        };
        let outer = div()
            .id("outer")
            .flex()
            .flex_col()
            .w(px(100.))
            .h(px(180.))
            .overflow_y_scroll()
            .track_scroll(&self.outer)
            .child(elastic_scroll(&self.inner, rows("inner", &self.inner)))
            .child(div().h(px(400.)).flex_none());
        div()
            .w(px(400.))
            .h(px(180.))
            .flex()
            .flex_row()
            .child(rows("grouped", &self.grouped))
            .child(
                uniform_list("uniform", 70, |range, _, _| {
                    range.map(|_| div().h(px(34.)).w_full()).collect()
                })
                .track_scroll(&self.uniform)
                .w(px(100.))
                .h(px(180.)),
            )
            .child(
                list(self.list.clone(), |_, _, _| {
                    div().h(px(34.)).w_full().into_any_element()
                })
                .w(px(100.))
                .h(px(180.)),
            )
            .child(elastic_scroll(&self.outer, outer))
    }
}

fn exercise(window: &mut Window, cx: &mut App, cols: &Columns) {
    use TouchPhase::*;
    cols.outer.set_offset(point(px(0.), px(-40.)));
    cols.inner.set_offset(point(px(0.), px(-10.)));
    cols.list
        .set_offset_from_scrollbar(point(px(0.), px(-200.)));
    window.refresh();
    window.draw(cx).clear(cx);
    let mut batch = |x, ys: &[f32]| {
        for (i, &y) in ys.iter().enumerate() {
            let event = TouchEvent {
                id: TouchId(1),
                phase: if i == 0 { Started } else { Moved },
                position: point(px(x), px(y)),
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::Touch(event), cx);
        }
        window.cancel_all_pointers(cx);
    };
    // Child consumes 10 of 25, parent receives 15, then child scrolls back by 6.
    batch(350., &[80., 105., 99.]);
    assert_eq!(cols.inner.offset().y, px(-6.));
    assert_eq!(cols.outer.offset().y, px(-25.));
    // Reverse in the middle of the list before another layout can update its anchor.
    batch(250., &[120., 110., 94., 70., 75., 80.]);
    for x in [50., 150.] {
        batch(x, &[120., 145., 160., 158., 154.]);
    }
    let offsets = || {
        [
            cols.grouped.offset().y,
            cols.uniform.0.borrow().base_handle.offset().y,
            cols.list.scroll_px_offset_for_scrollbar().y,
        ]
    };
    let expected = [px(-6.), px(-6.), px(-240.)];
    assert_eq!(offsets(), expected);
    window.refresh();
    window.draw(cx).clear(cx);
    assert_eq!(offsets(), expected);
}

#[test]
fn touch_reversals_preserve_scroll_distance_between_paints() {
    let done = Rc::new(Cell::new(false));
    let complete = done.clone();
    platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            let columns = Columns {
                grouped: ScrollHandle::new(),
                uniform: UniformListScrollHandle::new(),
                list: ListState::new(70, ListAlignment::Top, px(100.)).measure_all(),
                outer: ScrollHandle::new(),
                inner: ScrollHandle::new(),
            };
            let root = columns.clone();
            let pending = cx.open_window(WindowOptions::default(), move |_, cx| cx.new(|_| root));
            cx.spawn(async move |cx| {
                let result = pending.await;
                cx.update(|cx| cx.quit());
                let handle: AnyWindowHandle = result.unwrap().into();
                handle
                    .update(cx, |_, w, cx| exercise(w, cx, &columns))
                    .unwrap();
                complete.set(true);
            })
            .detach();
        });
    assert!(done.get());
}

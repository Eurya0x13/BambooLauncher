use super::gesture::{Gesture, Pager, Slots};
use super::{Tab, measure_tabs, render_tabs};
use crate::design_system::{Button, NavigationMarker, TabScroll};
use gpui_kit::{
    App, Div, IntoElement, ParentElement as _, ScrollHandle, SharedString, Styled as _, Window,
};
use std::{rc::Rc, time::Instant};

#[derive(Default)]
pub struct TabViewport {
    marker: NavigationMarker,
    scroll: Rc<TabScroll>,
    gesture: Rc<Gesture>,
}

impl TabViewport {
    pub fn handle(&self) -> &ScrollHandle {
        self.scroll.handle()
    }

    pub fn recenter(&self) {
        self.gesture.clear();
        self.scroll.recenter();
    }

    pub fn stop(&self) {
        self.scroll.stop();
    }

    pub fn render<T: Copy + Eq + 'static, const N: usize>(
        &self,
        id: &'static str,
        items: [(T, SharedString); N],
        selected: T,
        width: f32,
        window: &Window,
        cx: &App,
        select: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Div {
        let tabs = measure_tabs(items, width, window);
        self.measured(id, tabs, selected, width, 0., window, cx, select)
            .0
    }

    /// Only the content paired with this row accepts a horizontal page drag.
    pub fn pager<T: Copy + Eq + 'static, const N: usize>(
        &self,
        id: &'static str,
        items: [(T, SharedString); N],
        selected: T,
        width: f32,
        page: impl IntoElement,
        window: &Window,
        cx: &App,
        select: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> (Div, Div) {
        let tabs = measure_tabs(items, width, window);
        let (strip, pager) = self.measured(id, tabs, selected, width, 0., window, cx, select);
        let body = match pager {
            Some(pager) => pager.body(page),
            None => crate::column().size_full().child(page),
        };
        (strip, body)
    }

    /// A strip with no swipeable body still owns a drag on its labels.
    pub(super) fn measured<T: Copy + Eq + 'static, const N: usize>(
        &self,
        id: &'static str,
        tabs: [Tab<T>; N],
        selected: T,
        width: f32,
        gap: f32,
        window: &Window,
        cx: &App,
        select: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> (Div, Option<Rc<Pager<N>>>) {
        let scale = f32::from(window.rem_size()) / 16.;
        let values = tabs.each_ref().map(|tab| tab.value);
        let select = Rc::new(select);
        let click = select.clone();
        let bind = move |value, button: Button| {
            let click = click.clone();
            button.on_click(move |_, window, cx| click(&value, window, cx))
        };
        let Some(index) = values.iter().position(|value| *value == selected) else {
            self.recenter();
            let frame = self.marker.tab_row(None, N, window, cx);
            let strip = render_tabs(frame, id, tabs, selected, gap, false, cx, bind);
            return (strip, None);
        };
        let slots = Slots::spaced(
            tabs.each_ref().map(|t| t.width * scale),
            width * scale,
            gap * scale,
        );
        let (preview, manual) = self.gesture.preview(&slots, index, window);
        let frame = match preview {
            Some(position) => self.marker.dragged_tab(position),
            None => self.marker.tab_row(Some(index), N, window, cx),
        };
        let pan = self.scroll.follow_pager(
            slots.viewport,
            slots.extent,
            slots.center(frame.left),
            frame.left,
            manual,
            cx.reduce_motion(),
        );
        let (shift, moving) =
            self.gesture
                .slide(index, N, scale, Instant::now(), cx.reduce_motion());
        if moving || pan {
            window.request_animation_frame();
        }
        let pager = Rc::new(Pager {
            gesture: self.gesture.clone(),
            scroll: self.scroll.clone(),
            slots,
            scale,
            selected: index,
            position: frame.left,
            shift,
            select: Rc::new(move |i, window, cx| select(&values[i], window, cx)),
        });
        let dragging = preview.is_some() || manual;
        let strip = render_tabs(frame, id, tabs, selected, gap, dragging, cx, bind);
        (pager.strip(strip), Some(pager))
    }
}

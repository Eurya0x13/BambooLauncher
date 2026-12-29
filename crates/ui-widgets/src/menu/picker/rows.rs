//! Rows are indexed by command. A divider occupies space, never a focus or drag target.
use super::*;

#[derive(Clone, Default)]
pub(super) struct Sections {
    dividers: Rc<[usize]>,
    disabled: Rc<[usize]>,
}

pub(super) fn divider_height(scale: f32) -> f32 {
    f32::from(STROKE_DIVIDER + 2. * SPACE_S1 * scale)
}

impl Sections {
    pub(super) fn new(items: &[MenuItem]) -> Self {
        let mut dividers = Vec::new();
        let mut disabled = Vec::new();
        for (i, item) in items.iter().enumerate() {
            if i > 0 && item.divider() {
                dividers.push(i);
            }
            if !item.enabled() {
                disabled.push(i);
            }
        }
        Self {
            dividers: dividers.into(),
            disabled: disabled.into(),
        }
    }

    pub(super) fn gaps(&self) -> usize {
        self.dividers.len()
    }

    pub(super) fn enabled(&self, i: usize) -> bool {
        self.disabled.binary_search(&i).is_err()
    }

    pub(super) fn next(
        &self,
        count: usize,
        current: Option<usize>,
        selected: Option<usize>,
        key: &str,
    ) -> Option<usize> {
        if current.is_none() && matches!(key, "up" | "down") && selected.is_some() {
            return selected;
        }
        next_enabled(count, current, key, |i| self.enabled(i))
    }

    fn start(&self, index: usize, row: f32, gap: f32) -> f32 {
        row * index as f32 + gap * self.dividers.partition_point(|&i| i <= index) as f32
    }

    pub(super) fn top(&self, position: f32, count: usize, row: f32, gap: f32) -> f32 {
        let last = count.saturating_sub(1);
        let p = position.clamp(0., last as f32);
        let i = p as usize;
        let a = self.start(i, row, gap);
        let b = self.start((i + 1).min(last), row, gap);
        a + (b - a) * (p - i as f32)
    }

    pub(super) fn hit(&self, y: f32, count: usize, row: f32, gap: f32) -> Option<usize> {
        let mut local = y;
        for &i in self.dividers.iter() {
            if local < i as f32 * row {
                break;
            }
            local -= gap;
            if local < i as f32 * row {
                return None;
            }
        }
        let index = (local / row) as usize;
        (local >= 0. && index < count && self.enabled(index)).then_some(index)
    }
}

impl List {
    // This sensor paints after both list implementations. Consume notches
    // before native scrolling, leaving pixel gestures and drag selection alone.
    pub(super) fn listen_wheel(&self, state: Shared, hit: gpui_kit::Hitbox, window: &mut Window) {
        let scroll = self.scroll.0.borrow().base_handle.clone();
        let line = window.line_height();
        window.on_mouse_event(move |event: &gpui_kit::ScrollEvent, phase, window, cx| {
            if !phase.bubble() || !hit.should_handle_scroll(window) {
                return;
            }
            let mut session = state.borrow_mut();
            if session.pointer.is_none() && session.closing.is_none() {
                session.wheel.handle(&scroll, event, line, window, cx);
            }
        });
    }

    // Long, equally sized lists (notably game versions) remain virtualized.
    // Grouped lists keep each gap in the same scroll slot as the following row.
    pub(super) fn render(
        &self,
        render_row: impl Fn(usize, &Window, &App) -> Div + 'static,
        retiring: bool,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        if self.sections.gaps() == 0 {
            return uniform_list("picker-options", self.count, move |range, window, cx| {
                range.map(|i| render_row(i, window, cx)).collect()
            })
            .when(retiring, |body| body.overflow_hidden())
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element();
        }

        let inset = px((self.gap - f32::from(STROKE_DIVIDER)) * 0.5);
        let border = palette(cx).text.opacity(0.12);
        column()
            .id("picker-options")
            .gap_0()
            .size_full()
            .when_else(
                retiring,
                |el| el.overflow_hidden(),
                |el| el.overflow_y_scroll(),
            )
            .track_scroll(&self.scroll.0.borrow().base_handle)
            .children((0..self.count).map(|i| {
                column()
                    .gap_0()
                    .flex_none()
                    .when(self.sections.dividers.binary_search(&i).is_ok(), |entry| {
                        entry.child(
                            div()
                                .flex_none()
                                .h(STROKE_DIVIDER)
                                .my(inset)
                                .mx(ui_length(SPACE_S3))
                                .bg(border),
                        )
                    })
                    .child(render_row(i, window, cx))
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliding_over_a_divider_or_disabled_row_never_activates_a_neighbor() {
        let sections = Sections {
            dividers: Rc::from([2, 3]),
            disabled: Rc::from([1]),
        };
        for scale in [0.88, 1., 1.25, 1.5] {
            let row = logical::METRIC_MENU_ITEM_HEIGHT * scale;
            let gap = divider_height(scale);
            let top = |i| sections.top(i, 4, row, gap);
            let hit = |y| sections.hit(y, 4, row, gap);
            assert_eq!(hit(-1.), None);
            assert_eq!(hit(0.), Some(0));
            assert_eq!(hit(row), None);
            assert_eq!(hit(top(2.) - 1.), None);
            assert_eq!(hit(top(2.) + 0.01), Some(2));
            assert_eq!(hit(top(3.) - 1.), None);
            assert_eq!(hit(top(3.) + 1.), Some(3));
            assert_eq!(hit(top(3.) + row + 1.), None);
            assert!((top(1.5) - (row * 1.5 + gap * 0.5)).abs() < 0.001);
            assert_eq!(sections.next(4, Some(0), None, "down"), Some(2));
        }
    }
}

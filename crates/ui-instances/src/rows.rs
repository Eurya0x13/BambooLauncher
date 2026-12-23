use super::*;
use bamboo_design::design_system::tokens::*;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::{AnyElement, ListAlignment, ListOffset, ListState, Pixels, canvas, list};
use gpui_kit::{
    Div, InteractiveElement as _, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, div, px,
};

/// Size from the safe viewport. A partially populated last row keeps the same tracks.
#[derive(Clone, Copy)]
pub struct Shelf {
    pub padding: Pixels,
    pub gap: Pixels,
    pub top: Pixels,
    pub card: Pixels,
    pub columns: usize,
    pub scene: Pixels,
    pub inset: Pixels,
    pub short: bool,
    pub narrow: bool,
    pub scale: f32,
}

impl Shelf {
    pub fn new(width: Pixels, height: Pixels, scale: f32, compact: bool) -> Self {
        let short = compact || height <= px(580.);
        let narrow = width < px(700.) * scale;
        let padding = if !cfg!(target_os = "android") {
            px(desktop_gutter(f32::from(width) / scale))
        } else if narrow {
            px(12.)
        } else if short {
            (width * 0.033).clamp(px(16.), px(38.))
        } else if width <= px(1300.) {
            width * 0.04
        } else {
            (width * 0.06).min(px(104.))
        };
        let gap = if short {
            px(12.)
        } else {
            (width * 0.0135).clamp(px(14.), px(22.))
        };
        let body = (width - padding * (2. * scale)).max(px(1.));
        let min = px(if short { 228. } else { 277. }) * scale;
        let max = px(if short { 360. } else { 376. }) * scale;
        let count = ((body + gap) / (min + gap)).floor().max(1.);
        // Round only at paint time so fractional gaps do not accumulate at the right edge.
        let card = ((body + gap) / count - gap).min(max);
        let scene = if short {
            (height * 0.22).clamp(px(78.), px(120.))
        } else {
            (width * 0.115).min(height * 0.18).clamp(px(129.), px(175.))
        };
        let top = if short {
            px(10.)
        } else {
            (height * 0.03).clamp(px(18.), px(32.))
        };
        let inset = if short {
            px(12.)
        } else {
            (width * 0.0141).clamp(px(16.), px(22.))
        };

        Self {
            padding,
            gap,
            top,
            card,
            columns: count as usize,
            scene,
            inset,
            short,
            narrow,
            scale,
        }
    }

    pub fn indices(self, row: usize, len: usize) -> std::ops::Range<usize> {
        let first = row.saturating_mul(self.columns).min(len);
        first..first.saturating_add(self.columns).min(len)
    }

    pub fn row_height(self) -> Pixels {
        px(if self.short { 60. } else { 79. }) * self.scale
    }
}

pub struct Rows {
    pub scroll: ListState,
    // Keep the library index for O(1) lookup and verify identity after library updates.
    pub order: Vec<(usize, ItemId)>,
    pub height_hint: Pixels,
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            scroll: ListState::new(0, ListAlignment::Top, SPACE_S12),
            order: Vec::new(),
            height_hint: Pixels::ZERO,
        }
    }
}

impl Rows {
    pub fn reset_scroll(&self) {
        self.scroll.scroll_to(ListOffset::default());
    }

    pub fn sync(
        &mut self,
        visible: &[(usize, &Instance)],
        focus: &HashMap<ItemId, FocusHandle>,
        height: Pixels,
    ) -> bool {
        let order = visible.iter().map(|(index, item)| (*index, item.id));
        if self.height_hint == height && self.order.iter().copied().eq(order.clone()) {
            return false;
        }

        let top = self.scroll.logical_scroll_top();
        let anchor = self.order.get(top.item_ix).map(|&(_, id)| id);
        self.order.clear();
        self.order.extend(order);
        self.height_hint = height;
        self.scroll.splice_focusable(
            0..self.scroll.item_count(),
            self.order.iter().map(|(_, id)| focus.get(id).cloned()),
        );
        let restored = anchor
            .filter(|_| top != ListOffset::default())
            .and_then(|id| self.order.iter().position(|&(_, item)| item == id))
            .map(|item_ix| ListOffset { item_ix, ..top });
        self.scroll.scroll_to(restored.unwrap_or_default());
        true
    }

    pub fn render(
        &mut self,
        visible: &[(usize, &Instance)],
        focus: &HashMap<ItemId, FocusHandle>,
        height: Pixels,
        render: impl Fn(usize, &mut App) -> AnyElement + 'static,
    ) -> gpui_kit::Stateful<Div> {
        let changed = self.sync(visible, focus, height);
        let scroll = self.scroll.clone();
        let previous_width = scroll.viewport_bounds().size.width;
        let rows = list(self.scroll.clone(), move |index, _, cx| render(index, cx));

        div()
            .id("instance-list")
            .role(Role::List)
            .aria_label(tr!("实例列表"))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            // Keep focus outlines inside the clip and the scrollbar in the page gutter.
            .mx(-DESKTOP_MAIN_PADDING)
            .child(
                rows.flex_1()
                    .min_h_0()
                    .px(DESKTOP_MAIN_PADDING)
                    .pb(DESKTOP_MAIN_PADDING),
            )
            // GPUI 0.3.14 drops height hints on first layout and width changes.
            // Restore them after list prepaint, before the scrollbar reads its extent.
            .child(
                canvas(
                    move |_, _, _| {
                        if changed || scroll.viewport_bounds().size.width != previous_width {
                            scroll.with_uniform_item_height(height);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute(),
            )
            .child(Scrollbar::vertical(&self.scroll).id("instance-list-scrollbar"))
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/instance_rows.rs"]
mod tests;

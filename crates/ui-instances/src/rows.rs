use super::*;
use bamboo_design::design_system::tokens::*;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::{AnyElement, ListAlignment, ListOffset, ListState, Pixels, canvas, list};
use gpui_kit::{
    Div, InteractiveElement as _, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, div, px,
};

// Share the same column widths with the fixed header, including in multi-select.
#[derive(Clone, Copy)]
pub struct Columns {
    pub version: Pixels,
    pub loader: Pixels,
    pub status: Pixels,
}

impl Columns {
    pub fn for_width(width: Pixels) -> Self {
        Self {
            version: (width * 0.125).max(px(72.)).min(px(112.)),
            loader: (width * 0.14).max(px(80.)).min(px(112.)),
            status: (width * 0.15).max(px(88.)).min(px(144.)),
        }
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
        compact: bool,
        scale: f32,
        render: impl Fn(usize, &mut App) -> AnyElement + 'static,
    ) -> gpui_kit::Stateful<Div> {
        // Estimate one line of tags. GPUI replaces the hint with measured heights
        // as rows enter view, including wrapped names and groups.
        let height = (TEXT_BODY.line_height + TEXT_CAPTION.line_height + SPACE_S2) * scale
            + STROKE_CONTROL * 2.
            + STROKE_DIVIDER * 3.
            + if compact { Pixels::ZERO } else { SPACE_S3 };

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

//! Pages of islands sized from the page, so the pager never changes its own input.
use bamboo_design::design_system::tokens::*;
use bamboo_ui_widgets::staging::stage_top;

/// Islands without cards. Every length is in unscaled layout units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub padding: f32,
    pub width: f32,
    pub card: [f32; 2],
    pub gap: f32,
    pub columns: usize,
    pub size: usize,
    /// Height of the bar with the selected instance. Zero when the islands need its room.
    pub strip: f32,
    pub paged: bool,
    pub stacked_toolbar: bool,
}

struct Cells {
    width: f32,
    gap: f32,
    strip: f32,
    /// A page shorter than this gives the bar's height to the islands.
    strip_from: f32,
    top: f32,
    bottom: f32,
}

impl Cells {
    fn new(compact: bool) -> Self {
        if compact {
            Self {
                width: MEASURE_ISLAND_COMPACT_MIN,
                gap: logical::SPACE_S2,
                strip: logical::METRIC_LIBRARY_STRIP_COMPACT,
                strip_from: MEASURE_COMPACT_STRIP_PAGE,
                top: stage_top(compact),
                bottom: logical::SPACE_S2,
            }
        } else {
            Self {
                width: MEASURE_ISLAND_MIN,
                gap: logical::SPACE_S4,
                strip: logical::METRIC_LIBRARY_STRIP,
                strip_from: BREAKPOINT_COMPACT_HEIGHT,
                top: stage_top(compact),
                bottom: logical::SPACE_S5,
            }
        }
    }
}

impl Grid {
    pub const PAGER: f32 = logical::METRIC_LIBRARY_PAGER;

    pub fn gutter(width: f32, compact: bool) -> f32 {
        if compact {
            compact_gutter(width)
        } else {
            regular_gutter(width)
        }
    }

    pub fn strip_height(compact: bool) -> f32 {
        Cells::new(compact).strip
    }

    /// `width` and `height` are the page below its header. `strip` is false while a
    /// selection has no single instance to show. `dense` fits smaller islands.
    pub fn new(
        [width, height]: [f32; 2],
        compact: bool,
        dense: bool,
        strip: bool,
        total: usize,
    ) -> Self {
        Self::measure([width, height], compact, dense, strip, total, |_| false)
    }

    /// Reserve the actual tab strip height, plus the action line only when needed.
    pub fn measure(
        [width, height]: [f32; 2],
        compact: bool,
        dense: bool,
        strip: bool,
        total: usize,
        stack_touch: impl FnOnce(f32) -> bool,
    ) -> Self {
        let cells = Cells::new(compact);
        let density = if dense { 0.75 } else { 1. };
        let minimum = (cells.width * density).max(MEASURE_ISLAND_COMPACT_MIN);
        let padding = Self::gutter(width, compact);
        let body = (width - padding * 2.).max(1.);
        let gap = cells.gap * density;
        let stacked_toolbar = if compact {
            stack_touch(body)
        } else {
            body < BREAKPOINT_LIBRARY_TOOLBAR
        };
        let mut toolbar = f32::from(BUTTON_LARGE);
        if stacked_toolbar {
            let lines_gap = if compact { logical::SPACE_S2 } else { gap };
            toolbar += f32::from(TOOLBAR_FIELD_HEIGHT) + lines_gap;
        }

        let strip = if strip && height >= cells.strip_from {
            cells.strip
        } else {
            0.
        };
        // The compact setting affects spacing within the grid only.
        let [top, bottom, margin] = Self::frame(compact);
        let foot = if strip > 0. { strip + margin } else { 0. };
        let mut room = (height - top - toolbar - margin - foot - bottom).max(1.);

        // First determine whether the full results fit at readable sizes. The pager
        // must never make itself necessary by consuming the height of the last row.
        let columns_at = |width: f32| ((body + gap) / (width + gap)).floor().clamp(1., 9.) as usize;
        let span = |count: usize| ((body + gap) / count as f32 - gap).max(1.);
        let capacity = columns_at(minimum);
        let text = island_caption_height(compact);
        let caption = if compact {
            text
        } else {
            text.max(logical::METRIC_LIBRARY_CAPTION)
        };
        let least = if compact {
            caption + MEASURE_ISLAND_COMPACT_ART_MIN
        } else {
            // Preserve the desktop grid's row density and space for a wrapped name.
            (span(capacity) * Self::RATIO + caption) * 0.8
        };
        let lines = |room: f32| ((room + gap) / (least + gap)).floor().clamp(1., 4.) as usize;
        let paged = total > capacity * lines(room);
        if paged {
            room = (room - Self::PAGER).max(1.);
        }
        let rows = if compact && !paged {
            // A short set of search results can use the height of otherwise empty rows.
            total.div_ceil(capacity).max(1)
        } else {
            lines(room)
        };
        let budget = (room + gap) / rows as f32 - gap;

        // Match Card::gallery's artwork and side clearance to the actual row height.
        // A tall single row can spend its height on wider islands and longer names.
        let mut columns = capacity;
        if compact {
            let art = (budget - caption).max(0.) / Self::RATIO;
            let preferred = (art + logical::SPACE_S3) * density;
            columns = columns_at(preferred.clamp(minimum, MEASURE_ISLAND_MIN));
            if !paged {
                columns = columns.max(total.div_ceil(rows));
            }
        }
        let card = span(columns);
        let ideal = card * Self::RATIO + caption;
        // At extreme zoom the existing results scroller keeps a single row accessible.
        let row = budget
            .min(ideal * 1.1)
            .max(text + logical::CONTROL_TOUCH_MIN_TARGET);

        Self {
            padding,
            width: body,
            card: [card, row],
            gap,
            columns,
            size: columns * rows,
            strip,
            paged,
            stacked_toolbar,
        }
    }

    /// The island renders are 16 by 15.
    const RATIO: f32 = 15. / 16.;

    /// Space above the toolbar, below the page and between its parts.
    pub fn frame(compact: bool) -> [f32; 3] {
        let cells = Cells::new(compact);
        [cells.top, cells.bottom, cells.gap]
    }

    pub fn range(self, anchor: usize, total: usize) -> std::ops::Range<usize> {
        let start = anchor.min(total.saturating_sub(1)) / self.size * self.size;
        start..(start + self.size).min(total)
    }
}

/// Make a common instance name fit before truncating it. Keep it readable at body size.
pub fn fit_title(size: f32, available: f32, measured: f32) -> f32 {
    (size * available / measured.ceil().max(1.)).clamp(f32::from(TEXT_BODY.size), size)
}

/// Mod and world totals on cards and detail tabs stay short once they pass two digits.
pub struct CardCounts;

impl CardCounts {
    pub const LIMIT: &'static str = "99+";

    pub fn display(count: usize) -> String {
        if count > 99 {
            Self::LIMIT.to_owned()
        } else {
            count.to_string()
        }
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/instance_rows.rs"]
mod tests;

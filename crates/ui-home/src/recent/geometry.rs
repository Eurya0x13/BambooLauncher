use crate::layout::Layout;
use bamboo_design::design_system::tokens::{
    HOME_RECENT_TOUCH_COLUMNS, MEASURE_TOUCH_CARD_MIN, logical::*,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rail {
    pub card: Card,
    pub gap: f32,
    pub width: f32,
}

impl Rail {
    pub fn new(m: Layout, count: usize) -> Self {
        let gap = if m.pocket { SPACE_S2 } else { SPACE_S3 } * m.shelf_scale;
        let n = count.max(1) as f32;
        let available = (m.inner() - (n - 1.) * gap) / n;
        let width = if m.pocket && count > HOME_RECENT_TOUCH_COLUMNS {
            MEASURE_TOUCH_CARD_MIN * m.shelf_scale
        } else {
            let min = if m.pocket {
                MEASURE_TOUCH_CARD_MIN
            } else {
                METRIC_RECENT_ART_WIDTH + SPACE_S4
            };
            available.max(min * m.shelf_scale)
        };
        let width = width.min(m.inner().max(1.));

        Self {
            card: Card::new(m, width, count),
            gap,
            width: n * width + (n - 1.) * gap,
        }
    }

    /// Round cumulative edges, not each column independently. A five-card row
    /// of 262.4 px cells must still end on the same edge as its header.
    pub fn slot(self, index: usize) -> (Card, f32) {
        let mut card = self.card;
        let x = index as f32 * (card.width + self.gap);
        let width = (x + card.width).round() - x.round();
        let shift = width - card.width;
        card.width = width;
        card.art_x += shift;
        if card.pocket {
            card.badge_x += shift;
        }

        let stride = (x + self.card.width + self.gap).round() - x.round();
        (card, stride)
    }

    pub fn reveal(self, index: usize, viewport: f32, offset: f32) -> f32 {
        let left = index as f32 * (self.card.width + self.gap);
        let min = (left + self.card.width - viewport).max(0.);
        let max = left.min((self.width - viewport).max(0.));
        -(-offset).clamp(min.min(max), max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    pub width: f32,
    pub height: f32,
    pub art_x: f32,
    pub art_y: f32,
    pub art_width: f32,
    pub art_height: f32,
    pub badge_x: f32,
    pub badge_y: f32,
    pub badge_size: f32,
    pub pocket: bool,
    pub scale: f32,
    pub reveal: f32,
    pub radius: f32,
    pub(super) inset: f32,
    pub(super) solo: bool,
    pub(super) wide: bool,
    pub(super) trio: bool,
}

impl Card {
    fn new(m: Layout, width: f32, count: usize) -> Self {
        let s = m.shelf_scale;
        let h = m.shelf;
        let wide = count <= 2 && (m.pocket || width >= METRIC_RECENT_WIDE_MIN * s);
        let solo = wide && count == 1;
        let trio = !m.pocket && count == 3 && width >= METRIC_RECENT_WIDE_MIN * s;
        let reveal = if m.pocket {
            0.
        } else {
            METRIC_RECENT_REVEAL * s
        };
        let inset = match () {
            _ if m.pocket && !wide => ICON_COMPACT,
            _ if m.pocket => SPACE_S5,
            _ if solo => SPACE_S10,
            _ if wide => SPACE_S8,
            _ if trio => SPACE_S6,
            _ => SPACE_S5,
        } * s;

        let (art_w, art_h, right, top) = if m.pocket {
            let right = if wide { SPACE_S3 } else { SPACE_S1 };
            (
                METRIC_RECENT_TOUCH_ART_WIDTH,
                METRIC_RECENT_TOUCH_ART_HEIGHT,
                right,
                METRIC_RECENT_TOUCH_TITLE_GAP,
            )
        } else if wide {
            let right = if solo { SPACE_S12 } else { SPACE_S6 };
            (
                METRIC_RECENT_WIDE_WIDTH,
                METRIC_RECENT_WIDE_HEIGHT,
                right,
                -SPACE_S3,
            )
        } else if trio {
            (
                METRIC_RECENT_TRIO_WIDTH,
                METRIC_RECENT_TRIO_HEIGHT,
                SPACE_S2,
                SPACE_S1,
            )
        } else {
            (
                METRIC_RECENT_ART_WIDTH,
                METRIC_RECENT_ART_HEIGHT,
                SPACE_S2,
                -SPACE_S3,
            )
        };
        let base = if m.pocket {
            METRIC_RECENT_TOUCH_HEIGHT
        } else {
            METRIC_RECENT_HEIGHT
        };
        let limit = if m.pocket || wide || trio {
            h / base
        } else {
            // Keep the text clear of the island as a desktop window becomes shorter.
            (h - (base - art_h) * s) / art_h
        };
        let fit = limit
            .min(s)
            .min((width - inset - right * s) / art_w)
            .max(0.);
        let art_width = art_w * fit;
        let art_height = art_h * fit;

        let badge_size = if m.pocket { ICON_SMALL } else { ICON_MEDIUM } * s;
        let (badge_x, badge_y) = if m.pocket {
            let edge = SPACE_S2 * s + badge_size;
            (width - edge, h - edge)
        } else if wide {
            (inset, reveal + if solo { SPACE_S8 } else { SPACE_S5 } * s)
        } else {
            let edge = if trio {
                SPACE_S6
            } else {
                METRIC_RECENT_BADGE_INSET
            } * s;
            (edge, reveal + edge)
        };

        Self {
            width,
            height: h,
            art_x: width - right * s - art_width,
            art_y: top * s,
            art_width,
            art_height,
            badge_x,
            badge_y,
            badge_size,
            pocket: m.pocket,
            scale: s,
            reveal,
            radius: if m.pocket {
                METRIC_RECENT_TOUCH_RADIUS
            } else {
                RADIUS_PANEL
            } * s,
            inset,
            solo,
            wide,
            trio,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_and_landscape_reference_sizes() {
        let pc = Layout::new(1440., 900., 1., false);
        assert_eq!(pc.header + pc.hero + pc.desktop_tools, 601.);
        let five = Rail::new(pc, 5);
        assert_eq!(five.card.width, 262.4);
        assert_eq!(five.card.art_height, 146.);
        let start: f32 = (0..4).map(|i| five.slot(i).1).sum();
        assert_eq!(start + five.slot(4).0.width, pc.inner());
        assert_eq!(five.card.height - five.card.reveal, 183.);
        assert_eq!(Rail::new(pc, 3).card.art_width, 220.);
        assert_eq!(Rail::new(pc, 2).card.art_width, 252.);
        assert_eq!(Rail::new(pc, 1).card.width, pc.inner());

        let mut phone = Layout::with_shelf_scale(774., 360., 0.88, true, 1.);
        phone.inset = (phone.width - 721.) / 2.;
        let three = Rail::new(phone, 3);
        assert_eq!(phone.header + phone.hero + phone.desktop_tools, 256.);
        assert_eq!(three.card.height, 84.);
        assert_eq!(three.card.width, 235.);
        assert_eq!(three.card.art_width, 80.);
        let five = Rail::new(phone, 5);
        assert_eq!(five.card.width, 216.);
        assert_eq!(five.reveal(4, 721., 0.), 721. - five.width);
        assert_eq!(five.reveal(0, 721., -128.), 0.);
        assert_eq!(five.reveal(2, 721., -128.), -128.);
    }
}

use crate::layout::Layout;
use bamboo_design::design_system::tokens::{
    BUTTON_SMALL, CHECKBOX_SIZE, HOME_RECENT_TILE_MIN_HEIGHT, MEASURE_ISLAND_COMPACT_MIN,
    MEASURE_ISLAND_MIN, island_caption_height, logical::*,
};

const ISLAND_ASPECT: f32 = 16. / 15.;

fn inline_art_height(height: f32, scale: f32) -> f32 {
    (height - SPACE_S2 * scale).clamp(1., METRIC_RECENT_COMPACT_ART_HEIGHT * scale)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rail {
    pub card: Card,
    pub gap: f32,
    pub width: f32,
}

impl Rail {
    pub fn new(m: Layout, count: usize) -> Self {
        let viewport = m.inner().max(1.);
        let scale = m.shelf_scale;
        let gap = if m.pocket { SPACE_S2 } else { SPACE_S3 } * scale;
        // On short shelves the caption can consume most of the height. Fit it beside
        // the island only when we can afford both a readable label and the full artwork.
        let stacked_art = m.shelf - island_caption_height(m.pocket) * scale;
        let inline_min = inline_art_height(m.shelf, scale) * ISLAND_ASPECT
            + (MEASURE_ISLAND_COMPACT_MIN + SPACE_S2 * 2.) * scale;
        let inline =
            stacked_art < f32::from(HOME_RECENT_TILE_MIN_HEIGHT) * scale && viewport >= inline_min;
        let minimum = if inline {
            inline_min
        } else if m.pocket {
            MEASURE_ISLAND_COMPACT_MIN * scale
        } else {
            (METRIC_RECENT_ART_WIDTH + SPACE_S4) * scale
        };
        // Fit whole cards between the header edges. Extra records extend the scroll range.
        let count = count.max(1);
        let capacity = ((viewport + gap) / (minimum + gap)).floor() as usize;
        let visible = capacity.clamp(1, count);
        let width = (viewport - (visible - 1) as f32 * gap) / visible as f32;

        let mut card = Card::landscape(width, m.shelf, scale, m.pocket, count);
        card.inline = inline;
        Self {
            card,
            gap,
            width: viewport + (count - visible) as f32 * (width + gap),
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

#[derive(Clone, Copy, Debug)]
pub struct Corners {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub side: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    pub width: f32,
    pub height: f32,
    pub art_x: f32,
    pub art_y: f32,
    pub art_width: f32,
    pub art_height: f32,
    pub badge_size: f32,
    pub inline: bool,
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
    /// Keep the entire slot for input, regardless of where the caption fits.
    pub fn shelf_icon(mut self) -> Self {
        let s = self.scale;
        if self.inline {
            self.art_height = inline_art_height(self.height, s);
            self.art_width = self.art_height * ISLAND_ASPECT;
            let content = self.art_width + (SPACE_S2 + MEASURE_ISLAND_MIN) * s;
            self.art_x = ((self.width - content) * 0.5).max(SPACE_S1 * s);
            self.art_y = (self.height - self.art_height) * 0.5;
        } else {
            let room = (self.height - island_caption_height(self.pocket) * s).max(1.);
            self.art_width = (room * ISLAND_ASPECT)
                .min(self.width - SPACE_S3 * s)
                .max(1.);
            self.art_height = self.art_width / ISLAND_ASPECT;
            self.art_x = (self.width - self.art_width) * 0.5;
            self.art_y = (room - self.art_height).max(0.) * 0.5;
        }
        self
    }

    /// Mirror the menu and selection around the artwork, including on a wide shelf.
    /// The selection and batch checkbox stay centered in this slot throughout their animations.
    pub fn corners(self) -> Corners {
        let side = if self.pocket {
            self.badge_size.max(f32::from(CHECKBOX_SIZE) * self.scale)
                + STROKE_FOCUS * 2. * self.scale
        } else {
            f32::from(BUTTON_SMALL) * self.scale
        };
        let outset = if self.inline {
            0.
        } else {
            self.art_x.min(side * 0.5)
        };
        Corners {
            left: self.art_x - outset,
            right: self.art_x + self.art_width + outset - side,
            top: (self.art_y + self.art_height - side).max(0.),
            side,
        }
    }

    /// A cell of the instance library. It uses the same island and caption as the shelf.
    pub fn gallery(width: f32, height: f32, scale: f32, pocket: bool) -> Self {
        Self::landscape(width, height, scale, pocket, 5).shelf_icon()
    }

    pub fn inset(self) -> f32 {
        self.inset
    }

    pub fn caption_left(self) -> f32 {
        if self.inline {
            self.art_x + self.art_width + SPACE_S2 * self.scale
        } else {
            0.
        }
    }

    fn landscape(width: f32, h: f32, s: f32, pocket: bool, count: usize) -> Self {
        let wide = count <= 2 && (pocket || width >= METRIC_RECENT_WIDE_MIN * s);
        let solo = wide && count == 1;
        let trio = !pocket && count == 3 && width >= METRIC_RECENT_WIDE_MIN * s;
        let reveal = if pocket { 0. } else { METRIC_RECENT_REVEAL * s };
        let inset = match () {
            _ if pocket && !wide => ICON_COMPACT,
            _ if pocket => SPACE_S5,
            _ if solo => SPACE_S10,
            _ if wide => SPACE_S8,
            _ if trio => SPACE_S6,
            _ => SPACE_S5,
        } * s;

        let (art_w, art_h, right, top) = if pocket {
            let right = if wide { SPACE_S3 } else { SPACE_S1 };
            (
                METRIC_RECENT_COMPACT_ART_WIDTH,
                METRIC_RECENT_COMPACT_ART_HEIGHT,
                right,
                METRIC_RECENT_COMPACT_TITLE_GAP,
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
        let base = if pocket {
            METRIC_RECENT_COMPACT_HEIGHT
        } else {
            METRIC_RECENT_HEIGHT
        };
        let limit = if pocket || wide || trio {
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

        let badge_size = if pocket { ICON_SMALL } else { ICON_MEDIUM } * s;
        Self {
            width,
            height: h,
            art_x: width - right * s - art_width,
            art_y: top * s,
            art_width,
            art_height,
            badge_size,
            inline: false,
            pocket,
            scale: s,
            reveal,
            radius: if pocket {
                METRIC_RECENT_COMPACT_RADIUS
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
    use bamboo_design::design_system::tokens::TEXT_CAPTION;

    #[test]
    fn shelf_icons_leave_room_for_text_and_keep_the_full_hit_area() {
        for (w, h) in [(1290., 797.), (782., 358.), (720., 300.), (1440., 900.)] {
            for count in 1..=5 {
                let rail = Rail::new(Layout::new(w, h, 1.), count);
                for i in 0..count {
                    let card = rail.slot(i).0;
                    let icon = card.shelf_icon();
                    assert_eq!((icon.width, icon.height), (card.width, card.height));
                    assert!(icon.art_y >= 0. && icon.art_height > 0.);
                    let slots = icon.corners();
                    assert!(slots.right + slots.side <= card.width + 0.01);
                    let bottom = icon.art_y + icon.art_height;
                    assert!(slots.top + slots.side <= bottom + 0.01);
                    if icon.inline {
                        assert!((icon.art_y + bottom - card.height).abs() < 0.01);
                        assert!(icon.caption_left() > slots.right + slots.side);
                        let text = card.width - icon.caption_left() - icon.art_x;
                        assert!(text >= MEASURE_ISLAND_COMPACT_MIN * card.scale - 1.);
                    } else {
                        assert!((icon.art_x * 2. + icon.art_width - card.width).abs() < 0.01);
                        assert!(
                            bottom + island_caption_height(icon.pocket) * card.scale
                                <= card.height + 0.01
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn desktop_and_landscape_reference_sizes() {
        let pc = Layout::new(1440., 900., 1.);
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

        let mut phone = Layout::with_shelf_scale(774., 360., 0.88, 1.);
        phone.inset = (phone.width - 721.) / 2.;
        let three = Rail::new(phone, 3);
        assert_eq!(three.card.height, phone.shelf);
        assert!(three.card.art_y + three.card.art_height <= three.card.height);
        assert!((three.card.art_width / three.card.art_height - 80. / 76.).abs() < 0.001);
        assert!(three.card.inline);
        assert_eq!(three.width, 721.);
        assert!(Rail::new(phone, 4).width > 721.);

        let long = Rail::new(phone, 8);
        assert!(long.width > 721.);
        assert!((long.reveal(7, 721., 0.) - (721. - long.width)).abs() < 0.01);
        assert_eq!(long.reveal(0, 721., -128.), 0.);
        assert_eq!(long.reveal(2, 721., -128.), -128.);
    }

    #[test]
    fn a_short_shelf_spends_its_height_on_the_island_before_adding_columns() {
        let mut m = Layout::new(800., 360., 1.);
        m.width = 712. + m.inset * 2.;
        m.shelf = 76.;
        let short = Rail::new(m, 5);
        assert!(short.card.inline && short.width > m.inner());
        assert!(short.card.shelf_icon().art_height >= 68.);
        assert!(short.reveal(3, m.inner(), 0.) < 0.);
        m.shelf = island_caption_height(true) + f32::from(HOME_RECENT_TILE_MIN_HEIGHT);
        let tall = Rail::new(m, 5);
        assert!(!tall.card.inline);
        assert_eq!(tall.width, m.inner());
        assert!(!Card::gallery(118., 84., 1., true).inline);
    }

    #[test]
    fn compact_columns_fit_the_available_width_at_each_threshold() {
        for scale in [1., 1.25] {
            let mut m = Layout::with_shelf_scale(800., 420., 1., scale);
            m.inset = SPACE_S4;
            m.shelf = (60. + SPACE_S2) * scale;
            // 60-high island (64 wide), text column, inset and gap.
            let slot = 64. + MEASURE_ISLAND_COMPACT_MIN + 2. * SPACE_S2;
            for columns in 2..=5 {
                let threshold = columns as f32 * (slot + SPACE_S2) - SPACE_S2;
                for (inner, capacity) in [(threshold - 1., columns - 1), (threshold, columns)] {
                    m.width = inner * scale + m.inset * 2.;
                    for count in 1..=5 {
                        let rail = Rail::new(m, count);
                        let visible = count.min(capacity);
                        let last = visible - 1;
                        let start: f32 = (0..last).map(|i| rail.slot(i).1).sum();
                        assert_eq!(start + rail.slot(last).0.width, m.inner().round());
                        assert_eq!(rail.width > m.inner(), count > capacity);
                        let end = rail.reveal(count - 1, m.inner(), 0.);
                        assert!((rail.width + end - m.inner()).abs() < 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn regular_rows_also_grow_the_visible_cards_before_scrolling() {
        let mut m = Layout::new(1000., 680., 1.);
        m.inset = SPACE_S10;
        let rail = Rail::new(m, 5);
        assert_eq!(rail.card.width, 221.);
        assert_eq!(rail.reveal(4, m.inner(), 0.), -233.);
        m.width = 1048.;
        assert_eq!(Rail::new(m, 5).width, m.inner());
    }

    #[test]
    fn library_islands_leave_room_for_two_lines_of_text() {
        for scale in [0.88, 1., 1.5] {
            for (width, height, pocket) in [
                (168., 230., false),
                (190., 262., false),
                (260., 300., false),
                (118., 160., true),
                (150., 178., true),
            ] {
                let card = Card::gallery(width * scale, height * scale, scale, pocket);
                let caption = f32::from(TEXT_CAPTION.line_height) * 2. * scale;

                assert!(card.art_x >= 0. && card.art_y >= 0.);
                assert!((card.art_x * 2. + card.art_width - card.width).abs() < 0.01);
                assert!(card.art_y + card.art_height + caption <= card.height + 0.01);
                let slots = card.corners();
                assert!(slots.left >= 0. && slots.right >= slots.left + slots.side);
                assert!(slots.right + slots.side <= card.width + 0.01);
                assert!((slots.left + slots.right + slots.side - card.width).abs() < 0.01);
                assert!((slots.top + slots.side - card.art_y - card.art_height).abs() < 0.01);
            }
        }
    }
}

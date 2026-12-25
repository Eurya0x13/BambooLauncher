use bamboo_design::design_system::tokens::*;
use gpui_kit::{Pixels, px};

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
            scale,
        }
    }

    pub fn indices(self, row: usize, len: usize) -> std::ops::Range<usize> {
        let first = row.saturating_mul(self.columns).min(len);
        first..first.saturating_add(self.columns).min(len)
    }
}

#[derive(Clone, Copy)]
pub struct Grid {
    /// Unscaled page inset, shared by the header and the card grid.
    pub padding: Pixels,
    pub card: Pixels,
    pub row: Pixels,
    pub row_gap: Pixels,
    pub gap: Pixels,
    pub left: Pixels,
    pub columns: usize,
    pub size: usize,
    pub wide: bool,
    pub short: bool,
}

impl Grid {
    pub fn has_scene(width: f32, height: f32) -> bool {
        width >= BREAKPOINT_LIBRARY_SCENE && height >= BREAKPOINT_SCENE_HEIGHT
    }

    pub fn new(width: Pixels, height: Pixels, scale: f32, shelf: Shelf) -> Self {
        let w = f32::from(width) / scale;
        let h = f32::from(height) / scale;
        let wide = Self::has_scene(w, h);
        let padding = if wide {
            shelf.padding.max(SPACE_S12)
        } else {
            shelf.padding
        };
        let body = w - 2. * f32::from(padding);
        let columns = if body < BREAKPOINT_LIBRARY_PAIR { 1 } else { 2 };
        let gap = if columns == 1 { 0. } else { logical::SPACE_S4 };
        // The two columns share two thirds of the wide layout, including their gap.
        let card = if wide {
            (body / 3. - gap / 2.).max(MEASURE_CARD_MIN)
        } else {
            (body - gap) / columns as f32
        };
        let left = body - card * columns as f32 - gap;
        let short = h < BREAKPOINT_SCENE_HEIGHT;
        let row = if wide {
            // Preserve the reference proportions down to the minimum usable height.
            (card * MEASURE_CARD_HEIGHT / MEASURE_CARD_WIDTH).max(MEASURE_CARD_MIN_HEIGHT)
        } else if short {
            MEASURE_CARD_MIN_HEIGHT
        } else {
            MEASURE_CARD_HEIGHT
        };
        let reserved = if short {
            MEASURE_GRID_RESERVED_SHORT
        } else if wide {
            MEASURE_GRID_RESERVED_SCENE
        } else {
            MEASURE_GRID_RESERVED_PLAIN
        };
        let row_gap = logical::SPACE_S3;
        let lines = ((h - reserved + row_gap) / (row + row_gap))
            .floor()
            .clamp(1., 5.) as usize;
        Self {
            padding,
            card: px(card) * scale,
            gap: px(gap) * scale,
            left: px(left.max(0.)) * scale,
            row: px(row) * scale,
            row_gap: px(row_gap) * scale,
            columns,
            size: columns * lines,
            wide,
            short,
        }
    }

    pub fn range(self, anchor: usize, total: usize) -> std::ops::Range<usize> {
        let start = anchor.min(total.saturating_sub(1)) / self.size * self.size;
        start..(start + self.size).min(total)
    }
}

/// Fixed number tracks keep card actions aligned as the library scan completes.
#[derive(Clone, Copy)]
pub struct CardCounts {
    pub font: Pixels,
    pub gap: Pixels,
    pub number: Pixels,
    pub mods: Pixels,
    pub saves: Pixels,
    pub saves_label: &'static str,
}

impl CardCounts {
    pub const LIMIT: &'static str = "99+";

    pub fn display(count: usize) -> String {
        if count > 99 {
            Self::LIMIT.to_owned()
        } else {
            count.to_string()
        }
    }

    /// In a phone row both shortcuts have the same hit area. Reserve the number
    /// first and keep both captions only when neither needs ellipsis.
    pub fn phone(
        track: Pixels,
        scale: f32,
        values: [&str; 2],
        measure: impl Fn(&str, Pixels, gpui_kit::FontWeight) -> Pixels,
    ) -> Self {
        use gpui_kit::FontWeight;

        let mut font = TEXT_LABEL.size * scale;
        let gap = px(2.) * scale;
        let saves_label = tr!("存档");
        let caption = |text| measure(text, font, FontWeight::NORMAL).ceil();
        let labels = caption(tr!("模组")).max(caption(saves_label));
        let mut number = values
            .map(|value| measure(value, font, FontWeight::SEMIBOLD).ceil())
            .into_iter()
            .fold(px(1.), Pixels::max);

        // Two pixels of clearance around a 12 dp glyph and its following gap.
        let room = (track - px(14.) * scale - gap).max(px(1.));
        let label = if labels + gap + number <= room {
            labels
        } else {
            if number > room {
                font *= room / number;
                number = room;
            }
            px(0.)
        };

        Self {
            font,
            gap,
            number,
            mods: label,
            saves: label,
            saves_label,
        }
    }

    pub fn new(
        card: Pixels,
        scale: f32,
        measure: impl Fn(&str, Pixels, gpui_kit::FontWeight) -> Pixels,
    ) -> Self {
        use gpui_kit::FontWeight;

        let tight = card < px(390.) * scale;
        let font = if tight {
            TEXT_LABEL.size
        } else {
            TEXT_BODY.size
        } * scale;
        let gap = px(if tight { 3. } else { 6. }) * scale;
        let number = measure(Self::LIMIT, font, FontWeight::SEMIBOLD).ceil();
        let width = |label| measure(label, font, FontWeight::NORMAL).ceil();
        let mut mods = width(tr!("模组"));
        let mut saves_label = tr!("游戏存档");
        let mut saves = width(saves_label);

        // Budget for normal mode even in multi-select, so entering it cannot move a column.
        let left = Self::text_left(f32::from(card) / scale);
        let action = px(3. + 16. + 4. + 3.) * scale + gap + number;
        let space = (card - px(left + 89. - 3.) * scale - action * 2.).max(px(0.));
        if mods + saves > space {
            let short = tr!("存档");
            let shorter = width(short);
            if shorter < saves {
                saves_label = short;
                saves = shorter;
            }
            // Only the labels may elide. Keep the count and both icons readable.
            if mods + saves > space {
                let ratio = space / (mods + saves);
                mods *= ratio;
                saves *= ratio;
            }
        }

        Self {
            font,
            gap,
            number,
            mods,
            saves,
            saves_label,
        }
    }

    pub fn text_left(card: f32) -> f32 {
        if card < 390. {
            76.
        } else {
            88. + 20. * ((card - 360.) / 80.).clamp(0., 1.)
        }
    }
}

#[test]
fn phone_counts_keep_short_captions_without_clipping_large_values() {
    for scale in [0.9, 1., 1.25, 1.5] {
        for (track, value, caption, visible) in [
            (64., 0, 22., true),
            (64., 9, 33., true),
            (64., 99, 22., true),
            (64., 128, 22., true),
            (64., 128, 33., false),
            (48., 0, 22., true),
            (48., 9, 22., true),
            (48., 9, 33., false),
            (48., 12, 22., false),
            (40., 128, 22., false),
            (80., 128, 33., true),
        ] {
            let count = CardCounts::display(value);
            let track = px(track) * scale;
            let counts = CardCounts::phone(track, scale, [&count, "0"], |s, _, weight| {
                let width = if weight == gpui_kit::FontWeight::NORMAL {
                    caption
                } else {
                    7. * s.len() as f32
                };
                px(width) * scale
            });
            assert_eq!(counts.mods > px(0.), visible);
            assert_eq!(counts.mods, counts.saves);
            let gap = if visible { counts.gap } else { px(0.) };
            let used = px(14.) * scale + counts.gap + counts.mods + gap + counts.number;
            assert!(used <= track + px(0.01));
        }
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/instance_rows.rs"]
mod tests;

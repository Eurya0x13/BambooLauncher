//! Measurements inside the display cutout, in unscaled layout units.
use bamboo_design::design_system::tokens::*;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Library {
    pub padding: f32,
    pub side: f32,
    pub content: f32,
    pub actions: f32,
    pub inline_heading: bool,
    pub columns: usize,
    pub card: f32,
    /// The scope tabs and their gutter, when they share the search row.
    pub tabs: Option<f32>,
    /// Height below the top bar.
    room: f32,
}

impl Library {
    pub const GAP: f32 = logical::SPACE_S2;
    pub const ROW: f32 = Card::HEIGHT;
    /// Space between the scope tabs and the search field.
    pub const GUTTER: f32 = Self::GAP;
    const CARD: f32 = MEASURE_TOUCH_CARD_MIN;
    pub const SEARCH: f32 = MEASURE_TOUCH_SEARCH_MIN;
    const BOTTOM: f32 = logical::SPACE_S3;

    /// `room` is the height below the top bar. A titled bar already shows the page heading.
    /// `tabs` and `actions` are the measured widths of the translated controls.
    pub fn new(width: f32, room: f32, titled: bool, tabs: f32, actions: f32) -> Self {
        let padding = (width * 0.033).clamp(logical::SPACE_S3, logical::SPACE_S8);
        let body = (width - padding * 2.).max(1.);
        let tabs = tabs + Self::GUTTER;
        let controls = actions + Self::SEARCH;

        // Let translated tabs use a little more space than the island before giving up
        // a column. Their strip scrolls independently when the search needs the space.
        let cards = controls.max(Self::CARD * 2. + Self::GAP);
        let side = (body * 0.318)
            .min(MEASURE_TOUCH_SIDE_MAX)
            .max(tabs)
            .min(body - cards);
        let open = room - Self::heading(titled) - Self::BOTTOM;
        let side = if side >= MEASURE_TOUCH_SIDE_MIN && open >= MEASURE_TOUCH_SIDE_HEIGHT {
            side
        } else {
            0.
        };
        let content = body - side;
        let columns = ((content + Self::GAP) / (Self::CARD + Self::GAP))
            .floor()
            .clamp(1., 4.) as usize;
        let card = (content + Self::GAP) / columns as f32 - Self::GAP;
        // Leave a gutter as well as one complete card before adding a separate tab row.
        let short = room < Self::heading(false) + Self::ROW + Self::GAP + Self::BOTTOM;
        let inline_heading = short && !titled;
        let tabs = if short {
            Some(
                (body - controls)
                    .max(MEASURE_TOUCH_SCOPE_MIN)
                    .min(tabs.max(side)),
            )
        } else if !titled {
            None
        } else if side > 0. {
            Some(tabs.max(side).min(body - controls))
        } else {
            (body >= tabs + controls).then_some(tabs)
        };

        Self {
            padding,
            side,
            content,
            actions,
            inline_heading,
            columns,
            card,
            tabs,
            room,
        }
    }

    /// Four visible menus share the content edge. Only very narrow screens need to scroll.
    pub const MIN_FIELDS: f32 = 4. * MEASURE_TOUCH_FILTER_MIN + 3. * Self::GAP;

    /// The search and menu rows, with a separate scope strip when it does not fit above.
    fn heading(titled: bool) -> f32 {
        // Account for the top inset, search, row gap, filters and scaffold body gap.
        let actions = f32::from(SPACE_S1 + BUTTON_MEDIUM + SPACE_S1 + BUTTON_SMALL + SPACE_S2);
        if titled {
            actions
        } else {
            actions + MEASURE_TOUCH_EXTRA_HEADING
        }
    }

    /// The top of the free area and its height, above the gesture bar.
    fn area(self) -> (f32, f32) {
        let top = Self::heading(self.tabs.is_some());
        (top, (self.room - top - Self::BOTTOM).max(1.))
    }

    /// Left, top, width and height of the island, measured from the lower left
    /// corner of the top bar. It stays centered below the tabs and clear of the cards.
    pub fn island(self) -> [f32; 4] {
        let (top, open) = self.area();
        let edge = self.padding + self.side - logical::SPACE_S3;
        let width = edge.clamp(1., MEASURE_TOUCH_ISLAND_MAX);
        let height = open.min(width * 0.81);

        [edge - width, top + (open - height) * 0.5, width, height]
    }

    /// A sparse list stays near its scope and search controls even on a tall display.
    pub fn lead(self, items: usize) -> f32 {
        let rows = items.div_ceil(self.columns) as f32;
        if self.side == 0. || rows > 1. {
            return 0.;
        }
        let (_, open) = self.area();
        ((open - Self::ROW) * 0.4).clamp(0., logical::SPACE_S3)
    }
}

/// One coordinate system for the card artwork, its two text lines and the action row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Card {
    pub art: f32,
    pub text_left: f32,
    pub track: f32,
}

impl Card {
    pub const HEIGHT: f32 = MEASURE_TOUCH_CARD_HEIGHT;
    pub const EDGE: f32 = logical::SPACE_S3;
    pub const TITLE: f32 = logical::SPACE_S2;
    pub const META: f32 = Self::TITLE + logical::SPACE_S5 + logical::SPACE_MICRO;
    pub const HIT: f32 = logical::METRIC_TOUCH_HIT;
    pub const ACTION_BOTTOM: f32 = logical::SPACE_S0;
    pub const ACTION_INSET: f32 = logical::SPACE_S1;

    pub fn new(width: f32, compact: bool) -> Self {
        // Keep the space between artwork and text even when short labels need more room.
        let art = if compact {
            MEASURE_TOUCH_ART_MIN
        } else {
            (width - MEASURE_TOUCH_TITLE_BUDGET).clamp(MEASURE_TOUCH_ART_MIN, MEASURE_TOUCH_ART_MAX)
        };
        let text_left = Self::EDGE
            + art
            + if compact {
                logical::SPACE_S2
            } else {
                logical::SPACE_COMPACT
            };
        let track = (width - text_left - Self::HIT) * 0.5;
        Self {
            art,
            text_left,
            track,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Detail {
    pub padding: f32,
    pub side: f32,
    pub panel: f32,
}

pub(super) struct Tiles {
    pub top: f32,
    pub primary: f32,
    pub secondary: f32,
}

impl Detail {
    pub const GUTTER: f32 = logical::SPACE_TIGHT;
    const GAP: f32 = logical::SPACE_S3;
    /// The narrowest strip that shows the character and its camera menu.
    pub const SCENE: f32 = MEASURE_DETAIL_SCENE_MIN;

    pub fn fits(width: f32, height: f32) -> bool {
        width >= BREAKPOINT_DETAIL_WIDTH && height >= BREAKPOINT_DETAIL_HEIGHT && width > height
    }

    pub fn sections(inner: f32, gap: f32) -> [[f32; 2]; 3] {
        let width = (inner - 2. * gap) / 3.;
        std::array::from_fn(|i| [i as f32 * (width + gap), width])
    }

    pub fn tiles(height: f32) -> Tiles {
        // Reserve the title, metadata, launch row and the gap between both card rows.
        let fixed = MEASURE_DETAIL_TITLE
            + MEASURE_DETAIL_METADATA
            + logical::SPACE_S1
            + logical::METRIC_TOUCH_LAUNCH
            + Self::GUTTER;
        let slack = (height
            - fixed
            - logical::SPACE_S2
            - MEASURE_DETAIL_TILE_PRIMARY
            - MEASURE_DETAIL_TILE_SECONDARY)
            .max(0.);
        Tiles {
            top: logical::SPACE_S2 + (slack * 0.18).min(logical::SPACE_S3),
            primary: MEASURE_DETAIL_TILE_PRIMARY + (slack * 0.53).min(logical::SPACE_S7),
            secondary: MEASURE_DETAIL_TILE_SECONDARY + (slack * 0.29).min(logical::SPACE_S4),
        }
    }

    pub fn new(width: f32) -> Self {
        let padding = (width * 0.033).clamp(logical::SPACE_S3, logical::SPACE_S8);
        let body = width - 2. * padding;
        let side = (body * 0.24).clamp(MEASURE_DETAIL_SIDE_MIN, MEASURE_DETAIL_SIDE_MAX);
        let max_panel = (body - side - Self::GAP).max(1.);
        // Keep the tabs, controls and camera anchored while switching content.
        let scene_limit = body - side - Self::SCENE;
        let panel = if scene_limit >= MEASURE_DETAIL_PANEL_MIN {
            (body * 0.43)
                .clamp(MEASURE_DETAIL_PANEL_PREFERRED, MEASURE_DETAIL_PANEL_MAX)
                .min(scene_limit)
        } else {
            max_panel
        };

        Self {
            padding,
            side,
            panel,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Approximate widths of the tabs and the actions, in Chinese and in English.
    const LABELS: [(f32, f32); 2] = [(190., 260.), (230., 306.)];

    #[test]
    fn detail_tabs_share_the_body_width_equally() {
        for viewport in [584., 648., 720., 800., 1024., 1280.] {
            let inner = Detail::new(viewport).panel - 2. * logical::SPACE_S3;
            let [left, middle, right] = Detail::sections(inner, 4.);
            assert_eq!(left[0], 0.);
            assert_eq!(left[1], middle[1]);
            assert_eq!(middle[1], right[1]);
            assert!(left[1] >= 76.);
            assert!((middle[0] + middle[1] / 2. - inner / 2.).abs() < 0.001);
            assert!((right[0] + right[1] - inner).abs() < 0.001);
        }
    }

    #[test]
    fn card_preserves_insets_and_separate_touch_targets() {
        for width in [216., 232., 242., 264., 320., 420.] {
            for compact in [true, false] {
                let card = Card::new(width, compact);
                let gap = card.text_left - Card::EDGE - card.art;
                let actions = card.text_left - Card::ACTION_INSET;
                let end = actions + card.track * 2. + Card::HIT;

                assert!(gap >= 8.);
                assert!(card.track >= Card::HIT);
                assert_eq!(end, width - Card::ACTION_INSET);
                assert!(actions >= Card::EDGE + card.art);
                assert!(Card::META + 18. <= Card::HEIGHT - Card::ACTION_BOTTOM - Card::HIT);
            }
        }
    }

    #[test]
    fn two_phone_rows_clear_the_gesture_bar() {
        let list = Library::new(774., 316., true, 194., 270.);
        let inset = 12.;
        let bottom = Library::heading(true) + list.lead(3) + 2. * Library::ROW + Library::GAP;
        assert!(bottom <= 316. - Library::BOTTOM - inset);
        assert!(list.content >= Library::MIN_FIELDS);
        assert!(Card::HIT >= f32::from(CONTROL_ANDROID_MIN_TARGET_DP));
    }

    #[test]
    fn phone_library_stands_the_island_beside_two_columns() {
        for (tabs, actions) in LABELS {
            let list = Library::new(774., 316., true, tabs, actions);
            assert_eq!(list.columns, 2);
            assert!(list.card >= 232.);

            // The tabs fill the island column, so the search starts above the cards.
            assert_eq!(list.tabs, Some(list.side));
            assert!(list.side >= tabs + Library::GUTTER);
            assert!(list.content >= actions + Library::SEARCH);

            let [x, y, w, h] = list.island();
            assert!(x >= 0. && x + w + 12. <= list.padding + list.side + 0.01);
            assert!(y >= Library::heading(true) && y + h <= 316. - Library::BOTTOM + 0.01);
            assert!(w <= 774. * 0.36);
        }
    }

    #[test]
    fn direct_menus_and_actions_fit_in_landscape_at_larger_scale() {
        for (tabs, actions) in LABELS {
            for scale in [1., 1.1, 1.25] {
                let width = 774. / scale;
                let room = 360. / scale - 44.;
                let list = Library::new(width, room, true, tabs, actions);
                let body = width - list.padding * 2.;
                let primary = list.tabs.unwrap_or_default() + list.actions + Library::SEARCH;
                assert!(primary <= body);
                assert!(Library::MIN_FIELDS <= body);
                if scale <= 1.1 {
                    assert!(list.side > 0.);
                    assert_eq!(list.columns, 2);
                    assert!(list.tabs.unwrap() >= list.side);
                    assert!(list.area().1 >= Library::ROW);
                }
            }

            let narrow = Library::new(360., 720., false, tabs, actions);
            assert!(Library::MIN_FIELDS > narrow.content);
        }
    }

    #[test]
    fn largest_scale_keeps_the_heading_and_scopes_in_the_two_toolbar_rows() {
        for (tabs, actions) in LABELS {
            for scale in [1.3, 1.4, 1.5] {
                let list = Library::new(774. / scale, 360. / scale - 44., false, tabs, actions);
                assert!(list.inline_heading);
                assert!(list.tabs.unwrap() >= 120.);
                assert!(list.area().1 >= Card::HIT);
                assert_eq!(list.side, 0.);
            }
        }
    }

    #[test]
    fn short_libraries_keep_the_first_row_close_to_the_filters() {
        let list = Library::new(774., 316., true, 194., 270.);

        assert_eq!(list.lead(1), list.lead(2));
        assert!(list.lead(1) <= logical::SPACE_S3);
        assert!(list.lead(4) <= Library::GAP);
        assert_eq!(list.lead(5), 0.);

        let plain = Library::new(480., 316., true, 194., 270.);
        assert_eq!(plain.side, 0.);
        assert_eq!(plain.lead(1), 0.);
    }

    #[test]
    fn wide_library_keeps_the_island_clear_of_the_cards() {
        for width in [1140., 1280., 1366.] {
            for (tabs, actions) in LABELS {
                let room = 800. - 58.;
                let list = Library::new(width, room, false, tabs, actions);
                let [x, y, w, h] = list.island();
                assert!(list.side > 0. && list.columns >= 3);
                assert!(x >= 0. && x + w + 12. <= list.padding + list.side + 0.01);
                assert!(y >= Library::heading(false) && y + h <= room);
                assert!(list.tabs.is_none());
            }
        }
    }

    #[test]
    fn detail_keeps_both_shortcut_rows_in_view_even_with_a_launch_error() {
        for height in [218., 232., 251., 289., 308., 350.] {
            let tiles = Detail::tiles(height);
            let used = 99. + tiles.top + tiles.primary + Detail::GUTTER + tiles.secondary;
            assert!(used <= height + 0.01, "{used} > {height}");
            assert!(tiles.primary >= 56. && tiles.secondary >= 48.);
        }
    }

    #[test]
    fn detail_shows_a_whole_character_or_no_scene_at_all() {
        let gap = |width: f32| {
            let d = Detail::new(width);
            width - 2. * d.padding - d.side - d.panel
        };

        assert!((Detail::new(774.).panel - 324.).abs() < 1.);
        assert!(gap(774.) >= Detail::SCENE);
        assert!((gap(584.) - Detail::GAP).abs() < 0.01);
        for width in [584., 640., 685., 720., 774., 900., 1024.] {
            let space = gap(width);
            let closed = (space - Detail::GAP).abs() < 0.01;
            assert!(closed || space >= Detail::SCENE - 0.01, "{width} {space}");
        }
    }

    #[test]
    fn large_text_and_small_windows_give_the_content_priority() {
        for (tabs, actions) in LABELS {
            let enlarged = Library::new(774. / 1.3, 316. / 1.3, true, tabs, actions);
            assert_eq!(enlarged.side, 0.);
            assert_eq!(enlarged.columns, 2);
            assert!(enlarged.tabs.is_some());
        }
        assert!(!Detail::fits(774. / 1.5, 360. / 1.5));
        assert!(!Detail::fits(360., 800.));
        for width in [320., 480., 584., 685., 720., 774., 900., 1024., 1366.] {
            for (tabs, actions) in LABELS {
                let library = Library::new(width, 316., true, tabs, actions);
                let columns = library.columns as f32;
                let grid = library.card * columns + Library::GAP * (columns - 1.);
                assert!((grid - library.content).abs() < 0.01);
                assert!(library.card >= Library::CARD - 0.01);
                if library.side > 0. {
                    assert!(library.columns >= 2);
                    assert!(library.tabs.unwrap() >= library.side);
                    assert!(library.content >= actions + Library::SEARCH - 0.01);
                }
            }
            if Detail::fits(width, 360.) {
                let d = Detail::new(width);
                assert!(d.panel + d.side + 2. * d.padding + 11.9 <= width);
            }
        }
    }
}

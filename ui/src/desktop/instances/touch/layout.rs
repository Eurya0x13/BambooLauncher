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
        } else {
            // The scope strip scrolls independently. Keep the search and actions on
            // the same row when only the translated tab labels need more width.
            let available = body - controls;
            (available >= MEASURE_TOUCH_SCOPE_MIN).then(|| tabs.max(side).min(available))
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

    /// The search row, with a separate scope strip when it does not fit beside the search.
    fn heading(titled: bool) -> f32 {
        // Account for the top inset, the search row and the scaffold body gap.
        let actions = f32::from(SPACE_S1 + BUTTON_MEDIUM + SPACE_S2);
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

/// Fit the name on cards and in the detail heading before falling back to an ellipsis.
pub(crate) fn fit_title(size: f32, available: f32, measured: f32) -> f32 {
    (size * available / measured.ceil().max(1.)).clamp(f32::from(TEXT_BODY.size), size)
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
    pub const TITLE: f32 = logical::SPACE_TIGHT;
    pub const META: f32 = Self::TITLE + logical::SPACE_S5 + logical::SPACE_MICRO;
    pub const HIT: f32 = logical::METRIC_CARD_ACTION;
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

/// The card that holds the instance name, launch actions and all eight views.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rail {
    /// The version line gives way when a launch error needs its height.
    pub metadata: bool,
    pub row: f32,
    pub height: f32,
}

impl Detail {
    pub const GUTTER: f32 = logical::SPACE_TIGHT;
    const GAP: f32 = logical::SPACE_S3;
    /// The narrowest strip that shows the character and one control.
    pub const SCENE: f32 = MEASURE_DETAIL_SCENE_MIN;
    /// A strip with room for the camera menu beside the preview control.
    pub const CONTROLS: f32 = Self::SCENE + logical::METRIC_TOUCH_HIT + Self::GUTTER;

    pub const TOP: f32 = logical::SPACE_TIGHT;
    pub const BOTTOM: f32 = logical::SPACE_S3;
    /// Padding inside the rail card.
    pub const EDGE: f32 = logical::SPACE_S2;
    /// Space between navigation cells.
    pub const LINE: f32 = logical::SPACE_S1;
    /// Sections, mods, then two rows of paired content categories.
    const ROWS: f32 = 4.;

    pub fn fits(width: f32, height: f32) -> bool {
        width >= BREAKPOINT_DETAIL_WIDTH && height >= BREAKPOINT_DETAIL_HEIGHT && width > height
    }

    /// The height of both cards, given the space below the top bar.
    pub fn room(body: f32) -> f32 {
        (body - Self::TOP - Self::BOTTOM).max(1.)
    }

    /// The width inside the rail card, clear of its outline.
    pub fn inner(side: f32) -> f32 {
        (side - 2. * Self::EDGE - logical::SPACE_MICRO).max(1.)
    }

    /// A standalone control keeps its physical size when the page density shrinks.
    pub fn target(scale: f32) -> f32 {
        logical::METRIC_TOUCH_HIT / scale.min(1.)
    }

    /// Left edge and width of each equal cell in a navigation row.
    pub fn cells<const N: usize>(inner: f32) -> [[f32; 2]; N] {
        let count = N as f32;
        let width = (inner - (count - 1.) * Self::LINE) / count;
        std::array::from_fn(|i| [i as f32 * (width + Self::LINE), width])
    }

    /// `extra` is the height of download, error and back rows. `toggle` places the
    /// preview control beside the name when no scene strip is open.
    pub fn rail(height: f32, extra: f32, toggle: bool) -> Rail {
        // Strokes are not scaled with the page, so allow slightly more than their width.
        let strokes = 3. * logical::SPACE_MICRO;
        let fixed = 2. * Self::EDGE
            + strokes
            + logical::METRIC_TOUCH_LAUNCH
            + 2. * logical::SPACE_S2
            + Self::ROWS * Self::LINE
            + extra;
        let heading = |metadata: bool| {
            let line = if metadata {
                MEASURE_DETAIL_METADATA
            } else {
                0.
            };
            let text = MEASURE_DETAIL_TITLE + line;
            if toggle {
                text.max(logical::METRIC_TOUCH_HIT)
            } else {
                text
            }
        };
        let row = |metadata: bool| (height - fixed - heading(metadata)) / Self::ROWS;
        let metadata = extra == 0. || row(true) >= logical::METRIC_LIST_DENSE;
        let row = row(metadata).clamp(logical::METRIC_LIST_DENSE, MEASURE_DETAIL_TILE_PRIMARY);

        Rail {
            metadata,
            row,
            height: (fixed + heading(metadata) + Self::ROWS * row).min(height),
        }
    }

    pub fn new(width: f32) -> Self {
        let padding = (width * 0.033).clamp(logical::SPACE_S3, logical::SPACE_S8);
        let body = width - 2. * padding;
        let side = (body * 0.32).clamp(MEASURE_DETAIL_SIDE_MIN, MEASURE_DETAIL_SIDE_MAX);
        // Open the strip only when both the character and the workspace have enough room.
        // The split depends on the window alone, so changing views moves nothing.
        let scene_limit = body - side - Self::SCENE;
        let panel = if scene_limit >= MEASURE_DETAIL_PANEL_PREFERRED {
            (body * 0.52)
                .clamp(MEASURE_DETAIL_PANEL_PREFERRED, MEASURE_DETAIL_PANEL_MAX)
                .min(scene_limit)
        } else {
            (body - side - Self::GAP).max(1.)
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

    /// The reference phone at its landscape density: safe width and space below the bar.
    const PHONE: f32 = 773. / 0.88;
    const PHONE_BODY: f32 = 352. / 0.88 - 44.;

    #[test]
    fn detail_navigation_cells_fill_the_rail_equally() {
        for viewport in [584., 648., 720., 800., PHONE, 1024., 1280.] {
            let inner = Detail::inner(Detail::new(viewport).side);
            let [left, middle, right] = Detail::cells::<3>(inner);
            assert_eq!(left[0], 0.);
            assert_eq!(left[1], middle[1]);
            assert_eq!(middle[1], right[1]);
            assert!(left[1] >= 48.);
            assert!((middle[0] + middle[1] / 2. - inner / 2.).abs() < 0.001);
            assert!((right[0] + right[1] - inner).abs() < 0.001);

            let [world, texture] = Detail::cells::<2>(inner);
            assert_eq!(world[1], texture[1]);
            assert!((texture[0] - world[1] - Detail::LINE).abs() < 0.001);
            assert!((texture[0] + texture[1] - inner).abs() < 0.001);
        }
    }

    #[test]
    fn instance_titles_use_the_actual_line_budget() {
        let minimum = f32::from(TEXT_BODY.size);
        for size in [TEXT_CARD_TITLE.size, TEXT_H1.size] {
            let normal = f32::from(size);
            assert_eq!(fit_title(normal, 180., 150.), normal);
            assert_eq!(fit_title(normal, 180., 0.), normal);
            assert_eq!(fit_title(normal, 180., 500.), minimum);
            let fit = fit_title(normal, 180., 199.6);
            assert!(fit > minimum && fit < normal);
            assert!(199.6 * fit / normal <= 180.);
        }
        let heading = f32::from(TEXT_H1.size);
        let fit = fit_title(heading, 208., 310.);
        assert!(fit < f32::from(TEXT_CARD_TITLE.size));
        assert!(310. * fit / heading <= 208.01);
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
                assert!(Card::HIT * SHORT_LANDSCAPE_DENSITY >= 38.);
                assert_eq!(end, width - Card::ACTION_INSET);
                assert!(actions >= Card::EDGE + card.art);
                assert!(Card::META + 18. <= Card::HEIGHT - Card::ACTION_BOTTOM - Card::HIT);
            }
        }
    }

    #[test]
    fn reference_phone_shows_three_columns_and_three_whole_rows() {
        for (tabs, actions) in LABELS {
            let list = Library::new(PHONE, 360. / 0.88 - 44., true, tabs, actions);
            assert_eq!(list.columns, 3);
            assert_eq!(list.side, 0.);
            assert!(list.card >= 260.);

            // One toolbar row holds the scopes, search, filter and actions.
            let primary = list.tabs.unwrap() + list.actions + Library::SEARCH;
            assert!(primary <= list.content);

            let rows = 3. * Library::ROW + 2. * Library::GAP;
            let view = PHONE_BODY - Library::heading(true) - Library::BOTTOM;
            assert!(rows <= view + 0.01, "{rows} > {view}");
        }
    }

    #[test]
    fn island_waits_for_a_window_with_room_below_the_toolbar() {
        for (tabs, actions) in LABELS {
            for room in [250., 316., PHONE_BODY] {
                assert_eq!(Library::new(1024., room, true, tabs, actions).side, 0.);
            }
            let tablet = Library::new(1140., 740., true, tabs, actions);
            assert!(tablet.side >= MEASURE_TOUCH_SIDE_MIN);
            assert!(tablet.columns >= 3);
        }
    }

    #[test]
    fn toolbar_stays_reachable_at_larger_scale() {
        for (tabs, actions) in LABELS {
            for scale in [1., 1.1, 1.25] {
                let list = Library::new(773. / scale, 360. / scale - 44., true, tabs, actions);
                let primary = list.tabs.unwrap_or_default() + list.actions + Library::SEARCH;
                assert!(primary <= list.content + 0.01);
                assert!(list.columns >= 2);
                assert!(list.area().1 >= Library::ROW);
            }
        }
    }

    #[test]
    fn largest_scale_keeps_the_heading_and_scopes_in_one_toolbar_row() {
        for (tabs, actions) in LABELS {
            let list = Library::new(774. / 1.5, 360. / 1.5 - 44., false, tabs, actions);
            assert!(list.inline_heading);
            assert!(list.tabs.unwrap() >= MEASURE_TOUCH_SCOPE_MIN);
            assert!(list.area().1 >= Library::ROW);
            assert_eq!(list.side, 0.);
        }
    }

    #[test]
    fn sparse_libraries_keep_the_first_row_close_to_the_toolbar() {
        let list = Library::new(1140., 740., true, 194., 270.);
        assert!(list.side > 0.);
        assert_eq!(list.lead(1), list.lead(2));
        assert!(list.lead(1) <= logical::SPACE_S3);
        assert_eq!(list.lead(list.columns + 1), 0.);

        let phone = Library::new(PHONE, 365., true, 194., 270.);
        assert_eq!(phone.lead(1), 0.);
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

    /// The height that the rail contents need, before the card starts to scroll.
    fn rail_content(rail: Rail, extra: f32) -> f32 {
        let line = if rail.metadata {
            MEASURE_DETAIL_METADATA
        } else {
            0.
        };
        let heading = MEASURE_DETAIL_TITLE + line;
        let launch = logical::METRIC_TOUCH_LAUNCH + logical::SPACE_S2;
        let navigation = logical::SPACE_S2 + 4. * (rail.row + Detail::LINE);

        2. * Detail::EDGE + heading + launch + navigation + extra
    }

    #[test]
    fn reference_phone_shows_all_eight_views_without_scrolling() {
        let height = Detail::room(PHONE_BODY);
        let rail = Detail::rail(height, 0., false);

        assert!(rail.metadata);
        assert!(rail_content(rail, 0.) <= rail.height);
        assert!(rail.height <= height);
        assert!(rail.row * 0.88 >= 40.);
        assert!(Detail::TOP + height + Detail::BOTTOM <= PHONE_BODY + 0.01);
    }

    #[test]
    fn launch_error_takes_the_version_line_before_the_navigation() {
        let height = Detail::room(PHONE_BODY);
        let extra = f32::from(BUTTON_MEDIUM);
        let rail = Detail::rail(height, extra, false);
        assert!(!rail.metadata);
        assert!(rail.row >= logical::METRIC_LIST_DENSE);
        assert!(rail_content(rail, extra) <= rail.height);

        let tall = Detail::rail(500., extra, false);
        assert!(tall.metadata);
        assert!(tall.row >= rail.row);
    }

    #[test]
    fn short_rail_scrolls_with_usable_rows() {
        for height in [180., 220., 260.] {
            for toggle in [false, true] {
                let rail = Detail::rail(height, 0., toggle);
                assert_eq!(rail.row, logical::METRIC_LIST_DENSE);
                assert_eq!(rail.height, height);
                assert!(rail_content(rail, 0.) > rail.height);
            }
        }
    }

    #[test]
    fn tall_rail_ends_after_its_last_view() {
        let rail = Detail::rail(740., 0., true);
        assert_eq!(rail.row, MEASURE_DETAIL_TILE_PRIMARY);
        assert!(rail.height < 400.);
        assert!(rail_content(rail, 0.) <= rail.height);
    }

    #[test]
    fn preview_controls_keep_their_physical_size() {
        let minimum = f32::from(CONTROL_ANDROID_MIN_TARGET_DP);
        for scale in [0.75, 0.88, 1., 1.25, 1.5] {
            assert!(Detail::target(scale) * scale >= minimum - 0.01);
        }
    }

    #[test]
    fn detail_shows_a_whole_character_or_no_scene_at_all() {
        let gap = |width: f32| {
            let d = Detail::new(width);
            width - 2. * d.padding - d.side - d.panel
        };

        let phone = Detail::new(PHONE);
        assert!(phone.panel >= 420.);
        assert!(phone.panel > phone.side * 1.8);
        assert!(gap(PHONE) >= Detail::SCENE);
        assert!(gap(1024.) >= Detail::CONTROLS);
        assert!((gap(584.) - Detail::GAP).abs() < 0.01);
        for width in [584., 640., 685., 720., 774., PHONE, 900., 1024.] {
            let space = gap(width);
            let closed = (space - Detail::GAP).abs() < 0.01;
            assert!(closed || space >= Detail::SCENE - 0.01, "{width} {space}");
            assert!(Detail::new(width).panel >= MEASURE_DETAIL_PANEL_PREFERRED - 0.01);
        }
    }

    #[test]
    fn large_text_and_small_windows_give_the_content_priority() {
        for (tabs, actions) in LABELS {
            let enlarged = Library::new(774. / 1.3, 316. / 1.3, true, tabs, actions);
            assert_eq!(enlarged.side, 0.);
            assert_eq!(enlarged.columns, 2);
            assert!(enlarged.tabs.is_some());
            let strip = enlarged.tabs.unwrap();
            assert!(strip >= MEASURE_TOUCH_SCOPE_MIN);
            assert!(strip + actions + Library::SEARCH <= enlarged.content + 0.01);
            assert!(Library::new(480., 316., true, tabs, actions).tabs.is_none());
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

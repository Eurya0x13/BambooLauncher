use super::*;

/// Page sizes below the header, from a phone to a large monitor.
const PAGES: [(f32, f32, bool); 8] = [
    (730., 340., true),
    (800., 400., true),
    (584., 590., true),
    (1190., 470., true),
    (946., 725., false),
    (1180., 880., false),
    (1680., 1060., false),
    (2300., 1420., false),
];

#[test]
fn islands_fill_the_width_between_equal_gutters() {
    for (width, height, compact) in PAGES {
        for dense in [false, true] {
            let grid = Grid::new([width, height], compact, dense, true, 7);
            let columns = grid.columns as f32;
            let used = grid.card[0] * columns + grid.gap * (columns - 1.);

            assert!((used - grid.width).abs() < 0.01);
            assert!((grid.width + grid.padding * 2. - width).abs() < 0.01);
        }
    }
}

#[test]
fn rows_the_pager_and_the_strip_stay_inside_the_page() {
    for (width, height, compact) in PAGES {
        for total in [1, 7, 60, 481] {
            for strip in [false, true] {
                let grid = Grid::new([width, height], compact, false, strip, total);
                let [top, bottom, gap] = Grid::frame(compact);
                let rows = (grid.size / grid.columns) as f32;
                let mut used = top + bottom + gap + f32::from(BUTTON_LARGE);
                used += grid.card[1] * rows + gap * (rows - 1.);
                if grid.stacked_toolbar {
                    used += f32::from(TOOLBAR_FIELD_HEIGHT) + gap;
                }
                if grid.strip > 0. {
                    used += grid.strip + gap;
                }
                if grid.paged {
                    used += Grid::PAGER;
                }

                assert!(used <= height + 0.01, "{width}x{height}: {used}");
                assert!(!grid.paged || total > grid.size);
                assert!(grid.paged || total <= grid.size);
            }
        }
    }
}

#[test]
fn the_tab_strip_and_actions_reserve_their_rendered_heights() {
    let [top, bottom, margin] = Grid::frame(true);
    for (width, height) in [(390., 710.), (500., 340.), (800., 360.), (862., 408.)] {
        for dense in [false, true] {
            for stacked in [false, true] {
                let grid = Grid::measure([width, height], true, dense, true, 31, |body| {
                    assert!(body > 0. && body < width);
                    stacked
                });
                assert_eq!(grid.stacked_toolbar, stacked);

                let mut reserved = top + bottom + margin + f32::from(BUTTON_LARGE);
                if stacked {
                    reserved += f32::from(BUTTON_MEDIUM + SPACE_S2);
                }
                if grid.strip > 0. {
                    reserved += grid.strip + margin;
                }
                if grid.paged {
                    reserved += Grid::PAGER;
                }

                let rows = (grid.size / grid.columns) as f32;
                let used = reserved + grid.card[1] * rows + grid.gap * (rows - 1.);
                assert!(used <= height + 0.01, "{width}x{height}: {used}");
            }
        }
    }
}

#[test]
fn pages_never_repeat_or_drop_an_instance() {
    for (width, height, compact) in PAGES {
        for total in [0_usize, 1, 5, 16, 481, 1000] {
            let grid = Grid::new([width, height], compact, false, true, total);
            let pages = (0..total)
                .step_by(grid.size)
                .flat_map(|first| grid.range(first, total));

            assert!(pages.eq(0..total));
            assert!(grid.range(total + 40, total).end == total);
            if total > 0 {
                assert!(grid.range(total - 1, total).contains(&(total - 1)));
            }
        }
    }
}

#[test]
fn the_compact_setting_shows_more_islands() {
    for (width, height, compact) in PAGES {
        let usual = Grid::new([width, height], compact, false, true, 481);
        let dense = Grid::new([width, height], compact, true, true, 481);
        assert!(dense.columns >= usual.columns);
        assert!(dense.size >= usual.size);
    }
}

#[test]
fn short_landscape_uses_the_space_above_the_pager_for_larger_islands() {
    let scale = SHORT_LANDSCAPE_DENSITY;
    let page = [
        732. / scale,
        341. / scale - logical::METRIC_SHEET_TOP_COMPACT,
    ];
    let normal = Grid::new(page, true, false, true, 13);
    let dense = Grid::new(page, true, true, true, 13);
    assert_eq!((normal.columns, dense.columns), (4, 5));
    for grid in [normal, dense] {
        assert!(grid.paged && grid.strip > 0.);
        assert_eq!(grid.size, grid.columns);
        let [w, h] = grid.card;
        let art = (w - logical::SPACE_S3).min((h - island_caption_height(true)) / Grid::RATIO);
        assert!(art >= MEASURE_ISLAND_COMPACT_MIN);
        assert_eq!(grid.range(12, 13).end, 13);
    }
}

#[test]
fn the_same_width_uses_more_columns_when_another_readable_row_fits() {
    let [top, bottom, margin] = Grid::frame(true);
    let row = island_caption_height(true) + MEASURE_ISLAND_COMPACT_ART_MIN;
    let controls = top
        + f32::from(BUTTON_LARGE)
        + margin
        + Grid::PAGER
        + margin
        + logical::METRIC_LIBRARY_STRIP_COMPACT
        + bottom;
    let height = controls + row * 2. + margin;
    let single = Grid::new([800., height - 1.], true, false, true, 31);
    let double = Grid::new([800., height], true, false, true, 31);

    assert_eq!(single.size, single.columns);
    assert_eq!(double.size, double.columns * 2);
    assert!(single.columns < double.columns);
    assert!(double.card[1] >= row);
}

#[test]
fn neither_a_preferred_island_size_nor_the_pager_forces_an_extra_page() {
    let filtered = Grid::new([800., 430.], true, false, true, 3);
    assert_eq!(filtered.size, filtered.columns);

    let fit = Grid::new([800., 430.], true, false, true, 12);
    assert!(!fit.paged);
    assert_eq!(fit.size, 12);
    assert!(fit.card[0] >= MEASURE_ISLAND_COMPACT_MIN);
    assert!(filtered.card[0] > fit.card[0]);
    assert!(filtered.card[1] > fit.card[1]);

    let next = Grid::new([800., 430.], true, false, true, 13);
    assert!(next.paged);
    assert!(next.size < 13);
    assert_eq!(next.range(next.size, 13), next.size..13);
}

#[test]
fn a_narrow_panel_can_drop_to_one_column_and_desktop_keeps_its_capacity() {
    let narrow = Grid::new([240., 660.], true, true, false, 8);
    assert_eq!(narrow.columns, 1);
    assert_eq!(narrow.card[0], narrow.width);

    let zoomed = Grid::measure([390., 260.], true, true, true, 31, |_| true);
    assert_eq!(zoomed.size, zoomed.columns);
    assert!(zoomed.card[1] >= island_caption_height(true) + logical::CONTROL_TOUCH_MIN_TARGET);

    let regular = Grid::new([1180., 880.], false, false, true, 31);
    let dense = Grid::new([1180., 880.], false, true, true, 31);
    assert_eq!((regular.columns, regular.size), (6, 18));
    assert_eq!((dense.columns, dense.size), (8, 32));
}

#[test]
fn a_phone_shows_two_rows_and_a_very_short_page_drops_the_strip() {
    let phone = Grid::new([800., 400.], true, false, true, 7);
    assert_eq!(phone.size / phone.columns, 2);
    assert!(phone.strip > 0. && !phone.paged);

    let paged = Grid::new([800., 400.], true, false, true, 31);
    assert_eq!(paged.size / paged.columns, 2);
    assert!(paged.strip > 0. && paged.paged);

    let short = Grid::new(
        [700., MEASURE_COMPACT_STRIP_PAGE - 1.],
        true,
        false,
        true,
        7,
    );
    assert_eq!(short.strip, 0.);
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
}

#[test]
fn card_counts_only_abbreviate_past_ninety_nine() {
    for (count, expected) in [
        (0, "0"),
        (1, "1"),
        (9, "9"),
        (10, "10"),
        (99, "99"),
        (100, "99+"),
        (usize::MAX, "99+"),
    ] {
        assert_eq!(CardCounts::display(count), expected);
    }
}

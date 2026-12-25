use super::*;

#[cfg(not(target_os = "android"))]
#[test]
fn library_uses_the_same_gutter_on_both_sides_of_the_old_breakpoint() {
    for (width, scale, edge) in [
        (1280., 1., 40.),
        (1300., 1., 40.),
        (1301., 1., 40.),
        (1600., 1.25, 50.),
        (1920., 1., 80.),
    ] {
        for height in [480., 1030.] {
            let shelf = Shelf::new(px(width), px(height), scale, false);
            assert_eq!(shelf.padding * scale, px(edge));

            let cols = shelf.columns as f32;
            let used = shelf.card * cols + shelf.gap * (cols - 1.);
            assert!((f32::from(used) - (width - 2. * edge)).abs() < 0.01);
        }
    }
}

#[test]
fn cards_fit_the_safe_area_and_never_expand_to_fill_sparse_rows() {
    for (w, h, scale, cols) in [
        (1280., 800., 1., 4.),
        (1280., 480., 1., 5.),
        (860., 384., 1., 3.),
        (640., 360., 1.2, 2.),
        (420., 300., 1.3, 1.),
    ] {
        let shelf = Shelf::new(px(w), px(h), scale, false);
        let body = px(w) - shelf.padding * (2. * scale);
        assert_eq!(shelf.columns, cols as usize);
        assert!(shelf.card * cols + shelf.gap * (cols - 1.) <= body);
        assert!(shelf.card * (cols + 1.) + shelf.gap * cols > body);
        assert!(shelf.card <= px(376.) * scale);
        assert!(shelf.scene <= px(if h <= 580. { 120. } else { 175. }));
    }
}

#[test]
fn a_partial_grid_row_never_repeats_or_drops_an_instance() {
    for width in [420., 856., 1280., 1440., 2130.] {
        let shelf = Shelf::new(px(width), px(740.), 1., false);
        for n in [0_usize, 1, 5, 16, 481, 1000] {
            let rows = n.div_ceil(shelf.columns);
            let indices = (0..rows).flat_map(|row| shelf.indices(row, n));
            assert!(indices.eq(0..n));
            assert!(shelf.indices(rows, n).is_empty());
        }
    }
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_library_pages_follow_the_viewport_and_keep_the_anchor_visible() {
    let grid = |w, h, scale| {
        let size = (px(w) * scale, px(h) * scale);
        let shelf = Shelf::new(size.0, size.1, scale, false);
        Grid::new(size.0, size.1, scale, shelf)
    };

    let wide = grid(1440., 900., 1.);
    assert!(wide.wide);
    assert_eq!(wide.size, 10);
    assert_eq!(wide.range(0, 0), 0..0);
    assert_eq!(wide.range(10, 23), 10..20);
    assert_eq!(wide.range(20, 23), 20..23);
    assert_eq!(wide.range(20, 19), 10..19);
    assert_eq!(grid(1440., 900., 1.25).size, wide.size);

    let short = grid(1280., 480., 1.);
    assert!(!short.wide);
    assert_eq!(short.size, 4);
    assert!(short.range(10, 23).contains(&10));
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_cards_match_the_reference_at_each_scale() {
    for scale in [1., 1.25, 1.5] {
        let width = px(1440.) * scale;
        let height = px(900.) * scale;
        let shelf = Shelf::new(width, height, scale, false);
        let grid = Grid::new(width, height, scale, shelf);

        assert_eq!(grid.padding * scale + grid.left, px(496.) * scale);
        assert_eq!(grid.card, px(440.) * scale);
        assert_eq!(grid.row, px(114.) * scale);
        assert_eq!(grid.row_gap, px(12.) * scale);
        assert_eq!(grid.gap, px(16.) * scale);
        assert_eq!(grid.columns, 2);
        assert_eq!(grid.size, 10);
    }
}

#[cfg(not(target_os = "android"))]
#[test]
fn desktop_library_never_exceeds_five_rows_or_skips_items() {
    for (width, columns) in [(700., 1), (980., 2), (1440., 2), (1920., 2)] {
        let height = px(1600.);
        let shelf = Shelf::new(px(width), height, 1., false);
        let grid = Grid::new(px(width), height, 1., shelf);
        assert_eq!(grid.columns, columns);
        assert_eq!(grid.size, 5 * columns);

        let pages = (0..23).step_by(grid.size).flat_map(|i| grid.range(i, 23));
        assert!(pages.eq(0..23));
    }
}

#[cfg(not(target_os = "android"))]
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

#[cfg(not(target_os = "android"))]
#[test]
fn card_counts_reserve_both_numbers_before_shortening_labels() {
    for scale in [1., 1.25, 1.5] {
        for width in [338., 360., 389., 390., 440.] {
            for stretch in [1., 3.] {
                let card = px(width) * scale;
                let stats = CardCounts::new(card, scale, |text, size, _| {
                    if text == "99+" {
                        px(24.) * scale
                    } else {
                        size * (text.chars().count() as f32 * stretch)
                    }
                });
                assert_eq!(stats.number, px(24.) * scale);
                assert!(stats.mods > px(0.) && stats.saves > px(0.));

                let fixed = px(CardCounts::text_left(width) + 89. - 3.) * scale;
                let controls = (px(26.) * scale + stats.gap + stats.number) * 2.;
                assert!(fixed + controls + stats.mods + stats.saves <= card + px(0.01));
                if width == 440. && stretch == 1. {
                    assert_eq!(stats.saves_label, tr!("游戏存档"));
                }
            }
        }
    }
}

#[test]
fn narrow_cards_reserve_the_count_at_the_same_size_as_desktop() {
    for scale in [1., 1.25, 1.5] {
        let measure = |text: &str, size: Pixels, _: gpui_kit::FontWeight| {
            let units = match text {
                "0" | "2" => 0.6,
                "99+" => 1.8,
                _ => 2.,
            };
            size * units
        };
        let desktop = CardCounts::new(px(360.) * scale, scale, measure);
        for track in [56., 63., 74.] {
            for values in [["0", "2"], ["99+", "99+"]] {
                let track = px(track) * scale;
                let counts = CardCounts::phone(track, scale, values, measure);
                assert_eq!(counts.font, desktop.font);
                assert_eq!(counts.mods, counts.saves);
                let used = px(14.) * scale + counts.gap + counts.number;
                let used = if counts.mods > px(0.) {
                    used + counts.gap + counts.mods
                } else {
                    used
                };
                assert!(used <= track);
            }
        }
    }
}

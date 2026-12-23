use super::*;

fn instance(id: ItemId) -> Instance {
    Instance::new(
        id,
        format!("World {id}"),
        "1.21.4".into(),
        Loader::Vanilla,
        None,
    )
}

#[test]
fn unchanged_rows_keep_measurements_and_reordering_preserves_the_anchor() {
    let mut rows = Rows::default();
    let focus = HashMap::new();
    let (a, b, c) = (instance(1), instance(2), instance(3));
    let initial = [(0, &a), (1, &b), (2, &c)];

    assert!(rows.sync(&initial, &focus, px(61.)));
    let top = ListOffset {
        item_ix: 1,
        offset_in_item: px(7.),
    };
    rows.scroll.scroll_to(top);
    assert!(!rows.sync(&initial, &focus, px(61.)));
    assert_eq!(rows.scroll.logical_scroll_top(), top);
    assert!(rows.sync(&[(1, &b), (0, &a), (2, &c)], &focus, px(61.)));
    assert_eq!(
        rows.scroll.logical_scroll_top(),
        ListOffset { item_ix: 0, ..top }
    );
    assert_eq!(rows.order[0], (1, b.id));
}

#[test]
fn filtering_resets_position_even_when_the_result_count_is_unchanged() {
    let mut rows = Rows::default();
    let focus = HashMap::new();
    let (a, b, c) = (instance(1), instance(2), instance(3));

    rows.sync(&[(0, &a), (1, &b)], &focus, px(61.));
    rows.scroll.scroll_to(ListOffset {
        item_ix: 1,
        offset_in_item: px(8.),
    });
    rows.reset_scroll();
    let result = [(1, &b), (2, &c)];
    assert!(rows.sync(&result, &focus, px(61.)));
    assert_eq!(rows.order, [(1, b.id), (2, c.id)]);
    assert_eq!(rows.scroll.logical_scroll_top(), ListOffset::default());
    assert!(rows.sync(&result, &focus, px(49.)));
    assert_eq!(rows.scroll.item_count(), 2);
    assert!(rows.sync(&[], &focus, px(49.)));
    assert_eq!(rows.scroll.item_count(), 0);
    rows.reset_scroll();
    assert!(rows.sync(&result, &focus, px(49.)));
    assert_eq!(rows.scroll.logical_scroll_top(), ListOffset::default());
}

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

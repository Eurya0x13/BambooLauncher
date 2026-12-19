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

#[test]
fn narrow_instance_table_returns_space_to_the_name_column() {
    let metadata = |width| {
        let columns = Columns::for_width(px(width));
        columns.version + columns.loader + columns.status
    };
    assert_eq!(metadata(480.), px(240.));
    assert!(metadata(628.) < px(264.));
    assert_eq!(metadata(1048.), px(368.));
    assert_eq!(metadata(1440.), px(368.));
}

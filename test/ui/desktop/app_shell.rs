use gpui_kit::{Edges, px};

use super::{
    Route,
    navigation::preview_owner,
    render::{sheet_insets, workspace_insets},
};
use crate::design_system::tokens::page_size;
use crate::desktop::page_scaffold::WorkspaceLayout;

#[test]
fn download_switches_preserve_previews_until_leaving_the_flow() {
    for preview in [Route::PackUpdate(1), Route::ExportInstances] {
        for route in [preview, Route::Download(2), Route::Download(3), preview] {
            assert_eq!(preview_owner(route, preview), preview);
        }

        assert_ne!(preview_owner(Route::Instances, preview), preview);
        assert_ne!(preview_owner(Route::Detail(1), preview), preview);
    }
}

#[test]
fn overlapping_safe_edges_count_once_before_scale_and_layout() {
    let safe = Edges {
        left: px(32.),
        right: px(8.),
        top: px(10.),
        bottom: px(12.),
    };
    let bar = Edges {
        left: px(8.),
        right: px(24.),
        top: px(18.),
        bottom: px(0.),
    };
    let edges = workspace_insets(safe, bar);
    assert_eq!((edges.left, edges.right), (px(32.), px(24.)));
    assert_eq!((edges.top, edges.bottom), (px(18.), px(12.)));

    let height = px(720.) - edges.top - edges.bottom;
    let layout = |scale| WorkspaceLayout::new(px(1080.), height, edges.left, edges.right, scale);
    assert_eq!(layout(1.).width, px(1024.));
    assert!(!layout(1.).compact);
    assert!(layout(1.25).compact);
    assert!(!layout(1.).compact);
}

#[test]
fn the_sheet_keeps_a_margin_where_no_system_inset_covers_it() {
    let safe = Edges {
        left: px(28.),
        right: px(0.),
        top: px(16.),
        bottom: px(34.),
    };
    let gap = px(8.);
    let open = sheet_insets(safe, px(240.), px(8.), gap);
    assert_eq!((open.left, open.right), (px(268.), gap));
    assert_eq!((open.top, open.bottom), (px(24.), px(34.)));

    // The launch page hides the sidebar, so the sheet takes its room.
    let whole = sheet_insets(safe, px(0.), px(8.), gap);
    assert_eq!(whole.left, px(36.));
}

#[test]
fn pages_measure_the_sheet_instead_of_the_window() {
    let edges = Edges {
        left: px(76.),
        right: px(8.),
        top: px(16.),
        bottom: px(8.),
    };
    for (width, height) in [(800., 360.), (600., 300.), (360., 800.), (857., 620.)] {
        let client = gpui_kit::size(px(width), px(height));
        let page = page_size(client, edges);
        assert_eq!(page, gpui_kit::size(px(width - 84.), px(height - 24.)));
    }

    let transient = gpui_kit::size(px(20.), px(10.));
    assert_eq!(page_size(transient, edges), gpui_kit::size(px(1.), px(1.)));
}

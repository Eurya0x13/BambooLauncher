// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiDropdown(content) measures its child at rest. Controls own their gestures.
use super::*;

pub fn icon_popover(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    width: Pixels,
    trigger: impl FnOnce(bool) -> Div + 'static,
    content: impl FnOnce(&App) -> Div + 'static,
) -> AnyElement {
    Picker {
        id: id.into(),
        trigger: Box::new(move |state, _| trigger(state.open).into_any_element()),
        anchor: Some(Anchor::TopRight),
        group: None,
        icon: Some(icon),
        width,
        fixed_ink: true,
        title: Some(title.into()),
        rows: 0,
        searchable: false,
        build: Build::Content(Box::new(content)),
    }
    .into_any_element()
}

pub(super) fn panel(
    state: Shared,
    popup: Handle,
    requested: Pixels,
    now: Instant,
    body: Div,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mut s = state.borrow_mut();
    s.popup = Some(popup);
    let layout = Layout::new(window, s.anchor, 0, false, 0, true);
    let width = (f32::from(requested) * layout.scale).min(layout.max_width);
    let measured = s.measured_height;
    let height = measured
        .map_or(layout.available, f32::from)
        .min(layout.available);
    let up = s.anchor.center().y > window.viewport_size().height * 0.5;
    let mut view = s.panel_frame([width, height], up, now, cx.reduce_motion(), window);
    drop(s);
    let frame = &mut view.frame;
    if frame.done {
        return div();
    }
    if frame.active {
        window.request_animation_frame();
    }
    // The first prepaint measures wrapped rows without showing a full-sized flash.
    // Never feed scaled line wraps back into the destination height.
    if measured.is_none() {
        frame.content_scale = 1.;
        frame.content = 0.;
    }
    let zoom = frame.content_scale.max(0.01);
    let cache = state.clone();
    let contents = column()
        .absolute()
        .left(px((frame.width - width * zoom) * 0.5))
        .top(px((frame.height - height * zoom) * 0.5))
        .w(px(width * zoom))
        .opacity(frame.content)
        .child(body.w_full().max_h(px(layout.available * zoom)))
        .when(zoom == 1., |panel| {
            panel.on_children_prepainted(move |children, window, _| {
                let Some(child) = children.first() else {
                    return;
                };
                let height = child.size.height;
                let mut s = cache.borrow_mut();
                if height > px(0.) && s.measured_height != Some(height) {
                    s.measured_height = Some(height);
                    window.request_animation_frame();
                }
            })
        });
    view.wrap(state, false, contents, cx)
}

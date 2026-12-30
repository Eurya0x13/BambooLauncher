// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiLightbox, with a loaded-image thumbnail as the shared transition source.
mod gesture;

use crate::design_system::{
    ALERT_PRIORITY, Button, ButtonVariant, Continuous as _, Curve, IconName, MotionPreset,
    MotionSpring, palette, tokens::*,
};
use gesture::Motion;
use gpui_kit::base::{DeferredPopover, GlobalState, actions::Cancel};
use gpui_kit::{
    App, Bounds, Context, ElementId, FocusHandle, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Pixels, Point, RenderImage, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, anchored,
    deferred, div, img, point, px, size,
};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Instant};

#[derive(IntoElement)]
pub struct Lightbox {
    id: ElementId,
    images: Vec<Arc<RenderImage>>,
    label: SharedString,
}

impl Lightbox {
    pub fn new(
        id: impl Into<ElementId>,
        image: Arc<RenderImage>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            images: vec![image],
            label: label.into(),
        }
    }

    pub fn additional_images(mut self, images: impl IntoIterator<Item = Arc<RenderImage>>) -> Self {
        self.images.extend(images);
        self
    }
}

// ProjectImages already deduplicates decoded images in completion order. The
// viewer holds them strongly, so a missing or reordered prefix means the source
// changed. Never mix two projects just because their trigger IDs are identical.
fn sync_images(
    current: &mut Vec<Arc<RenderImage>>,
    loaded: &[Arc<RenderImage>],
    closing: bool,
) -> bool {
    let Some(new) = loaded.strip_prefix(current.as_slice()) else {
        return false;
    };
    if !closing {
        current.extend_from_slice(new);
    }
    true
}

struct Viewer {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    controls: [FocusHandle; 4],
    previous: Option<FocusHandle>,
    images: Vec<Arc<RenderImage>>,
    index: usize,
    open: MotionSpring,
    motion: Motion,
    listeners: Option<([Subscription; 3], DeferredPopover)>,
}

#[derive(Clone, Copy)]
enum Action {
    Close(Option<f32>),
    Zoom(Option<Point<Pixels>>),
    Next,
    Previous,
}

fn next_focus(count: usize, current: Option<usize>, back: bool) -> usize {
    if back {
        (current.unwrap_or(0) + count - 1) % count
    } else {
        current.map_or(0, |i| (i + 1) % count)
    }
}

impl Viewer {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            bounds: Rc::default(),
            focus: cx.focus_handle(),
            controls: std::array::from_fn(|_| cx.focus_handle()),
            previous: None,
            images: vec![],
            index: 0,
            open: MotionSpring::rest(0.),
            motion: Motion::default(),
            listeners: None,
        }
    }

    fn show(&mut self, images: Vec<Arc<RenderImage>>, window: &mut Window, cx: &mut Context<Self>) {
        self.previous = window.focused(cx);
        self.focus.focus(window, cx);
        self.images = images;
        self.index = 0;
        self.motion = Motion::default();
        self.open.aim(
            1.,
            Instant::now(),
            MotionPreset::Present,
            cx.reduce_motion(),
        );
        let blur = cx.on_focus_out(&self.focus, window, |viewer, _, _, cx| {
            viewer.motion.cancel(Instant::now(), cx.reduce_motion());
            cx.notify();
        });
        let active = cx.observe_window_activation(window, |viewer, window, cx| {
            if !window.is_window_active() {
                viewer.motion.cancel(Instant::now(), cx.reduce_motion());
                cx.notify();
            }
        });
        let weak = cx.weak_entity();
        // Consume Escape before the parent dialog's dismiss binding.
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let _ = weak.update(cx, |viewer, cx| {
                if !viewer.focus.contains_focused(window, cx) {
                    return;
                }
                if event.keystroke.key == "tab" {
                    let controls = if viewer.images.len() > 1 {
                        &viewer.controls[..]
                    } else {
                        &viewer.controls[2..]
                    };
                    let next = next_focus(
                        controls.len(),
                        controls.iter().position(|f| f.is_focused(window)),
                        event.keystroke.modifiers.shift,
                    );
                    controls[next].focus(window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                let action = match event.keystroke.key.as_str() {
                    "escape" => Action::Close(None),
                    "right" => Action::Next,
                    "left" => Action::Previous,
                    "+" | "=" | "-" | "space" | "enter" if viewer.focus.is_focused(window) => {
                        Action::Zoom(None)
                    }
                    _ => return,
                };
                viewer.act(action, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            });
        });
        // Android Back dispatches Cancel rather than an Escape keystroke.
        // Keep registration alive through exit, including repeated Back events.
        let popup = GlobalState::register_deferred_popover(cx);
        self.listeners = Some(([keys, blur, active], popup));
        cx.notify();
    }

    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.target() == 0. {
            return;
        }
        match action {
            Action::Close(speed) => {
                let now = Instant::now();
                let reduce = cx.reduce_motion();
                if let Some(speed) = speed {
                    self.open
                        .fling(0., now, MotionPreset::Settle, speed, reduce);
                } else {
                    self.open.aim(0., now, MotionPreset::Settle, reduce);
                }
                self.motion.close(now, reduce);
            }
            Action::Zoom(at) => self
                .motion
                .zoom(at, window.viewport_size(), cx.reduce_motion()),
            Action::Previous | Action::Next if self.images.len() > 1 => {
                let count = self.images.len();
                let increment = if matches!(action, Action::Next) {
                    1
                } else {
                    count - 1
                };
                self.index = (self.index + increment) % count;
                self.motion = Motion::default();
            }
            _ => return,
        }
        cx.notify();
    }

    fn presentation(
        &mut self,
        loaded: &[Arc<RenderImage>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<f32> {
        if self.images.is_empty() {
            return None;
        }
        if !sync_images(&mut self.images, loaded, self.open.target() == 0.) {
            self.open = MotionSpring::rest(0.);
            self.motion = Motion::default();
        }
        let now = Instant::now();
        let reduce = cx.reduce_motion();
        let open = self.open.sample(now, reduce);
        let moving = self.motion.sample(now, reduce);
        if self.open.running() || (moving && self.open.target() != 0.) {
            window.request_animation_frame();
        } else if self.open.target() == 0. {
            self.images.clear();
            self.listeners = None;
            if let Some(previous) = self.previous.take()
                && self.focus.contains_focused(window, cx)
            {
                previous.focus(window, cx);
            }
            return None;
        }
        Some(open.max(0.))
    }

    fn overlay(
        &self,
        open: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let viewport = window.viewport_size();
        let image = self.images[self.index].clone();
        let s = image.size(0);
        let aspect = s.width.0.max(1) as f32 / s.height.0.max(1) as f32;
        let threshold = ui_length(METRIC_LIGHTBOX_DISMISS).to_pixels(window.rem_size());
        let width = viewport.width.min(viewport.height * aspect);
        let fit = size(width, width / aspect);
        let (rect, veil) = self
            .motion
            .frame(self.bounds.get(), viewport, fit, threshold, open);
        let button = |id, label, glyph, action| {
            let index = match action {
                Action::Previous => 0,
                Action::Next => 1,
                Action::Zoom(_) => 2,
                Action::Close(_) => 3,
            };
            Button::icon_only(id, label, glyph)
                .track_focus(&self.controls[index])
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(move |viewer, _, window, cx| viewer.act(action, window, cx)))
        };
        let multiple = self.images.len() > 1;
        let (label, glyph) = if self.motion.zoomed() {
            (tr!("缩小"), IconName::Minus)
        } else {
            (tr!("放大"), IconName::Plus)
        };
        let tools = crate::row()
            .occlude()
            .absolute()
            .right(ui_length(SPACE_S3))
            .top(ui_length(SPACE_S3))
            .bg(palette(cx).surface)
            .g2(Curve::Panel)
            .gap_0()
            .opacity(open.clamp(0., 1.))
            .children(multiple.then(|| {
                button(
                    "previous",
                    tr!("上一张"),
                    IconName::ChevronLeft,
                    Action::Previous,
                )
            }))
            .children(multiple.then(|| {
                TEXT_CAPTION.apply(div().child(format!("{}/{}", self.index + 1, self.images.len())))
            }))
            .children(
                multiple
                    .then(|| button("next", tr!("下一张"), IconName::ChevronRight, Action::Next)),
            )
            .child(button("zoom", label, glyph, Action::Zoom(None)))
            .child(button(
                "close",
                tr!("关闭预览"),
                IconName::Close,
                Action::Close(None),
            ));
        let content = div()
            .id("lightbox-overlay")
            .track_focus(&self.focus)
            .role(Role::Dialog)
            .on_action(cx.listener(|viewer, _: &Cancel, window, cx| {
                viewer.act(Action::Close(None), window, cx);
                cx.stop_propagation();
            }))
            .aria_label(tr!("查看图片"))
            .occlude()
            .relative()
            .overflow_hidden()
            .w(viewport.width)
            .h(viewport.height)
            .bg(gpui_kit::hsla(0.62, 0.2, 0.069, 0.92 * veil))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                img(image)
                    .absolute()
                    .left(rect.left())
                    .top(rect.top())
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .object_fit(ObjectFit::Contain),
            )
            .child(gesture::surface(rect, fit, threshold, cx))
            .child(tools);
        deferred(anchored().position(point(px(0.), px(0.))).child(content))
            .with_priority(ALERT_PRIORITY)
    }
}

impl RenderOnce for Lightbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let viewer = window.with_element_namespace(self.id.clone(), |window| {
            window.use_keyed_state("lightbox", cx, |_, cx| Viewer::new(cx))
        });
        let (bounds, overlay) = viewer.update(cx, |state, cx| {
            let overlay = state
                .presentation(&self.images, window, cx)
                .map(|open| state.overlay(open, window, cx));
            (state.bounds.clone(), overlay)
        });
        let active = overlay.is_some();
        let image = img(self.images[0].clone())
            .size(ui_length(ICON_LARGE))
            .flex_none()
            .object_fit(ObjectFit::Contain);
        let trigger = Button::with_content("preview", self.label, image)
            .padding(Pixels::ZERO, Pixels::ZERO)
            .full_width()
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, window, cx| {
                viewer.update(cx, |state, cx| state.show(self.images.clone(), window, cx));
            });
        div()
            .relative()
            .flex_none()
            .size(ui_length(BUTTON_MEDIUM))
            .on_children_prepainted(move |children, _, _| {
                if let Some(rect) = children.first() {
                    bounds.set(*rect);
                }
            })
            .child(
                div()
                    .size_full()
                    .opacity(if active { 0. } else { 1. })
                    .child(trigger),
            )
            .id(self.id)
            .children(overlay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only the identity of each decoded image is needed, never its pixel data.
    fn image() -> Arc<RenderImage> {
        Arc::new(RenderImage::new(Vec::new()))
    }

    #[test]
    fn delayed_images_join_once_in_source_order_without_replacing_the_current_image() {
        let images = [image(), image(), image()];
        let mut current = images[..1].to_vec();
        assert!(sync_images(&mut current, &images[..2], false));
        let selected = current[1].clone();
        for _ in 0..3 {
            assert!(sync_images(&mut current, &images, false));
            assert_eq!(current.len(), 3);
            assert!(Arc::ptr_eq(&selected, &current[1]));
            assert!(Arc::ptr_eq(&images[2], &current[2]));
        }
    }

    #[test]
    fn exit_freezes_the_gallery_and_replacements_cannot_reuse_a_shared_thumbnail() {
        let images = [image(), image(), image()];
        let mut current = images[..2].to_vec();
        assert!(sync_images(&mut current, &images, true));
        assert_eq!(current.len(), 2);
        assert!(!sync_images(&mut current, &images[..1], false));
        assert!(!sync_images(&mut current, &images[1..], false));
        let other = [images[0].clone(), images[2].clone(), images[1].clone()];
        assert!(!sync_images(&mut current, &other, false));
        assert!(Arc::ptr_eq(&images[1], &current[1]));
    }

    #[test]
    fn focus_cycles_within_visible_actions() {
        for count in [2, 4] {
            assert_eq!(super::next_focus(count, None, false), 0);
            assert_eq!(super::next_focus(count, None, true), count - 1);
            assert_eq!(super::next_focus(count, Some(0), true), count - 1);
            assert_eq!(super::next_focus(count, Some(count - 1), false), 0);
        }
    }
}

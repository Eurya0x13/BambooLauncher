use std::{sync::Arc, time::Instant};

use gpui_kit::{
    Context, HitboxBehavior, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    ObjectFit, ParentElement, Render, RenderImage, ScrollSource, Styled, StyledImage,
    TouchDragEvent, TouchPhase, Window, canvas, div, img, prelude::FluentBuilder as _, px,
};

use crate::{
    motion::Slot,
    terrain::{Shot, World},
};

use super::{Signal, Stage, pointer_look, still, wheel_scale};

fn picture(dest: Slot, image: Arc<RenderImage>, opacity: f32) -> gpui_kit::Img {
    img(image)
        .absolute()
        .left(px(dest.x))
        .top(px(dest.y))
        .w(px(dest.width))
        .h(px(dest.height))
        .opacity(opacity)
        .object_fit(ObjectFit::Fill)
}

fn tiled(mut layer: gpui_kit::Div, frame: &super::Frame, fade: f32) -> gpui_kit::Div {
    let dest = frame.slot;
    let region = |r: Slot| Slot {
        x: dest.x + r.x * dest.width,
        y: dest.y + r.y * dest.height,
        width: r.width * dest.width,
        height: r.height * dest.height,
    };

    // Clip the backing image to panel interiors. Drawing it under
    // live transparent pixels would leave trails in the sky.
    for rect in &frame.hidden {
        let r = region(*rect);
        let local = Slot {
            x: dest.x - r.x,
            y: dest.y - r.y,
            ..dest
        };
        layer = layer.child(
            div()
                .absolute()
                .overflow_hidden()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.width))
                .h(px(r.height))
                .child(picture(local, frame.image.image.clone(), fade)),
        );
    }
    for (rect, piece) in &frame.live {
        layer = layer.child(picture(region(*rect), piece.image.clone(), fade));
    }
    layer
}

impl super::ParkedScene {
    /// Reuse the original atlas bindings, including partially refreshed regions.
    pub fn paint(&self) -> gpui_kit::Div {
        let layer = div().absolute().inset_0().overflow_hidden();
        if self.frame.live.is_empty() {
            layer.child(picture(
                self.frame.slot,
                self.frame.image.image.clone(),
                self.alpha,
            ))
        } else {
            tiled(layer, &self.frame, self.alpha)
        }
    }
}

impl Render for Stage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tick(window, cx);
        if self.failed && self.frame.is_some() {
            self.clear(window, cx);
            self.clear_blur(window, cx);
        }

        self.defocus(window, cx);
        let slot = self.slot();
        let mut layer = div().absolute().inset_0().overflow_hidden();
        let fade = self.arrival();
        let waiting = self.cue.is_some() || self.frame.is_none() && self.ghost.is_some();
        let covered = !waiting && fade >= 1.;
        if covered || self.failed {
            self.clear_ghost(window, cx);
        }

        if let Some(ghost) = &self.ghost {
            let rest = if waiting {
                1.
            } else if self.placement.gathering {
                1. - fade * fade
            } else {
                1. - fade
            };
            layer = layer.child(picture(ghost.slot, ghost.image.image.clone(), rest));
        }

        if waiting && !self.failed {
            return layer;
        }

        if self.entry != super::Entry::Poster && fade < 1. {
            window.request_animation_frame();
        }

        if (self.frame.is_none() || fade < 1.)
            && (self.entry == super::Entry::Poster || self.failed)
        {
            let world = self.placement.world;
            let night = self.placement.night >= 0.5;
            let art = div()
                .relative()
                .size_full()
                .child(if matches!(world, World::Island { .. }) {
                    crate::thumbnail::Thumbnail {
                        card_shadow: false,
                        id: "stage-poster".into(),
                        world,
                        night,
                        scale: 0.88,
                        shift: 0.,
                    }
                    .into_any_element()
                } else {
                    let height = slot.height.min(slot.width * 15. / 16.) * 0.96;
                    let width = height * 16. / 15.;
                    img(still(world, night, false))
                        .absolute()
                        .left(px((slot.width - width) * 0.5))
                        .top(px((slot.height - height) * 0.5))
                        .w(px(width))
                        .h(px(height))
                        .object_fit(ObjectFit::Fill)
                        .into_any_element()
                })
                .absolute()
                .left(px(slot.x))
                .top(px(slot.y))
                .w(px(slot.width))
                .h(px(slot.height))
                .opacity(1. - fade * fade * f32::from(self.frame.is_some()));
            layer = layer.child(art);
            if self.frame.is_some() {
                window.request_animation_frame();
            }
        }
        let mut pin_size = None;
        if let Some(frame) = &self.frame {
            if frame.live.is_empty() || self.blurred.is_some() {
                let image = self.blurred.as_ref().unwrap_or(&frame.image.image);
                // Keep translating the live texture through landing. The last GPU
                // frame in flight can still carry the previous screen coordinates.
                let translate = self.placement.flight.is_some()
                    || !self.transition.compact
                        && !self.placement.full
                        && !self.transition.moving();
                let dest = if translate
                    && frame.slot.width == slot.width
                    && frame.slot.height == slot.height
                {
                    slot
                } else {
                    frame.slot
                };
                layer = layer.child(picture(dest, image.clone(), fade));
                if self.blurred.is_none() && !frame.image.is_gpu() {
                    pin_size = Some(image.size(0));
                }
            } else {
                layer = tiled(layer, frame, fade);
                if self.blurred.is_none() && frame.live.len() == 1 && !frame.live[0].1.is_gpu() {
                    pin_size = Some(frame.live[0].1.image.size(0));
                }
            }
        }
        if let Some(size) = pin_size
            && let Some(pin) = self.pin_for(size, window, cx)
        {
            layer = layer.child(picture(
                Slot {
                    x: 0.,
                    y: 0.,
                    width: 1.,
                    height: 1.,
                },
                pin,
                1.,
            ));
        }

        if self.failed || !self.placement.accepts_input() {
            return layer;
        }
        if self.rig.shot == Shot::Panorama
            && let (Some(shot), Some(frame)) = (self.hot, &self.frame)
            && let Some([x, y]) = frame.projection.anchor(shot)
        {
            use bamboo_design::{
                design_system::{
                    Continuous as _, Curve, palette,
                    tokens::{SPACE_S1, TEXT_CAPTION},
                },
                i18n::text,
            };
            let tone = palette(cx);
            let label = match shot {
                Shot::Fox => text("近看小狐"),
                Shot::Pond => text("近看野鸭"),
                Shot::Cabin => text("走近山顶"),
                Shot::Panorama => "",
            };
            let label = if let Some(names) = frame.projection.names
                && shot != Shot::Panorama
            {
                text(names[shot as usize - 1])
            } else {
                label
            };
            let width = if label.is_ascii() { 124. } else { 76. };
            let appear = match self.hot_at {
                Some(at) if !cx.reduce_motion() => {
                    let t = (at.elapsed().as_secs_f32() / 0.18).min(1.);
                    if t < 1. {
                        window.request_animation_frame();
                    }
                    crate::motion::rise(t)
                }
                _ => 1.,
            };

            layer = layer.child(
                div()
                    .absolute()
                    .left(px(
                        slot.x + (x - width * 0.5).clamp(0., (slot.width - width).max(0.))
                    ))
                    .top(px(slot.y + (y - 51.).max(0.) + (1. - appear) * 6.))
                    .w(px(width))
                    .text_center()
                    .py(SPACE_S1)
                    .line_height(TEXT_CAPTION.line_height)
                    .text_size(TEXT_CAPTION.size)
                    .opacity(appear)
                    .bg(tone.text)
                    .g2(Curve::Chip)
                    .text_color(tone.canvas)
                    .shadow_md()
                    .child(label),
            );
        }

        let stage = cx.weak_entity();
        let surface_bounds = if self.placement.overview_only {
            slot.left_rail()
        } else {
            slot
        };
        let surface = div()
            .id("home-terrain")
            .absolute()
            .left(px(surface_bounds.x))
            .top(px(surface_bounds.y))
            .w(px(surface_bounds.width))
            .h(px(surface_bounds.height))
            .cursor(gpui_kit::CursorStyle::OpenHand)
            .when(self.hot.is_some(), |el| el.cursor_pointer())
            .when(self.drag.is_some(), |el| {
                el.cursor(gpui_kit::CursorStyle::ClosedHand)
            })
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, cx| {
                        let _ = stage.update(cx, |this, _| this.bounds = bounds);
                        let touch = stage.clone();
                        let mouse_hit = hitbox.clone();
                        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                            if !phase.bubble() {
                                return;
                            }

                            let _ = touch.update(cx, |this, cx| {
                                if e.phase == TouchPhase::Started {
                                    if window.default_prevented() || !hitbox.is_hovered(window) {
                                        return;
                                    }
                                    this.begin(e.start_position, false, true, cx);
                                }
                                if this.drag.is_none() {
                                    return;
                                }
                                window.prevent_default();
                                cx.stop_propagation();
                                if e.phase != TouchPhase::Cancelled {
                                    this.drag_to(e.position, cx);
                                }
                                match e.phase {
                                    TouchPhase::Ended => this.end(Some(e.position), cx),
                                    TouchPhase::Cancelled => this.end(None, cx),
                                    _ => {}
                                }
                            });
                        });

                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if !phase.capture() || !window.is_window_active() {
                                return;
                            }
                            let _ = stage.update(cx, |this, cx| {
                                if e.pressed_button.is_some() {
                                    this.drag_to(e.position, cx);
                                    return;
                                }

                                let hot = mouse_hit
                                    .is_hovered(window)
                                    .then(|| this.hit(e.position, false))
                                    .flatten();
                                if this.hot != hot {
                                    this.hot = hot;
                                    this.interrupt();
                                    this.dirty = true;
                                    this.hot_at = hot.map(|_| Instant::now());
                                    cx.notify();
                                }
                                if this.accepts_look(window, cx)
                                    && let Some(look) =
                                        pointer_look(e.position, window.viewport_size())
                                {
                                    this.rig.look(look);
                                }
                            });
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_scroll(cx.listener(|this, e: &gpui_kit::ScrollEvent, _, cx| {
                if e.source == ScrollSource::Pointer {
                    let d = f32::from(e.delta.pixel_delta(px(42.)).y);
                    this.zoom(e.position, wheel_scale(d), false, cx);
                    cx.stop_propagation();
                }
            }))
            .on_pinch(cx.listener(|this, e: &gpui_kit::PinchEvent, _, cx| {
                match e.phase {
                    TouchPhase::Started => {
                        this.drag = None;
                        this.hot = None;
                        this.rig.stop();
                        if !this.placement.full && !this.placement.overview_only {
                            cx.emit(Signal::Expand);
                        }
                        this.pinch = Some(e.position);
                        cx.notify();
                    }
                    TouchPhase::Moved => {
                        this.zoom(e.position, 1. + e.delta, true, cx);
                        this.pinch = Some(e.position);
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => this.pinch = None,
                }
                cx.stop_propagation();
            }));

        let mut surface = surface;
        for button in [MouseButton::Left, MouseButton::Right] {
            surface = surface
                .on_mouse_down(
                    button,
                    cx.listener(move |this, e: &gpui_kit::MouseDownEvent, window, cx| {
                        let pan = (this.placement.full || this.placement.overview_only)
                            && (button == MouseButton::Right || e.modifiers.shift);
                        this.begin(e.position, pan, window.last_input_was_touch(), cx);
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(|this, e: &gpui_kit::MouseUpEvent, _, cx| {
                        this.end(Some(e.position), cx);
                    }),
                )
                .on_mouse_up_out(button, cx.listener(|this, _, _, cx| this.end(None, cx)));
        }

        layer.child(surface)
    }
}

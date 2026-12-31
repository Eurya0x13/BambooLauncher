//! Placement, icon handoff and dismissal shared by lists and custom content.
use super::*;

pub(super) struct PanelFrame {
    pub(super) frame: picker_motion::Frame,
    pub(super) target: Point<Pixels>,
    width: f32,
    height: f32,
    scale: f32,
}

impl Session {
    pub(super) fn panel_frame(
        &mut self,
        [width, height]: [f32; 2],
        up: bool,
        now: Instant,
        reduced: bool,
        window: &Window,
    ) -> PanelFrame {
        let scale = f32::from(window.rem_size()) / 16.;
        let pad = f32::from(SPACE_S2) * scale;
        let anchor = self.anchor;
        let placement = self.placement_bounds();
        let deadline = self.closing.filter(|&time| now >= time || reduced);
        if let Some(time) = deadline {
            self.morph.set_closing(time.min(now), true, reduced);
        }
        let closing = deadline.is_some();
        self.morph
            .set_anchor(anchor.size.width.into(), anchor.size.height.into());
        // Use the popover host's resolved position, including edge clamping.
        // Only the first layout has no placement yet.
        let gap = if self.icon.is_some() {
            -anchor.size.height
        } else {
            px(pad)
        };
        let target = self.target.unwrap_or_else(|| {
            gpui_kit::point(
                anchor.right() - px(width),
                if up {
                    placement.top() - px(height) - gap
                } else {
                    anchor.bottom() + gap
                },
            )
        });
        let up = self.target.map_or(up, |pos| pos.y < anchor.top());
        let pointer = self
            .pointer
            .filter(|_| self.drag.dragging())
            .map(|p| ((p.x - target.x).into(), (p.y - target.y).into()));
        let safe_top = crate::safe_area::safe_insets(window).0.top + SPACE_S3 * scale;
        self.morph.set_view(
            (anchor.center().x - target.x).into(),
            (anchor.center().y - target.y).into(),
            (safe_top - target.y).into(),
            pointer,
        );
        let mut frame = self
            .morph
            .frame(now, closing, reduced, up, width, height, scale);
        if let Some(group) = self.group {
            // The host already right-aligns its content on this frame. A cached
            // target can still describe the previous window size during layout.
            let span = f32::from(group.width);
            frame.width = frame.width.min(span);
            frame.x = frame.x.clamp(width - span, width - frame.width);
        }
        PanelFrame {
            frame,
            target,
            width,
            height,
            scale,
        }
    }
}

impl PanelFrame {
    pub(super) fn wrap(self, state: Shared, owns_anchor: bool, contents: Div, cx: &App) -> Div {
        let Self {
            frame,
            width,
            height,
            scale,
            ..
        } = self;
        let zoom = frame.content_scale.max(0.01);
        let retiring = state.borrow().closing.is_some();
        let icon = state.borrow().icon.clone();
        let ink = palette(cx).text;
        let background = surface::layer(&frame, owns_anchor, scale, &state, cx);
        let panel = div()
            .absolute()
            .left(px(frame.x))
            .top(px(frame.y))
            .w(px(frame.width))
            .h(px(frame.height))
            .opacity(frame.opacity)
            .overflow_hidden()
            .child(crate::design_system::scaled_panel(contents, zoom));
        let glyph = icon.filter(|_| frame.glyph > 0.).map(|name| {
            let size = px(frame.anchor_width.min(frame.anchor_height));
            let ratio =
                f32::from(crate::design_system::tokens::ICON_MEDIUM) / f32::from(BUTTON_MEDIUM);
            crate::row()
                .absolute()
                .justify_center()
                .left(px(frame.anchor_x))
                .top(px(frame.anchor_y))
                .size(size)
                .text_color(ink)
                .opacity(frame.glyph)
                .child(crate::design_system::sized_icon(name, size * ratio / scale))
        });
        let root = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(background)
            .children(glyph)
            .child(panel);
        if retiring {
            return root;
        }
        let outside = state.clone();
        let guard = state.clone();
        let root = root.child(
            canvas(
                |_, window, _| {
                    let bounds = Bounds::new(Point::default(), window.viewport_size());
                    window.insert_hitbox(bounds, gpui_kit::HitboxBehavior::Normal)
                },
                move |bounds, hit, window, _| {
                    let check = guard.clone();
                    bamboo_design::pointer::hold_and_menu::backdrop(
                        &hit,
                        window,
                        move |event, window, cx| {
                            // An expanded target outside the popover may
                            // belong to the page. Keep the dismissal shield.
                            let at = event.position;
                            let mut s = check.borrow_mut();
                            if s.closing.is_some() || bounds.contains(&at) {
                                return false;
                            }
                            // The primary side of a split action gets its
                            // original press even when the menu is showing.
                            if s.anchor.contains(&at) {
                                if !s.menu_hit(at) {
                                    s.close(false, cx.reduce_motion());
                                    window.refresh();
                                }
                                return false;
                            }
                            true
                        },
                        move |window, cx| {
                            let mut s = guard.borrow_mut();
                            if s.closing.is_none() {
                                s.close(false, cx.reduce_motion());
                                window.refresh();
                            }
                        },
                    );
                },
            )
            .absolute()
            .inset_0(),
        );
        root.on_mouse_down_out(move |e, window, cx| {
            // Only secondary buttons still use native outside presses.
            if e.button == MouseButton::Left {
                return;
            }
            let consumed =
                outside
                    .borrow_mut()
                    .outside_press(e.position, e.button, cx.reduce_motion());
            window.refresh();
            if consumed {
                cx.stop_propagation();
            }
        })
        .capture_key_down(move |e, window, cx| {
            if e.keystroke.key == "escape" && state.borrow().closing.is_none() {
                state.borrow_mut().close(false, cx.reduce_motion());
                window.refresh();
                cx.stop_propagation();
            }
        })
    }
}

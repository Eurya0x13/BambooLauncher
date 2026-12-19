use super::{model::Pose, *};
use gpui_kit::{
    HitboxBehavior, MouseButton, MouseExitEvent, MouseMoveEvent, Point, Render, RenderImage,
    TouchDragEvent, TouchPhase, canvas,
};

pub(super) const DEFAULT_VIEW: (f32, f32) = (0., 0.);

pub(super) fn stage_height(height: f32) -> f32 {
    if height < 400. {
        return (height - 230.).clamp(88., 128.);
    }
    (height - if height < 620. { 314. } else { 282. }).clamp(128., 284.)
}

pub(super) struct Player {
    atlas: Arc<image::RgbaImage>,
    model: Model,
    cape: Option<Arc<skin::CapeTexture>>,
    reset: Option<(Instant, (f32, f32))>,
    view: (f32, f32),
    gaze: (f32, f32),
    drag: Option<Point<Pixels>>,
    frame: Option<Arc<RenderImage>>,
    dirty: bool,
}

impl Player {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_release_in(window, |this, window, cx| {
            if let Some(old) = this.frame.take() {
                cx.drop_image(old, Some(window));
            }
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.drag = None;
                this.look((0., 0.), cx);
            }
        })
        .detach();
        Self {
            atlas: Arc::default(),
            model: Model::Classic,
            cape: None,
            reset: None,
            view: DEFAULT_VIEW,
            gaze: (0., 0.),
            drag: None,
            frame: None,
            dirty: true,
        }
    }

    pub(super) fn select(
        &mut self,
        preview: Option<&Preview>,
        cape: Option<Arc<skin::CapeTexture>>,
        cx: &mut Context<Self>,
    ) {
        self.atlas = preview.map(|p| p.atlas.clone()).unwrap_or_default();
        self.model = preview.map(|p| p.skin.model).unwrap_or(Model::Classic);
        self.cape = cape;
        self.dirty = true;
        cx.notify();
    }

    // Return from the automatic cape pose, but keep a manually adjusted view.
    pub(super) fn leave_cape_view(&mut self, cx: &mut Context<Self>) {
        if self.view == (std::f32::consts::PI + DEFAULT_VIEW.0, DEFAULT_VIEW.1) {
            self.view = DEFAULT_VIEW;
            self.reset = None;
            self.dirty = true;
            cx.notify();
        }
    }

    pub(super) fn show_back(&mut self, cx: &mut Context<Self>) {
        self.reset = None;
        self.view = (std::f32::consts::PI + DEFAULT_VIEW.0, DEFAULT_VIEW.1);
        self.gaze = (0., 0.);
        self.dirty = true;
        cx.notify();
    }

    fn begin_rotation(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.look((0., 0.), cx);
        self.reset = None;
        self.drag = Some(position);
    }

    fn rotate_to(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(last) = self.drag else { return };
        if position == last {
            return;
        }
        let scale = 16. / f32::from(window.rem_size());
        self.view.0 += f32::from(position.x - last.x) * 0.023 * scale;
        self.view.1 =
            (self.view.1 + f32::from(position.y - last.y) * 0.012 * scale).clamp(-0.85, 0.85);
        self.drag = Some(position);
        self.dirty = true;
        cx.notify();
    }

    fn look(&mut self, gaze: (f32, f32), cx: &mut Context<Self>) {
        if self.gaze != gaze {
            self.gaze = gaze;
            self.dirty = true;
            cx.notify();
        }
    }

    // Coalesce input into the next paint. The atlas is already decoded, so
    // switching skins needs neither a worker round-trip nor a second redraw.
    fn update_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.atlas.is_empty() || (!self.dirty && self.reset.is_none()) {
            return;
        }
        self.dirty = false;
        let now = Instant::now();
        if let Some((start, delta)) = self.reset {
            let p = (now.duration_since(start).as_secs_f32() / MOTION_NORMAL.as_secs_f32()).min(1.);
            let remaining = (1. - p).powi(3);
            self.view = (
                DEFAULT_VIEW.0 + delta.0 * remaining,
                DEFAULT_VIEW.1 + delta.1 * remaining,
            );
            if p >= 1. {
                self.reset = None;
            }
        }
        let pose = Pose {
            yaw: self.view.0,
            pitch: self.view.1,
            gaze: self.gaze,
        };
        let image = model::render(
            &self.atlas,
            self.model,
            self.cape.as_deref().map(skin::CapeTexture::rgba),
            pose,
        );
        let frame = Arc::new(RenderImage::new(vec![image::Frame::new(image)]));
        if let Some(old) = self.frame.replace(frame) {
            cx.drop_image(old, Some(window));
        }
        if self.reset.is_some() {
            window.request_animation_frame();
        }
    }
}
impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if cx.reduce_motion() && self.gaze != (0., 0.) {
            self.gaze = (0., 0.);
            self.dirty = true;
        }
        self.update_frame(window, cx);
        let player = cx.weak_entity();
        let height = f32::from(window.viewport_size().height) * 16. / f32::from(window.rem_size());
        let side = ui_length(px(stage_height(height)));
        let stage = div()
            .id("player-stage")
            .w_full()
            .h(side)
            .flex()
            .justify_center()
            .items_center()
            .overflow_hidden()
            .relative()
            .cursor_pointer()
            // Listen during window capture, even over siblings. The listener
            // lives only for frames where the preview is actually painted.
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        // Claim only drags starting on the visible stage. Elsewhere
                        // the page scroll and wardrobe long presses keep priority.
                        let touch = player.clone();
                        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                            if !phase.bubble() {
                                return;
                            }
                            if e.phase == TouchPhase::Started {
                                if window.default_prevented() || !hitbox.is_hovered(window) {
                                    return;
                                }
                                window.prevent_default();
                                cx.stop_propagation();
                                let _ = touch.update(cx, |this, cx| {
                                    this.begin_rotation(e.start_position, cx)
                                });
                            } else {
                                let _ = touch.update(cx, |this, cx| {
                                    if this.drag.is_none() {
                                        return;
                                    }
                                    if e.phase != TouchPhase::Cancelled {
                                        this.rotate_to(e.position, window, cx);
                                    }
                                    if matches!(e.phase, TouchPhase::Ended | TouchPhase::Cancelled)
                                    {
                                        this.drag = None;
                                    }
                                });
                            }
                        });
                        let exit = player.clone();
                        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                            if phase.capture() {
                                let _ = exit.update(cx, |this, cx| this.look((0., 0.), cx));
                            }
                        });
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if !phase.capture()
                                || !window.is_window_active()
                                || e.pressed_button.is_some()
                            {
                                return;
                            }
                            let _ = player.update(cx, |this, cx| {
                                if this.reset.is_some() || this.drag.is_some() || cx.reduce_motion()
                                {
                                    return;
                                }
                                let center = bounds.center();
                                let unit = f32::from(bounds.size.height).max(1.);
                                let x = f32::from(e.position.x - center.x) / unit;
                                let y = f32::from(e.position.y - center.y) / unit + 0.29;
                                this.look((x.atan() * 0.31, -y.atan() * 0.20), cx);
                            });
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(self.frame.clone().map(|frame| img(frame).size(side)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui_kit::MouseDownEvent, _, cx| {
                    this.begin_rotation(e.position, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    this.rotate_to(e.position, window, cx);
                }
            }));
        column().w_full().gap(SPACE_S1).child(stage).child(
            row()
                .justify_between()
                .child(TEXT_CAPTION.apply(muted(tr!("拖动旋转"), cx)))
                .child(
                    Button::new("player-reset", tr!("重置视角"))
                        .tile()
                        .size(ControlSize::Small)
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.gaze = (0., 0.);
                            if cx.reduce_motion() {
                                this.reset = None;
                                this.view = DEFAULT_VIEW;
                            } else {
                                let yaw = this.view.0 - DEFAULT_VIEW.0;
                                this.reset = Some((
                                    Instant::now(),
                                    (yaw.sin().atan2(yaw.cos()), this.view.1 - DEFAULT_VIEW.1),
                                ));
                            }
                            this.dirty = true;
                            cx.notify();
                        })),
                ),
        )
    }
}

use super::{
    model::{self, Action, Motion, Pose},
    *,
};
use gpui_kit::{MouseButton, MouseMoveEvent, Point, Render, RenderImage, canvas};
use std::{cell::Cell, rc::Rc};

const DEFAULT_VIEW: (f32, f32) = (-0.48, 0.18);

pub(super) struct Player {
    atlas: Arc<image::RgbaImage>,
    model: Model,
    cape: Option<Arc<skin::CapeTexture>>,
    action: Action,
    start: Instant,
    from: Motion,
    shown: Motion,
    reset: Option<(Instant, (f32, f32))>,
    view: (f32, f32),
    drag: Option<Point<Pixels>>,
    gaze: (f32, f32),
    center: Rc<Cell<Point<Pixels>>>,
    frame: Option<Arc<RenderImage>>,
    rendering: bool,
    dirty: bool,
    reduced: bool,
}

impl Player {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_release_in(window, |this, window, cx| {
            if let Some(old) = this.frame.take() {
                cx.drop_image(old, Some(window));
            }
        })
        .detach();
        cx.observe_window_activation(window, |_, _, cx| cx.notify())
            .detach();
        Self {
            atlas: Arc::default(),
            model: Model::Classic,
            cape: None,
            action: Action::Idle,
            start: Instant::now(),
            from: Motion::sample(Action::Idle, 0.),
            shown: Motion::sample(Action::Idle, 0.),
            reset: None,
            view: DEFAULT_VIEW,
            drag: None,
            gaze: (0., 0.),
            center: Rc::default(),
            frame: None,
            rendering: false,
            dirty: true,
            reduced: false,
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

    // At most one CPU frame in flight. Only this view schedules its next frame.
    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reduced != cx.reduce_motion() {
            self.reduced = cx.reduce_motion();
            self.dirty = true;
        }
        let active = window.is_window_active() && !self.reduced;
        if self.rendering || self.atlas.is_empty() || (!active && !self.dirty) {
            return;
        }
        self.rendering = true;
        self.dirty = false;
        let atlas = self.atlas.clone();
        let atlas_key = atlas.clone();
        let model = self.model;
        let cape = self.cape.clone();
        let now = Instant::now();
        let t = now.duration_since(self.start).as_secs_f32();
        let motion = if self.reduced {
            Motion::sample(self.action, 0.24)
        } else {
            self.from.blend(
                Motion::sample(self.action, t),
                t / MOTION_NORMAL.as_secs_f32(),
            )
        };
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
            motion,
            gaze: if self.reduced { (0., 0.) } else { self.gaze },
        };
        let executor = cx.background_executor().clone();
        let job = executor.spawn(async move {
            let image = model::render(
                &atlas,
                model,
                cape.as_deref().map(skin::CapeTexture::rgba),
                pose,
            );
            Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
        });
        let interval = executor.timer(Duration::from_millis(if active { 33 } else { 0 }));
        cx.spawn_in(window, async move |view, cx| {
            let frame = job.await;
            interval.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.rendering = false;
                if Arc::ptr_eq(&this.atlas, &atlas_key) {
                    this.shown = motion;
                    if let Some(old) = this.frame.replace(frame) {
                        cx.drop_image(old, Some(window));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.schedule(window, cx);
        let center = self.center.clone();
        // Keep the action picker next to the model on short landscape windows.
        let height = f32::from(window.viewport_size().height) * 16. / f32::from(window.rem_size());
        let side = ui_length(px((height - 354.).clamp(128., 284.)));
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
            .child(
                canvas(
                    move |bounds, _, _| center.set(bounds.center()),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .children(self.frame.clone().map(|frame| img(frame).size(side)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui_kit::MouseDownEvent, _, _| {
                    this.reset = None;
                    this.drag = Some(e.position);
                    this.gaze = (0., 0.);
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
            .on_hover(cx.listener(|this, hover: &bool, _, _| {
                if !*hover {
                    this.gaze = (0., 0.);
                }
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                let scale = 16. / f32::from(window.rem_size());
                if let Some(last) = this.drag
                    && e.pressed_button == Some(MouseButton::Left)
                {
                    this.view.0 += f32::from(e.position.x - last.x) * 0.023 * scale;
                    this.view.1 = (this.view.1 + f32::from(e.position.y - last.y) * 0.012 * scale)
                        .clamp(-0.85, 0.85);
                    this.drag = Some(e.position);
                    this.dirty = true;
                    cx.notify();
                } else {
                    let center = this.center.get();
                    this.gaze = (
                        (f32::from(e.position.x - center.x) * 0.003 * scale).clamp(-0.38, 0.38),
                        (-f32::from(e.position.y - center.y) * 0.002 * scale).clamp(-0.26, 0.26),
                    );
                }
            }));
        let actions = [
            (Action::Idle, tr!("待机")),
            (Action::Walk, tr!("行走")),
            (Action::Run, tr!("奔跑")),
            (Action::Wave, tr!("挥手")),
            (Action::Jump, tr!("跳跃")),
            (Action::Sneak, tr!("潜行")),
        ];
        column()
            .w_full()
            .gap(SPACE_S1)
            .child(stage)
            .child(
                row()
                    .justify_between()
                    .child(TEXT_CAPTION.apply(muted(tr!("拖动旋转"), cx)))
                    .child(
                        Button::new("player-reset", tr!("重置视角"))
                            .tile()
                            .size(ControlSize::Small)
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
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
            .child(div().grid().grid_cols(3).gap(SPACE_S1).children(
                actions.into_iter().enumerate().map(|(i, (action, label))| {
                    Button::with_content(
                        ("pose", i),
                        label,
                        TEXT_LABEL.apply(div().w_full().text_center().child(label)),
                    )
                    .tile()
                    .padding(SPACE_S1, SPACE_S1)
                    .size(ControlSize::Small)
                    .full_width()
                    .variant(ButtonVariant::Ghost)
                    .selected(self.action == action)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.action == action {
                            return;
                        }
                        this.from = this.shown;
                        this.action = action;
                        this.start = Instant::now();
                        this.dirty = true;
                        cx.notify();
                    }))
                }),
            ))
    }
}

use super::*;
use crate::design_system::{SliderEvent, SliderState, square_slider};
use gpui_kit::{AppContext as _, Entity, FocusHandle};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Range {
    Width,
    Height,
    Size,
    Opacity,
    Pad,
    Deadzone,
}

impl Range {
    fn list(target: Target, w: &TouchWidget, details: bool) -> &'static [Self] {
        use Range::*;
        match target {
            Target::Settings => &[],
            Target::Input => &[Size, Opacity],
            Target::Widget(_) if details && w.kind == WidgetKind::Joystick => &[Pad, Deadzone],
            Target::Widget(_) if details => &[Pad],
            Target::Widget(_)
                if w.shape == WidgetShape::Circle || w.kind == WidgetKind::Joystick =>
            {
                &[Size, Opacity]
            }
            Target::Widget(_) => &[Width, Height, Opacity],
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Width => tr!("宽度"),
            Self::Height => tr!("高度"),
            Self::Size => tr!("大小"),
            Self::Opacity => tr!("不透明度"),
            Self::Pad => tr!("隐形热区外扩"),
            Self::Deadzone => tr!("摇杆死区"),
        }
    }

    fn limits(self, target: Target, widget: &TouchWidget) -> (f32, f32) {
        match self {
            Self::Pad => (0., 24.),
            Self::Deadzone => (8., 45.),
            Self::Opacity => (15., 100.),
            _ if target == Target::Input => (32., 80.),
            _ if widget.kind == WidgetKind::Joystick => (84., 220.),
            _ => (32., 160.),
        }
    }

    fn value(self, w: &TouchWidget) -> f32 {
        match self {
            Self::Width | Self::Size => w.width,
            Self::Height => w.height,
            Self::Opacity => w.opacity * 100.,
            Self::Pad => w.hitbox_pad,
            Self::Deadzone => w.deadzone * 100.,
        }
        .round()
    }

    fn apply(self, editor: &mut Editor, value: f32, canvas: Canvas) {
        let Some(w) = editor.selected_widget() else {
            return;
        };
        if self.value(&w) == value || !value.is_finite() {
            return;
        }
        match self {
            Self::Width => editor.resize(value, w.height, canvas),
            Self::Height => editor.resize(w.width, value, canvas),
            Self::Size => editor.resize(value, value, canvas),
            Self::Opacity => editor.edit(|w| w.opacity = value / 100.),
            Self::Pad => editor.edit(|w| w.hitbox_pad = value),
            Self::Deadzone => editor.edit(|w| w.deadzone = value / 100.),
        };
    }
}

pub(super) struct Field {
    kind: Range,
    state: Entity<SliderState>,
    focus: FocusHandle,
}

pub(super) struct Preview {
    kind: Range,
    before: TouchWidget,
    drawing: Editor,
}

impl Field {
    fn new(
        kind: Range,
        target: Target,
        widget: &TouchWidget,
        window: &Window,
        cx: &mut Context<ControlsEditor>,
    ) -> Self {
        let (min, max) = kind.limits(target, widget);
        let state = cx.new(|_| {
            SliderState::new()
                .min(min)
                .max(max)
                .step(1.)
                .default_value(kind.value(widget))
        });
        cx.subscribe_in(&state, window, move |view, source, event, window, cx| {
            let inspector = &view.inspector;
            if !view.accepts(inspector.generation)
                || !inspector.fields.iter().any(|f| f.state == *source)
            {
                return;
            }
            let Some(before) = view.model.selected_widget() else {
                return;
            };
            let canvas = view.sync_viewport(window).area;
            let previous = view.inspector.preview.take();
            match event {
                SliderEvent::Change(value) => {
                    if kind.value(&before) != value.end() {
                        let mut preview = previous
                            .filter(|p| p.kind == kind && p.before == before)
                            .unwrap_or_else(|| Preview {
                                kind,
                                before,
                                drawing: view.model.preview(),
                            });
                        // Each sample starts at the saved geometry. In particular, a
                        // resize clipped at the edge must not drift on reversal.
                        preview.drawing.begin_edit();
                        preview
                            .drawing
                            .edit(|widget| widget.clone_from(&preview.before));
                        kind.apply(&mut preview.drawing, value.end(), canvas);
                        view.inspector.preview = Some(preview);
                    }
                }
                SliderEvent::Release(value) => kind.apply(&mut view.model, value.end(), canvas),
            }
            cx.notify();
        })
        .detach();
        Self {
            kind,
            state,
            focus: cx.focus_handle(),
        }
    }

    pub(super) fn row(&self, widget: &TouchWidget, cx: &App) -> Div {
        let title = self.kind.title();
        let units = match self.kind {
            Range::Opacity | Range::Deadzone => "%",
            _ => " dp",
        };
        let value = self.state.read(cx).value().end();
        let slider = square_slider(&self.state, &self.focus, title)
            .commit_on_release(self.kind.value(widget));
        SettingRow::slider(title, "", format!("{value:.0}{units}"), slider, cx)
    }
}

impl Inspector {
    pub(in crate::controls_editor) fn preview<'a>(&'a self, model: &'a Editor) -> &'a Editor {
        self.preview.as_ref().map_or(model, |p| &p.drawing)
    }

    pub(super) fn sync_fields(
        &mut self,
        target: Target,
        widget: &TouchWidget,
        window: &mut Window,
        cx: &mut Context<ControlsEditor>,
    ) {
        let kinds = Range::list(target, widget, self.details);
        if !self.fields.iter().map(|f| f.kind).eq(kinds.iter().copied()) {
            self.preview = None;
            self.fields = kinds
                .iter()
                .map(|&kind| Field::new(kind, target, widget, window, cx))
                .collect();
            return;
        }

        // A blur, undo or interrupted drag can retire the preview without Release.
        if let Some(p) = &self.preview
            && (!window.is_window_active()
                || &p.before != widget
                || !self.fields.iter().any(|f| {
                    f.kind == p.kind && f.state.read(cx).value().end() != p.kind.value(widget)
                }))
        {
            self.preview = None;
        }
        for field in &self.fields {
            let current = field.kind.value(widget);
            if !self.preview.as_ref().is_some_and(|p| p.kind == field.kind)
                && field.state.read(cx).value().end() != current
            {
                field
                    .state
                    .update(cx, |state, cx| state.set_value(current, window, cx));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamboo_core::touch_controls::TouchControlsStore;

    #[test]
    fn fixed_controls_never_expose_regular_button_ranges() {
        let w = TouchWidget::default();
        for advanced in [true, false] {
            assert!(Range::list(Target::Settings, &w, advanced).is_empty());
            assert_eq!(
                Range::list(Target::Input, &w, advanced),
                [Range::Size, Range::Opacity]
            );
        }
        assert_eq!(Range::Size.limits(Target::Input, &w), (32., 80.));
    }

    #[test]
    fn a_preview_is_detached_and_release_is_a_single_undo() {
        let mut model = Editor::new(TouchControlsStore::default(), "zh-CN");
        model.select(Some(Target::Input));
        let before = model.selected_widget().unwrap();
        let canvas = Canvas::new(800., 360., 1.);
        let mut preview = model.preview();
        Range::Size.apply(&mut preview, 72., canvas);
        assert_eq!(preview.selected_widget().unwrap().width, 72.);
        assert!(!model.dirty());
        Range::Size.apply(&mut model, 72., canvas);
        assert!(model.undo());
        assert_eq!(model.selected_widget(), Some(before));
        assert!(!model.dirty());
    }
}

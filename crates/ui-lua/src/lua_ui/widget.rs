use std::{cell::RefCell, rc::Rc};

use gpui_kit::base::Button;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, BoxShadow, Context, Entity, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, point, px, transparent_black,
};
use mlua::{AnyUserData, Function, Lua, LuaSerdeExt, Result, Table, UserData, Value};

use crate::design_system::tokens::{
    BUTTON_MEDIUM, ICON_MEDIUM, LINEAR_TRACK_HEIGHT, RADIUS_NONE, SPACE_S1, SPACE_S3,
    STROKE_CONTROL, STROKE_FOCUS, TEXT_BODY, TEXT_LABEL,
};
use crate::design_system::{
    Continuous as _, InputEvent, InputState, checkbox, elastic_viewport, loading_spinner, palette,
    progress_fill, toggle,
};

use super::LuaView;
use super::binding::{Binding, Scalar, State};
use super::fields::{Selector, Slider};
use super::style::{Color, Style};

#[derive(Clone)]
pub(super) struct Widget(Rc<Node>);

impl UserData for Widget {}

impl Widget {
    fn new(kind: Kind, style: Style) -> Self {
        Self(Rc::new(Node { id: 0, kind, style }))
    }

    pub(super) fn from_userdata(data: &AnyUserData) -> Result<Self> {
        Ok(data.borrow::<Self>()?.clone())
    }

    pub(super) fn needs_polling(&self) -> bool {
        match &self.0.kind {
            Kind::Layout { children, .. } => children.iter().any(Self::needs_polling),
            Kind::Text { text } => text.needs_polling(),
            Kind::Button {
                label, disabled, ..
            } => label.needs_polling() || disabled.needs_polling(),
            Kind::Check { disabled, .. } => disabled.needs_polling(),
            Kind::Select(select) => select.needs_polling(),
            Kind::Progress { fraction, .. } => fraction.needs_polling(),
            Kind::Input(_) | Kind::Slider(_) => false,
        }
    }

    pub(super) fn mount(
        &mut self,
        next: &mut usize,
        window: &mut Window,
        cx: &mut Context<LuaView>,
    ) -> Result<()> {
        let node = Rc::make_mut(&mut self.0);
        node.id = *next;
        *next += 1;

        match &mut node.kind {
            Kind::Layout { children, .. } => {
                for child in children {
                    child.mount(next, window, cx)?;
                }
            }
            Kind::Input(input) => input.mount(window, cx)?,
            Kind::Select(select) => select.mount(window, cx)?,
            Kind::Slider(slider) => slider.mount(window, cx)?,
            _ => {}
        }

        Ok(())
    }

    pub(super) fn refresh(
        &mut self,
        window: &mut Window,
        cx: &mut Context<LuaView>,
        update: &mut Update,
    ) {
        let result = match &mut Rc::make_mut(&mut self.0).kind {
            Kind::Layout { children, .. } => {
                for child in children {
                    child.refresh(window, cx, update);
                }

                return;
            }
            Kind::Text { text } => text.refresh(),
            Kind::Button {
                label, disabled, ..
            } => {
                update.record(label.refresh());
                disabled.refresh()
            }
            Kind::Input(input) => input.refresh(window, cx),
            Kind::Select(select) => select.refresh(window, cx),
            Kind::Slider(slider) => slider.refresh(window, cx),
            Kind::Check {
                checked,
                value,
                disabled,
                ..
            } => {
                update.record(value.get().boolean().map(|next| {
                    let changed = *checked != next;
                    *checked = next;
                    changed
                }));
                disabled.refresh()
            }
            Kind::Progress { fraction, .. } => fraction.refresh(),
        };
        update.record(result);
    }

    pub(super) fn render(&self, window: &Window, cx: &Context<LuaView>) -> AnyElement {
        self.0.render(window, cx)
    }
}

#[derive(Default)]
pub(super) struct Update {
    pub(super) changed: bool,
    pub(super) error: Option<mlua::Error>,
}

impl Update {
    fn record(&mut self, result: Result<bool>) {
        match result {
            Ok(changed) => self.changed |= changed,
            Err(error) => {
                self.error.get_or_insert(error);
            }
        }
    }
}

#[derive(Clone)]
struct Node {
    id: usize,
    kind: Kind,
    style: Style,
}

#[derive(Clone, Copy)]
enum Layout {
    Box,
    Scroll,
    Row,
    Column,
}

#[derive(Clone)]
enum Kind {
    Layout {
        layout: Layout,
        children: Vec<Widget>,
    },
    Text {
        text: Binding<String>,
    },
    Button {
        label: Binding<String>,
        disabled: Binding<bool>,
        on_click: Function,
        hover: Option<Color>,
        pressed: Option<Color>,
    },
    Input(Editor),
    Select(Selector),
    Slider(Slider),
    Check {
        label: SharedString,
        switch: bool,
        disabled: Binding<bool>,
        checked: bool,
        value: State,
        on_change: Option<Function>,
    },
    Progress {
        label: SharedString,
        fraction: Binding<Option<f32>>,
        fill: Option<Color>,
    },
}

impl Node {
    fn render(&self, window: &Window, cx: &Context<LuaView>) -> AnyElement {
        let colors = palette(cx);
        match &self.kind {
            Kind::Layout { layout, children } => {
                let box_element = div().id(self.id);
                let element = match layout {
                    Layout::Box => box_element,
                    Layout::Scroll => box_element
                        .min_h_0()
                        .bg(colors.surface)
                        .border_color(colors.border),
                    Layout::Row => box_element.flex().flex_row(),
                    Layout::Column => box_element.flex().flex_col(),
                };

                let element = self
                    .style
                    .apply(element)
                    .children(children.iter().map(|child| child.render(window, cx)));
                if matches!(layout, Layout::Scroll) {
                    elastic_viewport(element).into_any_element()
                } else {
                    element.into_any_element()
                }
            }
            Kind::Text { text } => self
                .style
                .apply(div())
                .child(SharedString::from(text.value.clone()))
                .into_any_element(),
            Kind::Button {
                label,
                disabled,
                on_click,
                hover,
                pressed,
            } => {
                let label = SharedString::from(label.value.clone());
                let click = on_click.clone();
                let hover = hover.map_or(colors.surface_hover, |color| color.0);
                let pressed = pressed.map_or(colors.surface_pressed, |color| color.0);
                let button = Button::new(self.id)
                    .accessibility_label(label.clone())
                    .disabled(disabled.value)
                    .min_h(BUTTON_MEDIUM)
                    .px(SPACE_S3)
                    .bg(colors.surface)
                    .border(STROKE_CONTROL)
                    .border_color(colors.border_control)
                    .hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(pressed))
                    .focus_visible(move |style| focus_ring(style, colors.focus_ring))
                    .styles(|styles| {
                        styles.disabled(|style| {
                            style
                                .bg(colors.surface_disabled)
                                .text_color(colors.text_disabled)
                        })
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.finish_event(click.call::<()>(()), window, cx);
                    }));

                self.style
                    .apply(TEXT_LABEL.apply(button))
                    .child(label)
                    .into_any_element()
            }
            Kind::Input(input) => input.render(self.id, &self.style, window, cx),
            Kind::Select(select) => select.render(self.id, &self.style, cx),
            Kind::Slider(slider) => slider.render(&self.style),
            Kind::Check {
                label,
                switch,
                disabled,
                checked,
                value,
                on_change,
            } => {
                let value = value.clone();
                let on_change = on_change.clone();
                let on_change = cx.listener(move |view, checked: &bool, window, cx| {
                    value.set(Scalar::Boolean(*checked));
                    let result = on_change
                        .as_ref()
                        .map_or(Ok(()), |call| call.call(*checked));
                    view.finish_event(result, window, cx);
                });

                if *switch {
                    return self
                        .style
                        .apply(TEXT_LABEL.apply(div().flex().items_center().gap(SPACE_S1)))
                        .child(toggle(
                            self.id,
                            label.clone(),
                            *checked,
                            disabled.value,
                            on_change,
                        ))
                        .child(div().child(label.clone()))
                        .into_any_element();
                }

                let control = checkbox(
                    self.id,
                    label.clone(),
                    *checked,
                    false,
                    disabled.value,
                    on_change,
                )
                .min_h(BUTTON_MEDIUM)
                .justify_start()
                .gap(SPACE_S1);

                self.style
                    .apply(TEXT_LABEL.apply(control))
                    .child(div().child(label.clone()))
                    .into_any_element()
            }
            Kind::Progress {
                label,
                fraction,
                fill,
            } => {
                let bar = div()
                    .id(self.id)
                    .role(Role::ProgressIndicator)
                    .aria_label(label.clone())
                    .w_full();
                let fill = fill.map_or(colors.accent, |color| color.0);

                match fraction.value {
                    Some(fraction) => self
                        .style
                        .apply(
                            bar.h(LINEAR_TRACK_HEIGHT)
                                .border(STROKE_CONTROL)
                                .bg(colors.surface_pressed)
                                .border_color(colors.border_control),
                        )
                        .aria_min_numeric_value(0.)
                        .aria_max_numeric_value(100.)
                        .aria_numeric_value(f64::from(fraction) * 100.)
                        .overflow_hidden()
                        .child(progress_fill(self.id.into(), fraction, fill))
                        .into_any_element(),
                    None => self
                        .style
                        .apply(bar.flex().items_center().min_h(ICON_MEDIUM))
                        .child(loading_spinner(ICON_MEDIUM, cx))
                        .into_any_element(),
                }
            }
        }
    }
}

#[derive(Clone)]
struct Editor {
    label: SharedString,
    placeholder: SharedString,
    value: State,
    readonly: bool,
    on_change: Option<Function>,
    mounted: Option<MountedEditor>,
}

#[derive(Clone)]
struct MountedEditor {
    entity: Entity<InputState>,
    synced: Rc<RefCell<SharedString>>,
}

impl Editor {
    fn mount(&mut self, window: &mut Window, cx: &mut Context<LuaView>) -> Result<()> {
        let text = SharedString::from(self.value.get().text()?);
        let synced = Rc::new(RefCell::new(text.clone()));
        let entity = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(self.placeholder.clone())
                .default_value(text)
        });
        let value = self.value.clone();
        let on_change = self.on_change.clone();
        let committed = synced.clone();

        cx.subscribe_in(&entity, window, move |view, input, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value();
                *committed.borrow_mut() = text.clone();
                let text = text.to_string();
                value.set(Scalar::Text(text.clone()));
                let result = on_change.as_ref().map_or(Ok(()), |call| call.call(text));
                view.finish_event(result, window, cx);
            }
        })
        .detach();
        self.mounted = Some(MountedEditor { entity, synced });

        Ok(())
    }

    fn mounted(&self) -> &MountedEditor {
        self.mounted.as_ref().expect("input is mounted")
    }

    fn refresh(&self, window: &mut Window, cx: &mut Context<LuaView>) -> Result<bool> {
        let text = self.value.get().text()?;
        let mounted = self.mounted();
        let mut synced = mounted.synced.borrow_mut();

        // IME composition is still being edited until InputEvent::Change.
        if synced.as_ref() == text {
            return Ok(false);
        }

        *synced = SharedString::from(text);
        mounted
            .entity
            .update(cx, |input, cx| input.set_value(synced.clone(), window, cx));

        Ok(true)
    }

    fn render(
        &self,
        id: usize,
        style: &Style,
        window: &Window,
        cx: &Context<LuaView>,
    ) -> AnyElement {
        let colors = palette(cx);
        let dark = colors.canvas.l < 0.5;
        let entity = &self.mounted().entity;
        let focused = entity.read(cx).focus_handle(cx).is_focused(window);
        let bg = if focused {
            if dark {
                colors.surface.blend(colors.surface_raised.opacity(0.45))
            } else {
                colors.surface
            }
        } else {
            colors.surface_raised
        };
        let (frame, editor, curve, stroke) = style.input_parts();
        let input = Input::new(entity)
            .id(id)
            .aria_label(self.label.clone())
            .appearance(false)
            .readonly(self.readonly)
            .size_full()
            .px(SPACE_S3)
            .bg(transparent_black())
            .border_0()
            .rounded(RADIUS_NONE);
        let body = div()
            .relative()
            .w_full()
            .h(BUTTON_MEDIUM)
            .min_h(BUTTON_MEDIUM)
            .bg(bg);

        frame
            .apply(body)
            .g2_stroke(curve, stroke)
            .child(editor.apply(TEXT_BODY.apply(input)))
            .when(focused, |body| {
                body.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border(STROKE_FOCUS)
                        .border_color(colors.focus_ring)
                        .g2_stroke(curve, STROKE_FOCUS),
                )
            })
            .into_any_element()
    }
}

fn focus_ring<T: gpui_kit::Styled>(element: T, color: Hsla) -> T {
    element.shadow(vec![BoxShadow {
        color,
        spread_radius: px(2.),
        blur_radius: px(0.),
        offset: point(px(0.), px(0.)),
        inset: true,
    }])
}

pub(super) fn register(lua: &Lua, module: &Table) -> Result<()> {
    for (name, layout) in [("row", Layout::Row), ("column", Layout::Column)] {
        module.raw_set(
            name,
            lua.create_function(move |lua, (children, style): (Table, Value)| {
                let children = children
                    .sequence_values::<AnyUserData>()
                    .map(|result| Widget::from_userdata(&result?))
                    .collect::<Result<Vec<_>>>()?;

                Ok(Widget::new(
                    Kind::Layout { layout, children },
                    Style::from_lua(lua, style)?,
                ))
            })?,
        )?;
    }

    for (name, layout) in [("box", Layout::Box), ("scroll", Layout::Scroll)] {
        module.raw_set(
            name,
            lua.create_function(move |lua, (child, style): (Option<AnyUserData>, Value)| {
                let children = child
                    .as_ref()
                    .map(Widget::from_userdata)
                    .transpose()?
                    .into_iter()
                    .collect();

                Ok(Widget::new(
                    Kind::Layout { layout, children },
                    Style::from_lua(lua, style)?,
                ))
            })?,
        )?;
    }

    module.raw_set(
        "text",
        lua.create_function(|lua, (text, style): (Value, Value)| {
            Ok(Widget::new(
                Kind::Text {
                    text: Binding::new(lua, text, Scalar::text)?,
                },
                Style::from_lua(lua, style)?,
            ))
        })?,
    )?;
    module.raw_set(
        "button",
        lua.create_function(
            |lua, (label, on_click, options): (Value, Function, Option<Table>)| {
                let options = options.unwrap_or(lua.create_table()?);

                Ok(Widget::new(
                    Kind::Button {
                        label: Binding::new(lua, label, Scalar::text)?,
                        disabled: disabled(lua, &options)?,
                        on_click,
                        hover: optional_color(lua, &options, "hover")?,
                        pressed: optional_color(lua, &options, "pressed")?,
                    },
                    style(lua, &options)?,
                ))
            },
        )?,
    )?;
    module.raw_set(
        "input",
        lua.create_function(|lua, options: Table| {
            let value =
                State::from_value(lua, options.raw_get("value")?, Scalar::Text(String::new()))?;
            value.get().text()?;

            Ok(Widget::new(
                Kind::Input(Editor {
                    label: options.raw_get::<String>("label")?.into(),
                    placeholder: options
                        .raw_get::<Option<String>>("placeholder")?
                        .unwrap_or_default()
                        .into(),
                    readonly: options
                        .raw_get::<Option<bool>>("readonly")?
                        .unwrap_or_default(),
                    value,
                    on_change: options.raw_get("on_change")?,
                    mounted: None,
                }),
                style(lua, &options)?,
            ))
        })?,
    )?;

    for (name, switch) in [("checkbox", false), ("switch", true)] {
        module.raw_set(
            name,
            lua.create_function(move |lua, (label, options): (String, Option<Table>)| {
                let options = options.unwrap_or(lua.create_table()?);
                let value =
                    State::from_value(lua, options.raw_get("checked")?, Scalar::Boolean(false))?;

                Ok(Widget::new(
                    Kind::Check {
                        label: label.into(),
                        switch,
                        disabled: disabled(lua, &options)?,
                        checked: value.get().boolean()?,
                        value,
                        on_change: options.raw_get("on_change")?,
                    },
                    style(lua, &options)?,
                ))
            })?,
        )?;
    }

    module.raw_set(
        "select",
        lua.create_function(|lua, options: Table| {
            Ok(Widget::new(
                Kind::Select(Selector::new(lua, &options)?),
                style(lua, &options)?,
            ))
        })?,
    )?;
    module.raw_set(
        "slider",
        lua.create_function(|lua, options: Table| {
            Ok(Widget::new(
                Kind::Slider(Slider::new(lua, &options)?),
                style(lua, &options)?,
            ))
        })?,
    )?;
    module.raw_set(
        "progress",
        lua.create_function(|lua, (value, options): (Value, Option<Table>)| {
            let options = options.unwrap_or(lua.create_table()?);

            Ok(Widget::new(
                Kind::Progress {
                    label: options
                        .raw_get::<Option<String>>("label")?
                        .unwrap_or_else(|| "Progress".into())
                        .into(),
                    fraction: Binding::new(lua, value, Scalar::fraction)?,
                    fill: optional_color(lua, &options, "fill")?,
                },
                style(lua, &options)?,
            ))
        })?,
    )?;

    Ok(())
}

fn style(lua: &Lua, options: &Table) -> Result<Style> {
    Style::from_lua(lua, options.raw_get("style")?)
}

fn optional_color(lua: &Lua, options: &Table, key: &str) -> Result<Option<Color>> {
    lua.from_value(options.raw_get(key)?)
}

pub(super) fn disabled(lua: &Lua, options: &Table) -> Result<Binding<bool>> {
    let value: Value = options.raw_get("disabled")?;

    Binding::new(
        lua,
        if value.is_nil() {
            Value::Boolean(false)
        } else {
            value
        },
        Scalar::boolean,
    )
}

use std::collections::HashSet;

use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::component::{IndexPath, Sizable as _, Size, select::Select};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div,
};
use mlua::{Error, Function, Lua, LuaSerdeExt, Result, Table};
use serde::Deserialize;

use crate::design_system::tokens::{BUTTON_MEDIUM, RADIUS_CONTROL, STROKE_DIVIDER, TEXT_BODY};
use crate::design_system::{Choice, SelectEvent, SelectFieldState, palette, square_slider};

use super::LuaView;
use super::binding::{Binding, Scalar, State};
use super::style::Style;
use super::widget::disabled;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    value: String,
    label: String,
}

#[derive(Clone)]
pub(super) struct Selector {
    label: SharedString,
    placeholder: SharedString,
    items: Vec<Item>,
    value: State,
    disabled: Binding<bool>,
    on_change: Option<Function>,
    mounted: Option<Entity<SelectFieldState<String>>>,
}

impl Selector {
    pub(super) fn new(lua: &Lua, options: &Table) -> Result<Self> {
        let items: Vec<Item> = lua.from_value(options.raw_get("items")?)?;
        let mut keys = HashSet::with_capacity(items.len());

        if items.iter().any(|item| !keys.insert(item.value.as_str())) {
            return Err(Error::runtime("select item values must be unique"));
        }

        let select = Self {
            label: options.raw_get::<String>("label")?.into(),
            placeholder: options
                .raw_get::<Option<String>>("placeholder")?
                .unwrap_or_default()
                .into(),
            items,
            value: State::from_value(lua, options.raw_get("value")?, Scalar::Nil)?,
            disabled: disabled(lua, options)?,
            on_change: options.raw_get("on_change")?,
            mounted: None,
        };
        select.selection()?;

        Ok(select)
    }

    fn selection(&self) -> Result<Option<usize>> {
        let Some(key) = self.value.get().optional_text()? else {
            return Ok(None);
        };

        self.items
            .iter()
            .position(|item| item.value == key)
            .map(Some)
            .ok_or_else(|| Error::runtime(format!("unknown select value '{key}'")))
    }

    pub(super) fn mount(&mut self, window: &mut Window, cx: &mut Context<LuaView>) -> Result<()> {
        let selected = self.selection()?.map(IndexPath::new);
        let choices = self
            .items
            .iter()
            .map(|item| Choice::new(item.value.clone(), item.label.clone()))
            .collect();
        let entity =
            cx.new(|cx| SelectFieldState::new(choices, selected, window, cx).searchable(false));
        let value = self.value.clone();
        let on_change = self.on_change.clone();

        cx.subscribe_in(&entity, window, move |view, _, event, window, cx| {
            let SelectEvent::Confirm(next) = event;
            if value
                .get()
                .optional_text()
                .is_ok_and(|current| current == *next)
            {
                return;
            }

            value.set(next.clone().map_or(Scalar::Nil, Scalar::Text));
            let result = on_change
                .as_ref()
                .map_or(Ok(()), |callback| callback.call(next.clone()));
            view.finish_event(result, window, cx);
        })
        .detach();
        self.mounted = Some(entity);

        Ok(())
    }

    pub(super) fn needs_polling(&self) -> bool {
        self.disabled.needs_polling()
    }

    pub(super) fn refresh(
        &mut self,
        window: &mut Window,
        cx: &mut Context<LuaView>,
    ) -> Result<bool> {
        let next = self.selection()?;
        let entity = self.mounted.as_ref().expect("select is mounted");
        let value_changed =
            entity.read(cx).selected_value() != next.map(|index| &self.items[index].value);

        if value_changed {
            entity.update(cx, |state, cx| {
                state.set_selected_index(next.map(IndexPath::new), window, cx)
            });
        }

        Ok(value_changed | self.disabled.refresh()?)
    }

    pub(super) fn render(&self, id: usize, style: &Style, cx: &Context<LuaView>) -> AnyElement {
        let colors = palette(cx);
        let entity = self.mounted.as_ref().expect("select is mounted");

        style
            .apply(
                TEXT_BODY.apply(
                    Select::new(entity)
                        .id(id)
                        .placeholder(self.placeholder.clone())
                        .accessibility_label(self.label.clone())
                        .appearance(false)
                        .disabled(self.disabled.value || self.items.is_empty())
                        .with_size(Size::Large)
                        .h(BUTTON_MEDIUM)
                        .w_full()
                        .px(Size::Medium.input_px())
                        .bg(colors.surface_raised)
                        .text_color(colors.text)
                        .border(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .rounded(RADIUS_CONTROL),
                ),
            )
            .into_any_element()
    }
}

#[derive(Clone)]
pub(super) struct Slider {
    label: SharedString,
    value: State,
    min: f32,
    max: f32,
    step: f32,
    on_change: Option<Function>,
    mounted: Option<(Entity<SliderState>, FocusHandle)>,
}

impl Slider {
    pub(super) fn new(lua: &Lua, options: &Table) -> Result<Self> {
        let min = options.raw_get::<Option<f32>>("min")?.unwrap_or(0.);
        let max = options.raw_get::<Option<f32>>("max")?.unwrap_or(100.);
        let step = options.raw_get::<Option<f32>>("step")?.unwrap_or(1.);
        let range = max - min;

        if !range.is_finite()
            || range <= 0.
            || !step.is_finite()
            || step <= 0.
            || !(range / step).is_finite()
        {
            return Err(Error::runtime(
                "slider requires finite min < max and a positive, finite step",
            ));
        }

        let slider = Self {
            label: options.raw_get::<String>("label")?.into(),
            value: State::from_value(lua, options.raw_get("value")?, Scalar::Number(min.into()))?,
            min,
            max,
            step,
            on_change: options.raw_get("on_change")?,
            mounted: None,
        };
        slider.position()?;

        Ok(slider)
    }

    fn position(&self) -> Result<f32> {
        Ok(self
            .value
            .get()
            .number()?
            .clamp(self.min.into(), self.max.into()) as f32)
    }

    pub(super) fn mount(&mut self, window: &Window, cx: &mut Context<LuaView>) -> Result<()> {
        let position = self.position()?;
        let entity = cx.new(|_| {
            SliderState::new()
                .min(self.min)
                .max(self.max)
                .step(self.step)
                .default_value(position)
        });
        let value = self.value.clone();
        let on_change = self.on_change.clone();

        cx.subscribe_in(&entity, window, move |view, _, event, window, cx| {
            if let SliderEvent::Change(next) = event {
                let next = f64::from(next.end());
                value.set(Scalar::Number(next));
                let result = on_change
                    .as_ref()
                    .map_or(Ok(()), |callback| callback.call(next));
                view.finish_event(result, window, cx);
            }
        })
        .detach();
        self.mounted = Some((entity, cx.focus_handle().tab_stop(true)));

        Ok(())
    }

    pub(super) fn refresh(&self, window: &mut Window, cx: &mut Context<LuaView>) -> Result<bool> {
        let next = self.position()?;
        let (entity, _) = self.mounted.as_ref().expect("slider is mounted");

        if entity.read(cx).value().end() == next {
            return Ok(false);
        }

        entity.update(cx, |state, cx| state.set_value(next, window, cx));

        Ok(true)
    }

    pub(super) fn render(&self, style: &Style) -> AnyElement {
        let (entity, focus) = self.mounted.as_ref().expect("slider is mounted");

        style
            .apply(div().w_full().px(crate::design_system::tokens::SPACE_S2))
            .child(square_slider(entity, focus, self.label.clone()))
            .into_any_element()
    }
}

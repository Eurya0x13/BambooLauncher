mod binding;
mod fields;
mod style;
mod widget;

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::Path,
    rc::Rc,
    time::Duration,
};

use anyhow::{Context as _, Result};
use bamboo_scripting::scripting::LuaRuntime;
use gpui_kit::{
    AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, TitlebarOptions, Window, WindowBounds, WindowOptions,
    application, div, init, open_window, px, size,
};
use mlua::{AnyUserData, Lua, LuaSerdeExt as _, Table, UserData, Value};

use crate::design_system::{
    Appearance, elastic_viewport, palette, register_fonts, resolve_palette,
    tokens::{Palette, SPACE_S3, TEXT_BODY},
};
use bamboo_ui_assets::LauncherAssets;

use self::binding::{Scalar, State};
use self::widget::{Update, Widget};

#[derive(Clone)]
struct WindowSpec {
    title: SharedString,
    width: f32,
    height: f32,
    theme: Appearance,
    content: Widget,
}

impl UserData for WindowSpec {}

#[derive(Default)]
struct WindowCommands {
    close: Cell<bool>,
    theme: Cell<Option<(Palette, Palette)>>,
}

impl WindowCommands {
    fn take_palette(&self, appearance: Appearance) -> Option<Palette> {
        let (dark, light) = self.theme.take()?;

        Some(match appearance {
            Appearance::Dark => dark,
            Appearance::Light => light,
        })
    }
}

pub fn run(path: &Path) -> Result<()> {
    let source = std::fs::read(path).with_context(|| format!("Read {}", path.display()))?;
    let commands = Rc::new(WindowCommands::default());
    let data_dir = bamboo_platform::data_dir()?;
    let runtime = LuaRuntime::with_host_modules(data_dir, |lua| register(lua, commands.clone()))?;
    let spec = runtime
        .run::<AnyUserData>(&format!("@{}", path.display()), &source)
        .and_then(|value| Ok(value.borrow::<WindowSpec>()?.clone()))
        .context("Lua UI script must return a window from ui.window")?;

    if commands.close.get() {
        return Ok(());
    }

    let open_error = Rc::new(RefCell::new(None));
    let error_sink = open_error.clone();
    application().with_assets(LauncherAssets).run(move |cx| {
        init(cx);
        register_fonts(cx);

        if let Some(colors) = commands.take_palette(spec.theme) {
            spec.theme.apply_palette(colors, cx);
        } else {
            spec.theme.apply(cx);
        }

        let bounds = Bounds::centered(None, size(px(spec.width), px(spec.height)), cx);
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(spec.title),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };

        let opening = open_window(options, cx, move |window, cx| {
            cx.new(|cx| LuaView::new(runtime, spec.content, commands, window, cx))
        });
        cx.spawn(async move |cx| {
            let result = opening.await;
            cx.update(|cx| match result {
                Ok(_) => {
                    cx.on_window_closed(|cx, _| {
                        if cx.windows().is_empty() {
                            cx.quit();
                        }
                    })
                    .detach();
                    cx.activate(true);
                }
                Err(error) => {
                    *error_sink.borrow_mut() = Some(error);
                    cx.quit();
                }
            });
        })
        .detach();
    });

    match open_error.take() {
        Some(error) => Err(error).context("Open Lua UI window"),
        None => Ok(()),
    }
}

fn register(lua: &Lua, commands: Rc<WindowCommands>) -> mlua::Result<()> {
    lua.preload_module(
        "bamboo.ui",
        lua.create_function(move |lua, ()| {
            let module = lua.create_table()?;
            widget::register(lua, &module)?;
            module.raw_set(
                "state",
                lua.create_function(|_, initial: Scalar| Ok(State::new(initial)))?,
            )?;
            module.raw_set(
                "window",
                lua.create_function(|_, (options, content): (Table, AnyUserData)| {
                    let theme = match options.raw_get::<Option<String>>("theme")?.as_deref() {
                        None | Some("dark") => Appearance::Dark,
                        Some("light") => Appearance::Light,
                        _ => return Err(mlua::Error::runtime("expected theme 'dark' or 'light'")),
                    };

                    Ok(WindowSpec {
                        title: options
                            .raw_get::<Option<String>>("title")?
                            .unwrap_or_else(|| "Bamboo Launcher".into())
                            .into(),
                        width: window_dimension(&options, "width", 640.)?,
                        height: window_dimension(&options, "height", 480.)?,
                        theme,
                        content: Widget::from_userdata(&content)?,
                    })
                })?,
            )?;
            let theme_commands = commands.clone();
            module.raw_set(
                "setTheme",
                lua.create_function(move |lua, colors: Option<Table>| {
                    let colors: BTreeMap<String, String> = colors
                        .map(|table| lua.from_value(Value::Table(table)))
                        .transpose()?
                        .unwrap_or_default();
                    let resolve = |mode| {
                        resolve_palette(mode, &colors)
                            .map_err(|error| mlua::Error::runtime(format!("{error:#}")))
                    };
                    theme_commands.theme.set(Some((
                        resolve(Appearance::Dark)?,
                        resolve(Appearance::Light)?,
                    )));
                    Ok(())
                })?,
            )?;
            let close_commands = commands.clone();
            module.raw_set(
                "close",
                lua.create_function(move |_, ()| {
                    close_commands.close.set(true);
                    Ok(())
                })?,
            )?;

            Ok(module)
        })?,
    )
}

fn window_dimension(options: &Table, name: &str, default: f32) -> mlua::Result<f32> {
    let value = options.raw_get::<Option<f32>>(name)?.unwrap_or(default);
    if value.is_finite() && value > 0. {
        Ok(value)
    } else {
        Err(mlua::Error::runtime(format!(
            "window {name} must be positive and finite"
        )))
    }
}

struct LuaView {
    _runtime: LuaRuntime,
    content: Option<Widget>,
    commands: Rc<WindowCommands>,
    callback_error: Option<String>,
    binding_error: Option<String>,
}

impl LuaView {
    fn new(
        runtime: LuaRuntime,
        mut content: Widget,
        commands: Rc<WindowCommands>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let result = content.mount(&mut 0, window, cx);
        let mut view = Self {
            _runtime: runtime,
            content: result.is_ok().then_some(content),
            commands,
            callback_error: None,
            binding_error: None,
        };
        set_error(&mut view.binding_error, result);
        view.refresh(window, cx);

        if view.content.as_ref().is_some_and(Widget::needs_polling) {
            let weak = cx.weak_entity();
            window
                .spawn(cx, async move |cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;

                        if !matches!(
                            cx.update(|window, cx| {
                                weak.update(cx, |view, cx| view.refresh(window, cx))
                            }),
                            Ok(Ok(()))
                        ) {
                            break;
                        }
                    }
                })
                .detach();
        }

        view
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.commands.close.get() {
            window.remove_window();
            return;
        }

        let mut update = Update::default();
        if let Some(content) = &mut self.content {
            content.refresh(window, cx, &mut update);
        }

        let appearance = Appearance::current(cx);
        if let Some(colors) = self.commands.take_palette(appearance) {
            appearance.apply_palette(colors, cx);
            update.changed = true;
        }

        if set_error(&mut self.binding_error, update.error.map_or(Ok(()), Err)) || update.changed {
            cx.notify();
        }
    }

    fn finish_event(
        &mut self,
        result: mlua::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if set_error(&mut self.callback_error, result) {
            cx.notify();
        }

        self.refresh(window, cx);
    }
}

fn set_error(slot: &mut Option<String>, result: mlua::Result<()>) -> bool {
    let error = result.err().map(|error| error.to_string());
    if *slot == error {
        return false;
    }

    if let Some(text) = &error {
        eprintln!("Lua UI: {text}");
    }

    *slot = error;
    true
}

impl Render for LuaView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);

        TEXT_BODY
            .apply(div().size_full().flex().flex_col())
            .bg(colors.canvas)
            .text_color(colors.text)
            .child(elastic_viewport(
                div()
                    .id("lua-ui-content")
                    .flex_1()
                    .min_h_0()
                    .children(
                        self.content
                            .iter()
                            .map(|content| content.render(window, cx)),
                    )
                    .children(
                        self.callback_error
                            .iter()
                            .chain(&self.binding_error)
                            .map(|error| {
                                div()
                                    .p(SPACE_S3)
                                    .text_color(colors.danger)
                                    .child(SharedString::from(error.clone()))
                            }),
                    ),
            ))
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/lua_ui/theme.rs"]
mod tests;

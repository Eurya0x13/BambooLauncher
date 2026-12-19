pub(super) mod menu;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Pixels, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Window, div, img, point, transparent_black,
};

use crate::design_system::{
    Button, ButtonVariant, Choice, IconName, InputEvent, InputState, SelectEvent, SelectFieldState,
    bamboo_mark, icon, localized_placeholder, new_select, palette, tag, tokens::*,
};

use super::{
    app_shell::AppShell,
    catalog::{Loader, VersionKind, loader_icon},
    instance_icons::IconDraft,
    model::{Instance, InstanceIcon},
    settings::game::{AdvancedForm, GameSettings},
};

pub(super) fn row() -> Div {
    div().flex().items_center().gap(SPACE_S3)
}

pub(super) fn column() -> Div {
    div().flex().flex_col().min_w_0().gap(SPACE_S3)
}

/// A full-width choice that leads to another step in a dialog.
pub(super) fn dialog_item(
    id: impl Into<gpui_kit::ElementId>,
    glyph: IconName,
    label: &'static str,
    detail: &'static str,
    cx: &App,
) -> Button {
    let colors = palette(cx);
    let content = row()
        .w_full()
        .py(SPACE_S2)
        .child(
            div()
                .size(BUTTON_SMALL)
                .flex_shrink_0()
                .bg(colors.surface_selected)
                .text_color(colors.accent)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph)),
        )
        .child(
            column()
                .flex_1()
                .gap(SPACE_S1)
                .child(TEXT_H3.apply(div().child(label)))
                .child(TEXT_CAPTION.apply(muted(detail, cx))),
        )
        .child(icon(IconName::ChevronRight));

    Button::with_content(id, label, content)
        .tile()
        .full_width()
        .variant(ButtonVariant::Outline)
}

pub(super) fn focus_text_on_desktop(
    input: &Entity<InputState>,
    container: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if cfg!(target_os = "android") {
        container.focus(window, cx);
    } else {
        input.focus_handle(cx).focus(window, cx);
    }
}

impl AppShell {
    pub(super) fn detail_tile(&self, compact: bool, cx: &App) -> Div {
        self.workspace_panel(cx)
            .p(if compact { SPACE_S2 } else { SPACE_S4 })
            .gap_0()
    }

    pub(super) fn tile_icon(&self, glyph: IconName, compact: bool, cx: &App) -> Div {
        let colors = palette(cx);

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(ui_length(if compact { SPACE_S6 } else { BUTTON_MEDIUM }))
            .bg(colors.surface_selected)
            .text_color(colors.accent)
            .child(if compact {
                crate::design_system::inline_icon(glyph).into_any_element()
            } else {
                icon(glyph).into_any_element()
            })
    }

    pub(super) fn detail_section(
        &self,
        number: &'static str,
        label: impl Into<SharedString>,
        cx: &App,
    ) -> Div {
        let colors = palette(cx);

        row()
            .min_h(ui_length(BUTTON_SMALL + SPACE_S2 + STROKE_DIVIDER))
            .flex_wrap()
            .justify_between()
            .gap(SPACE_S2)
            .pb(SPACE_S2)
            .border_b(STROKE_DIVIDER)
            .border_color(if self.appearance.has_backdrop() {
                gpui_kit::transparent_black()
            } else {
                colors.text
            })
            .child(
                row()
                    .gap(SPACE_S3)
                    .child(TEXT_H3.apply(div().text_color(colors.accent).child(number)))
                    .child(TEXT_H3.apply(div().child(label.into()))),
            )
    }

    pub(super) fn detail_empty(&self, glyph: IconName, message: &'static str, cx: &App) -> Div {
        row()
            .border_b(STROKE_DIVIDER)
            .border_color(self.appearance.workspace_divider(cx))
            .items_center()
            .py(SPACE_S3)
            .child(mark(None, glyph, BUTTON_SMALL, cx))
            .child(TEXT_DETAIL.apply(muted(message, cx).id("detail-empty").role(Role::Status)))
    }

    pub(super) fn workspace_panel(&self, cx: &App) -> Div {
        panel_on(self.appearance.workspace_surface(cx), cx)
    }
}

pub(super) fn panel_on(surface: Hsla, cx: &App) -> Div {
    column()
        .bg(surface)
        .p(SPACE_S4)
        .border(STROKE_DIVIDER)
        .border_color(palette(cx).border)
}

pub(super) fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_color(palette(cx).text_muted).child(text.into())
}

pub(super) fn empty(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    muted(text, cx)
        .id("empty-state")
        .role(Role::Status)
        .py(SPACE_S4)
}

pub(super) fn picture(path: &'static str, size: Pixels) -> impl IntoElement {
    img(path)
        .size(size)
        .flex_shrink_0()
        .object_fit(ObjectFit::Contain)
}

pub(super) fn mark(path: Option<&'static str>, fallback: IconName, size: Pixels, cx: &App) -> Div {
    let colors = palette(cx);

    div()
        .size(size)
        .flex_shrink_0()
        .text_color(colors.text_muted)
        .flex()
        .items_center()
        .justify_center()
        .child(match path {
            Some(path) => img(path)
                .size(size)
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => icon(fallback).into_any_element(),
        })
}

pub(super) fn instance_mark(
    instance: &Instance,
    show_cover: bool,
    size: Pixels,
    cx: &App,
) -> impl IntoElement {
    instance_icon_mark(instance, &instance.icon, show_cover, size, cx)
}

pub(super) fn instance_icon_mark(
    instance: &Instance,
    selected: &InstanceIcon,
    show_cover: bool,
    size: Pixels,
    cx: &App,
) -> AnyElement {
    match selected {
        InstanceIcon::Bamboo => div()
            .size(size)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(bamboo_mark(cx))
            .into_any_element(),
        InstanceIcon::Block(kind) => {
            mark(Some(kind.icon()), IconName::Package, size, cx).into_any_element()
        }
        InstanceIcon::Custom(image) => img(image.clone())
            .size(size)
            .flex_shrink_0()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        InstanceIcon::Auto => {
            if let Some(image) = instance.pack.as_ref().and_then(|pack| pack.icon.as_ref()) {
                img(image.clone())
                    .size(size)
                    .flex_shrink_0()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element()
            } else {
                let source = instance
                    .cover
                    .filter(|_| show_cover)
                    .or(loader_icon(instance.loader))
                    .or_else(|| instance.kind().map(VersionKind::icon));
                mark(source, IconName::Package, size, cx).into_any_element()
            }
        }
    }
}

pub(super) fn labels<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    parent_selected: bool,
    cx: &App,
) -> impl IntoElement {
    let border = palette(cx).accent;

    div()
        .flex()
        .flex_wrap()
        .gap(SPACE_S1)
        .children(labels.into_iter().map(|label| {
            tag(label.to_owned(), None::<AnyElement>, parent_selected, cx)
                .border(STROKE_DIVIDER)
                .border_color(border)
                .whitespace_nowrap()
        }))
}

pub(super) fn loader_tag(loader: Loader, parent_selected: bool, cx: &App) -> impl IntoElement {
    tag(
        loader.label(),
        loader_icon(loader).map(|path| picture(path, SPACE_S3)),
        parent_selected,
        cx,
    )
    .border(STROKE_DIVIDER)
    .border_color(palette(cx).accent)
}

pub(super) fn version_tag(kind: VersionKind, label: &'static str, cx: &App) -> impl IntoElement {
    version_tag_with_icon(kind, label, true, cx)
}

pub(super) fn version_text_tag(
    kind: VersionKind,
    label: &'static str,
    cx: &App,
) -> impl IntoElement {
    version_tag_with_icon(kind, label, false, cx)
}

fn version_tag_with_icon(
    kind: VersionKind,
    label: &'static str,
    show_icon: bool,
    cx: &App,
) -> impl IntoElement {
    let colors = palette(cx);
    let foreground = if kind == VersionKind::Release {
        colors.accent
    } else {
        colors.text_muted
    };

    tag(
        label,
        show_icon.then(|| picture(kind.icon(), ICON_SMALL)),
        false,
        cx,
    )
    .bg(transparent_black())
    .text_color(foreground)
    .border(STROKE_DIVIDER)
    .border_color(colors.border_control)
    .whitespace_nowrap()
}

pub(super) fn instance_meta(instance: &Instance, cx: &App) -> Div {
    row()
        .gap(SPACE_S2)
        .child(TEXT_CAPTION.apply(muted(format!("Minecraft {}", instance.version), cx)))
        .child(loader_tag(instance.loader, false, cx))
}

pub(super) fn field_row(label: &'static str, value: impl IntoElement, cx: &App) -> Div {
    field_row_element(label, value.into_any_element(), cx)
}

fn field_row_element(label: &'static str, value: AnyElement, cx: &App) -> Div {
    TEXT_DETAIL.apply(
        row()
            .justify_between()
            .flex_wrap()
            .py(SPACE_S1)
            .border_b(STROKE_DIVIDER)
            .border_color(palette(cx).border)
            .child(muted(label, cx))
            .child(value),
    )
}

pub(super) fn configuration_row(label: &'static str, value: impl IntoElement, cx: &App) -> Div {
    configuration_row_element(label, value.into_any_element(), cx)
}

fn configuration_row_element(label: &'static str, value: AnyElement, cx: &App) -> Div {
    TEXT_DETAIL.apply(
        row()
            .min_h(BUTTON_MEDIUM)
            .py(SPACE_S1)
            .border_b(STROKE_DIVIDER)
            .border_color(palette(cx).border)
            .child(muted(label, cx).flex_shrink_0())
            .child(div().flex_1().min_w_0().text_right().child(value)),
    )
}

pub(super) fn runtime_summary(
    instance: &Instance,
    settings: Option<&GameSettings>,
    cx: &App,
) -> impl IntoElement + use<> {
    let game = row()
        .justify_end()
        .flex_wrap()
        .gap(SPACE_S2)
        .children(instance.kind().map(|kind| picture(kind.icon(), ICON_SMALL)))
        .child(instance.version.clone());
    let loader = row()
        .justify_end()
        .flex_wrap()
        .gap(SPACE_S2)
        .children(loader_icon(instance.loader).map(|path| picture(path, ICON_SMALL)))
        .child(instance.loader.label());
    let applied = settings.map(|settings| instance.options.resolve(&settings.saved.game));

    div()
        .flex()
        .flex_col()
        .child(configuration_row(tr!("Minecraft 版本"), game, cx))
        .child(configuration_row(tr!("Mod 加载器"), loader, cx))
        .children(
            instance
                .build
                .as_ref()
                .map(|build| configuration_row(tr!("加载器版本"), div().child(build.clone()), cx)),
        )
        .child(configuration_row(
            tr!("所需 Java"),
            required_java_label(instance.required_java()),
            cx,
        ))
        .children(settings.zip(applied.as_ref()).map(|(settings, game)| {
            configuration_row(
                "JVM",
                settings.java_label(&game.java, instance.required_java()),
                cx,
            )
        }))
        .children(instance.pack.as_ref().map(|pack| {
            configuration_row(
                tr!("整合包"),
                format!("{} - {}", pack.record.title, pack.record.version),
                cx,
            )
        }))
        .children(
            applied
                .filter(|game| !game.jvm_args.trim().is_empty())
                .map(|game| configuration_row(tr!("JVM 参数"), div().child(game.jvm_args), cx)),
        )
}

pub(super) fn required_java_label(java: Option<u8>) -> String {
    java.map_or_else(|| tr!("待检测").into(), |version| format!("Java {version}"))
}

pub(super) fn reset_scroll(scroll: &ScrollHandle) {
    scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
}

// These callbacks capture no state. Share the GPUI subscription across call sites.
pub(super) fn input(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<AppShell>,
    on_change: fn(&mut AppShell, &mut Context<AppShell>),
) -> Entity<InputState> {
    let field = cx.new(|cx| {
        let placeholder = localized_placeholder(placeholder, window, cx);
        InputState::new(window, cx).placeholder(placeholder)
    });
    cx.subscribe(&field, move |view, _, event, cx| {
        if matches!(event, InputEvent::Change) {
            on_change(view, cx);
            cx.notify();
        }
    })
    .detach();
    field
}

pub(super) fn select<T: Clone + PartialEq + 'static>(
    choices: Vec<Choice<T>>,
    value: T,
    window: &mut Window,
    cx: &mut Context<AppShell>,
    on_change: fn(&mut AppShell, &T, &mut Context<AppShell>),
) -> Entity<SelectFieldState<T>> {
    let field = new_select(choices, value, window, cx);
    cx.subscribe(&field, move |view, _, event, cx| {
        if let SelectEvent::Confirm(Some(value)) = event {
            on_change(view, value, cx);
            cx.notify();
        }
    })
    .detach();
    field
}

pub(super) struct InstanceForm {
    pub icon: IconDraft,
    pub name: Entity<InputState>,
    pub game: AdvancedForm,
}

impl InstanceForm {
    pub(super) fn new(
        instance: &Instance,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Self {
        let name = input("输入实例名称", window, cx, |_, _| {});
        name.update(cx, |name, cx| {
            name.set_value(instance.name.clone(), window, cx)
        });

        Self {
            name,
            game: AdvancedForm::instance(
                settings,
                instance.options.clone(),
                instance.required_java(),
                window,
                cx,
            ),
            icon: IconDraft::new(instance.icon.clone(), cx.focus_handle()),
        }
    }

    pub(super) fn focus_on_entry(
        &self,
        container: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        focus_text_on_desktop(&self.name, container, window, cx);
    }

    pub(super) fn name_field(
        &self,
        error: Option<&'static str>,
        surface: Hsla,
        cx: &App,
    ) -> impl IntoElement {
        crate::design_system::text_field_on(
            "instance-name",
            tr!("实例名称"),
            &self.name,
            error,
            surface,
            cx,
        )
    }

    pub(super) fn fields(
        &self,
        error: Option<&'static str>,
        settings: &GameSettings,
        surface: Hsla,
        cx: &Context<AppShell>,
    ) -> impl IntoElement {
        column()
            .gap(SPACE_S2)
            .child(self.name_field(error, surface, cx))
            .child(self.game.instance_panel(settings, surface, cx))
    }
}

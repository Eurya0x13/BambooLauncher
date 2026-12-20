use bamboo_design::design_system::{IconName, bamboo_mark, palette, tag, tokens::*};
use bamboo_ui_model::{
    catalog::{Loader, VersionKind, loader_icon},
    model::{Instance, InstanceIcon},
};
use bamboo_ui_widgets::{mark, muted, picture, row};
use gpui_kit::{
    AnyElement, App, Div, IntoElement, ObjectFit, ParentElement as _, Pixels, Styled as _,
    StyledImage as _, div, img, transparent_black,
};

pub fn instance_mark(
    instance: &Instance,
    show_cover: bool,
    size: Pixels,
    cx: &App,
) -> impl IntoElement {
    instance_icon_mark(instance, &instance.icon, show_cover, size, cx)
}

pub fn instance_icon_mark(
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

pub fn loader_tag(loader: Loader, parent_selected: bool, cx: &App) -> impl IntoElement {
    tag(
        loader.label(),
        loader_icon(loader).map(|path| picture(path, SPACE_S3)),
        parent_selected,
        cx,
    )
    .border(STROKE_DIVIDER)
    .border_color(palette(cx).accent)
}

pub fn version_tag(kind: VersionKind, label: &'static str, cx: &App) -> impl IntoElement {
    version_tag_with_icon(kind, label, true, cx)
}

pub fn version_text_tag(kind: VersionKind, label: &'static str, cx: &App) -> impl IntoElement {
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

pub fn instance_meta(instance: &Instance, cx: &App) -> Div {
    row()
        .gap(SPACE_S2)
        .child(TEXT_CAPTION.apply(muted(format!("Minecraft {}", instance.version), cx)))
        .child(loader_tag(instance.loader, false, cx))
}

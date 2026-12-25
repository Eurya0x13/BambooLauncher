use bamboo_design::design_system::{IconName, bamboo_mark};
use bamboo_ui_model::{
    catalog::{VersionKind, loader_icon},
    model::{Instance, InstanceIcon},
};
use bamboo_ui_widgets::mark;
use gpui_kit::{
    AnyElement, App, IntoElement, ObjectFit, ParentElement as _, Pixels, Styled as _,
    StyledImage as _, div, img,
};

pub fn instance_icon_mark(
    instance: &Instance,
    selected: &InstanceIcon,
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
                let source =
                    loader_icon(instance.loader).or_else(|| instance.kind().map(VersionKind::icon));
                mark(source, IconName::Package, size, cx).into_any_element()
            }
        }
    }
}

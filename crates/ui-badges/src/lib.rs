use bamboo_design::design_system::{IconName, scaled_bamboo_mark, tokens::BUTTON_SMALL};
use bamboo_ui_model::{
    catalog::{VersionKind, loader_icon},
    model::{Instance, InstanceIcon},
};
use bamboo_ui_widgets::mark;
use gpui_kit::{
    AnyElement, App, Image, IntoElement, ObjectFit, ParentElement as _, Pixels, Styled as _,
    StyledImage as _, div, img,
};
use std::sync::Arc;

/// Resolved artwork survives changes to the instance while its old icon fades out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceMark {
    Bamboo,
    Asset(Option<&'static str>),
    Image(Arc<Image>),
}

impl InstanceMark {
    pub fn resolve(instance: &Instance, selected: &InstanceIcon) -> Self {
        match selected {
            InstanceIcon::Bamboo => Self::Bamboo,
            InstanceIcon::Block(kind) => Self::Asset(Some(kind.icon())),
            InstanceIcon::Custom(image) => Self::Image(image.clone()),
            InstanceIcon::Auto => {
                if let Some(image) = instance.pack.as_ref().and_then(|pack| pack.icon.as_ref()) {
                    return Self::Image(image.clone());
                }
                let source =
                    loader_icon(instance.loader).or_else(|| instance.kind().map(VersionKind::icon));
                Self::Asset(source)
            }
        }
    }

    pub fn render(&self, size: Pixels, cx: &App) -> AnyElement {
        match self {
            Self::Bamboo => div()
                .size(size)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(scaled_bamboo_mark(
                    cx,
                    (f32::from(size) / f32::from(BUTTON_SMALL)).min(1.),
                ))
                .into_any_element(),
            Self::Asset(path) => mark(*path, IconName::Package, size, cx).into_any_element(),
            Self::Image(image) => img(image.clone())
                .size(size)
                .flex_shrink_0()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
        }
    }
}

pub fn instance_icon_mark(
    instance: &Instance,
    selected: &InstanceIcon,
    size: Pixels,
    cx: &App,
) -> AnyElement {
    InstanceMark::resolve(instance, selected).render(size, cx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bamboo_ui_model::catalog::Loader;
    use gpui_kit::ImageFormat;

    #[test]
    fn identical_resolved_artwork_keeps_the_same_transition_key() {
        let mut item = Instance::new(1, String::new(), String::new(), Loader::Vanilla, None);
        item.version_kind = Some(VersionKind::Release);
        let grass = InstanceMark::resolve(&item, &InstanceIcon::Auto);
        item.id = 2;
        item.loader = Loader::Fabric;
        assert_eq!(
            grass,
            InstanceMark::resolve(&item, &InstanceIcon::Block(VersionKind::Release))
        );
        assert_ne!(grass, InstanceMark::resolve(&item, &InstanceIcon::Auto));
    }

    #[test]
    fn changing_custom_artwork_preserves_the_previous_snapshot() {
        let mut item = Instance::new(1, String::new(), String::new(), Loader::Vanilla, None);
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, vec![1]));
        item.icon = InstanceIcon::Custom(image.clone());
        let old = InstanceMark::resolve(&item, &item.icon);
        item.icon = InstanceIcon::Custom(Arc::new(Image::from_bytes(ImageFormat::Png, vec![2])));
        assert_ne!(old, InstanceMark::resolve(&item, &item.icon));
        assert_eq!(old, InstanceMark::Image(image));
    }
}

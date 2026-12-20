use bamboo_ui_model::model::{Account, AccountKind};
use gpui_kit::{
    AnyElement, App, Asset, Image, ImageFormat, IntoElement, ParentElement as _, Pixels,
    Styled as _, Window, div, img,
};
use std::sync::Arc;
use uuid::Uuid;

// GPUI caches resolved images by launcher account id (including site identity).
// No network, file access, or skin projection runs in the render callback.
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
enum Source {
    Cached(Uuid),
    Current(Uuid),
}

struct Head;
impl Asset for Head {
    type Source = Source;
    type Output = Option<Arc<Image>>;

    fn load(source: Source, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            use bamboo_account::account::head;
            let png = match source {
                Source::Cached(id) => head::cached(id).or_else(|| head::fallback(id).ok()),
                Source::Current(id) => head::saved(id),
            }?;
            Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
        }
    }
}

pub fn invalidate(id: Uuid, cx: &mut App) {
    cx.remove_asset::<Head>(&Source::Cached(id));
    cx.remove_asset::<Head>(&Source::Current(id));
}

pub fn head(account: &Account, size: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
    let id = account.uuid;
    let current = window.use_asset::<Head>(&Source::Current(id), cx);
    let image = match current {
        Some(Some(image)) => Some(image),
        None if account.kind == AccountKind::Offline => None,
        _ => window.use_asset::<Head>(&Source::Cached(id), cx).flatten(),
    };

    div()
        .size(size)
        .flex_shrink_0()
        .children(image.map(|image| img(image).size_full()))
        .into_any_element()
}

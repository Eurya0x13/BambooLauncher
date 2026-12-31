use std::{
    borrow::Cow,
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};

use futures_util::{
    FutureExt as _,
    future::{BoxFuture, Shared},
};
use gpui_kit::{
    App, Asset, AssetSource, Corners, Div, Global, Image, ImageFormat, ObjectFit,
    ParentElement as _, Pixels, RenderImage, SharedString, Styled as _, Window, assets::AllAssets,
    canvas, fill,
};

use bamboo_design::design_system::{IconName, palette};
use bamboo_images as images;
use bamboo_modrinth::modrinth;
use bamboo_ui_model::model::{InstalledMod, ItemId};
use bamboo_ui_widgets::mark;

pub struct LauncherAssets;

macro_rules! images {
    ($($file:literal),* $(,)?) => {
        const IMAGES: &[(&str, &[u8])] = &[
            $(
                (
                    concat!("desktop/", $file),
                    include_bytes!(concat!("../../../ui/assets/desktop/", $file)),
                ),
            )*
        ];
    };
}

images![
    "gamepad.svg",
    "bamboo-light.png",
    "bamboo-dark.png",
    "version-release.png",
    "version-snapshot.png",
    "version-april.png",
    "version-legacy.png",
    "loader-fabric.png",
    "loader-forge.png",
    "loader-neoforge.png",
    "loader-quilt.png",
    "project-fabulously-optimized.webp",
    "project-iris.webp",
    "project-sodium.webp",
    "project-lithium.webp",
    "project-jei.webp",
    "project-w0TnApzs.png",
    "project-HVnmMxH1.webp",
    "project-aSby5nDx.png",
];

impl AssetSource for LauncherAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = IMAGES.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }

        AllAssets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut names = AllAssets.list(path)?;
        names.extend(
            IMAGES
                .iter()
                .filter(|(name, _)| name.starts_with(path))
                .map(|(name, _)| SharedString::from(*name)),
        );
        Ok(names)
    }
}

pub fn project_icon(id: &str) -> Option<&'static str> {
    match id {
        "fabulously-optimized" => Some("desktop/project-fabulously-optimized.webp"),
        "iris" => Some("desktop/project-iris.webp"),
        "sodium" => Some("desktop/project-sodium.webp"),
        "lithium" => Some("desktop/project-lithium.webp"),
        "jei" => Some("desktop/project-jei.webp"),
        "w0TnApzs" => Some("desktop/project-w0TnApzs.png"),
        "HVnmMxH1" => Some("desktop/project-HVnmMxH1.webp"),
        "aSby5nDx" => Some("desktop/project-aSby5nDx.png"),
        _ => None,
    }
}

// resize_to_fill scales the entire long edge before cropping. Trim equal margins
// first, retaining the original center and enough pixels for the Lanczos kernel.
fn icon_source(image: image::DynamicImage) -> image::DynamicImage {
    let (w, h) = (image.width(), image.height());
    let short = w.min(h);
    if w.max(h) <= (short * 4).max(9) {
        return image;
    }

    let keep = short + short.max(6);
    let x = w.saturating_sub(keep) / 2;
    let y = h.saturating_sub(keep) / 2;
    image.crop_imm(x, y, w - x * 2, h - y * 2)
}

pub fn decode_thumbnail(bytes: &[u8], width: u32, height: u32) -> Option<Arc<Image>> {
    let mut source = images::decode(bytes)?;
    if width == height {
        source = icon_source(source);
    }

    let pixels = source.resize_to_fill(width, height, image::imageops::FilterType::Lanczos3);
    Some(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        images::png(pixels)?,
    )))
}

fn render_icon(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }

    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

struct ProjectIconSource {
    artwork: Shared<BoxFuture<'static, Option<Arc<image::DynamicImage>>>>,
    sizes: Vec<u32>,
}

#[derive(Default)]
struct ProjectIcons(VecDeque<(SharedString, ProjectIconSource)>);

// Retain enough sources for the visible rows and inspector, including installed
// mods that have no archive artwork. Browsing many instances must stay bounded.
const RETAINED_PROJECT_ICONS: usize = if cfg!(target_os = "android") { 32 } else { 64 };
const RETAINED_ICON_SIZES: usize = 4;

impl Global for ProjectIcons {}

pub struct ModrinthIcon;

impl ModrinthIcon {
    pub fn clear(cx: &mut App) {
        let sources = std::mem::take(&mut cx.default_global::<ProjectIcons>().0);
        for (url, source) in sources {
            Self::remove_sizes(url, source, cx);
        }
    }

    pub fn release(url: &str, cx: &mut App) {
        let sources = &mut cx.default_global::<ProjectIcons>().0;
        let Some(index) = sources.iter().position(|(key, _)| key.as_ref() == url) else {
            return;
        };

        let (url, source) = sources.remove(index).unwrap();
        Self::remove_sizes(url, source, cx);
    }

    fn remove_sizes(url: SharedString, source: ProjectIconSource, cx: &mut App) {
        for edge in source.sizes {
            cx.remove_asset::<Self>(&(url.clone(), edge));
        }
    }
}

impl Asset for ModrinthIcon {
    type Source = (SharedString, u32);
    type Output = Option<Arc<RenderImage>>;

    fn load(
        (url, edge): Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        // Concurrent requests for different physical sizes share one fetch and decode.
        let sources = &mut cx.default_global::<ProjectIcons>().0;
        let mut source = match sources.iter().position(|(key, _)| *key == url) {
            Some(index) => sources.remove(index).unwrap().1,
            None => {
                let url = url.clone();

                ProjectIconSource {
                    artwork: async move { modrinth::icon_artwork(&url).ok().map(Arc::new) }
                        .boxed()
                        .shared(),
                    sizes: Vec::new(),
                }
            }
        };
        let artwork = source.artwork.clone();

        source.sizes.push(edge);
        let old_size = (source.sizes.len() > RETAINED_ICON_SIZES).then(|| source.sizes.remove(0));
        sources.push_back((url.clone(), source));
        let oldest = (sources.len() > RETAINED_PROJECT_ICONS).then(|| sources[0].0.clone());
        if let Some(old_size) = old_size {
            cx.remove_asset::<Self>(&(url, old_size));
        }

        if let Some(oldest) = oldest {
            Self::release(&oldest, cx);
        }

        async move {
            let artwork = artwork.await?;
            Some(render_icon(images::icon_at_size(&artwork, edge)))
        }
    }
}

pub fn resource_mark(
    url: Option<&str>,
    bundled: Option<&'static str>,
    size: Pixels,
    cx: &App,
) -> Div {
    let fallback = mark(bundled, IconName::Package, size, cx);
    let Some(url) = url.filter(|url| !url.is_empty()).map(SharedString::from) else {
        return fallback;
    };

    asset_mark(fallback, size, cx, move |edge, window, cx| {
        window.use_asset::<ModrinthIcon>(&(url, edge), cx).flatten()
    })
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct InstalledModIcon {
    path: PathBuf,
    id: ItemId,
    version: String,
    edge: u32,
}

#[derive(Default)]
struct InstalledModIcons(VecDeque<InstalledModIcon>);

impl Global for InstalledModIcons {}

const RETAINED_INSTALLED_MOD_ICONS: usize = 128;

impl Asset for InstalledModIcon {
    type Source = Self;
    type Output = Option<Arc<RenderImage>>;

    fn load(source: Self, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let retained = &mut cx.default_global::<InstalledModIcons>().0;
        if let Some(index) = retained.iter().position(|existing| existing == &source) {
            retained.remove(index);
        }

        retained.push_back(source.clone());
        let oldest = (retained.len() > RETAINED_INSTALLED_MOD_ICONS).then(|| retained.pop_front());
        if let Some(Some(oldest)) = oldest {
            cx.remove_asset::<Self>(&oldest);
        }

        async move { bamboo_mod_icon::thumbnail_at(&source.path, source.edge).map(render_icon) }
    }
}

struct ModProjectIconUrl;

#[derive(Default)]
struct ModProjectIconUrls(VecDeque<String>);

impl Global for ModProjectIconUrls {}

const RETAINED_MOD_PROJECT_URLS: usize = 256;

impl Asset for ModProjectIconUrl {
    type Source = String;
    type Output = Option<SharedString>;

    fn load(id: String, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let retained = &mut cx.default_global::<ModProjectIconUrls>().0;
        if let Some(index) = retained.iter().position(|existing| existing == &id) {
            retained.remove(index);
        }

        retained.push_back(id.clone());
        let oldest = (retained.len() > RETAINED_MOD_PROJECT_URLS).then(|| retained.pop_front());
        if let Some(Some(oldest)) = oldest {
            cx.remove_asset::<Self>(&oldest);
        }

        async move { modrinth::mod_icon_url(&id).map(Into::into) }
    }
}

pub fn installed_mod_mark(
    mods: Option<&Path>,
    item: &InstalledMod,
    project_id: &str,
    size: Pixels,
    cx: &App,
) -> Div {
    let source = mods
        .filter(|_| modrinth::valid_mod_filename(&item.record.filename))
        .map(|mods| {
            let filename = &item.record.filename;
            let path = if item.enabled {
                mods.join(filename)
            } else {
                mods.join(format!("{filename}.disabled"))
            };

            (path, item.id, item.record.version_id.clone())
        });
    let bundled = project_icon(project_id);
    let fallback = if bundled.is_some() {
        mark(bundled, IconName::Package, size, cx)
    } else {
        use bamboo_design::design_system::{Continuous, Curve};
        let initial = item
            .record
            .name
            .chars()
            .next()
            .unwrap_or('?')
            .to_ascii_uppercase();

        gpui_kit::div()
            .size(size)
            .flex()
            .items_center()
            .justify_center()
            .bg(palette(cx).surface_raised)
            .g2(Curve::Control)
            .text_color(palette(cx).text_muted)
            .child(initial.to_string())
    };

    let Some((path, id, version)) = source else {
        return fallback;
    };

    let project_id = project_id.to_owned();

    asset_mark(fallback, size, cx, move |edge, window, cx| match window
        .use_asset::<InstalledModIcon>(
            &InstalledModIcon {
                path,
                id,
                version,
                edge,
            },
            cx,
        )? {
        Some(image) => Some(image),
        None if bundled.is_none() && !project_id.contains(':') => {
            let url = window.use_asset::<ModProjectIconUrl>(&project_id, cx)??;
            window.use_asset::<ModrinthIcon>(&(url, edge), cx).flatten()
        }
        None => None,
    })
}

fn asset_mark(
    fallback: Div,
    size: Pixels,
    cx: &App,
    resolve: impl FnOnce(u32, &mut Window, &mut App) -> Option<Arc<RenderImage>> + 'static,
) -> Div {
    let background = palette(cx).surface_hover;

    fallback.relative().child(
        canvas(
            move |bounds, window, cx| {
                let visible = bounds.intersect(&window.content_mask().bounds);
                if visible.size.width <= Pixels::ZERO || visible.size.height <= Pixels::ZERO {
                    return None;
                }

                let edge =
                    f32::from(bounds.size.width.max(bounds.size.height)) * window.scale_factor();

                resolve(
                    (edge.round() as u32).clamp(1, images::MAX_ICON_EDGE),
                    window,
                    cx,
                )
            },
            move |bounds, image, window, _| {
                if let Some(image) = image {
                    let corners = Corners::all(bounds.size.width * 0.2);
                    let fitted = ObjectFit::Contain.get_bounds(bounds, image.size(0));

                    window.paint_quad(fill(bounds, background).corner_radii(corners));
                    let _ = window.paint_image(bounds, fitted, corners, image, 0, false);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size(size),
    )
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/assets.rs"]
mod tests;

/// Project descriptions are untrusted. Never send provider credentials, accept
/// local file paths or follow arbitrary redirects from author-supplied markup.
struct ProjectMedia;

impl bamboo_download::SourcePolicy for ProjectMedia {
    fn allows(&self, url: &url::Url, _: bool) -> bool {
        bamboo_install::files::secure_url(url)
            && matches!(
                url.host_str(),
                Some(
                    "cdn.modrinth.com"
                        | "media.forgecdn.net"
                        | "mediafilez.forgecdn.net"
                        | "raw.githubusercontent.com"
                        | "i.imgur.com"
                )
            )
    }
}

#[derive(Default)]
struct ProjectMediaCache(VecDeque<SharedString>);

impl Global for ProjectMediaCache {}

impl Asset for ProjectMedia {
    type Source = SharedString;
    type Output = Option<Arc<RenderImage>>;

    fn load(
        url: SharedString,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        use bamboo_download as transfer;
        let cache = &mut cx.default_global::<ProjectMediaCache>().0;
        cache.push_back(url.clone());
        if cache.len() > 24
            && let Some(old) = cache.pop_front()
        {
            cx.remove_asset::<Self>(&old);
        }
        async move {
            let bytes = transfer::run(transfer::metadata(
                &url,
                transfer::Policy::Source(&ProjectMedia),
                8 * 1024 * 1024,
                false,
                &bamboo_install::Control::default(),
            ))
            .ok()?;
            let image = images::decode(&bytes)?;
            let image = if image.width() > 1280 || image.height() > 960 {
                image.thumbnail(1280, 960)
            } else {
                image
            };
            Some(render_icon(image.into_rgba8()))
        }
    }
}

/// Per-article index of successful decodes. The cache remains the owner until the
/// viewer opens. Never turn a description URL directly into an unguarded Img.
#[derive(Default, Clone)]
pub struct ProjectImages(Arc<std::sync::Mutex<Vec<std::sync::Weak<RenderImage>>>>);

impl ProjectImages {
    pub fn loaded(&self) -> Vec<Arc<RenderImage>> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|image| image.upgrade())
            .collect()
    }

    pub fn source(&self, url: SharedString) -> gpui_kit::ImageSource {
        let images = self.clone();
        gpui_kit::ImageSource::Custom(Arc::new(move |window, cx| {
            window.use_asset::<ProjectMedia>(&url, cx).map(|image| {
                let image = image
                    .ok_or_else(|| gpui_kit::ImageCacheError::Asset("project-media".into()))?;
                let weak = Arc::downgrade(&image);
                let mut loaded = images.0.lock().unwrap();
                if !loaded.iter().any(|entry| entry.ptr_eq(&weak)) {
                    loaded.retain(|entry| entry.strong_count() > 0);
                    loaded.push(weak);
                    window.request_animation_frame();
                }
                Ok(image)
            })
        }))
    }
}

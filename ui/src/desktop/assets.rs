use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    App, Asset, AssetSource, Corners, Div, Image, ImageFormat, ObjectFit, ParentElement as _,
    Pixels, RenderImage, SharedString, Styled as _, Window, assets::AllAssets, canvas, fill,
};

use crate::{
    design_system::{IconName, palette},
    minecraft::modrinth,
};

use super::{model::InstalledMod, widgets::mark};

pub(crate) struct LauncherAssets;

macro_rules! images {
    ($($file:literal),* $(,)?) => {
        const IMAGES: &[(&str, &[u8])] = &[
            $( (concat!("desktop/", $file), include_bytes!(concat!("../../assets/desktop/", $file))), )*
        ];
    };
}

images![
    "version-release.png",
    "version-snapshot.png",
    "version-april.png",
    "version-legacy.png",
    "loader-fabric.png",
    "loader-forge.png",
    "loader-neoforge.png",
    "loader-quilt.png",
    "avatar-1.png",
    "avatar-2.png",
    "avatar-3.png",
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

pub(super) fn project_icon(id: &str) -> Option<&'static str> {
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

pub(super) fn decode_thumbnail(
    bytes: &[u8],
    width: u32,
    height: u32,
) -> Option<std::sync::Arc<gpui_kit::Image>> {
    Some(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        crate::images::thumbnail_png(bytes, width, height)?,
    )))
}

pub(super) struct ModrinthIcon;

impl Asset for ModrinthIcon {
    type Source = String;
    type Output = Option<Arc<RenderImage>>;

    fn load(url: String, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let bytes = modrinth::icon_png(&url).ok()?;
            Image::from_bytes(ImageFormat::Png, bytes)
                .to_image_data(renderer)
                .ok()
        }
    }
}

pub(super) fn resource_mark(
    url: Option<&str>,
    bundled: Option<&'static str>,
    size: Pixels,
    cx: &App,
) -> Div {
    let fallback = mark(bundled, IconName::Package, size, cx);
    let Some(url) = url.filter(|url| !url.is_empty()).map(str::to_owned) else {
        return fallback;
    };
    asset_mark(fallback, size, cx, move |window, cx| {
        window.use_asset::<ModrinthIcon>(&url, cx).flatten()
    })
}

struct InstalledModIcon;

impl Asset for InstalledModIcon {
    // A reimport or an in-place version update can reuse the previous JAR filename.
    type Source = (PathBuf, super::model::ItemId, String);
    type Output = Option<Arc<RenderImage>>;

    fn load(
        (path, _, _): Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let bytes = crate::minecraft::mod_icon::thumbnail(&path)?;
            Image::from_bytes(ImageFormat::Png, bytes)
                .to_image_data(renderer)
                .ok()
        }
    }
}

struct ModProjectIconUrl;

impl Asset for ModProjectIconUrl {
    type Source = String;
    type Output = Option<String>;

    fn load(id: String, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move { modrinth::mod_icon_url(&id) }
    }
}

pub(super) fn installed_mod_mark(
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
    let fallback = mark(bundled, IconName::Package, size, cx);
    let Some(source) = source else {
        return fallback;
    };
    let project_id = project_id.to_owned();
    asset_mark(fallback, size, cx, move |window, cx| match window
        .use_asset::<InstalledModIcon>(&source, cx)?
    {
        Some(image) => Some(image),
        None if bundled.is_none() && !project_id.contains(':') => {
            let url = window.use_asset::<ModProjectIconUrl>(&project_id, cx)??;
            window.use_asset::<ModrinthIcon>(&url, cx).flatten()
        }
        None => None,
    })
}

fn asset_mark(
    fallback: Div,
    size: Pixels,
    cx: &App,
    resolve: impl FnOnce(&mut Window, &mut App) -> Option<Arc<RenderImage>> + 'static,
) -> Div {
    let background = palette(cx).surface_hover;
    fallback.relative().child(
        canvas(
            move |bounds, window, cx| {
                let visible = bounds.intersect(&window.content_mask().bounds);
                if visible.size.width <= Pixels::ZERO || visible.size.height <= Pixels::ZERO {
                    return None;
                }
                resolve(window, cx)
            },
            move |bounds, image, window, _| {
                if let Some(image) = image {
                    window.paint_quad(fill(bounds, background));
                    let fitted = ObjectFit::Contain.get_bounds(bounds, image.size(0));
                    let _ = window.paint_image(bounds, fitted, Corners::default(), image, 0, false);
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

use crate::model;
use bamboo_account::account::skin::{self, Model, Skin, Wardrobe};
use gpui_kit::{App, Image, ImageFormat, WeakEntity};
use std::sync::{Arc, Once, OnceLock};
use uuid::Uuid;

// Only the two bundled projections outlive the page.
#[derive(Default)]
struct Thumbnail {
    started: Once,
    image: OnceLock<Arc<gpui_kit::RenderImage>>,
}

impl Preview {
    pub fn thumbnail<T: 'static>(
        &self,
        owner: WeakEntity<T>,
        cx: &App,
    ) -> Option<Arc<gpui_kit::RenderImage>> {
        self.thumbnail.started.call_once(|| {
            let cache = Arc::downgrade(&self.thumbnail);
            let atlas = self.atlas.clone();
            let model = self.skin.model;
            let task = cx.background_executor().spawn(async move {
                let frame = model::thumbnail(&atlas, model);
                Arc::new(gpui_kit::RenderImage::new(vec![image::Frame::new(frame)]))
            });

            cx.spawn(async move |cx| {
                let image = task.await;
                if let Some(cache) = cache.upgrade() {
                    let _ = cache.image.set(image);
                    let _ = owner.update(cx, |_, cx| cx.notify());
                }
            })
            .detach();
        });
        self.thumbnail.image.get().cloned()
    }
}

#[derive(Clone)]
pub struct Preview {
    pub skin: Skin,
    thumbnail: Arc<Thumbnail>,
    pub atlas: Arc<image::RgbaImage>,
}
impl Preview {
    pub fn new(skin: Skin) -> anyhow::Result<Self> {
        let atlas = skin.rgba()?;
        Ok(Self::decoded(skin, atlas))
    }

    fn decoded(skin: Skin, atlas: image::RgbaImage) -> Self {
        Self {
            atlas: Arc::new(atlas),
            thumbnail: Default::default(),
            skin,
        }
    }
}
pub struct Tile {
    pub name: String,
    pub preview: Preview,
    pub local: bool,
}

// Imported files keep their names, including numeric ones.
pub fn backup_names(taken: std::collections::HashSet<usize>) -> impl Iterator<Item = String> {
    (1usize..)
        .filter(move |n| !taken.contains(n))
        .map(|n| format!("{n:02}"))
}

fn builtin_preview(model: Model) -> anyhow::Result<Preview> {
    static CLASSIC: OnceLock<Preview> = OnceLock::new();
    static SLIM: OnceLock<Preview> = OnceLock::new();
    let slot = match model {
        Model::Classic => &CLASSIC,
        Model::Slim => &SLIM,
    };

    if let Some(preview) = slot.get() {
        return Ok(preview.clone());
    }

    let preview = Preview::new(Skin::builtin(model)?)?;

    Ok(slot.get_or_init(|| preview).clone())
}

pub fn gallery() -> anyhow::Result<Vec<Tile>> {
    let mut tiles = Vec::new();
    for (name, model) in [("Steve", Model::Classic), ("Alex", Model::Slim)] {
        tiles.push(Tile {
            name: name.into(),
            preview: builtin_preview(model)?,
            local: false,
        });
    }

    let builtin_count = tiles.len();
    let entries = skin::library::previews()?;
    let mut names = backup_names(
        entries
            .iter()
            .filter_map(|(e, _)| e.name.parse().ok())
            .collect(),
    );

    for (mut entry, atlas) in entries {
        // An imported copy of a bundled skin must not create a second slot.
        if tiles[..builtin_count]
            .iter()
            .any(|tile| tile.preview.skin == entry.skin)
        {
            continue;
        }

        // Older copies used "account · YYYY-MM-DD HH:MM:SS". Only shorten their display label.
        if let Some((_, stamp)) = entry.name.rsplit_once(" · ")
            && stamp.len() == 19
            && chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").is_ok()
        {
            entry.name = names.next().unwrap();
        }

        tiles.push(Tile {
            name: entry.name,
            preview: Preview::decoded(entry.skin, atlas),
            local: true,
        });
    }

    Ok(tiles)
}

pub fn load_cape(source: &Wardrobe, id: Uuid) -> Option<CapePreview> {
    cape_preview(source.cape_texture(id)?)
}

pub fn cape_preview(texture: skin::CapeTexture) -> Option<CapePreview> {
    let texture = Arc::new(texture);
    let image = Arc::new(Image::from_bytes(
        ImageFormat::Png,
        texture.thumbnail().ok()?,
    ));
    Some(CapePreview { texture, image })
}

pub struct CapePreview {
    pub texture: Arc<skin::CapeTexture>,
    pub image: Arc<Image>,
}

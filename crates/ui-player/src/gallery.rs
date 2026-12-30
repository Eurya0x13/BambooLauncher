mod thumbnails;

use bamboo_account::account::skin::{self, Model, Skin, Wardrobe};
use gpui_kit::{Image, ImageFormat};
use std::sync::{Arc, OnceLock};
pub use thumbnails::{ThumbnailState, Thumbnails};
use uuid::Uuid;

#[derive(Clone)]
pub struct Preview {
    pub skin: Skin,
    key: Arc<()>,
    // The equipped skin and freshly imported textures are already decoded.
    // Catalog entries acquire pixels only while visible or selected.
    pub atlas: Option<Arc<image::RgbaImage>>,
}

impl Preview {
    pub fn new(skin: Skin) -> anyhow::Result<Self> {
        let atlas = Arc::new(skin.rgba()?);
        Ok(Self {
            skin,
            key: Arc::new(()),
            atlas: Some(atlas),
        })
    }

    fn listed(skin: Skin) -> Self {
        Self {
            skin,
            key: Arc::new(()),
            atlas: None,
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
    let entries = skin::library::catalog()?;
    let mut names = backup_names(entries.iter().filter_map(|e| e.name.parse().ok()).collect());

    for mut entry in entries {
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
            preview: Preview::listed(entry.skin),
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

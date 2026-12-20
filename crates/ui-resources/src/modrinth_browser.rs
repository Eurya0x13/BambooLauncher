use super::Loader;
use bamboo_design::design_system::tokens::*;
use bamboo_minecraft::minecraft::modrinth::{self, ContentKind, PackDirectory, ProjectType};
use bamboo_ui_assets::ModrinthIcon;
use gpui_kit::{App, Div, ParentElement as _, Styled as _, Task, div};
use std::{cell::RefCell, collections::HashMap, sync::Arc, time::Instant};

const MOD_CATEGORIES: &[(&str, &str)] = &[
    ("adventure", "冒险"),
    ("decoration", "装饰"),
    ("equipment", "装备"),
    ("food", "食物"),
    ("game-mechanics", "游戏机制"),
    ("library", "前置库"),
    ("magic", "魔法"),
    ("mobs", "生物"),
    ("optimization", "优化"),
    ("storage", "存储"),
    ("technology", "科技"),
    ("transportation", "交通"),
    ("utility", "实用工具"),
    ("worldgen", "世界生成"),
    ("management", "管理"),
    ("social", "联机"),
    ("economy", "经济"),
    ("minigame", "小游戏"),
    ("cursed", "整活"),
];

const PACK_CATEGORIES: &[(&str, &str)] = &[
    ("adventure", "冒险"),
    ("challenging", "挑战"),
    ("combat", "战斗"),
    ("kitchen-sink", "综合"),
    ("lightweight", "轻量"),
    ("magic", "魔法"),
    ("multiplayer", "多人"),
    ("optimization", "优化"),
    ("quests", "任务"),
    ("technology", "科技"),
];

const TEXTURE_CATEGORIES: &[(&str, &str)] = &[
    ("8x-", "8× 及以下"),
    ("16x", "16×"),
    ("32x", "32×"),
    ("48x", "48×"),
    ("64x", "64×"),
    ("128x", "128×"),
    ("256x", "256×"),
    ("512x+", "512× 及以上"),
    ("vanilla-like", "原版风格"),
    ("realistic", "写实"),
    ("simplistic", "简约"),
    ("themed", "主题"),
    ("blocks", "方块"),
    ("items", "物品"),
    ("entities", "实体"),
    ("equipment", "装备"),
    ("environment", "环境"),
    ("decoration", "装饰"),
    ("gui", "界面"),
    ("fonts", "字体"),
    ("locale", "本地化"),
    ("audio", "音效"),
    ("models", "模型"),
    ("combat", "战斗"),
    ("modded", "模组支持"),
    ("core-shaders", "核心光影"),
    ("tweaks", "微调"),
    ("utility", "实用工具"),
    ("cursed", "整活"),
];

const SHADER_CATEGORIES: &[(&str, &str)] = &[
    ("potato", "极低配置"),
    ("low", "低配置"),
    ("medium", "中等配置"),
    ("high", "高配置"),
    ("vanilla-like", "原版风格"),
    ("realistic", "写实"),
    ("semi-realistic", "半写实"),
    ("cartoon", "卡通"),
    ("fantasy", "奇幻"),
    ("atmosphere", "大气"),
    ("bloom", "泛光"),
    ("colored-lighting", "彩色光照"),
    ("foliage", "植被"),
    ("path-tracing", "路径追踪"),
    ("pbr", "物理材质"),
    ("reflections", "反射"),
    ("shadows", "阴影"),
    ("screenshot", "截图"),
    ("cursed", "整活"),
];

pub fn categories(kind: ProjectType) -> &'static [(&'static str, &'static str)] {
    match kind {
        ProjectType::Pack => PACK_CATEGORIES,
        ProjectType::Mod => MOD_CATEGORIES,
        ProjectType::Content(ContentKind::ResourcePack) => TEXTURE_CATEGORIES,
        ProjectType::Content(ContentKind::Shader) => SHADER_CATEGORIES,
        ProjectType::Content(ContentKind::DataPack) => MOD_CATEGORIES,
    }
}

#[derive(Default)]
pub enum Remote<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Remote<T> {
    pub fn pending(&self) -> bool {
        matches!(self, Self::Idle | Self::Loading)
    }
}

#[derive(Default)]
pub struct ModrinthBrowser {
    pub offset: usize,
    pub game_versions: modrinth::GameVersions,
    pub requested_game_versions: bool,
    pub version_labels: RefCell<Option<(String, modrinth::SupportedGameVersions)>>,
    pub pack_games: HashMap<Option<Loader>, PackGameOptions>,
    pub key: Option<modrinth::Search<'static>>,
    pub results: Remote<modrinth::Page>,
    pub search_task: Option<Task<()>>,
    pub project: Option<String>,
    pub versions: Remote<Vec<Arc<modrinth::Version>>>,
    pub versions_task: Option<Task<()>>,
    pub expanded_versions: Option<String>,
}

#[derive(Default)]
pub struct PackGameOptions {
    pub games: Vec<String>,
    pub status: Remote<()>,
    pub requested_at: Option<Instant>,
}

impl ModrinthBrowser {
    pub fn clear(&mut self, cx: &mut App) {
        self.release_icons(cx);
        *self = Self {
            game_versions: std::mem::take(&mut self.game_versions),
            requested_game_versions: self.requested_game_versions,
            pack_games: std::mem::take(&mut self.pack_games),
            ..Self::default()
        };
    }

    pub fn pack_game_options(&self, loader: Option<Loader>) -> &[String] {
        self.pack_games
            .get(&loader)
            .map_or(&[], |entry| entry.games.as_slice())
    }

    pub fn release_icons(&self, cx: &mut App) {
        if let Some(page) = self.page() {
            for url in page.hits.iter().filter_map(|hit| hit.icon_url.as_ref()) {
                ModrinthIcon::release(url, cx);
            }
        }
    }

    pub fn page(&self) -> Option<&modrinth::Page> {
        match &self.results {
            Remote::Ready(page) => Some(page),
            _ => None,
        }
    }

    pub fn project(&self) -> Option<&modrinth::Project> {
        let id = self.project.as_deref()?;
        self.page()?
            .hits
            .iter()
            .find(|project| project.project_id == id)
    }

    pub fn release(&self, id: &str) -> Option<&Arc<modrinth::Version>> {
        match &self.versions {
            Remote::Ready(versions) => versions.iter().find(|version| version.id == id),
            _ => None,
        }
    }
}

pub fn project_labels(project: &modrinth::Project, kind: ProjectType) -> Vec<&'static str> {
    project
        .display_categories
        .iter()
        .filter_map(|name| {
            categories(kind)
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, label)| tr!(label))
        })
        .collect()
}

pub fn version_tokens(labels: Vec<String>) -> Div {
    let len = labels.len();
    div()
        .flex()
        .flex_wrap()
        .max_w_full()
        .min_w_0()
        .gap(SPACE_S1)
        .children(labels.into_iter().enumerate().map(|(index, mut label)| {
            if index + 1 < len {
                label.push('、');
            }
            div().whitespace_nowrap().child(label)
        }))
}

pub fn shader_requirement(version: &modrinth::Version) -> String {
    if version.loaders.is_empty() {
        tr!("此版本未标注").into()
    } else {
        version
            .loaders
            .iter()
            .map(|name| modrinth::shader_loader_name(name))
            .collect::<Vec<_>>()
            .join(tr!(" 或 "))
    }
}

pub fn shader_hint(version: &modrinth::Version) -> &'static str {
    if ContentKind::Shader.directory(&version.loaders) == PackDirectory::ResourcePacks {
        tr!("按所选版本的要求配置后，在游戏的「资源包」设置中启用。")
    } else {
        tr!("启用前请确认目标实例已配置兼容的光影加载器。")
    }
}

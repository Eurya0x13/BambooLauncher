//! Modrinth has stable slugs. CurseForge supplies display names at runtime.
use crate::design_system::{Choice, IconName};
use crate::desktop::widgets::menu::Mark;

pub(super) fn modrinth(choice: &Choice<Option<&'static str>>) -> Mark {
    Mark::Glyph(choice.value.map_or(IconName::LayoutGrid, glyph))
}

pub(super) fn curseforge(choice: &Choice<Option<u32>>) -> Mark {
    let Some(_) = choice.value else {
        return Mark::Glyph(IconName::LayoutGrid);
    };
    let slug = choice.text().trim().to_ascii_lowercase().replace(' ', "-");
    Mark::Glyph(glyph(&slug))
}

fn glyph(category: &str) -> IconName {
    use IconName::*;

    match category {
        "adventure" | "adventure-and-rpg" | "exploration" => Compass,
        "challenging" | "hardcore" => Trophy,
        "combat" | "pvp" => Swords,
        "kitchen-sink" | "miscellaneous" => Boxes,
        "lightweight" | "small-/-light" => Feather,
        "magic" | "fantasy" => WandSparkles,
        "multiplayer" | "social" => UsersRound,
        "optimization" | "performance" => Gauge,
        "quests" | "quests-and-challenges" => ScrollText,
        "technology" | "tech" => Cpu,
        "decoration" | "cosmetic" => Armchair,
        "equipment" | "armor,-tools,-and-weapons" => Shield,
        "food" | "food-and-farming" => Apple,
        "game-mechanics" | "management" => Settings2,
        "library" | "api-and-library" => Library,
        "mobs" | "entities" => Cat,
        "storage" => Database,
        "transportation" => TramFront,
        "utility" | "server-utility" => Wrench,
        "worldgen" | "world-gen" => Globe,
        "economy" => Coins,
        "minigame" | "mini-game" => Gamepad2,
        "cursed" => Ghost,
        "8x-" | "16x" | "32x" | "48x" | "64x" | "128x" | "256x" | "512x+" => Grid2x2,
        "vanilla-like" | "vanilla+" | "blocks" => Box,
        "realistic" | "environment" => Mountain,
        "simplistic" | "cartoon" => Shapes,
        "themed" | "semi-realistic" => Palette,
        "items" => Package,
        "gui" => PanelsTopLeft,
        "fonts" => Type,
        "locale" => Languages,
        "audio" => Volume2,
        "models" => Cuboid,
        "modded" => Puzzle,
        "core-shaders" | "bloom" => Sun,
        "tweaks" => SlidersHorizontal,
        "potato" | "low" | "medium" | "high" => ChartNoAxesColumn,
        "atmosphere" => CloudSun,
        "colored-lighting" => Rainbow,
        "foliage" => Leaf,
        "path-tracing" => Waypoints,
        "pbr" => Layers,
        "reflections" => Blend,
        "shadows" => SunMoon,
        "screenshot" => Camera,
        _ => Tag,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::catalog::ResourceKind;
    use bamboo_ui_resources::modrinth_browser::categories;

    #[test]
    fn every_bundled_category_has_artwork() {
        for kind in ResourceKind::ALL
            .into_iter()
            .filter_map(ResourceKind::modrinth)
        {
            for (slug, _) in categories(kind) {
                assert_ne!(glyph(slug), IconName::Tag, "{slug}");
            }
        }
        assert_eq!(glyph("new-provider-category"), IconName::Tag);
    }
}

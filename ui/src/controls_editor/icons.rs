//! Only the editor's fixed catalog can resolve a stored identifier to a bundled SVG.
use super::IconName;
use bamboo_core::touch_controls::WidgetIcon::{self, *};

pub(super) fn glyph(icon: WidgetIcon) -> IconName {
    match icon {
        Up => IconName::ArrowUp,
        Left => IconName::ArrowLeft,
        Down => IconName::ArrowDown,
        Right => IconName::ArrowRight,
        Jump => IconName::ArrowUpFromLine,
        Sneak => IconName::ChevronsDown,
        Sprint => IconName::ChevronsRight,
        Inventory => IconName::Backpack,
        Mine => IconName::Pickaxe,
        Place => IconName::Box,
        Attack => IconName::Sword,
        Shield => IconName::Shield,
        Bow => IconName::BowArrow,
        Aim => IconName::Crosshair,
        Perspective => IconName::Eye,
        Chat => IconName::MessageCircle,
    }
}

pub(super) fn choices() -> [(WidgetIcon, &'static str); 16] {
    [
        (Up, tr!("向上")),
        (Left, tr!("向左")),
        (Down, tr!("向下")),
        (Right, tr!("向右")),
        (Jump, tr!("跳跃")),
        (Sneak, tr!("潜行")),
        (Sprint, tr!("疾跑")),
        (Inventory, tr!("背包")),
        (Mine, tr!("挖掘")),
        (Place, tr!("放置")),
        (Attack, tr!("攻击")),
        (Shield, tr!("盾牌")),
        (Bow, tr!("弓箭")),
        (Aim, tr!("瞄准")),
        (Perspective, tr!("切换视角")),
        (Chat, tr!("聊天")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::AssetSource as _;
    use std::collections::HashSet;

    #[test]
    fn every_button_icon_resolves_to_a_distinct_bundled_svg() {
        let mut paths = HashSet::new();
        for (icon, label) in choices() {
            let path = glyph(icon).path();
            assert!(!label.is_empty());
            assert!(path.starts_with("icons/") && path.ends_with(".svg"));
            let data = crate::desktop::LauncherAssets.load(&path).unwrap().unwrap();
            assert!(std::str::from_utf8(&data).unwrap().contains("<svg"));
            assert!(paths.insert(path));
        }
    }
}

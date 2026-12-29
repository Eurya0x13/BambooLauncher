pub(super) use bamboo_ui_badges::*;
pub(super) use bamboo_ui_widgets::*;

use gpui_kit::{App, Div, Styled as _};

use super::{app_shell::AppShell, catalog::ResourceKind};
use crate::design_system::{
    IconName,
    tokens::{SPACE_S4, ui_length},
};

impl AppShell {
    pub(super) fn detail_empty(&self, glyph: IconName, message: &'static str, cx: &App) -> Div {
        let layout = feedback::EmptyLayout::Staged {
            dense: self.appearance.compact,
        };

        feedback::EmptyState::new(glyph, message)
            .render(layout, None, None, cx)
            .pt(ui_length(SPACE_S4))
    }

    pub(super) fn workspace_panel(&self, cx: &App) -> Div {
        panel_on(self.appearance.workspace_surface(cx), cx)
    }
}

pub(super) fn kind_icon(kind: ResourceKind) -> IconName {
    match kind {
        ResourceKind::Pack => IconName::Package,
        ResourceKind::Mod => IconName::Puzzle,
        ResourceKind::Texture => IconName::Image,
        ResourceKind::Shader => IconName::Sun,
        ResourceKind::Data => IconName::Database,
        ResourceKind::World => IconName::Globe,
    }
}

pub(super) use bamboo_ui_create::InstanceForm;

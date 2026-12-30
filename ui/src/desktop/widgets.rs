pub(super) use bamboo_ui_badges::*;
pub(super) use bamboo_ui_widgets::*;

use gpui_kit::{App, Div};

use super::{app_shell::AppShell, catalog::ResourceKind};
use crate::design_system::IconName;

impl AppShell {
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

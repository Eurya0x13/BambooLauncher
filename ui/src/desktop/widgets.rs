pub(super) mod menu;
pub(super) use bamboo_ui_badges::*;
pub(super) use bamboo_ui_widgets::*;

use gpui_kit::{
    App, Div, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div,
};

use super::{
    app_shell::AppShell,
    catalog::{ResourceKind, loader_icon},
    model::Instance,
    settings::game::GameSettings,
};
use crate::design_system::{IconName, icon, sized_icon, tokens::*};

impl AppShell {
    pub(super) fn detail_tile(&self, compact: bool, cx: &App) -> Div {
        self.workspace_panel(cx)
            .p(if compact { SPACE_S2 } else { SPACE_S4 })
            .gap_0()
    }

    pub(super) fn tile_icon(&self, glyph: IconName, compact: bool, cx: &App) -> Div {
        let size = if compact { SPACE_S6 } else { BUTTON_MEDIUM };

        icon_tile(ui_length(size), cx).child(if compact {
            crate::design_system::inline_icon(glyph).into_any_element()
        } else {
            icon(glyph).into_any_element()
        })
    }

    pub(super) fn detail_section(
        &self,
        glyph: IconName,
        label: impl Into<SharedString>,
        cx: &App,
    ) -> Div {
        detail_section(self.appearance.has_backdrop(), glyph, label, cx)
    }

    pub(super) fn detail_empty(&self, glyph: IconName, message: &'static str, cx: &App) -> Div {
        // A panel on the landscape has height to spare.
        if self.appearance.staged {
            return column()
                .w_full()
                .items_center()
                .gap(SPACE_S3)
                .pt(ui_length(METRIC_PLACEHOLDER_EMPTY))
                .child(muted("", cx).child(sized_icon(glyph, ICON_EMPTY)))
                .child(TEXT_BODY.apply(muted(message, cx).id("detail-empty").role(Role::Status)));
        }

        row()
            .border_b(STROKE_DIVIDER)
            .border_color(self.appearance.workspace_divider(cx))
            .items_center()
            .py(SPACE_S3)
            .child(mark(None, glyph, BUTTON_SMALL, cx))
            .child(TEXT_DETAIL.apply(muted(message, cx).id("detail-empty").role(Role::Status)))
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

pub(super) fn runtime_summary(
    instance: &Instance,
    settings: Option<&GameSettings>,
    cx: &App,
) -> impl IntoElement + use<> {
    let game = row()
        .justify_end()
        .flex_wrap()
        .gap(SPACE_S2)
        .children(instance.kind().map(|kind| picture(kind.icon(), ICON_SMALL)))
        .child(instance.version.clone());
    let loader = row()
        .justify_end()
        .flex_wrap()
        .gap(SPACE_S2)
        .children(loader_icon(instance.loader).map(|path| picture(path, ICON_SMALL)))
        .child(instance.loader.label());
    let applied = settings.map(|settings| instance.options.resolve(&settings.saved.game));

    div()
        .flex()
        .flex_col()
        .child(configuration_row(tr!("Minecraft 版本"), game, cx))
        .child(configuration_row(tr!("Mod 加载器"), loader, cx))
        .children(
            instance
                .build
                .as_ref()
                .map(|build| configuration_row(tr!("加载器版本"), div().child(build.clone()), cx)),
        )
        .child(configuration_row(
            tr!("所需 Java"),
            required_java_label(instance.required_java()),
            cx,
        ))
        .children(settings.zip(applied.as_ref()).map(|(settings, game)| {
            configuration_row(
                "JVM",
                settings.java_label(&game.java, instance.required_java()),
                cx,
            )
        }))
        .children(instance.pack.as_ref().map(|pack| {
            configuration_row(
                tr!("整合包"),
                format!("{} - {}", pack.record.title, pack.record.version),
                cx,
            )
        }))
        .children(
            applied
                .filter(|game| !game.jvm_args.trim().is_empty())
                .map(|game| configuration_row(tr!("JVM 参数"), div().child(game.jvm_args), cx)),
        )
}

pub(super) use bamboo_ui_create::InstanceForm;

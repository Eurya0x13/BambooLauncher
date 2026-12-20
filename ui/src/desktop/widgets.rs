pub(super) use bamboo_ui_widgets::*;

use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div,
};

use super::{
    app_shell::AppShell,
    catalog::loader_icon,
    instance_icons::IconDraft,
    model::Instance,
    settings::game::{AdvancedForm, GameSettings},
};
use crate::design_system::{IconName, InputState, icon, palette, tokens::*};

impl AppShell {
    pub(super) fn detail_tile(&self, compact: bool, cx: &App) -> Div {
        self.workspace_panel(cx)
            .p(if compact { SPACE_S2 } else { SPACE_S4 })
            .gap_0()
    }

    pub(super) fn tile_icon(&self, glyph: IconName, compact: bool, cx: &App) -> Div {
        let colors = palette(cx);

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(ui_length(if compact { SPACE_S6 } else { BUTTON_MEDIUM }))
            .bg(colors.surface_selected)
            .text_color(colors.accent)
            .child(if compact {
                crate::design_system::inline_icon(glyph).into_any_element()
            } else {
                icon(glyph).into_any_element()
            })
    }

    pub(super) fn detail_section(
        &self,
        number: &'static str,
        label: impl Into<SharedString>,
        cx: &App,
    ) -> Div {
        let colors = palette(cx);

        row()
            .min_h(ui_length(BUTTON_SMALL + SPACE_S2 + STROKE_DIVIDER))
            .flex_wrap()
            .justify_between()
            .gap(SPACE_S2)
            .pb(SPACE_S2)
            .border_b(STROKE_DIVIDER)
            .border_color(if self.appearance.has_backdrop() {
                gpui_kit::transparent_black()
            } else {
                colors.text
            })
            .child(
                row()
                    .gap(SPACE_S3)
                    .child(TEXT_H3.apply(div().text_color(colors.accent).child(number)))
                    .child(TEXT_H3.apply(div().child(label.into()))),
            )
    }

    pub(super) fn detail_empty(&self, glyph: IconName, message: &'static str, cx: &App) -> Div {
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

pub(super) struct InstanceForm {
    pub icon: IconDraft,
    pub name: Entity<InputState>,
    pub game: AdvancedForm,
}

impl InstanceForm {
    pub(super) fn new(
        instance: &Instance,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Self {
        let name = input("输入实例名称", window, cx, |_, _| {});
        name.update(cx, |name, cx| {
            name.set_value(instance.name.clone(), window, cx)
        });

        Self {
            name,
            game: AdvancedForm::instance(
                settings,
                instance.options.clone(),
                instance.required_java(),
                window,
                cx,
            ),
            icon: IconDraft::new(instance.icon.clone(), cx.focus_handle()),
        }
    }

    pub(super) fn focus_on_entry(
        &self,
        container: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        focus_text_on_desktop(&self.name, container, window, cx);
    }

    pub(super) fn name_field(
        &self,
        error: Option<&'static str>,
        surface: Hsla,
        cx: &App,
    ) -> impl IntoElement {
        crate::design_system::text_field_on(
            "instance-name",
            tr!("实例名称"),
            &self.name,
            error,
            surface,
            cx,
        )
    }

    pub(super) fn fields(
        &self,
        error: Option<&'static str>,
        settings: &GameSettings,
        surface: Hsla,
        cx: &Context<AppShell>,
    ) -> impl IntoElement {
        column()
            .gap(SPACE_S2)
            .child(self.name_field(error, surface, cx))
            .child(self.game.instance_panel(settings, surface, cx))
    }
}

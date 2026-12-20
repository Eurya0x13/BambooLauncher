use bamboo_design::design_system::{
    Button, ButtonState, ButtonVariant, ControlSize, StatusTone, palette, status, tokens::*,
};
use bamboo_java::java::BundledRuntime;
use bamboo_ui_model::model::ItemId;
use bamboo_ui_widgets::{Dispatch, column, muted, row};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, InteractiveElement as _, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, div,
};

#[derive(Clone)]
pub enum Action {
    Edit(u8, bool),
}
pub struct Panel<'a> {
    pub runtimes: &'a [BundledRuntime],
    pub game_active: bool,
    pub download: &'a dyn Fn(u8) -> Option<(ItemId, &'static str, StatusTone)>,
    pub busy: bool,
    pub error: Option<&'a String>,
    pub actions: Dispatch<Action>,
}

impl Panel<'_> {
    pub fn render(&self, panel: Div, heading_section: Div, cx: &App) -> Div {
        let settings = self;
        let colors = palette(cx);
        let busy = settings.busy || self.game_active;

        panel
            .gap_0()
            .py(SPACE_S2)
            .child(heading_section)
            .children(settings.error.map(|error| {
                status(error.clone(), StatusTone::Danger, cx)
                    .id("java-operation-error")
                    .role(Role::Alert)
            }))
            .child(
                column()
                    .id("java-runtimes")
                    .role(Role::Table)
                    .aria_label(tr!("Java 运行时列表"))
                    .gap_0()
                    .children(
                        settings
                            .runtimes
                            .iter()
                            .enumerate()
                            .map(|(index, runtime)| {
                                let major = runtime.major;
                                let installed = runtime.version.is_some();
                                let queued = (self.download)(major);

                                let (label, tone, action) = if let Some((_, label, tone)) = queued {
                                    (label, tone, tr!("查看进度"))
                                } else if installed {
                                    (tr!("已解包"), StatusTone::Success, tr!("清理解包文件"))
                                } else {
                                    (tr!("待解包"), StatusTone::Neutral, tr!("解包"))
                                };

                                row()
                                    .id(("bundled-java", major as usize))
                                    .role(Role::Row)
                                    .min_h(ui_length(SETTINGS_RECORD_MIN_HEIGHT))
                                    .px(SPACE_S3)
                                    .border_color(colors.border)
                                    .when(index > 0, |row| row.border_t(STROKE_DIVIDER))
                                    .child(
                                        column()
                                            .flex_1()
                                            .gap_0()
                                            .child(TEXT_BODY.apply(div().child(tr_format!(
                                                "内置 Java {major}",
                                                major = major
                                            ))))
                                            .children(runtime.version.as_ref().map(|version| {
                                                TEXT_CAPTION.apply(muted(version.clone(), cx))
                                            })),
                                    )
                                    .child(status(label, tone, cx))
                                    .child(
                                        Button::new(("edit-bundled-java", major as usize), action)
                                            .tile()
                                            .size(ControlSize::Small)
                                            .variant(ButtonVariant::Outline)
                                            .state(ButtonState::disabled_if(
                                                queued.is_none() && busy,
                                            ))
                                            .on_click(
                                                self.actions.click(Action::Edit(major, installed)),
                                            ),
                                    )
                            }),
                    ),
            )
    }
}

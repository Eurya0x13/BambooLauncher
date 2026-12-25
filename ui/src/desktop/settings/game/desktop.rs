//! Global preferences. Keep the same choice entities as the saved form:
//! picking a value still goes through its normal validation and confirmation.
use super::*;
use crate::design_system::{Button, Choice, PickerBar};
use crate::desktop::{
    settings::cards::{Group, Groups, TrackedRow, heading, panel},
    staging::{choose, line_width, setting_face, units},
    widgets::{column, menu, row},
};
use gpui_kit::{
    FontWeight, InteractiveElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _,
    component::tooltip::Tooltip,
};

mod performance;

fn labels(title: &'static str, hint: &'static str, cx: &App) -> Div {
    column()
        .gap(ui_length(SPACE_MICRO))
        .child(TEXT_LABEL.apply(div().child(title)))
        .children((!hint.is_empty()).then(|| TEXT_CAPTION.apply(muted(hint, cx))))
}

fn line() -> Div {
    row()
        .w_full()
        .min_w_0()
        .min_h(ui_length(PickerBar::height()))
        .gap(ui_length(SPACE_S4))
        .justify_between()
}

fn group(title: &'static str, cx: &App) -> Div {
    panel(cx).gap(ui_length(SPACE_S2)).child(heading(title, cx))
}

impl AppShell {
    fn game_switch_row(
        &self,
        id: &'static str,
        title: &'static str,
        hint: &'static str,
        field: &Entity<bool>,
        cx: &Context<AppShell>,
    ) -> TrackedRow {
        let state = field.clone();
        let control = line().child(labels(title, hint, cx).flex_1()).child(toggle(
            id,
            title,
            *field.read(cx),
            false,
            cx.listener(move |view, value, window, cx| {
                state.update(cx, |checked, _| *checked = *value);
                view.save_global_game(window, cx);
            }),
        ));
        self.setting_row(title, control)
    }
}

#[derive(IntoElement)]
struct ChoiceRow {
    id: &'static str,
    width: f32,
    title: &'static str,
    hint: &'static str,
    value: SharedString,
    options: Vec<SharedString>,
    menu: Box<dyn FnOnce(gpui_kit::Pixels) -> Div>,
}

impl RenderOnce for ChoiceRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let padding = BUTTON_DESKTOP_PADDING * 2. + ICON_SMALL + SPACE_S2 + SPACE_S1;
        let required = |text: &str| {
            let label = line_width(text, TEXT_ACTION.size * scale, &style, window) / scale;
            label.ceil() + f32::from(padding)
        };
        let phone = cfg!(target_os = "android");
        let room = (self.width - if phone { 24. } else { 40. }).max(1.);
        let normal = if phone {
            (room * 0.54).clamp(150., 256.)
        } else {
            (room * 0.45).clamp(210., 340.)
        };
        // Size once for all choices so choosing a longer Java path or GPU name
        // doesn't move the field or hide the model number in the open menu.
        let narrow = room < if phone { 286. } else { 370. };
        let stacked = narrow || self.options.iter().any(|label| required(label) > normal);
        let width = units(if stacked { room } else { normal });
        let trigger = width.to_pixels(window.rem_size());
        let popup = if phone {
            // Reserve room for the menu insets, gap and check mark.
            // Grow left from the trigger, but stay within the settings card.
            let longest = self
                .options
                .iter()
                .map(|label| line_width(label, TEXT_ACTION.size * scale, &style, window))
                .fold(0., f32::max);
            let limit = units(room).to_pixels(window.rem_size());
            px(longest.ceil() + 69.).min(limit).max(trigger)
        } else {
            trigger
        };
        let menu = (self.menu)(popup);
        let menu = menu.w_full().when(required(&self.value) > room, |menu| {
            let value = self.value;
            div()
                .child(
                    menu.id(SharedString::from(format!("{}-value", self.id)))
                        .tooltip(move |window, cx| Tooltip::new(value.clone()).build(window, cx)),
                )
                .w_full()
        });
        let caption = labels(self.title, self.hint, cx);

        if stacked {
            column()
                .gap(ui_length(SPACE_TIGHT))
                .child(caption)
                .child(menu)
        } else {
            line()
                .child(caption.flex_1())
                .child(menu.w(width).flex_shrink_0())
        }
    }
}

impl AppShell {
    fn game_choice_row<T: Clone + Default + PartialEq + 'static>(
        &self,
        width: f32,
        id: &'static str,
        title: &'static str,
        hint: &'static str,
        state: &Entity<SelectFieldState<T>>,
        items: impl AsRef<[Choice<T>]> + 'static,
        cx: &App,
    ) -> TrackedRow {
        let current = state.read(cx).selected_value().cloned().unwrap_or_default();
        let value = items
            .as_ref()
            .iter()
            .find(|item| item.value == current)
            .map_or_else(|| tr!("请选择").into(), Choice::text);
        let face = setting_face(id, value.to_string(), false, cx);
        let field = state.clone();
        let control = ChoiceRow {
            id,
            width,
            title,
            hint,
            value,
            options: items.as_ref().iter().map(Choice::text).collect(),
            menu: Box::new(move |width| {
                div().min_w_0().child(menu::attach_choices_with(
                    id,
                    face,
                    title,
                    items,
                    current,
                    menu::Presentation::Field(width),
                    move |value, window, cx| choose(&field, value, window, cx),
                ))
            }),
        };
        self.setting_row(title, control)
    }

    pub(in crate::desktop::settings) fn general_settings_rows(
        &self,
        width: f32,
        cx: &Context<Self>,
    ) -> Option<Groups> {
        let settings = &self.game_settings;
        let form = settings.form.as_ref()?;
        let language = group(tr!("语言"), cx)
            .child(self.game_choice_row(
                width,
                "launcher-language",
                tr!("启动器语言"),
                "",
                &form.language,
                GlobalForm::language_choices(),
                cx,
            ))
            .child(self.game_switch_row(
                "sync-game-language",
                tr!("游戏语言跟随启动器"),
                tr!("下次启动 Minecraft 时应用同一语言。"),
                &form.sync_game_language,
                cx,
            ));

        let instances = group(tr!("实例与下载"), cx)
            .child(self.game_choice_row(
                width,
                "isolation",
                tr!("全局版本隔离"),
                tr!("只影响新建实例。"),
                &form.isolation,
                GlobalForm::isolation_choices(),
                cx,
            ))
            .child(self.game_choice_row(
                width,
                "game-download-source",
                tr!("游戏文件下载源"),
                "",
                &form.download_source,
                GlobalForm::source_choices(),
                cx,
            ));

        #[cfg(target_os = "android")]
        let window_size = self.setting_row(
            tr!("游戏窗口大小"),
            line()
                .child(
                    labels(
                        tr!("游戏窗口大小"),
                        tr!("Android 上的游戏固定全屏运行。"),
                        cx,
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(TEXT_LABEL.apply(muted(tr!("全屏"), cx))),
        );
        #[cfg(not(target_os = "android"))]
        let window_hint = if settings
            .platform
            .as_ref()
            .is_some_and(|host| host.borderless)
        {
            ""
        } else {
            tr!("当前窗口系统不提供全屏窗口模式。")
        };
        #[cfg(not(target_os = "android"))]
        let window_size = self.game_choice_row(
            width,
            "game-window-mode",
            tr!("游戏窗口大小"),
            window_hint,
            &form.window_mode,
            GlobalForm::window_choices(settings),
            cx,
        );
        let launch = group(tr!("启动设置"), cx)
            .child(window_size)
            .child(self.game_switch_row(
                "game-integrity",
                tr!("检查游戏完整性"),
                tr!("启动前校验必要的游戏文件。"),
                &form.integrity,
                cx,
            ));

        Some(vec![
            (Group::Language, language),
            (Group::Instances, instances),
            (Group::Launch, launch),
        ])
    }
}

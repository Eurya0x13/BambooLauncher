//! Global preferences. Keep the same choice entities as the saved form:
//! picking a value still goes through its normal validation and confirmation.
use super::*;
use crate::design_system::{Button, Choice, IconName, PickerBar};
use crate::desktop::{
    settings::cards::{Group, Groups, TrackedRow, heading},
    widgets::{column, row},
};
use bamboo_ui_widgets::settings::SettingRow;
use gpui_kit::FontWeight;

mod performance;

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
        let control = toggle(
            id,
            title,
            *field.read(cx),
            false,
            cx.listener(move |view, value, window, cx| {
                state.update(cx, |checked, _| *checked = *value);
                view.save_global_game(window, cx);
            }),
        );
        self.setting_row(title, SettingRow::control(title, hint, control, cx))
    }

    fn game_choice_row<T: Clone + Default + PartialEq + 'static>(
        &self,
        width: f32,
        icon: Option<IconName>,
        id: &'static str,
        title: &'static str,
        hint: &'static str,
        state: &Entity<SelectFieldState<T>>,
        items: impl AsRef<[Choice<T>]> + 'static,
        cx: &App,
    ) -> TrackedRow {
        let room = SettingRow::content_width(self.settings_layout().inner_width(width), icon);
        let control = Select::row(room, id, title, hint, state, items, cx);
        let row = self.setting_row(title, control);
        if let Some(icon) = icon {
            row.icon(icon)
        } else {
            row
        }
    }

    pub(in crate::desktop::settings) fn general_settings_rows(
        &self,
        width: f32,
        cx: &Context<Self>,
    ) -> Option<Groups> {
        let settings = &self.game_settings;
        let form = settings.form.as_ref()?;
        let language = self
            .settings_group(tr!("语言"), cx)
            .with_symbols()
            .child(self.game_choice_row(
                width,
                Some(IconName::Globe),
                "launcher-language",
                tr!("启动器语言"),
                "",
                &form.language,
                GlobalForm::language_choices(),
                cx,
            ))
            .child(
                self.game_switch_row(
                    "sync-game-language",
                    tr!("游戏语言跟随启动器"),
                    tr!("下次启动 Minecraft 时应用同一语言。"),
                    &form.sync_game_language,
                    cx,
                )
                .icon(IconName::RefreshCw),
            );

        let instances = self
            .settings_group(tr!("实例与下载"), cx)
            .with_symbols()
            .child(self.game_choice_row(
                width,
                Some(IconName::Layers),
                "isolation",
                tr!("全局版本隔离"),
                tr!("只影响新建实例。"),
                &form.isolation,
                GlobalForm::isolation_choices(),
                cx,
            ))
            .child(self.game_choice_row(
                width,
                Some(IconName::Download),
                "game-download-source",
                tr!("游戏文件下载源"),
                "",
                &form.download_source,
                GlobalForm::source_choices(),
                cx,
            ));

        #[cfg(target_os = "android")]
        let window_size = self
            .setting_row(
                tr!("游戏窗口大小"),
                SettingRow::control(
                    tr!("游戏窗口大小"),
                    tr!("Android 上的游戏固定全屏运行。"),
                    TEXT_LABEL.apply(muted(tr!("全屏"), cx)),
                    cx,
                ),
            )
            .icon(IconName::Monitor);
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
            Some(IconName::Monitor),
            "game-window-mode",
            tr!("游戏窗口大小"),
            window_hint,
            &form.window_mode,
            GlobalForm::window_choices(settings),
            cx,
        );
        let launch = self
            .settings_group(tr!("启动设置"), cx)
            .with_symbols()
            .child(window_size)
            .child(
                self.game_switch_row(
                    "game-integrity",
                    tr!("检查游戏完整性"),
                    tr!("启动前校验必要的游戏文件。"),
                    &form.integrity,
                    cx,
                )
                .icon(IconName::ShieldCheck),
            );

        Some(vec![
            (Group::Language, language.build()),
            (Group::Instances, instances.build()),
            (Group::Launch, launch.build()),
        ])
    }
}

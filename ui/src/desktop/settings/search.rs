//! Search the names of settings, never the contents of editable fields or paths.
use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, KeyDownEvent, Modifiers, ParentElement as _,
    ScrollHandle, Styled as _, Window, base::GlobalState, div,
};

use super::{SettingsTab, cards::Group, controls::ControlTarget};
use crate::design_system::{IconName, InputEvent, InputState, palette, sized_icon, tokens::*};
#[cfg(not(target_os = "android"))]
use crate::desktop::java_runtime::JavaButton;
use crate::desktop::{
    app_shell::{AppShell, Route},
    staging::ToolbarSearch,
    widgets::{input, reset_scroll},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchTarget {
    Section(Group),
    Control(ControlTarget),
    #[cfg(not(target_os = "android"))]
    Java(JavaButton),
}

impl SearchTarget {
    fn group(self) -> Group {
        match self {
            Self::Section(group) => group,
            Self::Control(_) => Group::Controls,
            #[cfg(not(target_os = "android"))]
            Self::Java(_) => Group::Java,
        }
    }
}

#[derive(Clone, Copy)]
struct Hit {
    target: SearchTarget,
    title: &'static str,
}

impl Group {
    fn tab(self) -> SettingsTab {
        use SettingsTab as Tab;
        match self {
            Self::Language | Self::Instances | Self::Launch => Tab::General,
            Self::Memory | Self::Runtime | Self::Graphics | Self::Jvm => Tab::Performance,
            #[cfg(not(target_os = "android"))]
            Self::Commands => Tab::Performance,
            Self::Storage => Tab::Directories,
            Self::Controls => Tab::Controls,
            Self::Java => Tab::Java,
            Self::Theme | Self::Wallpaper | Self::Display => Tab::Appearance,
            Self::Updates => Tab::About,
            #[cfg(any(windows, target_os = "linux"))]
            Self::Associations => Tab::About,
        }
    }
}

/// Controls sharing a panel are separate destinations on a short viewport.
fn matches_for(term: &str, touch: bool) -> Vec<Hit> {
    use Group::*;

    let term = term.trim().to_lowercase();
    if term.is_empty() {
        return Vec::new();
    }
    let terms = term.split_whitespace().collect::<Vec<_>>();
    let mut matches = Vec::new();
    let settings = [
        (
            Language,
            "启动器语言",
            "language english 中文 简体 英语 英文",
        ),
        (Language, "游戏语言跟随启动器", "minecraft language sync"),
        (Instances, "全局版本隔离", "isolation mods 模组 实例"),
        (Instances, "游戏文件下载源", "download mirror source 镜像"),
        (Launch, "游戏窗口大小", "window size fullscreen 全屏 无边框"),
        (Launch, "检查游戏完整性", "verify files integrity 校验"),
        (Memory, "内存分配", "memory ram heap 堆 分配"),
        (Runtime, "默认 Java", "java default 选择"),
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        (Runtime, "进程优先级", "priority process"),
        #[cfg(any(windows, target_os = "linux"))]
        (Runtime, "Java 线程调度", "scheduling threads"),
        (
            Graphics,
            "图形设置",
            "api gpu opengl vulkan renderer 显卡 渲染",
        ),
        (Jvm, "JVM 参数", "jvm arguments args 高级启动选项"),
        #[cfg(not(target_os = "android"))]
        (
            Commands,
            "启动与退出命令",
            "commands script hook 启动前 退出后 脚本",
        ),
        (
            Storage,
            "游戏目录与缓存",
            "storage folders cache cleanup 清理 空间 文件",
        ),
        (Java, "Java 运行时", "java runtime jdk jre"),
        (
            Theme,
            "界面主题",
            "theme light dark system 浅色 深色 跟随系统",
        ),
        (Theme, "主题配色", "accent color 自定义颜色"),
        (
            Wallpaper,
            "背景与壁纸",
            "background wallpaper 图片 透明度 模糊 opacity blur",
        ),
        (Display, "界面缩放", "scale zoom dpi 字号"),
        (Display, "减弱动画", "motion animation 动效"),
        (Display, "紧凑模式", "compact instances 行内间距"),
        #[cfg(not(target_os = "android"))]
        (
            Display,
            "启动游戏后",
            "launch minimize close restore 恢复窗口 最小化 关闭",
        ),
        (
            Updates,
            "启动器更新",
            "update version check releases 版本 发布 检查更新",
        ),
        #[cfg(any(windows, target_os = "linux"))]
        (
            Associations,
            "整合包文件关联",
            "association mrpack 打开方式",
        ),
    ]
    .into_iter()
    .map(|(group, label, aliases)| (SearchTarget::Section(group), label, aliases));
    #[cfg(not(target_os = "android"))]
    let settings = settings.chain([
        (
            SearchTarget::Java(JavaButton::AddPath),
            "添加自定义路径",
            "java path",
        ),
        (
            SearchTarget::Java(JavaButton::Download),
            "下载 JRE",
            "java download",
        ),
    ]);
    let controls = [
        (ControlTarget::Mode, "操作模式", "control mode presets 预设"),
        (
            ControlTarget::Profiles,
            "布局方案",
            "layout profile profiles 方案管理",
        ),
        (ControlTarget::Sensitivity, "视角灵敏度", "look sensitivity"),
        (
            ControlTarget::Horizontal,
            "水平灵敏度（X 轴）",
            "horizontal sensitivity x",
        ),
        (
            ControlTarget::Vertical,
            "垂直灵敏度（Y 轴）",
            "vertical sensitivity y",
        ),
        (
            ControlTarget::LookGesture,
            "反转 Y 轴",
            "invert y axis 反转",
        ),
        (
            ControlTarget::LookGesture,
            "转向加速模式",
            "look acceleration",
        ),
        (ControlTarget::Slop, "视角起滑死区", "look drag slop 起滑"),
        (
            ControlTarget::LookGesture,
            "左半屏禁止抢占视角",
            "block look on left half",
        ),
        (
            ControlTarget::LookGesture,
            "多指视角无缝接力",
            "multi finger look handoff",
        ),
        (
            ControlTarget::Interaction,
            "按键与交互",
            "buttons interaction gestures 手势",
        ),
        (
            ControlTarget::Interaction,
            "动作键拖动转视角",
            "drag to look on action keys",
        ),
        (
            ControlTarget::Interaction,
            "菜单/背包辅助按键",
            "menu inventory assist",
        ),
        (
            ControlTarget::EdgeGuard,
            "边缘防误触保护",
            "edge palm guard",
        ),
    ]
    .into_iter()
    .filter(|_| touch)
    .map(|(target, label, aliases)| (SearchTarget::Control(target), label, aliases));
    for (target, label, aliases) in settings.chain(controls) {
        let group = target.group();
        let title = tr!(label);
        let name = title.to_lowercase();
        let category = group.tab().title().to_lowercase();
        let touch_terms = if group == Controls {
            "touch controls 触控 操作与布局"
        } else {
            ""
        };
        let prefix = name.starts_with(&term) || label.starts_with(&term);
        let score = if name == term || label == term || (prefix && category == term) {
            0
        } else if prefix {
            1
        } else if name.contains(&term)
            || label.contains(&term)
            || (group == Controls && aliases.split_whitespace().any(|word| word == term))
        {
            2
        } else if terms.iter().all(|word| {
            // The trailing "y" in "sensitivity" is not an axis name.
            if group == Controls && matches!(*word, "x" | "y") {
                return aliases.split_whitespace().any(|alias| alias == *word);
            }
            [label, &name, &category, aliases, touch_terms]
                .iter()
                .any(|text| text.contains(word))
        }) {
            3
        } else {
            continue;
        };
        matches.push((score, Hit { target, title }));
    }
    matches.sort_by_key(|(score, _)| *score);

    matches.into_iter().map(|(_, hit)| hit).collect()
}

pub(in crate::desktop) struct Search {
    query: Entity<InputState>,
    cursor: usize,
    hits: Vec<Hit>,
    pub(super) scroll: ScrollHandle,
}

impl Search {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let query = input("搜索设置", window, cx, |view, cx| {
            let search = &mut view.settings_nav.search;
            let value = search.query.read(cx).value();
            search.hits = matches_for(&value, view.controls.available);
            search.cursor = 0;
            reset_scroll(&search.scroll);
        });
        cx.subscribe_in(&query, window, |view, _, event, window, cx| {
            if matches!(
                event,
                InputEvent::PressEnter {
                    secondary: false,
                    shift: false
                }
            ) {
                let search = &view.settings_nav.search;
                if let Some(&hit) = search.hits.get(search.cursor) {
                    view.visit_setting(hit, window, cx);
                }
            }
        })
        .detach();

        Self {
            query,
            cursor: 0,
            hits: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }

    pub(in crate::desktop) fn active(&self, cx: &App) -> bool {
        !self.query.read(cx).value().trim().is_empty()
    }

    pub(super) fn results(&self, compact: bool, cx: &Context<AppShell>) -> Vec<Div> {
        let c = palette(cx);
        if self.hits.is_empty() {
            return vec![
                bamboo_ui_widgets::settings::Panel::new(compact)
                    .body(cx)
                    .items_center()
                    .py(ui_length(SPACE_S9))
                    .gap(ui_length(SPACE_COMPACT))
                    .text_color(c.text_muted)
                    .child(sized_icon(IconName::Search, ICON_SMALL))
                    .child(tr!("找不到匹配的设置")),
            ];
        }

        self.hits
            .iter()
            .enumerate()
            .map(|(i, &hit)| {
                let button = hit
                    .target
                    .group()
                    .tab()
                    .destination()
                    .result(("setting-result", i), hit.title, self.cursor == i, c)
                    .on_click(cx.listener(move |view, _, w, cx| view.visit_setting(hit, w, cx)));

                div().w_full().child(button)
            })
            .collect()
    }
}

fn search_shortcut(key: &str, mods: Modifiers, editing: bool) -> bool {
    match key {
        "f" => (mods.control || mods.platform) && !mods.alt && !mods.shift,
        "/" => mods == Modifiers::default() && !editing,
        _ => false,
    }
}

impl AppShell {
    fn accepts_settings_keys(&self, cx: &App) -> bool {
        #[cfg(not(target_os = "android"))]
        if self.java_settings.has_dialog() {
            return false;
        }
        self.route == Route::Settings
            && self.overlay.is_none()
            && !self.has_appearance_dialog()
            && !GlobalState::is_in_deferred_context(cx)
    }

    // The slash belongs to a focused editor, including JVM and command paths.
    fn editing_setting(&self, window: &Window, cx: &App) -> bool {
        self.settings_nav
            .search
            .query
            .focus_handle(cx)
            .is_focused(window)
            || self.game_settings.form.as_ref().is_some_and(|form| {
                [
                    &form.game.args,
                    #[cfg(not(target_os = "android"))]
                    &form.commands.before,
                    #[cfg(not(target_os = "android"))]
                    &form.commands.after,
                ]
                .iter()
                .any(|input| input.focus_handle(cx).is_focused(window))
            })
    }

    pub(super) fn settings_search_field(
        &self,
        window: &mut Window,
        narrow: bool,
        cx: &mut App,
    ) -> Div {
        let label = if narrow {
            tr!("搜索")
        } else {
            tr!("搜索设置")
        };
        let shortcut = !narrow
            && !cfg!(target_os = "android")
            && self.accepts_settings_keys(cx)
            && !self.editing_setting(window, cx);
        ToolbarSearch::new(
            "settings-query",
            tr!("搜索设置"),
            &self.settings_nav.search.query,
        )
        .placeholder(label, window, cx)
        .render(shortcut)
        .opacity(self.appearance.workspace_surface_opacity())
        .w_full()
    }

    pub(in crate::desktop) fn clear_settings_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = &self.settings_nav.search.query;
        if !field.read(cx).value().is_empty() {
            field.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    fn visit_setting(&mut self, hit: Hit, window: &mut Window, cx: &mut Context<Self>) {
        let group = hit.target.group();
        if group == Group::Controls && !self.controls.available {
            return;
        }
        let tab = group.tab();
        self.clear_settings_search(window, cx);
        self.page_focus.focus(window, cx);
        if tab != self.settings_tab {
            self.select_settings_tab(tab, window, cx);
        }
        match hit.target {
            SearchTarget::Control(target) => self.visit_control(target, window, cx),
            #[cfg(not(target_os = "android"))]
            SearchTarget::Java(button) if window.last_input_was_keyboard() => {
                // Hand off the next keystroke without opening the dialog on search.
                self.java_settings.button_focus(button).focus(window, cx);
            }
            _ => {}
        }
        if let Some(form) = &self.game_settings.form {
            match group {
                Group::Graphics => form.game.ui.update(cx, |ui, _| ui.graphics_open = true),
                Group::Jvm => form.game.ui.update(cx, |ui, _| ui.args_open = true),
                #[cfg(not(target_os = "android"))]
                Group::Commands => form.commands.open.update(cx, |open, _| *open = true),
                _ => {}
            }
        }
        self.settings_nav.reveal(group);
        self.settings_nav.field = Some(hit.title);
        cx.notify();
    }

    pub(in crate::desktop) fn settings_keys(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented() || !self.accepts_settings_keys(cx) {
            return;
        }
        let mods = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        let editing = key == "/" && self.editing_setting(window, cx);
        let search = &mut self.settings_nav.search;
        let focused = search.query.focus_handle(cx).is_focused(window);
        if search_shortcut(key, mods, editing) {
            window.prevent_default();
            search.query.focus_handle(cx).focus(window, cx);
            search
                .query
                .update(cx, |state, cx| state.select_all(window, cx));
        } else if mods == Default::default() && (focused || search.active(cx)) {
            match key {
                "escape" => {
                    self.clear_settings_search(window, cx);
                    self.page_focus.focus(window, cx);
                }
                "up" | "down" if focused && !search.hits.is_empty() => {
                    search.cursor = if key == "up" {
                        search.cursor.saturating_sub(1)
                    } else {
                        (search.cursor + 1).min(search.hits.len() - 1)
                    };
                    search.scroll.scroll_to_item(search.cursor);
                }
                _ => return,
            }
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::settings::controls::ControlSubTab;

    #[test]
    fn touch_results_select_the_right_page_and_field_in_both_languages() {
        use ControlSubTab as Tab;
        use ControlTarget as Target;

        for (query, target, tab, title) in [
            ("操作模式", Target::Mode, Tab::Mode, "操作模式"),
            ("control mode", Target::Mode, Tab::Mode, "操作模式"),
            ("布局方案", Target::Profiles, Tab::Mode, "布局方案"),
            ("Layout Profiles", Target::Profiles, Tab::Mode, "布局方案"),
            (
                "灵敏度",
                Target::Sensitivity,
                Tab::Sensitivity,
                "视角灵敏度",
            ),
            (
                "touch sensitivity",
                Target::Sensitivity,
                Tab::Sensitivity,
                "视角灵敏度",
            ),
            (
                "水平灵敏度",
                Target::Horizontal,
                Tab::Sensitivity,
                "水平灵敏度（X 轴）",
            ),
            (
                "sensitivity y",
                Target::Vertical,
                Tab::Sensitivity,
                "垂直灵敏度（Y 轴）",
            ),
            ("按键", Target::Interaction, Tab::Interaction, "按键与交互"),
            ("反转", Target::LookGesture, Tab::Sensitivity, "反转 Y 轴"),
            (
                "invert y",
                Target::LookGesture,
                Tab::Sensitivity,
                "反转 Y 轴",
            ),
            ("slop", Target::Slop, Tab::Sensitivity, "视角起滑死区"),
            (
                "误触",
                Target::EdgeGuard,
                Tab::Interaction,
                "边缘防误触保护",
            ),
            (
                "edge",
                Target::EdgeGuard,
                Tab::Interaction,
                "边缘防误触保护",
            ),
            (
                "inventory assist",
                Target::Interaction,
                Tab::Interaction,
                "菜单/背包辅助按键",
            ),
            (
                "interaction",
                Target::Interaction,
                Tab::Interaction,
                "按键与交互",
            ),
        ] {
            let hit = matches_for(query, true)[0];
            assert_eq!(hit.target.group(), Group::Controls, "{query}");
            assert_eq!(hit.title, tr!(title), "{query}");
            assert_eq!(hit.target, SearchTarget::Control(target), "{query}");
            assert_eq!(target.tab(), tab, "{query}");
            assert!(
                matches_for(query, false)
                    .iter()
                    .all(|hit| hit.target.group() != Group::Controls)
            );
        }
    }

    #[test]
    fn java_actions_are_only_indexed_where_their_buttons_exist() {
        for query in ["添加自定义路径", "下载 JRE"] {
            let hits = matches_for(query, false);
            assert_eq!(
                hits.iter().any(|hit| hit.title == tr!(query)),
                cfg!(not(target_os = "android")),
            );
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn java_search_keeps_the_action_distinct_from_the_runtime_list() {
        for (query, button) in [
            ("java path", JavaButton::AddPath),
            ("java download", JavaButton::Download),
        ] {
            let hit = matches_for(query, false)[0];
            assert_eq!(hit.target, SearchTarget::Java(button));
        }
        assert_eq!(
            matches_for("java", false)[0].target,
            SearchTarget::Section(Group::Java)
        );
    }

    #[test]
    fn slash_never_steals_typed_paths_or_modified_keys() {
        let plain = Modifiers::default();
        let ctrl = Modifiers {
            control: true,
            ..plain
        };
        assert!(search_shortcut("/", plain, false));
        assert!(!search_shortcut("/", plain, true));
        assert!(!search_shortcut("/", ctrl, false));
        assert!(!search_shortcut("f", plain, false));
        assert!(search_shortcut("f", ctrl, true));
    }

    #[test]
    fn distinct_hits_in_a_shared_panel_keep_their_destinations() {
        let hits = matches_for("  JAVA  ", false);
        assert_eq!(hits[0].target.group(), Group::Java);
        assert_eq!(hits[0].title, tr!("Java 运行时"));
        assert!(hits.iter().any(|hit| hit.title == tr!("默认 Java")));

        #[cfg(any(windows, target_os = "linux"))]
        {
            let thread = tr!("Java 线程调度");
            assert!(hits.iter().any(|hit| hit.title == thread));
            assert_eq!(matches_for("java thread", false)[0].title, thread);
        }
    }

    #[test]
    fn keyboard_search_obeys_aliases_and_visible_tabs() {
        assert!(matches_for("   ", false).is_empty());
        assert_eq!(matches_for("RaM", false)[0].target.group(), Group::Memory);
        #[cfg(not(target_os = "android"))]
        assert_eq!(
            matches_for("命令", false)[0].target.group(),
            Group::Commands
        );
        assert!(matches_for("touch", false).is_empty());
        assert_eq!(
            matches_for("touch", true)[0].target.group(),
            Group::Controls
        );
    }
}

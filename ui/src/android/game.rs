//! One embedded GPUI window per game process. Popup sessions own their views and drafts.
use super::*;
mod hud;
mod startup;
use crate::{
    controls_editor::ControlsEditor,
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, SliderEvent, SliderState, palette, scrollable,
        segmented, square_slider, toggle, tokens::*,
    },
    desktop::editor_appearance,
};
use bamboo_core::touch_controls::{SensitivityAxis, TouchProfile, save_sensitivity};
use bamboo_ui_widgets::{
    column,
    log::LogState,
    row,
    settings::{Panel, Select, SettingRow},
};
use gpui_kit::{
    Context, Div, Entity, FocusHandle, IntoElement, ParentElement as _, Render, ScrollHandle,
    Styled as _, div,
};
use serde::Deserialize;
use std::{path::PathBuf, sync::LazyLock};

pub use bamboo_ui_assets::LauncherAssets;

pub fn valid_input_slots(values: &[i32]) -> u64 {
    crate::game_input::valid_slots(values)
}

type SendAction = fn(i64, &str, i32, &str);

#[derive(Default, Deserialize)]
#[serde(default)]
struct Options {
    startup: Option<startup::Startup>,
    live: bool,
    zh: bool,
    reduce: bool,
    bound: bool,
    file: PathBuf,
    directory: PathBuf,
    profile: TouchProfile,
    enabled: bool,
    metrics: i32,
    gyro_available: bool,
    gyro_enabled: bool,
    gyro_sensitivity: i32,
    buttons: Vec<(i32, String, i32)>,
    deadzone: i32,
    speed: i32,
    device: String,
    system: String,
    screen: String,
}

impl Options {
    fn language(&self) -> &'static str {
        if self.zh { "zh-CN" } else { "en-US" }
    }

    fn locale(&self) -> crate::i18n::Locale {
        if self.zh {
            crate::i18n::Locale::Chinese
        } else {
            crate::i18n::Locale::English
        }
    }
}

enum Event {
    Open(Box<Options>),
    Progress(Box<startup::Progress>),
    Frame,
    Hud(hud::Sample),
    Back,
    Edited(Option<Box<TouchProfile>>),
    Close,
}

type Message = (i64, Event);

static EVENTS: LazyLock<(
    async_channel::Sender<Message>,
    async_channel::Receiver<Message>,
)> = LazyLock::new(async_channel::unbounded);

// Touch dispatch never waits for the renderer. A busy renderer consumes the latest
// pose, with at most one message per session outstanding and two recycled buffers.
#[derive(Default)]
struct Pending {
    session: Option<i64>,
    epoch: i32,
    values: Vec<f32>,
}

static LATEST: std::sync::Mutex<Pending> = std::sync::Mutex::new(Pending {
    session: None,
    epoch: 0,
    values: Vec::new(),
});

pub fn publish_hud(session: i64, mask: i32, rates: i64, cpu: i32, rss: i64, temperature: i32) {
    let sample = hud::Sample {
        mask,
        rates,
        cpu,
        rss,
        temperature,
    };
    let _ = EVENTS.0.try_send((session, Event::Hud(sample)));
}

pub const DISPLAY_STRIDE: usize = 11;

pub fn display(session: i64, epoch: i32, values: &[f32]) {
    let mut pending = LATEST.lock().unwrap_or_else(|error| error.into_inner());
    let wake = pending.session.replace(session) != Some(session);
    pending.epoch = epoch;
    pending.values.clear();
    pending.values.extend_from_slice(values);
    drop(pending);
    if wake {
        let _ = EVENTS.0.try_send((session, Event::Frame));
    }
}

pub fn open(id: i64, json: &str) -> bool {
    match serde_json::from_str::<Options>(json) {
        Ok(options) if options.startup.is_some() || options.file.is_absolute() => EVENTS
            .0
            .try_send((id, Event::Open(Box::new(options))))
            .is_ok(),
        Err(error) => {
            log::error!("Invalid game settings: {error}");
            false
        }
        _ => false,
    }
}

pub fn startup_progress(id: i64, json: &str) {
    match serde_json::from_str(json) {
        Ok(progress) => {
            let _ = EVENTS.0.try_send((id, Event::Progress(progress)));
        }
        Err(error) => log::warn!("Invalid startup snapshot: {error}"),
    }
}

pub fn input(id: i64, action: i32) {
    let event = match action {
        0 => Event::Back,
        3 => Event::Close,
        _ => return,
    };
    let _ = EVENTS.0.try_send((id, event));
}

pub(crate) fn finish_editor(id: i64, saved: Option<TouchProfile>) {
    let _ = EVENTS.0.try_send((id, Event::Edited(saved.map(Box::new))));
}

pub fn launch(
    cx: &mut App,
    platform: Rc<dyn gpui_kit::Platform>,
    send: SendAction,
    haptic: fn(Haptic),
    masked: fn(MaskedInputProvider),
) {
    bamboo_gpui_effects::install(cx, platform.text_system());
    bamboo_design::android::register(
        cx,
        Navigation {
            publish_back: |_| {},
            haptic,
        },
        |_| {},
    );
    init_android_theme(cx);
    let opening = open_window(WindowOptions::default(), cx, move |window, cx| {
        install_input(window, cx, masked);
        cx.new(|cx| {
            crate::android_insets::observe(cx);
            cx.spawn_in(window, async move |view, cx| {
                while let Ok((id, event)) = EVENTS.1.recv().await {
                    let result = view.update_in(cx, |view: &mut Overlay, window, cx| {
                        if let Event::Open(options) = event {
                            crate::i18n::apply(options.locale(), cx);
                            view.scale = editor_appearance(window, cx);
                            crate::design_system::use_overlay_background(cx);
                            let reduce = options.reduce || cx.reduce_motion();
                            cx.set_reduce_motion(reduce);
                            view.panel = Some((
                                id,
                                cx.new(|cx| Settings::new(id, send, *options, window, cx)),
                            ));
                        } else if let Some((current, panel)) = &view.panel
                            && *current == id
                        {
                            if matches!(event, Event::Close) {
                                AppShell::dismiss_menu(window, cx);
                                view.panel = None;
                            } else {
                                panel.update(cx, |panel, cx| panel.event(event, window, cx));
                            }
                        }
                        cx.notify();
                    });
                    if result.is_err() {
                        break;
                    }
                }
            })
            .detach();
            Overlay {
                panel: None,
                scale: 1.,
            }
        })
    });
    cx.spawn(async move |_| {
        if let Err(error) = opening.await {
            log::error!("Cannot open game overlay: {error}");
        }
    })
    .detach();
}

struct Overlay {
    panel: Option<(i64, Entity<Settings>)>,
    scale: f32,
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (safe, _) = crate::android_insets::logical(window);
        let size = window.viewport_size();
        let density = landscape_density(
            (size.width - safe.left - safe.right).into(),
            (size.height - safe.top - safe.bottom).into(),
        );
        window.set_rem_size(px(16.) * (density * self.scale));
        div()
            .size_full()
            .children(self.panel.as_ref().map(|(_, panel)| panel.clone()))
    }
}

struct Range {
    state: Entity<SliderState>,
    focus: FocusHandle,
    committed: f32,
}

struct Settings {
    session: i64,
    send: SendAction,
    options: Options,
    editor: Option<Entity<ControlsEditor>>,
    tab: usize,
    pad: usize,
    log: crate::game_log::Preview,
    log_list: Option<LogState>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    fields: Vec<Range>,
    frame: Vec<f32>,
    hud: hud::Bar,
    controls_epoch: i32,
    acknowledged: i32,
    saving: bool,
    close_after_save: bool,
}

impl Settings {
    fn new(
        session: i64,
        send: SendAction,
        options: Options,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        if options.startup.is_none() {
            focus.focus(window, cx);
        }
        let mut view = Self {
            session,
            send,
            options,
            editor: None,
            tab: 0,
            pad: 0,
            log: Default::default(),
            log_list: None,
            scroll: ScrollHandle::new(),
            focus,
            fields: Vec::new(),
            frame: Vec::new(),
            hud: hud::Bar::default(),
            controls_epoch: 0,
            acknowledged: 0,
            saving: false,
            close_after_save: false,
        };
        if !view.options.live && view.options.startup.is_none() {
            view.ranges(window, cx);
        }
        view
    }

    fn ranges(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::game_input::{DEADZONE, SPEED};

        self.fields.clear();
        let look = &self.options.profile.look;
        for (action, value, min, max, step) in [
            ("x", look.sensitivity_x * 100., 20., 300., 5.),
            ("y", look.sensitivity_y * 100., 20., 300., 5.),
            (
                "deadzone",
                self.options.deadzone as f32,
                DEADZONE.0 as f32,
                DEADZONE.1 as f32,
                1.,
            ),
            (
                "speed",
                self.options.speed as f32,
                SPEED.0 as f32,
                SPEED.1 as f32,
                1.,
            ),
            (
                "gyro_sensitivity",
                self.options.gyro_sensitivity as f32,
                10.,
                300.,
                5.,
            ),
        ] {
            let value = value.round().clamp(min, max);
            let state = cx.new(|_| {
                SliderState::new()
                    .min(min)
                    .max(max)
                    .step(step)
                    .default_value(value)
            });
            cx.subscribe_in(&state, window, move |view, source, event, window, cx| {
                let Some(field) = view.fields.iter_mut().find(|f| f.state == *source) else {
                    return;
                };
                if let SliderEvent::Release(value) = event {
                    let value = value.end().round();
                    if value != field.committed {
                        field.committed = value;
                        match action {
                            "x" | "y" => {
                                view.flush_sensitivity(window, cx);
                                cx.notify();
                                return;
                            }
                            "deadzone" => view.options.deadzone = value as i32,
                            "gyro_sensitivity" => view.options.gyro_sensitivity = value as i32,
                            _ => view.options.speed = value as i32,
                        }
                        (view.send)(view.session, action, value as i32, "");
                    }
                }
                cx.notify();
            })
            .detach();
            self.fields.push(Range {
                state,
                focus: cx.focus_handle(),
                committed: value,
            });
        }
    }

    // A release updates the desired slider value. Serialize writes for both axes
    // and coalesce additional releases while the previous fsync runs off-thread.
    fn flush_sensitivity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let axes = [SensitivityAxis::Horizontal, SensitivityAxis::Vertical];
        let next = axes.into_iter().enumerate().find(|&(index, axis)| {
            self.fields[index].committed != (axis.value(&self.options.profile) * 100.).round()
        });
        let Some((index, axis)) = next else {
            if self.close_after_save {
                (self.send)(self.session, "close", 0, "");
            }
            return;
        };

        self.saving = true;
        let path = self.options.file.clone();
        let live = self.options.profile.clone();
        let language = self.options.language();
        let desired = self.fields[index].committed;
        let job = cx
            .background_executor()
            .spawn(async move { save_sensitivity(&path, language, &live, axis, desired as u16) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.saving = false;
                match result {
                    Ok(profile) => view.apply_profile(profile),
                    Err(error) => {
                        log::warn!("Cannot save touch sensitivity: {error:#}");
                        let field = &mut view.fields[index];
                        if field.committed == desired {
                            let saved = (axis.value(&view.options.profile) * 100.).round();
                            field.committed = saved;
                            field
                                .state
                                .update(cx, |state, cx| state.set_value(saved, window, cx));
                        }
                        (view.send)(view.session, "sensitivity_failed", 0, "");
                    }
                }
                view.flush_sensitivity(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_profile(&mut self, profile: TouchProfile) {
        self.options.profile = profile;
        if let Ok(json) = serde_json::to_string(&self.options.profile) {
            (self.send)(self.session, "profile", 0, &json);
        }
    }

    fn event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(startup) = &mut self.options.startup {
            if let Event::Progress(progress) = event {
                startup.progress = *progress;
                cx.notify();
            }
            return;
        }
        match event {
            Event::Hud(sample) if self.options.live => self.hud.update(sample, window),
            Event::Frame if self.options.live => {
                let mut next = LATEST.lock().unwrap_or_else(|error| error.into_inner());
                if next.session != Some(self.session) {
                    return;
                }
                next.session = None;
                self.controls_epoch = next.epoch;
                // Keep the previous geometry for HUD spacing while the IME is visible.
                if next.epoch != 0 {
                    std::mem::swap(&mut self.frame, &mut next.values);
                }
            }
            Event::Back => {
                if AppShell::dismiss_menu(window, cx) {
                    return;
                }
                if let Some(editor) = &self.editor {
                    editor.update(cx, |view, cx| view.back(window, cx));
                } else if self.log.text.take().is_some() {
                    self.log_list = None;
                } else if self.saving {
                    self.close_after_save = true;
                } else {
                    (self.send)(self.session, "close", 0, "");
                }
            }
            Event::Edited(profile) if self.editor.is_some() => {
                self.editor = None;
                self.focus.focus(window, cx);
                if let Some(profile) = profile {
                    self.apply_profile(*profile);
                    self.ranges(window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn slider(&self, i: usize, title: &'static str, cx: &App) -> Div {
        let field = &self.fields[i];
        let value = field.state.read(cx).value().end();
        let slider =
            square_slider(&field.state, &field.focus, title).commit_on_release(field.committed);
        SettingRow::slider(title, "", format!("{value:.0}%"), slider, cx)
    }

    fn controls(&self, room: f32, cx: &Context<Self>) -> Div {
        let edit = Button::new("edit", tr!("编辑布局"))
            .variant(ButtonVariant::Tonal)
            .state(ButtonState::disabled_if(self.saving))
            .on_click(cx.listener(|view, _, window, cx| {
                if view.saving {
                    return;
                }
                let opts = &view.options;
                view.editor = Some(cx.new(|cx| {
                    let language = opts.language();
                    let mut editor =
                        ControlsEditor::new(opts.file.clone(), language.into(), window, cx);
                    editor.bind_game(view.session, &opts.profile, opts.bound, language);
                    editor
                }));
                cx.notify();
            }));
        let panel = Panel::new(true);
        let layout = panel.group(tr!("按键布局"), cx).child(SettingRow::control(
            tr!("当前布局"),
            &self.options.profile.name,
            edit,
            cx,
        ));
        let look = panel
            .group(tr!("视角灵敏度"), cx)
            .child(self.slider(0, tr!("水平灵敏度（X 轴）"), cx))
            .child(self.slider(1, tr!("垂直灵敏度（Y 轴）"), cx));
        let mut external = panel.group(tr!("手柄"), cx);
        let opts = &self.options;
        if let Some((key, name, selected)) = opts.buttons.get(self.pad) {
            let choices = opts
                .buttons
                .iter()
                .enumerate()
                .map(|(index, (_, name, _))| Choice::new(index, name.clone()))
                .collect::<Vec<_>>();
            let button = Select::picker(
                room,
                "physical",
                tr!("手柄按键"),
                name.clone().into(),
                choices,
                self.pad,
                cx.listener(|view, index, _, cx| {
                    view.pad = *index;
                    cx.notify();
                }),
            );
            let choices = crate::control_binding::choices();
            let label = choices
                .iter()
                .find(|choice| choice.value == *selected)
                .map(Choice::text)
                .unwrap_or_else(|| selected.to_string().into());
            let key = *key;
            let binding = Select::picker(
                room,
                "binding",
                tr!("绑定按键"),
                label,
                choices,
                *selected,
                cx.listener(move |view, value, _, cx| {
                    if let Some(button) = view.options.buttons.iter_mut().find(|b| b.0 == key) {
                        button.2 = *value;
                        (view.send)(view.session, "binding", *value, &key.to_string());
                        cx.notify();
                    }
                }),
            );
            external = external
                .child(button.in_row(room, tr!("手柄按键"), ""))
                .child(binding.in_row(room, tr!("绑定按键"), ""));
        }
        external = external
            .child(self.slider(2, tr!("摇杆死区"), cx))
            .child(self.slider(3, tr!("视角速度"), cx));
        column()
            .gap(ui_length(SPACE_S4))
            .child(layout.build())
            .child(look.build())
            .child(self.gyro(cx))
            .child(external.build())
    }

    fn gyro(&self, cx: &Context<Self>) -> Div {
        let opts = &self.options;
        let title = tr!("陀螺仪瞄准");
        let hint = if opts.gyro_available {
            tr!("仅在游戏内控制视角时生效，打开菜单或聊天时暂停。")
        } else {
            tr!("设备没有可用的陀螺仪。")
        };
        let enabled = opts.gyro_available && opts.gyro_enabled;
        let switch = toggle(
            "gyro-enabled",
            title,
            enabled,
            !opts.gyro_available,
            cx.listener(|view, next, _, cx| {
                view.options.gyro_enabled = *next;
                (view.send)(view.session, "gyro_enabled", i32::from(*next), "");
                cx.notify();
            }),
        );
        Panel::new(true)
            .section(cx)
            .child(SettingRow::control(title, hint, switch, cx))
            .child(self.slider(4, tr!("陀螺仪灵敏度"), cx))
            .disclosure("gyro-sensitivity", enabled)
    }

    fn display(&self, cx: &Context<Self>) -> Div {
        let opts = &self.options;
        let mut section = Panel::new(true).group(tr!("性能浮窗"), cx);
        for (bit, id, title) in [
            (0, "perf", tr!("显示性能浮窗")),
            (1, "submit", tr!("提交 FPS")),
            (2, "present", tr!("上屏 FPS")),
            (4, "time", tr!("上屏帧时间")),
            (8, "cpu", tr!("游戏 CPU 占用")),
            (16, "rss", tr!("游戏内存（RSS）")),
            (32, "battery", tr!("电池温度")),
        ] {
            let checked = if bit == 0 {
                opts.enabled
            } else {
                opts.metrics & bit != 0
            };
            let disabled = bit != 0 && (!opts.enabled || opts.metrics == bit);
            let switch = toggle(
                id,
                title,
                checked,
                disabled,
                cx.listener(move |view, next, _, cx| {
                    let opts = &mut view.options;
                    if bit == 0 {
                        opts.enabled = *next;
                    } else if opts.enabled && (opts.metrics != bit || *next) {
                        if *next {
                            opts.metrics |= bit;
                        } else {
                            opts.metrics &= !bit;
                        }
                    }
                    let mask = opts.metrics | if opts.enabled { 64 } else { 0 };
                    (view.send)(view.session, "hud", mask, "");
                    cx.notify();
                }),
            );
            let count = if bit == 0 {
                format!("{} / 6", opts.metrics.count_ones())
            } else {
                String::new()
            };
            section = section.child(SettingRow::control(title, &count, switch, cx));
        }
        section.build()
    }

    fn open_log(&mut self, cx: &mut Context<Self>) {
        let request = self.log.begin(tr!("正在读取游戏日志"));
        let directory = self.options.directory.clone();
        let load = cx
            .background_executor()
            .spawn(async move { crate::game_log::tail(&directory) });
        cx.spawn(async move |view, cx| {
            let text = load
                .await
                .unwrap_or_else(|| tr!("暂无游戏日志。").to_owned());
            let _ = view.update(cx, |view, cx| {
                if view.log.complete(request, text) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn tools(&self, cx: &Context<Self>) -> Div {
        let panel = Panel::new(true);
        let mut tools = panel.group(tr!("快捷操作"), cx);
        for (i, (name, key, draft)) in [
            (tr!("截图"), 291, ""),
            (tr!("隐藏或显示界面"), 290, ""),
            (tr!("调试信息"), 292, ""),
            (tr!("切换视角"), 294, ""),
            (tr!("查看游戏日志"), 0, ""),
            (tr!("命令帮助"), 0, "/help"),
            (tr!("查询时间"), 0, "/time query daytime"),
            (tr!("在线玩家"), 0, "/list"),
        ]
        .into_iter()
        .enumerate()
        {
            let label = if draft.is_empty() {
                tr!("执行")
            } else {
                tr!("填入")
            };
            let button = Button::new(("game-tool", i), label)
                .state(ButtonState::disabled_if(self.saving))
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.saving {
                        return;
                    }
                    if key == 0 && draft.is_empty() {
                        view.open_log(cx);
                    } else {
                        (view.send)(view.session, "tool", key, draft);
                    }
                }));
            tools = tools.child(SettingRow::control(name, draft, button, cx));
        }
        let opts = &self.options;
        let info = format!("{}\n{}\n{}", opts.device, opts.system, opts.screen);
        let copy =
            Button::new("device-copy", tr!("复制")).on_click(cx.listener(move |view, _, _, _| {
                (view.send)(view.session, "copy", 0, &info);
            }));
        let device = panel
            .group(tr!("设备信息"), cx)
            .child(SettingRow::control(tr!("设备"), &opts.device, copy, cx))
            .child(SettingRow::entry(tr!("系统"), &opts.system, cx))
            .child(SettingRow::entry(tr!("屏幕"), &opts.screen, cx));
        column()
            .gap(ui_length(SPACE_S4))
            .child(tools.build())
            .child(device.build())
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::InteractiveElement as _;
        if let Some(startup) = &self.options.startup {
            return startup.render(window, cx);
        }
        if self.options.live {
            let epoch = self.controls_epoch;
            let board = if epoch <= 0 {
                div().relative().size_full()
            } else {
                let (board, drawn) = crate::controls_editor::live_board(
                    &self.options.profile,
                    &self.frame,
                    window,
                    cx,
                );
                // A HUD-only present cannot arm the underlying native buttons.
                // on_next_frame wakes the platform once, after this layout is rendered.
                if drawn && self.acknowledged != epoch {
                    self.acknowledged = epoch;
                    let (send, session) = (self.send, self.session);
                    window.on_next_frame(move |_, _| send(session, "controls_ready", epoch, ""));
                }
                board
            };
            return board.children(self.hud.draw(&self.frame, window));
        }
        if let Some(editor) = &self.editor {
            return div().size_full().child(editor.clone());
        }
        let colors = palette(cx);
        let (safe, _) = crate::android_insets::logical(window);
        let scale = f32::from(window.rem_size()) / 16.;
        let width = f32::from(window.viewport_size().width - safe.left - safe.right) / scale;
        let room = Panel::new(true).inner_width(width - f32::from(SPACE_S4) * 2.);
        let (title, back, content) = if let Some(text) = &self.log.text {
            // LogState owns the only viewport here. Keep the tools handle untouched
            // so the same row is visible after Back, even when the log is empty.
            let height = f32::from(window.viewport_size().height - safe.top - safe.bottom) / scale;
            let list = self.log_list.get_or_insert_with(LogState::new);
            let log = list
                .view("game-log", text, compact_layout(width, height), cx)
                .flex_1()
                .min_h_0();
            (tr!("游戏日志"), tr!("返回"), log.into_any_element())
        } else {
            let content = match self.tab {
                1 => self.display(cx),
                2 => self.tools(cx),
                _ => self.controls(room, cx),
            };
            let page = scrollable(("game-scroll", self.tab), &self.scroll, content)
                .min_h_0()
                .flex_1();
            (tr!("游戏设置"), tr!("返回游戏"), page.into_any_element())
        };
        let mut header = row()
            .w_full()
            .flex_none()
            .gap(ui_length(SPACE_S3))
            .child(TEXT_SETTINGS_TITLE.label(div().flex_1(), title));
        if self.log.text.is_none() {
            header = header.child(segmented(
                "game-tabs",
                tr!("游戏设置"),
                &[
                    (None, tr!("触控")),
                    (None, tr!("显示")),
                    (None, tr!("工具")),
                ],
                self.tab,
                cx.listener(|view, tab, _, cx| {
                    if view.tab != *tab {
                        view.tab = *tab;
                        view.scroll = ScrollHandle::new();
                        cx.notify();
                    }
                }),
                cx,
            ));
        }
        header = header.child(
            row().flex_1().justify_end().child(
                Button::new("resume", back)
                    .variant(ButtonVariant::Primary)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.event(Event::Back, window, cx)),
                    ),
            ),
        );
        column()
            .size_full()
            .track_focus(&self.focus)
            .pl(safe.left)
            .pr(safe.right)
            .pt(safe.top)
            .pb(safe.bottom)
            .bg(colors.canvas)
            .text_color(colors.text)
            .child(
                column()
                    .size_full()
                    .p(ui_length(SPACE_S4))
                    .gap(ui_length(SPACE_S3))
                    .child(header)
                    .child(content),
            )
    }
}

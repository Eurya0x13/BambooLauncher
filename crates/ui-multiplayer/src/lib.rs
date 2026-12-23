#[macro_use]
extern crate bamboo_i18n;

use bamboo_design::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, InputState, SelectFieldState, StatusTone,
        menu_field, palette, status, tabs, text_field_on, tokens::*,
    },
    page_scaffold::PageScaffold,
};
use bamboo_multiplayer::multiplayer::{
    self, ServerAddress, ServerStatus,
    terracotta::{self, RoomState},
};
use bamboo_ui_types::ItemId;
use bamboo_ui_widgets::{Dispatch, column, detail_section, input, muted, panel_on, row};
use gpui_kit::{
    App, ClipboardItem, Context, Div, Entity, FocusHandle, Hsla, ParentElement as _, RenderImage,
    ScrollHandle, Styled as _, Window, div, transparent_black,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, mpsc::Sender},
    thread::JoinHandle,
};
use uuid::Uuid;

#[derive(Clone)]
pub struct Character {
    pub body: Arc<RenderImage>,
    pub face: Arc<RenderImage>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct SavedServer {
    pub id: Uuid,
    pub name: String,
    pub address: ServerAddress,
}

pub enum Ping {
    Checking,
    Online(ServerStatus),
    Unreachable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MultiplayerTab {
    Room,
    Servers,
}

impl MultiplayerTab {
    pub fn initial() -> Self {
        if multiplayer::terracotta::supported() {
            return Self::Room;
        }

        Self::Servers
    }
}

pub struct Multiplayer {
    pub tab: MultiplayerTab,
    pub scroll: ScrollHandle,
    pub adding_to: Option<ItemId>,
    pub add_focus: FocusHandle,
    pub instance: Entity<SelectFieldState<Option<ItemId>>>,
    pub name: Entity<InputState>,
    pub address: Entity<InputState>,
    pub servers: Vec<SavedServer>,
    pub pings: HashMap<Uuid, Ping>,
    pub read_error: Option<String>,
    pub room: RoomPage,
    /// Characters that stand on the scene, by player name.
    pub figures: HashMap<String, Option<Character>>,
}

impl Multiplayer {
    pub fn stop_on_quit(&mut self) -> Option<std::thread::JoinHandle<()>> {
        self.room.stop_on_quit()
    }
}
pub struct RoomPage {
    pub code: Entity<InputState>,
    pub stop: Option<Sender<()>>,
    pub worker: Option<JoinHandle<()>>,
    pub leaving: bool,
    pub state: Option<RoomState>,
    pub error: Option<String>,
}

impl RoomPage {
    pub fn new<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Self {
        Self {
            code: input("粘贴房间邀请或陶瓦房间码", window, cx, |_, _| {}),
            stop: None,
            worker: None,
            leaving: false,
            state: None,
            error: None,
        }
    }

    pub fn status(&self) -> &'static str {
        if self.leaving {
            tr!("正在关闭房间")
        } else {
            match &self.state {
                None | Some(RoomState::Waiting) => tr!("正在准备陶瓦联机组件"),
                Some(RoomState::HostScanning) => tr!("等待房主将游戏对局域网开放"),
                Some(RoomState::HostStarting { .. }) => tr!("正在创建房间"),
                Some(RoomState::GuestConnecting | RoomState::GuestStarting) => tr!("正在连接房间"),
                Some(RoomState::HostOk {
                    invitation: None, ..
                }) => tr!("正在连接公共节点，连通后可复制邀请。"),
                Some(RoomState::HostOk { .. } | RoomState::GuestOk { .. }) => tr!("联机房间已就绪"),
                Some(RoomState::Exception { kind }) => match kind {
                    0 => tr!("未能连接到房主，请确认房间仍开放且双方网络可用。"),
                    1 => tr!("与房主的连接已中断。"),
                    2 => tr!("访客端的联机服务已停止。"),
                    3 => tr!("房主端的联机服务已停止。"),
                    4 => tr!("游戏已停止响应，请确认世界仍对局域网开放。"),
                    5 => tr!("房主返回的联机协议响应无效。"),
                    _ => tr!("房间连接失败，请退出后重试。"),
                },
            }
        }
    }

    pub fn stop_on_quit(&mut self) -> Option<JoinHandle<()>> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }

        self.worker.take()
    }
}

#[derive(Clone)]
pub enum Action {
    Tab(MultiplayerTab),
    Add,
    Close,
    Save,
    Connect(Option<ItemId>, ServerAddress),
    Ping(Uuid),
    Remove(Uuid),
    Host,
    Join,
    Leave,
}

pub struct Page<'a> {
    pub multiplayer: &'a Multiplayer,
    pub selected: Option<ItemId>,
    pub blocked: bool,
    pub running: bool,
    pub surface: Hsla,
    pub opacity: f32,
    pub backdrop: bool,
    pub actions: Dispatch<Action>,
}

impl Page<'_> {
    pub fn render(&self, cx: &App) -> PageScaffold {
        let selected = self.selected;
        let ready = selected.is_some() && self.multiplayer.read_error.is_none();
        let tab = self.multiplayer.tab;
        let choices = [
            (MultiplayerTab::Room, tr!("陶瓦联机")),
            (MultiplayerTab::Servers, tr!("实例服务器")),
        ];
        let page = PageScaffold::new("multiplayer", tr!("多人联机"), DESKTOP_MAIN_PADDING)
            .separated()
            .actions(self.instance_picker(cx))
            .toolbar(tabs(
                "multiplayer-tabs",
                &choices.map(|(_, label)| label),
                tab as usize,
                self.opacity,
                self.actions
                    .change(move |index: &usize| Action::Tab(choices[*index].0)),
                cx,
            ))
            .track_scroll(&self.multiplayer.scroll);

        if tab == MultiplayerTab::Room {
            return page.body(self.room_panel(cx));
        }

        let adding = ready && self.multiplayer.adding_to == selected;
        let list = panel_on(self.surface, cx)
            .w_full()
            .child(
                detail_section(self.backdrop, IconName::Server, tr!("已保存的服务器"), cx)
                    .children((ready && !adding).then(|| {
                        Button::new("server-add", tr!("添加服务器"))
                            .track_focus(&self.multiplayer.add_focus)
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(self.actions.click(Action::Add))
                    })),
            )
            .children(
                (selected.is_none()).then(|| muted(tr!("安装实例后即可保存和直连服务器。"), cx)),
            )
            .children(self.multiplayer.read_error.as_ref().map(|error| {
                status(
                    format!("{} - {error}", tr!("读取服务器列表失败")),
                    StatusTone::Danger,
                    cx,
                )
            }))
            .children(adding.then(|| {
                column()
                    .child(text_field_on(
                        "server-name",
                        tr!("服务器名称"),
                        &self.multiplayer.name,
                        None,
                        transparent_black(),
                        cx,
                    ))
                    .child(text_field_on(
                        "server-address",
                        tr!("服务器地址"),
                        &self.multiplayer.address,
                        None,
                        transparent_black(),
                        cx,
                    ))
                    .child(
                        row()
                            .child(
                                Button::new("server-cancel", tr!("取消"))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(self.actions.click(Action::Close)),
                            )
                            .child(
                                Button::new("server-save", tr!("保存"))
                                    .tile()
                                    .variant(ButtonVariant::Primary)
                                    .state(ButtonState::disabled_if(
                                        self.multiplayer.address.read(cx).value().trim().is_empty(),
                                    ))
                                    .on_click(self.actions.click(Action::Save)),
                            ),
                    )
            }))
            .children(
                (ready && !adding && self.multiplayer.servers.is_empty())
                    .then(|| muted(tr!("此实例尚未添加服务器。"), cx)),
            )
            .children(
                self.multiplayer
                    .servers
                    .iter()
                    .map(|server| self.server_row(server, selected, cx)),
            );

        page.body(list)
    }

    fn instance_picker(&self, cx: &App) -> Div {
        row()
            .gap(SPACE_S2)
            .child(TEXT_LABEL.apply(div().child(tr!("目标实例"))))
            .child(div().w(ui_length(SETTINGS_MENU_WIDTH)).child(menu_field(
                "multiplayer-instance",
                tr!("目标实例"),
                &self.multiplayer.instance,
                tr!("选择目标实例"),
                None,
                cx,
            )))
    }

    fn server_row(&self, server: &SavedServer, selected: Option<ItemId>, cx: &App) -> Div {
        let id = server.id;
        let address = server.address.clone();
        let copy = address.to_string();
        let ping = match self.multiplayer.pings.get(&id) {
            Some(Ping::Online(server_status)) => status(
                format!(
                    "{} - {}/{} - {} ms",
                    server_status.version.name,
                    server_status.players.online,
                    server_status.players.max,
                    server_status.latency.as_millis(),
                ),
                StatusTone::Success,
                cx,
            ),
            Some(Ping::Checking) => status(tr!("正在检查服务器"), StatusTone::Active, cx),
            Some(Ping::Unreachable) => status(tr!("服务器未响应"), StatusTone::Warning, cx),
            None => muted(address.to_string(), cx),
        };

        row()
            .w_full()
            .flex_wrap()
            .justify_between()
            .border_t(STROKE_DIVIDER)
            .border_color(palette(cx).border)
            .pt(SPACE_S3)
            .child(
                column()
                    .gap(SPACE_S1)
                    .child(TEXT_BODY.apply(div().child(server.name.clone())))
                    .child(ping),
            )
            .child(
                row()
                    .flex_wrap()
                    .child(
                        Button::new(format!("server-connect-{id}"), tr!("启动并连接"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .state(ButtonState::disabled_if(self.blocked))
                            .on_click(self.actions.click(Action::Connect(selected, address))),
                    )
                    .child(
                        Button::new(format!("server-ping-{id}"), tr!("检查状态"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(matches!(
                                self.multiplayer.pings.get(&id),
                                Some(Ping::Checking)
                            )))
                            .on_click(self.actions.click(Action::Ping(id))),
                    )
                    .child(
                        Button::new(format!("server-copy-{id}"), tr!("复制地址"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                            }),
                    )
                    .child(
                        Button::new(format!("server-remove-{id}"), tr!("移除"))
                            .tile()
                            .variant(ButtonVariant::DangerOutline)
                            .on_click(self.actions.click(Action::Remove(id))),
                    ),
            )
    }
}

impl Page<'_> {
    fn room_panel(&self, cx: &App) -> Div {
        let room = &self.multiplayer.room;
        let credit = Button::new(
            "terracotta-project",
            "Terracotta - © burningtnt - AGPL-3.0-or-later",
        )
        .tile()
        .variant(ButtonVariant::Ghost)
        .on_click(|_, _, cx| cx.open_url("https://github.com/burningtnt/Terracotta"));
        let mut content = column().w_full();

        if !terracotta::supported() {
            return content
                .child(
                    panel_on(self.surface, cx)
                        .child(muted(tr!("此平台暂无可用的陶瓦联机组件。"), cx)),
                )
                .child(row().child(credit));
        }

        if let Some(error) = &room.error {
            content = content.child(status(
                format!("{} - {error}", tr!("陶瓦联机失败")),
                StatusTone::Danger,
                cx,
            ));
        }

        if room.stop.is_none() {
            let tile = || {
                panel_on(self.surface, cx)
                    .p(if cfg!(target_os = "android") {
                        SPACE_S2
                    } else {
                        SPACE_S4
                    })
                    .gap_0()
                    .gap(SPACE_S3)
                    .flex_grow(1.)
                    .flex_basis(ui_length(DESKTOP_INSPECTOR_WIDTH))
                    .justify_between()
            };
            let selected = self.selected;
            let host = tile()
                .child(detail_section(
                    self.backdrop,
                    IconName::UserPlus,
                    tr!("邀请朋友"),
                    cx,
                ))
                .child(muted(
                    match selected {
                        Some(_) if self.running => {
                            tr!("进入世界后，请选择「对局域网开放」。")
                        }
                        Some(_) => {
                            tr!("建房后自动启动所选实例。进入世界后，请选择「对局域网开放」。")
                        }
                        None => tr!("可为已打开的游戏建房。进入世界后，请选择「对局域网开放」。"),
                    },
                    cx,
                ))
                .child(
                    row().child(
                        Button::new("terracotta-host", tr!("创建房间"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .on_click(self.actions.click(Action::Host)),
                    ),
                );
            let join = tile()
                .child(detail_section(
                    self.backdrop,
                    IconName::LogIn,
                    tr!("加入朋友的房间"),
                    cx,
                ))
                .child(text_field_on(
                    "terracotta-code",
                    tr!("房间邀请或房间码"),
                    &room.code,
                    None,
                    transparent_black(),
                    cx,
                ))
                .child(
                    row().child(
                        Button::new("terracotta-join", tr!("加入房间"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(
                                room.code.read(cx).value().trim().is_empty(),
                            ))
                            .on_click(self.actions.click(Action::Join)),
                    ),
                );

            return content
                .child(
                    row()
                        .gap(SPACE_S4)
                        .items_stretch()
                        .flex_wrap()
                        .child(host)
                        .child(join),
                )
                .child(row().child(credit));
        }

        let mut card = panel_on(self.surface, cx).w_full().child(detail_section(
            self.backdrop,
            IconName::Users,
            tr!("当前房间"),
            cx,
        ));

        let status = room.status();

        card = card.child(TEXT_BODY.apply(div().child(status)));

        if !room.leaving {
            match &room.state {
                Some(RoomState::HostOk {
                    room,
                    profiles,
                    invitation,
                }) => {
                    card = card
                        .child(
                            row()
                                .flex_wrap()
                                .child(TEXT_MONO.apply(div().child(room.clone())))
                                .child(
                                    copy_button(
                                        "copy-invitation",
                                        tr!("复制邀请"),
                                        invitation.clone().unwrap_or_default(),
                                    )
                                    .state(ButtonState::disabled_if(invitation.is_none())),
                                )
                                .child(copy_button("copy-room", tr!("复制房间码"), room.clone())),
                        )
                        .child(column().children(
                            profiles.iter().map(|member| muted(member.name.clone(), cx)),
                        ));
                }
                Some(RoomState::GuestOk { url, profiles }) => {
                    let selected = self.selected;
                    let url = url.clone();
                    card = card
                        .child(
                            row()
                                .flex_wrap()
                                .child(TEXT_MONO.apply(div().child(url.to_string())))
                                .child(copy_button(
                                    "copy-room-address",
                                    tr!("复制地址"),
                                    url.to_string(),
                                )),
                        )
                        .child(
                            row().child(
                                Button::new("launch-room", tr!("启动并连接"))
                                    .tile()
                                    .variant(ButtonVariant::Primary)
                                    .state(ButtonState::disabled_if(self.blocked))
                                    .on_click(self.actions.click(Action::Connect(selected, url))),
                            ),
                        )
                        .child(column().children(
                            profiles.iter().map(|member| muted(member.name.clone(), cx)),
                        ));
                }
                _ => {}
            }
        }

        card = card.child(
            row().child(
                Button::new("leave-terracotta", tr!("关闭联机"))
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(room.leaving))
                    .on_click(self.actions.click(Action::Leave)),
            ),
        );

        content.child(card).child(row().child(credit))
    }
}

fn copy_button(id: &'static str, label: &'static str, value: String) -> Button {
    Button::new(id, label)
        .tile()
        .variant(ButtonVariant::Outline)
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(value.clone())))
}

use std::{collections::HashMap, fs::File, io::BufReader, path::Path};

use gpui_kit::component::select::SelectEvent;
use gpui_kit::{
    ClipboardItem, Context, Div, Entity, FocusHandle, Focusable as _, ParentElement as _,
    ScrollHandle, Styled as _, Window, div, transparent_black,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, InputState, SelectFieldState, StatusTone,
        menu_field, new_select, palette, status, tabs, text_field_on, tokens::*,
    },
    minecraft::multiplayer::{self, ServerAddress, ServerStatus},
};

use super::{
    app_shell::{AppShell, Route},
    model::ItemId,
    page_scaffold::{PageMotion, PageScaffold},
    store,
    widgets::{column, input, muted, reset_scroll, row},
};

mod rooms;

#[derive(Clone, Deserialize, Serialize)]
struct SavedServer {
    id: Uuid,
    name: String,
    address: ServerAddress,
}

enum Ping {
    Checking,
    Online(ServerStatus),
    Unreachable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MultiplayerTab {
    Room,
    Servers,
}

impl MultiplayerTab {
    fn initial() -> Self {
        if multiplayer::terracotta::supported() {
            return Self::Room;
        }

        Self::Servers
    }
}

pub(super) struct Multiplayer {
    tab: MultiplayerTab,
    scroll: ScrollHandle,
    adding_to: Option<ItemId>,
    add_focus: FocusHandle,
    instance: Entity<SelectFieldState<Option<ItemId>>>,
    name: Entity<InputState>,
    address: Entity<InputState>,
    servers: Vec<SavedServer>,
    pings: HashMap<Uuid, Ping>,
    read_error: Option<String>,
    room: rooms::RoomPage,
}

impl Multiplayer {
    pub(super) fn stop_on_quit(&mut self) -> Option<std::thread::JoinHandle<()>> {
        self.room.stop_on_quit()
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let instance = new_select(Vec::new(), None, window, cx);
        cx.subscribe_in(&instance, window, |view, _, event, window, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                if view.multiplayer.adding_to.is_some()
                    && view.multiplayer.adding_to != view.multiplayer_instance(cx)
                {
                    view.close_server_form(window, cx);
                }

                view.load_servers(cx);
            }
        })
        .detach();

        Self {
            tab: MultiplayerTab::initial(),
            scroll: ScrollHandle::new(),
            adding_to: None,
            add_focus: cx.focus_handle(),
            instance,
            name: input("服务器名称", window, cx, |_, _| {}),
            address: input("例如 play.example.org:25565", window, cx, |_, _| {}),
            servers: Vec::new(),
            pings: HashMap::new(),
            read_error: None,
            room: rooms::RoomPage::new(window, cx),
        }
    }
}

fn read(directory: &Path) -> anyhow::Result<Vec<SavedServer>> {
    match File::open(directory.join("bamboo-servers.json")) {
        Ok(file) => Ok(serde_json::from_reader(BufReader::new(file))?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

impl AppShell {
    fn multiplayer_instance(&self, cx: &Context<Self>) -> Option<ItemId> {
        self.multiplayer
            .instance
            .read(cx)
            .selected_value()
            .copied()
            .flatten()
    }

    pub(super) fn prepare_multiplayer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.multiplayer_instance(cx);
        let instances: Vec<_> = self
            .library
            .instances
            .iter()
            .filter(|instance| instance.directory.is_some())
            .collect();
        let target = selected
            .filter(|id| instances.iter().any(|item| item.id == *id))
            .or_else(|| {
                self.library
                    .home
                    .filter(|id| instances.iter().any(|item| item.id == *id))
            })
            .or_else(|| instances.first().map(|item| item.id));
        let choices = instances
            .into_iter()
            .map(|item| Choice::new(Some(item.id), item.name.clone()))
            .collect();

        self.multiplayer.instance.update(cx, |select, cx| {
            select.set_items(choices, window, cx);
            select.set_selected_value(&target, window, cx);
        });

        if self.multiplayer.adding_to.is_some() && self.multiplayer.adding_to != target {
            self.close_server_form(window, cx);
        }

        self.load_servers(cx);
    }

    fn load_servers(&mut self, cx: &mut Context<Self>) {
        let result = self
            .multiplayer_instance(cx)
            .and_then(|id| self.library.instance(id))
            .and_then(|instance| instance.directory.as_deref())
            .map(read)
            .transpose();
        self.multiplayer.read_error = result.as_ref().err().map(|error| format!("{error:#}"));
        self.multiplayer.servers = result.ok().flatten().unwrap_or_default();
        self.multiplayer.pings.clear();
        cx.notify();
    }

    fn change_servers(
        &mut self,
        change: impl FnOnce(&mut Vec<SavedServer>) -> anyhow::Result<()>,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = (|| {
            let id = self
                .multiplayer_instance(cx)
                .ok_or_else(|| anyhow::anyhow!(tr!("请选择目标实例")))?;
            let path = self
                .library
                .instance(id)
                .and_then(|item| item.directory.as_deref())
                .ok_or_else(|| anyhow::anyhow!(tr!("实例还未安装完成")))?;
            let _lock = store::lock(&path.join("bamboo-servers.lock"))?;
            let mut changed = read(path)?;

            change(&mut changed)?;
            store::write(&path.join("bamboo-servers.json"), &changed)?;

            Ok::<_, anyhow::Error>(changed)
        })();

        match result {
            Ok(changed) => {
                self.multiplayer
                    .pings
                    .retain(|id, _| changed.iter().any(|server| server.id == *id));
                self.multiplayer.servers = changed;
                self.multiplayer.read_error = None;
                cx.notify();
                true
            }
            Err(error) => {
                self.notify_error(format!("{} - {error:#}", tr!("保存服务器列表失败")), cx);
                false
            }
        }
    }

    fn add_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = match self
            .multiplayer
            .address
            .read(cx)
            .value()
            .parse::<ServerAddress>()
        {
            Ok(address) => address,
            Err(_) => {
                self.notify_warning(tr!("请输入有效的服务器地址"), cx);
                return;
            }
        };
        let name = self.multiplayer.name.read(cx).value().trim().to_owned();

        let name = if name.is_empty() {
            address.to_string()
        } else {
            name
        };

        if name.chars().count() > 96 || name.chars().any(char::is_control) {
            self.notify_warning(tr!("服务器名称无效"), cx);
            return;
        }

        if self.change_servers(
            |servers| {
                anyhow::ensure!(servers.len() < 256, tr!("服务器列表已满"));
                anyhow::ensure!(
                    servers.iter().all(|server| server.address != address),
                    tr!("服务器已在列表中")
                );
                servers.push(SavedServer {
                    id: Uuid::new_v4(),
                    name,
                    address,
                });
                Ok(())
            },
            cx,
        ) {
            self.close_server_form(window, cx);
            self.multiplayer.add_focus.focus(window, cx);
        }
    }

    pub(super) fn has_server_form(&self) -> bool {
        self.route == Route::Multiplayer && self.multiplayer.adding_to.is_some()
    }

    pub(super) fn dismiss_server_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.has_server_form() {
            return false;
        }

        self.close_server_form(window, cx);
        true
    }

    fn close_server_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.multiplayer.adding_to = None;

        for field in [&self.multiplayer.name, &self.multiplayer.address] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }

        cx.notify();
    }

    fn ping_server(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(server) = self
            .multiplayer
            .servers
            .iter()
            .find(|server| server.id == id)
        else {
            return;
        };

        if matches!(self.multiplayer.pings.get(&id), Some(Ping::Checking)) {
            return;
        }

        let address = server.address.clone();
        let instance = self.multiplayer_instance(cx);
        self.multiplayer.pings.insert(id, Ping::Checking);
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    multiplayer::status(&address).map_or(Ping::Unreachable, Ping::Online)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.multiplayer_instance(cx) == instance
                    && matches!(view.multiplayer.pings.get(&id), Some(Ping::Checking))
                {
                    view.multiplayer.pings.insert(id, result);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn multiplayer_page(&self, cx: &Context<Self>) -> PageScaffold {
        let selected = self.multiplayer_instance(cx);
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
                self.appearance.workspace_surface_opacity(),
                cx.listener(move |view, index: &usize, _, cx| {
                    let prev = view.multiplayer.tab;
                    let next = choices[*index].0;

                    if prev != next {
                        view.multiplayer.tab = next;
                        reset_scroll(&view.multiplayer.scroll);
                        view.page_motion =
                            Some(PageMotion::between_tabs(prev as usize, next as usize));
                        cx.notify();
                    }
                }),
                cx,
            ))
            .track_scroll(&self.multiplayer.scroll);

        if tab == MultiplayerTab::Room {
            return page.body(self.room_panel(cx));
        }

        let adding = ready && self.multiplayer.adding_to == selected;
        let list = self
            .workspace_panel(cx)
            .w_full()
            .child(
                self.detail_section("01", tr!("已保存的服务器"), cx)
                    .children((ready && !adding).then(|| {
                        Button::new("server-add", tr!("添加服务器"))
                            .track_focus(&self.multiplayer.add_focus)
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.multiplayer.adding_to = view.multiplayer_instance(cx);

                                if !cfg!(target_os = "android") {
                                    view.multiplayer.name.focus_handle(cx).focus(window, cx);
                                }

                                cx.notify();
                            }))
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
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.close_server_form(window, cx);
                                        view.multiplayer.add_focus.focus(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("server-save", tr!("保存"))
                                    .tile()
                                    .variant(ButtonVariant::Primary)
                                    .state(ButtonState::disabled_if(
                                        self.multiplayer.address.read(cx).value().trim().is_empty(),
                                    ))
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.add_server(window, cx)
                                    })),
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

    fn instance_picker(&self, cx: &Context<Self>) -> Div {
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

    fn server_row(
        &self,
        server: &SavedServer,
        selected: Option<ItemId>,
        cx: &Context<Self>,
    ) -> Div {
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
                            .state(ButtonState::disabled_if(
                                selected.is_none_or(|id| self.launch_blocked(id)),
                            ))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                if let Some(current) = selected {
                                    view.launch_from(
                                        current,
                                        Route::Multiplayer,
                                        Some(address.clone()),
                                        window,
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        Button::new(format!("server-ping-{id}"), tr!("检查状态"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(matches!(
                                self.multiplayer.pings.get(&id),
                                Some(Ping::Checking)
                            )))
                            .on_click(cx.listener(move |view, _, _, cx| view.ping_server(id, cx))),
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
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change_servers(
                                    |servers| {
                                        servers.retain(|server| server.id != id);
                                        Ok(())
                                    },
                                    cx,
                                );
                            })),
                    ),
            )
    }
}

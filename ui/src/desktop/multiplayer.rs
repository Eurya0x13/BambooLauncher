use std::{collections::HashMap, fs::File, io::BufReader, path::Path};

use super::{
    app_shell::{AppShell, Route},
    model::ItemId,
    page_scaffold::{PageMotion, PageScaffold},
    store,
    widgets::{input, reset_scroll},
};
use crate::{
    design_system::{Choice, new_select},
    minecraft::multiplayer::{self, ServerAddress},
};
use gpui_kit::component::select::SelectEvent;
use gpui_kit::{Context, Focusable as _, ScrollHandle, Window};
use uuid::Uuid;

mod rooms;
mod stage;

pub(super) use bamboo_ui_multiplayer::Multiplayer;
use bamboo_ui_multiplayer::{Action, MultiplayerTab, Page, Ping, SavedServer};
use bamboo_ui_widgets::Dispatch;
pub(super) use stage::Lounge;

pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Multiplayer {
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

    Multiplayer {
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
        room: bamboo_ui_multiplayer::RoomPage::new(window, cx),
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
    pub(super) fn multiplayer_instance(&self, cx: &Context<Self>) -> Option<ItemId> {
        self.multiplayer
            .instance
            .read(cx)
            .selected_value()
            .copied()
            .flatten()
    }

    pub(super) fn prepare_multiplayer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        self.restore_room(window, cx);

        // The room column is too narrow for the full placeholder.
        self.multiplayer.room.code.update(cx, |code, cx| {
            code.set_placeholder(tr!("粘贴邀请或房间码"), window, cx);
        });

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
        Page {
            multiplayer: &self.multiplayer,
            selected,
            blocked: selected.is_none_or(|id| self.launch_blocked(id)),
            running: selected.is_some_and(|id| self.game_launch.uses(id, None)),
            surface: self.appearance.workspace_surface(cx),
            opacity: self.appearance.workspace_surface_opacity(),
            backdrop: self.appearance.has_backdrop(),
            actions: Dispatch::new(cx, Self::multiplayer_action),
        }
        .render(cx)
    }

    fn multiplayer_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Tab(next) => {
                let prev = self.multiplayer.tab;
                if prev != next {
                    self.multiplayer.tab = next;
                    reset_scroll(&self.multiplayer.scroll);
                    self.page_motion = Some(PageMotion::between_tabs(prev as usize, next as usize));
                    cx.notify();
                }
            }
            Action::Add => {
                self.multiplayer.adding_to = self.multiplayer_instance(cx);

                if cfg!(target_os = "android") && self.appearance.staged {
                    let join = self.multiplayer.room.stop.is_none()
                        && multiplayer::terracotta::supported();
                    self.multiplayer
                        .scroll
                        .scroll_to_top_of_item(1 + usize::from(join));
                } else if !cfg!(target_os = "android") {
                    self.multiplayer.name.focus_handle(cx).focus(window, cx);
                }

                cx.notify();
            }
            Action::Close => {
                self.close_server_form(window, cx);
                self.multiplayer.add_focus.focus(window, cx);
            }
            Action::Save => self.add_server(window, cx),
            Action::Connect(Some(id), address) => {
                self.launch_from(id, Route::Multiplayer, Some(address), window, cx);
            }
            Action::Connect(None, _) => {}
            Action::Ping(id) => self.ping_server(id, cx),
            Action::Remove(id) => {
                self.change_servers(
                    |servers| {
                        servers.retain(|server| server.id != id);
                        Ok(())
                    },
                    cx,
                );
            }
            Action::Host => self.start_room(multiplayer::terracotta::Mode::Host, window, cx),
            Action::Join => {
                match multiplayer::terracotta::Mode::join(
                    self.multiplayer.room.code.read(cx).value().as_ref(),
                ) {
                    Ok(mode) => self.start_room(mode, window, cx),
                    Err(_) => self.notify_warning(tr!("请输入有效的陶瓦房间码或邀请"), cx),
                }
            }
            Action::Leave => {
                let room = &mut self.multiplayer.room;
                if let Some(stop) = room.stop.as_ref() {
                    let _ = stop.send(());
                    room.leaving = true;
                    cx.notify();
                }
            }
        }
    }
}

use super::*;
use ksni::blocking::TrayMethods;

struct Tray {
    menu: Menu,
    actions: Sender<Action>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "bamboo-launcher".into()
    }

    fn title(&self) -> String {
        "Bamboo Launcher".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [16, 22, 32, 48]
            .into_iter()
            .map(|side| ksni::Icon {
                width: side,
                height: side,
                data: icon::argb(side as usize),
            })
            .collect()
    }

    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.actions.try_send(Action::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        self.menu
            .iter()
            .map(|item| {
                let action = item.action;

                ksni::menu::StandardItem {
                    label: item.label.replace('_', "__"),
                    enabled: item.enabled,
                    activate: Box::new(move |tray: &mut Self| {
                        let _ = tray.actions.try_send(action);
                    }),
                    ..Default::default()
                }
                .into()
            })
            .collect()
    }
}

pub(super) fn run(menu: Menu, updates: Receiver<Menu>, actions: Sender<Action>) {
    let tray = Tray { menu, actions };
    let handle = match tray.assume_sni_available(true).spawn() {
        Ok(handle) => handle,
        Err(error) => {
            log::debug!("StatusNotifierItem unavailable: {error}");
            return;
        }
    };

    while let Ok(next) = updates.recv_blocking() {
        if handle.update(|tray| tray.menu = next).is_none() {
            return;
        }
    }

    handle.shutdown().wait();
}

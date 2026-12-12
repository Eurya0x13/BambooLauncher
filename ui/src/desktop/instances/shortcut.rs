//! Resolve shortcut arguments against the installed library, never against arbitrary paths.
use super::*;
use crate::desktop::{
    launch::Overrides,
    model::{AccountKind, Library},
};
use crate::minecraft::multiplayer::ServerAddress;
use anyhow::{Result, ensure};
use uuid::Uuid;

#[cfg(any(target_os = "linux", windows))]
mod create;
#[cfg(any(target_os = "linux", windows))]
pub(super) use create::Draft;

#[derive(Debug)]
enum Target {
    Name(String),
    Folder(String),
}

struct Request {
    target: Target,
    account: Option<String>,
    server: Option<ServerAddress>,
    safe: bool,
}

fn invalid() -> anyhow::Error {
    anyhow::anyhow!(tr!("快捷启动参数无效，请用 --help 查看用法。"))
}

fn server_address(s: &str) -> Result<ServerAddress> {
    s.parse()
        .map_err(|_| anyhow::anyhow!(tr!("服务器地址无效。")))
}

impl Request {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let (mut target, mut account, mut server, mut safe) = (None, None, None, false);
        while let Some(flag) = args.next() {
            let mut value = || {
                args.next()
                    .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
                    .ok_or_else(invalid)
            };
            match flag.as_str() {
                "--launch" if target.is_none() => target = Some(Target::Name(value()?)),
                "--launch-id" if target.is_none() => target = Some(Target::Folder(value()?)),
                "--account" if account.is_none() => account = Some(value()?),
                "--server" if server.is_none() => server = Some(server_address(&value()?)?),
                "--safe" if !safe => safe = true,
                _ => return Err(invalid()),
            }
        }
        Ok(Self {
            target: target.ok_or_else(invalid)?,
            account,
            server,
            safe,
        })
    }

    fn resolve(self, library: &Library) -> Result<(ItemId, Overrides)> {
        let mut instances = library.instances.iter().filter(|item| {
            item.directory
                .as_deref()
                .is_some_and(|dir| match &self.target {
                    Target::Name(name) => item.name == *name,
                    Target::Folder(folder) => {
                        dir.file_name().and_then(|s| s.to_str()) == Some(folder.as_str())
                    }
                })
        });
        let instance = instances
            .next()
            .ok_or_else(|| anyhow::anyhow!(tr!("找不到快捷启动指定的实例。")))?;
        ensure!(
            instances.next().is_none(),
            tr!("找到多个同名实例，请改用 --launch-id。")
        );
        let account = if let Some(name) = self.account {
            let uuid = Uuid::parse_str(&name).ok();
            let mut matching = library.accounts.iter().filter(|a| {
                a.kind != AccountKind::External
                    && uuid.map_or_else(|| a.name.eq_ignore_ascii_case(&name), |id| a.uuid == id)
            });
            let first = matching
                .next()
                .ok_or_else(|| anyhow::anyhow!(tr!("找不到快捷启动指定的账户。")))?;
            ensure!(
                matching.next().is_none(),
                tr!("找到多个同名账户，请改用 UUID。")
            );
            Some(first.uuid)
        } else {
            None
        };
        Ok((
            instance.id,
            Overrides {
                account,
                server: self.server,
                exclusions: self.safe.then(Default::default),
            },
        ))
    }
}

impl AppShell {
    pub(crate) fn schedule_desktop_request(&self, window: &mut Window, cx: &mut Context<Self>) {
        let mut args = std::env::args_os().skip(1).peekable();
        #[cfg(any(windows, target_os = "linux"))]
        if args
            .peek()
            .is_some_and(|s| s == bamboo_core::update::desktop::READY_ARGUMENT)
        {
            window.on_next_frame(|_, _| bamboo_core::update::desktop::announce_ready());
            return;
        }
        if args.peek().is_none() {
            return;
        }
        if args.peek().is_some_and(|s| s == "--open") {
            args.next();
            let paths = args.map(std::path::PathBuf::from).collect();
            cx.spawn_in(window, async move |view, cx| {
                let _ =
                    view.update_in(cx, |view, window, cx| view.receive_files(paths, window, cx));
            })
            .detach();
            return;
        }
        let parsed = args
            .map(|a| a.into_string().map_err(|_| invalid()))
            .collect::<Result<Vec<_>>>()
            .and_then(|args| Request::parse(args.into_iter()))
            .and_then(|request| request.resolve(&self.library));
        cx.spawn_in(window, async move |view, cx| {
            let _ = view.update_in(cx, |view, window, cx| match parsed {
                Err(e) => view.notify_error(e.to_string(), cx),
                Ok((id, _)) if view.launch_blocked(id) => {
                    view.notify_warning(tr!("此实例正在安装或运行。"), cx)
                }
                Ok((id, options)) => view.launch_configured(id, Route::Home, options, window, cx),
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/shortcut.rs"]
mod tests;

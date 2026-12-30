use super::*;
use crate::design_system::{SelectFieldState, new_select};
use anyhow::Context as _;
use bamboo_ui_widgets::{
    settings::{Section, Select, SettingRow},
    suggestion::{Suggestion, SuggestionField},
};
use gpui_kit::Task;
use std::{
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(in crate::desktop::instances) struct Draft {
    instance: ItemId,
    account: Entity<SelectFieldState<Option<Uuid>>>,
    suggestions: Rc<[Suggestion]>,
    loading: Option<Task<()>>,
    server: Entity<InputState>,
    safe: bool,
    saving: bool,
}

impl Draft {
    pub(in crate::desktop::instances) fn cancel_suggestions(&mut self) {
        self.loading = None;
        self.suggestions = Rc::default();
    }

    fn new(id: ItemId, view: &AppShell, window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let accounts =
            std::iter::once(Choice::localized(None, "跟随启动器账户"))
                .chain(view.library.accounts.iter().map(|a| {
                    Choice::new(Some(a.uuid), format!("{} - {}", a.name, a.description()))
                }))
                .collect();
        Self {
            instance: id,
            suggestions: Rc::default(),
            loading: None,
            account: new_select(accounts, None, window, cx),
            server: input("例如 play.example.org:25565", window, cx, |_, _| {}),
            safe: false,
            saving: false,
        }
    }
}

fn server_suggestions(directory: &Path) -> Vec<Suggestion> {
    let mut seen = HashSet::new();
    crate::desktop::multiplayer::saved_servers(directory)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|server| {
            let address = server.address.to_string();
            seen.insert(address.clone())
                .then(|| Suggestion::new(server.name, address))
        })
        .collect()
}

impl AppShell {
    pub(in crate::desktop::instances) fn begin_shortcut(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .detail
            .shortcut
            .as_ref()
            .is_none_or(|draft| draft.instance != id)
        {
            self.detail.shortcut = Some(Draft::new(id, self, window, cx));
        }
        let Some(draft) = &mut self.detail.shortcut else {
            return;
        };
        draft.cancel_suggestions();
        let Some(directory) = self
            .library
            .instance(id)
            .and_then(|item| item.directory.clone())
        else {
            return;
        };

        // The multiplayer page may be showing a different instance. Read only the
        // shortcut target, without pinging servers or changing the active server list.
        let field = draft.server.entity_id();
        draft.loading = Some(cx.spawn(async move |view, cx| {
            let items = cx
                .background_executor()
                .spawn(async move { server_suggestions(&directory) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.detail.tool == Some(tools::Tool::Shortcut)
                    && let Some(draft) = &mut view.detail.shortcut
                    && draft.instance == id
                    && draft.server.entity_id() == field
                {
                    draft.suggestions = items.into();
                    cx.notify();
                }
            });
        }));
    }

    pub(in crate::desktop::instances) fn shortcut_panel(
        &self,
        id: ItemId,
        cx: &Context<Self>,
    ) -> ToolPanel {
        let Some(draft) = self.detail.shortcut.as_ref().filter(|d| d.instance == id) else {
            return ToolPanel::new(column());
        };
        let accounts = draft.account.read(cx).choices();
        let account = if accounts.len() > 1 {
            Select::selection(
                "shortcut-account",
                tr!("启动账户"),
                &draft.account,
                accounts,
                cx,
            )
            .disabled(draft.saving)
            .into_any_element()
        } else {
            SettingRow::value(tr!("跟随启动器账户").to_owned(), cx).into_any_element()
        };
        let options = Section::on(palette(cx).paper())
            .child(SettingRow::control(tr!("启动账户"), "", account, cx))
            .child(SettingRow::check(
                "shortcut-safe",
                tr!("安全启动"),
                draft.safe,
                draft.saving,
                cx.listener(|view, value, _, cx| {
                    if let Some(d) = &mut view.detail.shortcut {
                        d.safe = *value;
                        cx.notify();
                    }
                }),
            ))
            .build();
        let server = SuggestionField::new(
            "shortcut-server",
            tr!("直连服务器（可选）"),
            &draft.server,
            draft.suggestions.clone(),
            &self.detail.tool_focus,
        )
        .track_scroll(&self.detail.scroll)
        .enabled(!draft.saving);
        let body = column().child(options).child(server);
        ToolPanel::new(body).action(
            Button::new("shortcut-create", tr!("创建快捷方式"))
                .tile()
                .variant(ButtonVariant::Primary)
                .state(ButtonState::disabled_if(draft.saving))
                .on_click(cx.listener(move |view, _, _, cx| view.save_shortcut(id, cx))),
        )
    }

    fn save_shortcut(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(item) = self.library.instance(id) else {
            return;
        };

        let Some(draft) = self
            .detail
            .shortcut
            .as_mut()
            .filter(|d| d.instance == id && !d.saving)
        else {
            return;
        };

        let Some(folder) = item
            .directory
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
        else {
            self.notify_error(tr!("找不到快捷启动指定的实例。"), cx);
            return;
        };

        if draft.server.read(cx).is_composing() {
            return;
        }

        let title = item.name.clone();
        let value = draft.server.read(cx).value();
        let server = match value.trim() {
            "" => None,
            s => match server_address(s) {
                Ok(s) => Some(s),
                Err(e) => {
                    self.notify_error(e.to_string(), cx);
                    return;
                }
            },
        };
        let account = draft.account.read(cx).selected_value().copied().flatten();
        let args = arguments(folder, account, server, draft.safe);
        let field = draft.server.entity_id();

        draft.saving = true;
        draft
            .server
            .update(cx, |input, cx| input.set_disabled(true, cx));
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let desktop = dirs::desktop_dir()
                        .filter(|d| d.is_dir())
                        .context(tr!("系统未提供桌面目录。"))?;
                    save(&desktop, &std::env::current_exe()?, &title, &args)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(d) = &mut view.detail.shortcut
                    && d.server.entity_id() == field
                {
                    if result.is_ok() {
                        view.detail.shortcut = None;

                        if view.detail.tool == Some(tools::Tool::Shortcut) {
                            view.detail.tool = None;
                        }
                    } else {
                        d.saving = false;
                        d.server
                            .update(cx, |input, cx| input.set_disabled(false, cx));
                    }
                }

                match result {
                    Ok(path) => {
                        view.notify_success(tr_format!("已创建快捷方式 - {}", path.display()), cx)
                    }
                    Err(e) => view.notify_error(tr_format!("创建快捷方式失败 - {}", e), cx),
                }

                cx.notify();
            });
        })
        .detach();
    }
}

pub(super) fn arguments(
    folder: &str,
    account: Option<Uuid>,
    server: Option<ServerAddress>,
    safe: bool,
) -> Vec<String> {
    let mut args = vec!["--launch-id".to_owned(), folder.to_owned()];
    if let Some(id) = account {
        args.extend(["--account".to_owned(), id.to_string()]);
    }

    if let Some(host) = server {
        args.extend(["--server".to_owned(), host.to_string()]);
    }

    if safe {
        args.push("--safe".to_owned());
    }

    args
}

pub(super) fn save(desktop: &Path, exe: &Path, title: &str, args: &[String]) -> Result<PathBuf> {
    let name: String = title
        .chars()
        .filter(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(*c))
        .take(48)
        .collect();
    let name = name.trim_end_matches([' ', '.']);
    let label = format!(
        "Bamboo - {}",
        if name.is_empty() { "Minecraft" } else { name }
    );
    let mut temp = tempfile::NamedTempFile::new_in(desktop)?;

    ensure!(
        !args.iter().any(|a| a.chars().any(char::is_control)),
        "Invalid shortcut argument"
    );
    let ext = write_link(&mut temp, exe, &label, args)?;
    temp.flush()?;

    for i in 1..=999 {
        let path = if i == 1 {
            desktop.join(format!("{label}.{ext}"))
        } else {
            desktop.join(format!("{label} ({i}).{ext}"))
        };

        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => temp = e.file,
            Err(e) => return Err(e.error.into()),
        }
    }

    anyhow::bail!(tr!("同名快捷方式过多。"))
}

#[cfg(target_os = "linux")]
fn write_link(
    file: &mut tempfile::NamedTempFile,
    exe: &Path,
    title: &str,
    args: &[String],
) -> Result<&'static str> {
    use std::os::unix::fs::PermissionsExt;
    let command = crate::desktop::integration::command(exe, args)?;
    writeln!(
        file,
        "[Desktop Entry]\nType=Application\nName={title}\nExec={command}\n\
            Terminal=false\nCategories=Game;"
    )?;
    file.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o755))?;

    Ok("desktop")
}

#[cfg(windows)]
fn write_link(
    file: &mut tempfile::NamedTempFile,
    exe: &Path,
    _title: &str,
    args: &[String],
) -> Result<&'static str> {
    use std::{os::windows::process::CommandExt, process::Command};
    ensure!(
        args.iter().all(|s| !s.contains(['"', '\\'])),
        "Invalid Windows shortcut argument"
    );
    let parameters = args
        .iter()
        .map(|s| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(" ");
    let dir = tempfile::tempdir()?;
    let link = dir.path().join("Bamboo.lnk");
    let out = Command::new("powershell.exe")
        .creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            concat!(
                r#"$ErrorActionPreference='Stop'; "#,
                r#"$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:BAMBOO_LINK); "#,
                r#"$s.TargetPath=$env:BAMBOO_APP; $s.Arguments=$env:BAMBOO_ARGS; "#,
                r#"$s.Save()"#,
            ),
        ])
        .env("BAMBOO_LINK", &link)
        .env("BAMBOO_APP", exe)
        .env("BAMBOO_ARGS", parameters)
        .output()?;

    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::io::copy(&mut std::fs::File::open(&link)?, file)?;

    Ok("lnk")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_suggestions_stay_in_the_target_instance() -> Result<()> {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target");
        let first = tempfile::tempdir_in(&target)?;
        let other = tempfile::tempdir_in(&target)?;
        let write = |dir: &Path, addresses: &[&str]| {
            let servers: Vec<_> = addresses
                .iter()
                .enumerate()
                .map(|(i, address)| {
                    serde_json::json!({
                        "id": Uuid::from_u128(i as u128),
                        "name": format!("Server {i}"),
                        "address": address
                    })
                })
                .collect();
            std::fs::write(
                dir.join("bamboo-servers.json"),
                serde_json::to_vec(&servers).unwrap(),
            )
        };
        write(
            first.path(),
            &["Play.example.org:25565", "play.example.org", "[::1]:25566"],
        )?;
        assert!(server_suggestions(other.path()).is_empty());
        write(other.path(), &["other.example.org"])?;
        let first = server_suggestions(first.path());
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].name.as_ref(), "Server 0");
        assert_eq!(first[0].value.as_ref(), "play.example.org");
        assert_eq!(first[1].value.as_ref(), "[::1]:25566");
        assert_eq!(
            server_suggestions(other.path())[0].value.as_ref(),
            "other.example.org"
        );
        write(other.path(), &["invalid address"])?;
        assert!(server_suggestions(other.path()).is_empty());
        Ok(())
    }
}

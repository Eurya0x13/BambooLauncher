use super::*;
use crate::design_system::{labeled_checkbox, new_select, text_field_on};
use anyhow::Context as _;
use std::{
    io::Write,
    path::{Path, PathBuf},
};

pub(in crate::desktop::instances) struct Draft {
    account: Entity<SelectFieldState<Option<Uuid>>>,
    server: Entity<InputState>,
    safe: bool,
    saving: bool,
}

impl AppShell {
    fn begin_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let accounts = std::iter::once(Choice::localized(None, "跟随启动器账户"))
            .chain(
                self.library
                    .accounts
                    .iter()
                    .filter(|a| a.kind != AccountKind::External)
                    .map(|a| Choice::new(Some(a.uuid), format!("{} - {}", a.name, a.kind.label()))),
            )
            .collect();
        self.detail.shortcut = Some(Draft {
            account: new_select(accounts, None, window, cx),
            server: input("例如 play.example.org:25565", window, cx, |_, _| {}),
            safe: false,
            saving: false,
        });
    }

    pub(in crate::desktop::instances) fn shortcut_panel(
        &self,
        id: ItemId,
        cx: &Context<Self>,
    ) -> Div {
        let draft = self.detail.shortcut.as_ref();
        let saving = draft.is_some_and(|d| d.saving);
        let top = row()
            .flex_wrap()
            .justify_between()
            .child(TEXT_H3.apply(div().child(tr!("桌面快捷方式"))))
            .child(
                Button::new(
                    "shortcut-configure",
                    if draft.is_some() {
                        tr!("取消")
                    } else {
                        tr!("配置")
                    },
                )
                .tile()
                .variant(ButtonVariant::Outline)
                .state(ButtonState::disabled_if(saving))
                .on_click(cx.listener(|view, _, window, cx| {
                    if view.detail.shortcut.take().is_none() {
                        view.begin_shortcut(window, cx);
                    }
                    cx.notify();
                })),
            );
        let panel = self.workspace_panel(cx).gap(SPACE_S2).child(top);
        let Some(draft) = draft else { return panel };
        let bg = self.appearance.workspace_surface(cx);
        panel
            .child(select_field_on(
                "shortcut-account",
                tr!("启动账户"),
                tr!("跟随启动器账户"),
                &draft.account,
                bg,
                cx,
            ))
            .child(text_field_on(
                "shortcut-server",
                tr!("直连服务器（可选）"),
                &draft.server,
                None,
                bg,
                cx,
            ))
            .child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(labeled_checkbox(
                        "shortcut-safe",
                        tr!("安全启动"),
                        draft.safe,
                        saving,
                        cx.listener(|view, v, _, cx| {
                            if let Some(d) = &mut view.detail.shortcut {
                                d.safe = *v;
                                cx.notify();
                            }
                        }),
                    ))
                    .child(
                        Button::new("shortcut-create", tr!("创建快捷方式"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .state(ButtonState::disabled_if(saving))
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.save_shortcut(id, cx)),
                            ),
                    ),
            )
    }

    fn save_shortcut(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(item) = self.library.instance(id) else {
            return;
        };
        let Some(draft) = self.detail.shortcut.as_mut().filter(|d| !d.saving) else {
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
                    } else {
                        d.saving = false;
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
    // Desktop Entry strings are unescaped once before the Exec argument parser runs.
    fn quote(s: &str) -> String {
        let mut out = String::from("\"");
        for c in s.chars() {
            if matches!(c, '\\' | '"' | '$' | '\x60') {
                out.push('\\');
            }
            if c == '%' {
                out.push('%');
            }
            out.push(c);
        }
        out.push('"');
        out.replace('\\', "\\\\")
    }
    let exe = exe.to_str().context("Executable path is not UTF-8")?;
    ensure!(
        !exe.chars().any(char::is_control),
        "Invalid executable path"
    );
    let command = std::iter::once(exe)
        .chain(args.iter().map(String::as_str))
        .map(quote)
        .collect::<Vec<_>>()
        .join(" ");
    writeln!(
        file,
        "[Desktop Entry]\nType=Application\nName={title}\nExec={command}\nTerminal=false\nCategories=Game;"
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
    let out=Command::new("powershell.exe").creation_flags(0x08000000)
        .args(["-NoProfile","-NonInteractive","-Command",r#"$ErrorActionPreference='Stop'; $s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:BAMBOO_LINK); $s.TargetPath=$env:BAMBOO_APP; $s.Arguments=$env:BAMBOO_ARGS; $s.Save()"#])
        .env("BAMBOO_LINK",&link).env("BAMBOO_APP",exe).env("BAMBOO_ARGS",parameters).output()?;
    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::io::copy(&mut std::fs::File::open(&link)?, file)?;
    Ok("lnk")
}

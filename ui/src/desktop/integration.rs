use super::{
    app_shell::AppShell,
    widgets::{muted, row},
};
use crate::design_system::{Button, ButtonVariant, IconName};
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{Context, Div, ParentElement as _, Styled as _};
use std::{path::Path, process::Command};

#[cfg(target_os = "linux")]
pub(super) fn command(exe: &Path, args: &[String]) -> Result<String> {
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

    Ok(command)
}

impl AppShell {
    pub(super) fn file_association_stage_body(&self, cx: &Context<Self>) -> Div {
        self.file_association_content(super::widgets::column().w_full(), cx)
    }

    pub(super) fn file_association_panel(&self, cx: &Context<Self>) -> Div {
        self.file_association_content(self.settings_panel(cx), cx)
    }

    fn file_association_content(&self, container: Div, cx: &Context<Self>) -> Div {
        let mut controls = row().flex_wrap();
        for (enable, id, label) in [
            (true, "add-mrpack", tr!("添加打开方式")),
            (false, "remove-mrpack", tr!("移除打开方式")),
        ] {
            controls = controls.child(
                Button::new(id, label)
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .on_click(cx.listener(move |view, _, _, cx| view.associate_files(enable, cx))),
            );
        }

        container
            .child(self.detail_section(IconName::Package, tr!("整合包文件关联"), cx))
            .child(muted(
                tr!("在 .mrpack 的打开方式中添加 Bamboo Launcher。仅当前用户生效，不更改已有的默认应用。"),
                cx,
            ))
            .child(controls)
    }

    fn associate_files(&mut self, enable: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let root = dirs::data_dir().context(tr!("系统未提供用户数据目录。"))?;
                    let _lock = super::store::lock(
                        &crate::minecraft::data_dir()?.join("association.lock"),
                    )?;
                    register(&root, &std::env::current_exe()?, enable)
                })
                .await;
            let _ = view.update(cx, |view, cx| match result {
                Ok(()) => view.notify_success(
                    if enable {
                        tr!("已添加整合包打开方式")
                    } else {
                        tr!("已移除整合包打开方式")
                    },
                    cx,
                ),
                Err(e) => {
                    view.notify_error(tr_format!("文件关联操作失败 - {}", format!("{e:#}")), cx)
                }
            });
        })
        .detach();
    }
}

#[cfg(target_os = "linux")]
fn register(data: &Path, exe: &Path, enable: bool) -> Result<()> {
    use std::{
        fs,
        io::{self, Write},
    };
    let apps = data.join("applications");
    let mime = data.join("mime");
    let package = mime.join("packages/bamboo-launcher-mrpack.xml");
    let handler = apps.join("com.eurya0x13.BambooLauncher.mrpack.desktop");

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-modrinth-modpack+zip">
    <comment>Modrinth modpack</comment>
    <glob pattern="*.mrpack"/>
  </mime-type>
</mime-info>
"#;
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Bamboo Launcher\nExec={} \
            %f\nTerminal=false\nNoDisplay=true\nMimeType=application/\
            x-modrinth-modpack+zip;\nX-Bamboo-Mrpack=true\n",
        command(exe, &["--open".to_owned()])?
    );
    let read = |path: &Path| -> Result<Option<String>> {
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                ensure!(meta.is_file(), tr!("已有文件不属于 Bamboo，未修改。"));
                Ok(Some(fs::read_to_string(path)?))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    };
    let original = [read(&handler)?, read(&package)?];

    ensure!(
        original[0]
            .as_deref()
            .is_none_or(|s| s.lines().any(|l| l == "X-Bamboo-Mrpack=true"))
            && original[1].as_deref().is_none_or(|s| s == XML),
        tr!("已有文件不属于 Bamboo，未修改。")
    );

    if !enable && original.iter().all(Option::is_none) {
        return Ok(());
    }

    let update = |path: &Path, content: Option<&str>| -> Result<()> {
        if let Some(text) = content {
            let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
            file.write_all(text.as_bytes())?;
            file.persist(path)?;
        } else if path.try_exists()? {
            fs::remove_file(path)?;
        }

        Ok(())
    };
    let refresh = || -> Result<()> {
        for (tool, dir) in [
            ("update-mime-database", &mime),
            ("update-desktop-database", &apps),
        ] {
            let output = Command::new(tool).arg(dir).output().with_context(|| tool)?;
            ensure!(
                output.status.success(),
                "{tool} - {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        Ok(())
    };
    fs::create_dir_all(&apps)?;
    fs::create_dir_all(mime.join("packages"))?;
    let apply = |desktop, xml| {
        update(&handler, desktop)?;
        update(&package, xml)?;
        refresh()
    };

    if let Err(error) = apply(enable.then_some(entry.as_str()), enable.then_some(XML)) {
        if let Err(recovery) = apply(original[0].as_deref(), original[1].as_deref()) {
            return Err(error.context(recovery));
        }

        return Err(error);
    }

    Ok(())
}

#[cfg(windows)]
fn register(_data: &Path, exe: &Path, enable: bool) -> Result<()> {
    use std::os::windows::process::CommandExt;

    // Register a per-user Open With candidate. Never set the default value of
    // the .mrpack key or alter Explorer's UserChoice.
    let script = r#"
$ErrorActionPreference = 'Stop'
$classes = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Classes')
$prog = 'BambooLauncher.ModrinthPack'
$list = '.mrpack\OpenWithProgids'
$existing = $classes.OpenSubKey($prog)
if ($existing -and $existing.GetValue('BambooManaged') -ne '1') {
    throw 'Existing ProgID is not owned by Bamboo'
}
if ($existing) { $existing.Close() }
if ($env:BAMBOO_ASSOCIATE -eq '1') {
    $app = $classes.CreateSubKey($prog)
    $app.SetValue('BambooManaged','1')
    $app.SetValue('','Bamboo Launcher')
    $app.CreateSubKey('shell\open\command').SetValue('',('"' + $env:BAMBOO_EXE + '" --open "%1"'))
    $classes.CreateSubKey($list).SetValue($prog,'')
} else {
    $options = $classes.OpenSubKey($list,$true)
    if ($options) { $options.DeleteValue($prog,$false) }
    $classes.DeleteSubKeyTree($prog,$false)
}
"#;
    let result = Command::new("powershell.exe")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("BAMBOO_ASSOCIATE", if enable { "1" } else { "0" })
        .env("BAMBOO_EXE", exe)
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
#[path = "../../../test/ui/desktop/integration.rs"]
mod tests;

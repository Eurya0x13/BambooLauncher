//! Compile a touch layout at game launch. The input thread only consumes the result.
use std::{
    fs::File,
    io::{ErrorKind, Read},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use mlua::{HookTriggers, Lua, LuaOptions, StdLib, Table, chunk::ChunkMode};
use serde::Serialize;

const DEFAULT: &[u8] = include_bytes!("../../../android/controls/default.lua");
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Serialize)]
struct Button {
    label: String,
    description: String,
    anchor: String,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    // Positive values are GLFW key codes. -1 and -2 are left and right mouse.
    binding: i32,
    trigger: &'static str,
}

fn binding(name: &str) -> Result<i32> {
    match name.as_bytes() {
        [c] if c.is_ascii_uppercase() || c.is_ascii_digit() => Ok(i32::from(*c)),
        b"Space" => Ok(32),
        b"Escape" => Ok(256),
        b"Enter" => Ok(257),
        b"Tab" => Ok(258),
        b"Backspace" => Ok(259),
        b"F1" => Ok(290),
        b"F2" => Ok(291),
        b"F3" => Ok(292),
        b"F4" => Ok(293),
        b"F5" => Ok(294),
        b"F6" => Ok(295),
        b"F7" => Ok(296),
        b"F8" => Ok(297),
        b"F9" => Ok(298),
        b"F10" => Ok(299),
        b"F11" => Ok(300),
        b"F12" => Ok(301),
        b"LeftShift" | b"Shift" => Ok(340),
        b"LeftControl" | b"Ctrl" => Ok(341),
        b"LeftAlt" | b"Alt" => Ok(342),
        b"MouseLeft" => Ok(-1),
        b"MouseRight" => Ok(-2),
        b"MouseMiddle" => Ok(-3),
        _ => bail!("unknown touch binding {name:?}"),
    }
}

fn button(spec: Table) -> Result<Button> {
    let down: Option<String> = spec.raw_get("on_press")?;
    let up: Option<String> = spec.raw_get("on_release")?;
    let (name, trigger) = match (down.as_deref(), up.as_deref()) {
        (Some(down), Some(up))
            if down.starts_with("press ")
                && up.strip_prefix("release ") == down.strip_prefix("press ") =>
        {
            (&down[6..], "hold")
        }
        (Some(down), None) if down.starts_with("tap ") => (&down[4..], "down"),
        (None, Some(up)) if up.starts_with("tap ") => (&up[4..], "up"),
        _ => bail!("expected a matching press/release pair or one tap action"),
    };
    let anchor: String = spec.raw_get("anchor")?;

    ensure!(
        matches!(
            anchor.as_str(),
            "bottom_left" | "bottom_right" | "top_left" | "top_right"
        ),
        "invalid anchor"
    );
    let label: String = spec.raw_get("label")?;
    let description: Option<String> = spec.raw_get("description")?;
    let description = description.unwrap_or_else(|| label.clone());

    ensure!(
        !label.is_empty() && label.len() <= 128 && description.len() <= 256,
        "invalid button text"
    );
    let width = spec.raw_get("width")?;
    let height = spec.raw_get("height")?;
    ensure!(width > 0 && height > 0, "button size must be positive");

    Ok(Button {
        label,
        description,
        anchor,
        width,
        height,
        x: spec.raw_get("x")?,
        y: spec.raw_get("y")?,
        binding: binding(name)?,
        trigger,
    })
}

fn compile(source: &[u8], language: &str) -> Result<String> {
    ensure!(
        source.len() as u64 <= MAX_BYTES,
        "touch layout exceeds 64 KiB"
    );
    let lua = Lua::new_with(StdLib::NONE, LuaOptions::default())?;
    lua.set_memory_limit(2 * 1024 * 1024)?;
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(100_000),
        |_, _| {
            Err(mlua::Error::runtime(
                "touch layout exceeded instruction budget",
            ))
        },
    )?;
    let env = lua.create_table()?;
    env.set("language", language)?;
    let list: Table = lua
        .load(source)
        .set_name("touch-layout.lua")
        .set_mode(ChunkMode::Text)
        .set_environment(env)
        .eval()?;
    let count = list.raw_len();
    ensure!(count <= 48, "too many touch buttons");
    ensure!(
        list.clone()
            .pairs::<usize, Table>()
            .all(|pair| pair.is_ok_and(|(index, _)| (1..=count).contains(&index))),
        "expected an array of buttons"
    );
    let buttons = (1..=count)
        .map(|i| button(list.raw_get(i)?).with_context(|| format!("button {i}")))
        .collect::<Result<Vec<_>>>()?;

    Ok(serde_json::to_string(&buttons)?)
}

pub fn load(path: Option<&Path>, language: &str) -> Result<String> {
    if let Some(path) = path {
        match File::open(path) {
            Ok(file) => {
                let mut source = Vec::new();
                file.take(MAX_BYTES + 1).read_to_end(&mut source)?;
                return compile(&source, language);
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
    }

    compile(DEFAULT, language)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_bindings_and_localization() {
        let buttons: Vec<serde_json::Value> =
            serde_json::from_str(&load(None, "zh-CN").unwrap()).unwrap();
        assert_eq!(
            buttons
                .iter()
                .map(|b| b["binding"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            [87, 65, 83, 68, 32, 69, -1, -2]
        );
        assert!(buttons.iter().all(|b| b["trigger"] == "hold"));
        assert_eq!(buttons[4]["label"], "跳");
    }

    #[test]
    fn custom_layout_and_invalid_programs() {
        let source = concat!(
            r#"return {{label="Use",anchor="top_left",x=24,y=40,width=80,"#,
            r#"height=60,on_release="tap MouseRight"}}"#,
        )
        .as_bytes();
        let mut file = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut file, source).unwrap();
        let result = load(Some(file.path()), "en-US").unwrap();
        assert!(result.contains(r#""trigger":"up""#));

        for source in [
            "while true do end",
            "return os.execute('id')",
            "return {x=1}",
            "return {{on_press='press A',on_release='release D'}}",
        ] {
            assert!(compile(source.as_bytes(), "en-US").is_err());
        }
    }
}

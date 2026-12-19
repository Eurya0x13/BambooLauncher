use std::collections::BTreeMap;
#[cfg(test)]
use std::{
    cell::Cell,
    fs::File,
    io::{self, Read as _},
    path::Path,
};

use anyhow::{Context as _, Result, ensure};
use gpui_kit::{rgb, rgba};
#[cfg(test)]
use mlua::{
    HookTriggers, Lua, LuaOptions, LuaSerdeExt as _, StdLib, Value, VmState, chunk::ChunkMode,
};
#[cfg(test)]
use serde::{Deserialize, Serialize};

use super::{Appearance, tokens::Palette};

#[cfg(test)]
const MAX_SOURCE_SIZE: u64 = 64 * 1024;

#[cfg(test)]
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ThemeDefinition {
    name: String,
    #[serde(default)]
    dark: BTreeMap<String, String>,
    #[serde(default)]
    light: BTreeMap<String, String>,
}

#[cfg(test)]
pub(crate) struct CustomTheme {
    pub(crate) name: String,
    dark: Palette,
    light: Palette,
}

#[cfg(test)]
impl ThemeDefinition {
    fn from_lua(source: &[u8]) -> Result<Self> {
        let lua = Lua::new_with(StdLib::NONE, LuaOptions::default())?;
        lua.set_memory_limit(2 * 1024 * 1024)?;
        let ticks = Cell::new(100);
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(1000),
            move |_, _| {
                let remaining = ticks.get() - 1;
                ticks.set(remaining);

                if remaining == 0 {
                    return Err(mlua::Error::runtime(tr!("主题脚本超出执行上限")));
                }

                Ok(VmState::Continue)
            },
        )?;
        let definition: Value = lua
            .load(source)
            .set_name("=theme")
            .set_mode(ChunkMode::Text)
            .set_environment(lua.create_table()?)
            .eval()?;

        Ok(lua.from_value(definition)?)
    }

    pub(crate) fn resolve(&self) -> Result<CustomTheme> {
        let name = self.name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control),
            tr!("主题名称需为 1 至 64 个字符，且不能包含控制字符")
        );
        ensure!(
            !self.dark.is_empty() || !self.light.is_empty(),
            tr!("主题需定义至少一个颜色")
        );

        Ok(CustomTheme {
            name: name.into(),
            dark: resolve_palette(Appearance::Dark, &self.dark).context("dark")?,
            light: resolve_palette(Appearance::Light, &self.light).context("light")?,
        })
    }
}

#[cfg(test)]
impl CustomTheme {
    pub(crate) fn load(path: &Path) -> Result<Option<Self>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let definition: ThemeDefinition = serde_json::from_slice(&read_theme(file)?)?;
        definition.resolve().map(Some)
    }

    pub(super) fn colors(&self, appearance: Appearance) -> Palette {
        match appearance {
            Appearance::Dark => self.dark,
            Appearance::Light => self.light,
        }
    }
}

#[cfg(test)]
fn read_theme(file: File) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_SIZE + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_SOURCE_SIZE,
        tr!("主题文件不能超过 64 KiB")
    );
    Ok(bytes)
}

pub(crate) fn resolve_palette(
    appearance: Appearance,
    overrides: &BTreeMap<String, String>,
) -> Result<Palette> {
    let mut resolved = appearance.default_palette();
    for (role, value) in overrides {
        let alpha = matches!(role.as_str(), "scrim" | "shadow");
        let expected = if alpha { 8 } else { 6 };

        let channels = value
            .strip_prefix('#')
            .filter(|hex| hex.len() == expected && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .with_context(|| {
                tr_format!(
                    "颜色 {role} 应为 {expected} 位十六进制值",
                    role = role,
                    expected = expected
                )
            })?;
        let color = if alpha { rgba(channels) } else { rgb(channels) };

        ensure!(
            resolved.set_role(role, color.into()),
            tr_format!("未知的主题颜色角色 {role}", role = role)
        );
    }

    // Older Lua themes supplied accent as the foreground of a selected surface.
    if !overrides.contains_key("on_selected")
        && (overrides.contains_key("accent") || overrides.contains_key("surface_selected"))
    {
        resolved.on_selected = resolved.accent;
    }

    Ok(resolved)
}

#[cfg(test)]
#[path = "../../../test/ui/design_system/custom_theme.rs"]
mod tests;

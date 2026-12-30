use std::collections::BTreeMap;

use anyhow::{Context as _, Result, ensure};
use gpui_kit::{rgb, rgba};

use super::{Appearance, tokens::Palette};

pub fn resolve_palette(
    appearance: Appearance,
    overrides: &BTreeMap<String, String>,
) -> Result<Palette> {
    let mut resolved = appearance.default_palette();
    for (role, value) in overrides {
        let alpha = Palette::uses_alpha(role);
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
    if !overrides.contains_key("on_selected") && overrides.contains_key("surface_selected") {
        resolved.on_selected = resolved.accent;
    }

    // Icons follow a new accent, unless it would vanish on the theme's surfaces.
    if overrides.contains_key("accent") && !overrides.contains_key("accent_ink") {
        resolved.accent_ink = super::theme::icon_accent(resolved);
    }

    Ok(resolved)
}

#[cfg(test)]
#[path = "../../../../test/ui/design_system/custom_theme.rs"]
mod tests;

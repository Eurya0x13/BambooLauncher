use std::{env, fmt::Write, fs, path::PathBuf};

use lua_src as _;
use toml::Table;

#[allow(dead_code)]
#[path = "src/desktop/settings/wallpaper/preview.rs"]
mod wallpaper_preview;

const BUILTIN_WALLPAPER: &str = "docs/previews/appearance-bamboo-wallpaper.png";
const DESIGN_SPEC: &str = "assets/design/tokens.toml";

const COLORS: &[&str] = &[
    "canvas",
    "surface",
    "surface_raised",
    "surface_hover",
    "surface_pressed",
    "surface_selected",
    "on_selected",
    "surface_disabled",
    "border",
    "border_control",
    "text",
    "text_muted",
    "text_disabled",
    "accent",
    "memory_used",
    "memory_allocated",
    "accent_hover",
    "accent_pressed",
    "on_accent",
    "focus_ring",
    "success",
    "warning",
    "warning_fill",
    "warning_fill_hover",
    "warning_fill_pressed",
    "on_warning",
    "danger",
    "danger_hover",
    "danger_pressed",
    "on_danger",
    "info",
    "scrim",
    "shadow",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed={DESIGN_SPEC}");
    let spec: Table = toml::from_str(&fs::read_to_string(DESIGN_SPEC)?)?;
    let desktop = &spec["desktop"];
    let android = &spec["android"];
    let is_android = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android");

    let android_scale = |key: &str| {
        if is_android {
            android[key]
                .as_float()
                .filter(|scale| *scale > 0.0 && *scale <= 1.0)
                .ok_or_else(|| format!("invalid Android scale {key}"))
        } else {
            Ok(1.0)
        }
    };

    let workspace_scale = android_scale("compact_workspace_scale")?;
    let sidebar_scale = android_scale("compact_sidebar_scale")?;
    let mut generated = String::new();
    let wallpaper_control_opacity = spec["theme"]["wallpaper_control_opacity"]
        .as_float()
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or("invalid theme.wallpaper_control_opacity")?;

    writeln!(
        generated,
        "pub(crate) const WALLPAPER_CONTROL_OPACITY: f32 = {wallpaper_control_opacity}f32;"
    )?;
    writeln!(
        generated,
        "pub(crate) const SHELL_SCALE: f32 = 1.0 / {workspace_scale}f32;"
    )?;
    writeln!(
        generated,
        "pub(crate) const SIDEBAR_SCALE: f32 = {sidebar_scale}f32 / {workspace_scale}f32;"
    )?;

    // Generate every specified color role, including roles without a caller yet.
    writeln!(
        generated,
        "#[allow(dead_code)] #[derive(Clone, Copy)] pub(crate) struct Palette {{"
    )?;

    for color in COLORS {
        writeln!(generated, "pub(crate) {color}: Hsla,")?;
    }

    writeln!(generated, "}}\nimpl Palette {{")?;

    for mode in ["dark", "light"] {
        writeln!(generated, "pub(super) fn {mode}() -> Self {{ Self {{")?;

        for color in COLORS {
            let (constructor, digits) = match *color {
                "scrim" | "shadow" => ("rgba", 8),
                _ => ("rgb", 6),
            };
            let value = spec["theme"][mode][color]
                .as_str()
                .and_then(|hex| hex.strip_prefix('#'))
                .filter(|hex| hex.len() == digits)
                .ok_or_else(|| format!("invalid {constructor} token theme.{mode}.{color}"))?;
            let hex = u32::from_str_radix(value, 16)?;

            writeln!(generated, "{color}: {constructor}({hex:#x}).into(),")?;
        }

        writeln!(generated, "}} }}")?;
    }

    writeln!(
        generated,
        "#[cfg(any(test, not(target_os = \"android\")))]\npub(super) fn \
            set_role(&mut self, role: &str, value: Hsla) -> bool {{ match role {{"
    )?;

    for color in COLORS {
        writeln!(generated, "{color:?} => self.{color} = value,")?;
    }

    writeln!(generated, "_ => return false, }} true }}")?;
    writeln!(generated, "}}")?;

    for (prefix, table, names) in [
        (
            "SPACE",
            &spec["space"],
            &["s1", "s2", "s3", "s4", "s6", "s8", "s12"][..],
        ),
        ("RADIUS", &spec["radius"], &["none", "md"]),
        (
            "STROKE",
            &spec["stroke"],
            &["divider", "control", "focus", "focus_offset", "selection"],
        ),
        (
            "BUTTON",
            &spec["controls"]["desktop_height"],
            &["small", "medium", "large", "list_row"],
        ),
        (
            "CONTROL",
            &spec["controls"],
            &["desktop_min_target", "android_min_target_dp"],
        ),
        (
            "LINEAR_TRACK",
            &spec["components"]["linear_track"],
            &["height"],
        ),
        ("SLIDER", &spec["components"]["slider"], &["thumb_size"]),
        (
            "RADIO_GROUP",
            &spec["components"]["radio_group"],
            &["minimum_button_width"],
        ),
        ("SETTINGS", &spec["layout"]["settings"], &["menu_width"]),
        ("LIST", &spec["controls"], &["action_padding"]),
        (
            "SWITCH",
            &spec["components"]["switch"],
            &["track_width", "track_height", "thumb_size"],
        ),
        (
            "ICON",
            &spec["icon"],
            &["small", "medium", "large", "inline", "launch"],
        ),
        (
            "SETTINGS",
            &spec["layout"]["settings"],
            &["record_min_height", "directory_size_width"],
        ),
        ("LAYOUT", &spec["layout"], &["dialog_width"]),
        ("HOME", &spec["layout"]["home"], &["recent_tile_min_height"]),
        (
            "FOOTER_ACTION",
            &spec["components"]["footer_action"],
            &["min_width"],
        ),
        (
            "RESOURCE_RESULT",
            &spec["layout"]["resource_results"],
            &["thumbnail_size"],
        ),
        (
            "MODS",
            &spec["layout"]["instance_mods"],
            &["row_min_height", "name_min_width", "state_column_width"],
        ),
        (
            "INSTALL",
            &spec["layout"]["install"],
            &["desktop_max_width", "task_row_height", "tile_meter_height"],
        ),
        ("DESKTOP", desktop, &["inspector_width"]),
    ] {
        for name in names {
            let value = table[*name]
                .as_integer()
                .ok_or_else(|| format!("invalid length token {prefix}.{name}"))?;
            let scale = match (prefix, *name) {
                ("RADIUS" | "STROKE" | "DESKTOP", _) | ("CONTROL", "android_min_target_dp") => 1.0,
                _ => workspace_scale,
            };
            let length = value as f64 * scale;
            let name = name.to_ascii_uppercase();

            writeln!(
                generated,
                "pub(crate) const {prefix}_{name}: Pixels = px({length}f32);"
            )?;
        }
    }

    let android_field_stroke = android["field_stroke_dp"]
        .as_float()
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or("invalid Android field stroke width")?;

    let field_stroke = if is_android {
        format!("px({android_field_stroke}f32)")
    } else {
        "STROKE_CONTROL".into()
    };

    writeln!(
        generated,
        "pub(crate) const STROKE_FIELD: Pixels = {field_stroke};"
    )?;

    if is_android {
        for (name, key) in [
            ("THUMB_WIDTH", "thumb_width_dp"),
            ("DRAG_WIDTH", "drag_width_dp"),
            ("INSET", "inset_dp"),
        ] {
            let value = android["scrollbar"][key]
                .as_integer()
                .ok_or_else(|| format!("invalid Android scrollbar token {key}"))?;
            writeln!(
                generated,
                "pub(crate) const ANDROID_SCROLLBAR_{name}: Pixels = px({value}f32);"
            )?;
        }
    }

    let news_limit = spec["layout"]["home"]["news_limit"]
        .as_integer()
        .and_then(|limit| usize::try_from(limit).ok())
        .ok_or("invalid news limit")?;
    writeln!(
        generated,
        "pub(crate) const HOME_NEWS_LIMIT: usize = {news_limit};"
    )?;

    let resource_toolbar = &spec["layout"]["resource_toolbar"];
    let width = resource_toolbar["min_column_width"]
        .as_integer()
        .ok_or("invalid resource filter minimum column width")? as f64
        * workspace_scale;
    writeln!(
        generated,
        "pub(crate) const RESOURCE_FILTER_MIN_COLUMN_WIDTH: Pixels = px({width}f32);"
    )?;

    for layer in ["modal", "popover"] {
        let elevation = spec["elevation"][layer]
            .as_array()
            .ok_or("invalid elevation")?;
        let [x, y, blur, spread]: [i64; 4] = elevation
            .iter()
            .map(|value| value.as_integer().ok_or("invalid elevation value"))
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .map_err(|_| "elevation needs four values")?;
        writeln!(
            generated,
            "pub(crate) fn {layer}_shadow(color: Hsla) -> BoxShadow {{ BoxShadow \
            {{ color, offset: point(px({x}f32), px({y}f32)), blur_radius: \
            px({blur}f32), spread_radius: px({spread}f32), inset: false }} }}"
        )?;
    }

    for (name, key) in [
        ("FAST", "fast_ms"),
        ("NORMAL", "normal_ms"),
        ("PAGE", "page_ms"),
        ("PAGE_FADE", "page_fade_ms"),
        ("PAGE_SLIDE", "page_slide_ms"),
    ] {
        let duration = spec["motion"][key]
            .as_integer()
            .filter(|&duration| duration > 0)
            .ok_or_else(|| format!("invalid motion duration {key}"))?;
        writeln!(
            generated,
            "pub(crate) const MOTION_{name}: std::time::Duration = std::time::\
                Duration::from_millis({duration});"
        )?;
    }

    let minimum = desktop["minimum_client_area"]
        .as_array()
        .ok_or("invalid desktop client size")?;

    let [width, height] = minimum.as_slice() else {
        return Err("desktop client size needs two values".into());
    };

    let width = width.as_integer().ok_or("invalid desktop client width")?;
    let height = height.as_integer().ok_or("invalid desktop client height")?;
    let desktop_padding = |key: &str| {
        let token = desktop[key]
            .as_str()
            .ok_or_else(|| format!("invalid spacing reference desktop.{key}"))?;

        spec["space"][token]
            .as_integer()
            .ok_or_else(|| format!("invalid length token space.{token}"))
    };
    let desktop_length = |key: &str| {
        desktop[key]
            .as_integer()
            .ok_or_else(|| format!("invalid length token desktop.{key}"))
    };
    let main_padding = desktop_padding("main_padding")?;
    let inspector_padding = desktop_padding("inspector_padding")?;
    let top_padding = desktop_padding("page_padding_top")?;

    for (name, desktop_value, android_key) in [
        (
            "SIDEBAR_WIDTH",
            desktop_length("nav_sidebar_width")?,
            "compact_sidebar_width_dp",
        ),
        (
            "TOPBAR_HEIGHT",
            desktop_length("topbar_min_height")?,
            "topbar_min_height_dp",
        ),
    ] {
        let value = if is_android {
            android[android_key]
                .as_integer()
                .ok_or("invalid Android shell length")?
        } else {
            desktop_value
        };

        writeln!(
            generated,
            "pub(crate) const SHELL_{name}: Pixels = px({value}f32);"
        )?;
    }

    let compact_padding = android["padding"]["compact"]
        .as_str()
        .and_then(|token| spec["space"][token].as_integer())
        .ok_or("invalid Android compact padding")?;
    let topbar_button = android["topbar_button_dp"]
        .as_integer()
        .ok_or("invalid Android topbar button size")?;
    let topbar_icon_target_width = android["topbar_icon_target_width_dp"]
        .as_integer()
        .ok_or("invalid Android topbar icon target width")?;

    let topbar_padding = if is_android {
        compact_padding
    } else {
        main_padding
    };

    let compact_header_width = android["compact_header_below_width_dp"]
        .as_integer()
        .ok_or("invalid Android compact header width")?;
    let compact_header_height = android["compact_header_below_height_dp"]
        .as_integer()
        .ok_or("invalid Android compact header height")?;

    for (name, key) in [
        ("NARROW_SIDEBAR_WIDTH", "narrow_sidebar_content_width_dp"),
        ("OVERVIEW_SPLIT_WIDTH", "overview_split_workspace_dp"),
        ("ACCOUNT_INLINE_WIDTH", "account_inline_workspace_dp"),
    ] {
        let value = android[key]
            .as_integer()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("invalid Android width {key}"))?;
        writeln!(
            generated,
            "pub(crate) const {name}: Pixels = px({value}f32);"
        )?;
    }

    let sidebar_padding = top_padding as f64 * sidebar_scale;
    let compact_height = android["compact_resources_height_dp"]
        .as_integer()
        .ok_or("invalid compact resource height")?;
    let compact_lines = android["compact_resources_result_text_lines"]
        .as_integer()
        .ok_or("invalid compact resource line limit")?;
    let compact_fraction = android["compact_resources_inspector_max_fraction"]
        .as_float()
        .ok_or("invalid compact resource inspector fraction")?;

    writeln!(
        generated,
        "pub(crate) const SHELL_TOPBAR_PADDING: Pixels = px({topbar_padding}f32);\n\
        pub(crate) const SHELL_TOPBAR_BUTTON: Pixels = px({topbar_button}f32);\n\
        pub(crate) const SHELL_TOPBAR_ICON_TARGET_WIDTH: Pixels = \
               px({topbar_icon_target_width}f32);\n\
        pub(crate) const COMPACT_HEADER_WIDTH: Pixels = px({compact_header_width}f32);\n\
        pub(crate) const COMPACT_HEADER_HEIGHT: Pixels = px({compact_header_height}f32);\n\
        pub(crate) const SHELL_SIDEBAR_PADDING: Pixels = px({sidebar_padding}f32);\n\
        pub(crate) const COMPACT_RESOURCES_HEIGHT: Pixels = px({compact_height}f32);\n\
        pub(crate) const COMPACT_RESOURCES_LINES: usize = {compact_lines};\n\
        pub(crate) const COMPACT_RESOURCES_INSPECTOR_FRACTION: f32 = {compact_fraction}f32;"
    )?;
    let required_width = desktop_length("nav_sidebar_width")?
        + desktop_length("inspector_width")?
        + desktop_length("inspector_main_min_width")?
        + 2 * main_padding;

    if width < required_width {
        return Err(format!(
            "desktop.minimum_client_area width {width} is below the \
                {required_width} px needed for the sidebar, main content and inspector"
        )
        .into());
    }

    writeln!(
        generated,
        "pub(crate) const DESKTOP_MIN_CLIENT: Size<Pixels> = size(px({width}f32), px({height}f32));"
    )?;

    for (name, padding) in [
        ("MAIN", main_padding),
        ("INSPECTOR", inspector_padding),
        ("PAGE_TOP", top_padding),
    ] {
        let padding = if is_android { compact_padding } else { padding };

        writeln!(
            generated,
            "pub(crate) const DESKTOP_{name}_PADDING: Pixels = px({padding}f32);"
        )?;
    }

    let inline_center = &spec["typography"]["inline_center"];
    for script in ["latin", "cjk"] {
        let offset = inline_center[format!("{script}_em")]
            .as_float()
            .filter(|value| value.is_finite() && (0.0..=0.25).contains(value))
            .ok_or("invalid typography inline center offset")?;
        let name = script.to_ascii_uppercase();
        writeln!(
            generated,
            "const INLINE_CENTER_{name}_EM: f32 = {offset}f32;"
        )?;
    }

    for role in [
        "display", "h1", "h2", "h3", "detail", "body", "label", "caption", "mono",
    ] {
        let token = &spec["typography"][role];
        let size = token["desktop_px"][0]
            .as_integer()
            .ok_or("invalid font size")? as f64
            * workspace_scale;
        let line_height = token["desktop_px"][1]
            .as_integer()
            .ok_or("invalid line height")? as f64
            * workspace_scale;
        let weight = token["weight"].as_integer().ok_or("invalid font weight")?;
        let constant = role.to_ascii_uppercase();

        writeln!(
            generated,
            "pub(crate) const TEXT_{constant}: TextStyle = TextStyle {{ size: \
                px({size}f32), line_height: px({line_height}f32), weight: \
                FontWeight({weight}f32) }};"
        )?;
    }

    let destination = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo output path")?);
    fs::write(destination.join("design_tokens.rs"), generated)?;
    println!("cargo:rerun-if-changed={BUILTIN_WALLPAPER}");
    println!("cargo:rerun-if-changed=src/desktop/settings/wallpaper/preview.rs");
    let wallpaper = image::open(BUILTIN_WALLPAPER)?;
    fs::write(
        destination.join("wallpaper-preview.rgba"),
        wallpaper_preview::encode(&wallpaper.into_rgba8()),
    )?;

    Ok(())
}

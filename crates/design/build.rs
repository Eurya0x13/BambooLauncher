use std::{env, fmt::Write, fs, path::PathBuf};

use lua_src as _;
use toml::Table;

const DESIGN_SPEC: &str = "../../ui/assets/design/tokens.toml";

fn role_name(key: &str) -> Result<String, String> {
    if key.is_empty()
        || !key.starts_with(|c: char| c.is_ascii_lowercase())
        || !key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    {
        return Err(format!("invalid design token name {key}"));
    }

    Ok(key.to_ascii_uppercase())
}

/// Keep the constants used for layout arithmetic and GPUI lengths in sync.
fn write_geometry(spec: &Table, output: &mut String) -> Result<(), Box<dyn std::error::Error>> {
    let mut logical = String::new();
    for (section, prefix, pixels) in [
        ("space", "SPACE", true),
        ("radius", "RADIUS", true),
        ("stroke", "STROKE", true),
        ("icon", "ICON", true),
        ("component_size", "METRIC", true),
        ("breakpoints", "BREAKPOINT", false),
        ("layout_measure", "MEASURE", false),
    ] {
        let table = spec[section].as_table().ok_or("invalid geometry table")?;
        for (name, token) in table {
            let allow_zero = matches!(
                (section, name.as_str()),
                ("space", "s0") | ("radius", "none")
            );
            let value = token
                .as_integer()
                .map(|n| n as f64)
                .or_else(|| token.as_float().filter(|_| section == "component_size"))
                .filter(|n| n.is_finite() && if allow_zero { *n == 0. } else { *n > 0. })
                .ok_or_else(|| format!("invalid length token {section}.{name}"))?;
            let key = format!("{prefix}_{}", role_name(name)?);
            if pixels {
                writeln!(logical, "pub const {key}: f32 = {value}f32;")?;
                writeln!(output, "pub const {key}: Pixels = px(logical::{key});")?;
            } else {
                writeln!(output, "pub const {key}: f32 = {value}f32;")?;
            }
        }
    }

    // The detail rail and camera controls measure in design units before applying scale.
    let target = spec["controls"]["touch_min_target"]
        .as_integer()
        .filter(|value| *value >= 48)
        .ok_or("invalid controls.touch_min_target")?;
    writeln!(
        logical,
        "pub const CONTROL_TOUCH_MIN_TARGET: f32 = {target}f32;"
    )?;
    writeln!(output, "pub mod logical {{\n{logical}}}")?;
    writeln!(
        output,
        "pub const CONTROL_TOUCH_MIN_TARGET: Pixels = px(logical::CONTROL_TOUCH_MIN_TARGET);"
    )?;
    Ok(())
}

const ALPHA_ROLES: &[&str] = &["scrim", "shadow", "secondary_label", "tertiary_fill"];

const COLORS: &[&str] = &[
    "shell",
    "canvas",
    "surface",
    "secondary_label",
    "tertiary_fill",
    "surface_highest",
    "surface_bright",
    "outline",
    "on_primary_container",
    "secondary_container",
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
    "accent_ink",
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
    let regular = &spec["layout"]["regular"];
    let compact = &spec["layout"]["compact"];

    let mut generated = String::new();
    let seed = spec["theme"]["seed"]
        .as_str()
        .and_then(|hex| hex.strip_prefix('#'))
        .filter(|hex| hex.len() == 6)
        .ok_or("invalid theme seed")?;
    let seed = u32::from_str_radix(seed, 16)?;
    writeln!(generated, "pub const DEFAULT_THEME_SEED: u32 = {seed};")?;

    let wallpaper_control_opacity = spec["theme"]["wallpaper_control_opacity"]
        .as_float()
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or("invalid theme.wallpaper_control_opacity")?;

    writeln!(
        generated,
        "pub const WALLPAPER_CONTROL_OPACITY: f32 = {wallpaper_control_opacity}f32;"
    )?;

    // Generate every specified color role, including roles without a caller yet.
    writeln!(
        generated,
        "#[allow(dead_code)] #[derive(Clone, Copy)] pub struct Palette {{"
    )?;

    for color in COLORS {
        writeln!(generated, "pub {color}: Hsla,")?;
    }

    writeln!(generated, "}}\nimpl Palette {{")?;

    for mode in ["dark", "light"] {
        writeln!(generated, "pub(super) fn {mode}() -> Self {{ Self {{")?;

        for color in COLORS {
            let (constructor, digits) = if ALPHA_ROLES.contains(color) {
                ("rgba", 8)
            } else {
                ("rgb", 6)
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
        "#[cfg(any(test, feature = \"dev-shell\", not(target_os = \"android\")))]\npub(super) fn \
            set_role(&mut self, role: &str, value: Hsla) -> bool {{ match role {{"
    )?;

    for color in COLORS {
        writeln!(generated, "{color:?} => self.{color} = value,")?;
    }

    writeln!(generated, "_ => return false, }} true }}")?;
    writeln!(
        generated,
        r#"#[cfg(any(test, not(target_os = "android"), feature = "dev-shell"))]"#
    )?;
    writeln!(
        generated,
        "pub(super) fn uses_alpha(role: &str) -> bool {{ {ALPHA_ROLES:?}.contains(&role) }}"
    )?;
    writeln!(generated, "}}")?;

    write_geometry(&spec, &mut generated)?;
    for (prefix, table, names) in [
        (
            "BUTTON",
            &spec["controls"]["height"],
            &["small", "medium", "large", "list_row"][..],
        ),
        (
            "BUTTON_MIN_WIDTH",
            &spec["components"]["button"]["min_width"],
            &["small", "medium"],
        ),
        ("CONTROL", &spec["controls"], &["min_target"]),
        (
            "LINEAR_TRACK",
            &spec["components"]["linear_track"],
            &["height"],
        ),
        (
            "WAVE",
            &spec["components"]["wave"],
            &["stroke", "amplitude", "wavelength", "gap"],
        ),
        (
            "SLIDER",
            &spec["components"]["slider"],
            &[
                "track_height",
                "track_inside_radius",
                "handle_width",
                "handle_pressed_width",
                "handle_height",
                "handle_gap",
                "stop_size",
            ],
        ),
        (
            "CHECKBOX",
            &spec["components"]["checkbox"],
            &["size", "radius", "stroke"],
        ),
        ("LIST", &spec["controls"], &["action_padding"]),
        (
            "SWITCH",
            &spec["components"]["switch"],
            &[
                "track_width",
                "track_height",
                "thumb_size",
                "thumb_off_size",
                "thumb_pressed_size",
                "outline_width",
            ],
        ),
        (
            "SETTINGS",
            &spec["layout"]["settings"],
            &["record_min_height", "directory_size_width"],
        ),
        (
            "LAYOUT",
            &spec["layout"],
            &[
                "dialog_width",
                "alert_width",
                "project_width",
                "project_height",
            ],
        ),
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
            &["row_min_height"],
        ),
        (
            "INSTALL",
            &spec["layout"]["install"],
            &["max_width", "task_row_height"],
        ),
        ("REGULAR", regular, &["inspector_width"]),
        ("BUTTON", &spec["components"]["button"], &["padding"]),
    ] {
        for name in names {
            let length = table[*name]
                .as_integer()
                .ok_or_else(|| format!("invalid length token {prefix}.{name}"))?;
            let name = name.to_ascii_uppercase();

            writeln!(
                generated,
                "pub const {prefix}_{name}: Pixels = px({length}f32);"
            )?;
        }
    }

    let recent_limit = spec["layout"]["home"]["recent_tile_limit"]
        .as_integer()
        .and_then(|limit| usize::try_from(limit).ok())
        .filter(|limit| *limit > 0)
        .ok_or("invalid layout.home.recent_tile_limit")?;
    writeln!(
        generated,
        "pub const HOME_RECENT_TILE_LIMIT: usize = {recent_limit};"
    )?;

    let pager = &spec["components"]["page_control"];
    let visible = pager["visible_dots"]
        .as_integer()
        .filter(|&n| n > 0)
        .ok_or("invalid page_control.visible_dots")?;
    writeln!(generated, "pub const PAGE_VISIBLE_DOTS: usize = {visible};")?;
    for name in [
        "edge_scale",
        "scrub_scale",
        "inactive_alpha",
        "track_light_alpha",
        "track_dark_alpha",
    ] {
        let value = pager[name]
            .as_float()
            .filter(|v| v.is_finite() && *v > 0.)
            .ok_or_else(|| format!("invalid page_control.{name}"))?;
        let token = role_name(name)?;
        writeln!(generated, "pub const PAGE_{token}: f32 = {value}f32;")?;
    }

    let sweep = spec["components"]["linear_track"]["sweep_fraction"]
        .as_float()
        .filter(|&width| width > 0. && width < 1.)
        .ok_or("invalid linear_track.sweep_fraction")?;
    writeln!(
        generated,
        "pub const LINEAR_TRACK_SWEEP_FRACTION: f32 = {sweep}f32;"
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
            "pub fn {layer}_shadow(color: Hsla) -> BoxShadow {{ BoxShadow \
            {{ color, offset: point(px({x}f32), px({y}f32)), blur_radius: \
            px({blur}f32), spread_radius: px({spread}f32), inset: false }} }}"
        )?;
    }

    for (name, key) in [
        ("FAST", "fast_ms"),
        ("NORMAL", "normal_ms"),
        ("PAGE", "page_ms"),
        ("PAGE_SLIDE", "page_slide_ms"),
        ("CHART_HOLD", "chart_hold_ms"),
        ("PAGE_SCRUB_HOLD", "page_scrub_hold_ms"),
        ("HAPTIC_TICK_GAP", "haptic_tick_gap_ms"),
        ("INDETERMINATE_SWEEP", "indeterminate_sweep_ms"),
        ("LOADING_DELAY", "loading_delay_ms"),
        ("LOADING_SPINNER", "loading_spinner_ms"),
        ("PROGRESS_SWEEP", "progress_sweep_ms"),
        ("SKELETON_PULSE", "skeleton_pulse_ms"),
        ("HOLD_CONFIRM", "hold_confirm_ms"),
        ("HOLD_RESET_DELAY", "hold_reset_delay_ms"),
        ("LOADING_MIN_SHOWN", "loading_min_shown_ms"),
        ("MARQUEE_PAUSE", "marquee_pause_ms"),
        ("TOAST_VISIBLE", "toast_visible_ms"),
        ("TOAST_EXIT", "toast_exit_ms"),
        ("TOAST_RESUME", "toast_resume_ms"),
        ("RELAY_RESPONSE", "relay_response_ms"),
        ("RELAY_WAIT", "relay_wait_ms"),
        ("SETTLE", "settle_ms"),
        ("CONTENT_ENTER", "content_enter_ms"),
        ("DEPTH_DELAY", "depth_delay_ms"),
        ("DEPTH_ENTER", "depth_enter_ms"),
        ("DEPTH_EXIT", "depth_exit_ms"),
        ("FADE_IN", "fade_in_ms"),
        ("FADE_OUT", "fade_out_ms"),
        ("WAVE", "wave_ms"),
        ("MORPH", "morph_ms"),
        ("MORPH_ROTATION", "morph_rotation_ms"),
    ] {
        let duration = spec["motion"][key]
            .as_integer()
            .filter(|&duration| duration > 0)
            .ok_or_else(|| format!("invalid motion duration {key}"))?;
        writeln!(
            generated,
            "pub const MOTION_{name}: std::time::Duration = std::time::\
                Duration::from_millis({duration});"
        )?;
    }

    for key in [
        "page",
        "present",
        "pop",
        "control",
        "press_down",
        "press_release",
        "settle",
        "bounce",
    ] {
        let invalid = || format!("invalid spring response or damping for {key}");
        let pair = spec["motion"]["spring"][key]
            .as_array()
            .ok_or_else(invalid)?;
        let [response, damping] = pair.as_slice() else {
            return Err(invalid().into());
        };
        let positive = |value: &toml::Value| value.as_float().filter(|v| v.is_finite() && *v > 0.);
        let response = positive(response).ok_or_else(invalid)?;
        let damping = positive(damping).filter(|v| *v <= 1.).ok_or_else(invalid)?;
        let name = key.to_ascii_uppercase();
        writeln!(
            generated,
            "pub const SPRING_{name}: (f32, f32) = ({response}f32, {damping}f32);"
        )?;
    }

    let client_size = |value: &toml::Value, key: &str| -> Result<(i64, i64), String> {
        let error = || format!("{key} needs two positive integers");
        let values = value.as_array().ok_or_else(error)?;
        let [width, height] = values.as_slice() else {
            return Err(error());
        };
        let width = width.as_integer().filter(|n| *n > 0).ok_or_else(error)?;
        let height = height.as_integer().filter(|n| *n > 0).ok_or_else(error)?;
        Ok((width, height))
    };
    let (width, height) = client_size(
        &desktop["initial_client_area"],
        "desktop.initial_client_area",
    )?;
    let (min_width, min_height) =
        client_size(&compact["phone_viewport"], "layout.compact.phone_viewport")?;
    if min_width > width || min_height > height {
        return Err("phone viewport exceeds initial window size".into());
    }

    let spacing = |layout: &str, key: &str| {
        let token = spec["layout"][layout][key]
            .as_str()
            .ok_or_else(|| format!("invalid spacing reference layout.{layout}.{key}"))?;

        spec["space"]
            .get(token)
            .and_then(toml::Value::as_integer)
            .ok_or_else(|| format!("invalid length token space.{token}"))
    };
    let main_padding = spacing("regular", "main_padding")?;
    let top_padding = spacing("regular", "page_padding_top")?;
    let compact_padding = spacing("compact", "main_padding")?;

    let topbar = regular["topbar_min_height"]
        .as_integer()
        .ok_or("invalid regular topbar height")?;
    let compact_topbar = compact["topbar_min_height"]
        .as_integer()
        .ok_or("invalid compact topbar height")?;
    writeln!(
        generated,
        "pub const REGULAR_TOPBAR_HEIGHT: Pixels = px({topbar}f32);"
    )?;
    writeln!(
        generated,
        "pub const COMPACT_TOPBAR_HEIGHT: Pixels = px({compact_topbar}f32);"
    )?;

    let short_density = compact["short_landscape_density"]
        .as_float()
        .filter(|value| *value > 0.0 && *value <= 1.0)
        .ok_or("invalid compact short landscape density")?;
    writeln!(
        generated,
        "pub const SHORT_LANDSCAPE_DENSITY: f32 = {short_density}f32;"
    )?;

    writeln!(
        generated,
        "pub const COMPACT_HEADER_HEIGHT: Pixels = px(BREAKPOINT_SHORT_HEIGHT);"
    )?;

    writeln!(
        generated,
        "pub const DESKTOP_INITIAL_CLIENT: Size<Pixels> = size(px({width}f32), px({height}f32));\n\
         pub const PHONE_VIEWPORT: Size<Pixels> = \
         size(px({min_width}f32), px({min_height}f32));"
    )?;

    for (name, padding) in [
        ("REGULAR_PAGE", main_padding),
        ("REGULAR_PAGE_TOP", top_padding),
        ("COMPACT_PAGE", compact_padding),
    ] {
        writeln!(
            generated,
            "pub const {name}_PADDING: Pixels = px({padding}f32);"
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

    let typography = spec["typography"].as_table().ok_or("invalid typography")?;
    for (role, token) in typography {
        if role == "inline_center" {
            continue;
        }

        // Text and component geometry share the window's UI scale.
        let metrics = token["metrics"]
            .as_array()
            .filter(|pair| pair.len() == 2)
            .ok_or("expected font size and line height")?;
        let size = metrics[0].as_integer().ok_or("invalid font size")?;
        let line_height = metrics[1].as_integer().ok_or("invalid line height")?;
        let weight = token["weight"].as_integer().ok_or("invalid font weight")?;
        if size < 1 || line_height < size || !(100..=900).contains(&weight) {
            return Err(format!("invalid typography.{role}").into());
        }

        let constant = role_name(role)?;

        writeln!(
            generated,
            "pub const TEXT_{constant}: TextStyle = TextStyle {{ size: \
                px({size}f32), line_height: px({line_height}f32), weight: \
                FontWeight({weight}f32), #[cfg(feature = \"dev-shell\")] role: {role:?} }};"
        )?;
    }

    let destination = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo output path")?);
    fs::write(destination.join("design_tokens.rs"), generated)?;

    Ok(())
}

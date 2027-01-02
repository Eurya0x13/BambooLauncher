"""Verify the shared Bamboo design contract and reject inline GPUI styling literals."""

from collections import Counter
import math
import re
import sys
from pathlib import Path

from check_theme import DEFAULT_SPEC, check_contract, read_contract


ROOT = Path(__file__).resolve().parents[2]
ROLE = re.compile(r"[a-z][a-z0-9_]*")
SECTIONS = ("space", "radius", "stroke", "icon", "component_size", "breakpoints", "layout_measure")
# Blank comments and strings, retaining offsets so diagnostics point at the original Rust.
TRIVIA = re.compile(
    r'//[^\n]*|/\*[\s\S]*?\*/|(?:b|c)?r(?P<hash>\#*)"(?s:.*?")(?P=hash)'
    r'|"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\\n])\''
)
PROPERTY = (
    r"gap(?:_[xy])?|[pm][trblxy]?|(?:header_|body_)?padding|margin|body_bottom|inset"
    r"|text_size|font_size|line_height|rounded(?:_\w+)?|corner_radius|icon_size"
    r"|(?:min_|max_|fill_)?(?:[wh]|height|width)|size"
)
CALL = re.compile(
    rf"\.(?P<prop>{PROPERTY})\s*\(\s*"
    r"|\b(?P<glyph>sized_icon|action_glyph|control_glyph|scaled_icon)\s*\([^,()]*,\s*"
    r"|\b(?P<curve>Curve::Uniform)\s*\(\s*"
)
NUMBER = r"-?\d[\d_]*(?:\.\d*)?(?:f32|f64)?"
SECOND_PADDING = re.compile(r"\.(?:header_)?padding\([^,;{}]*,\s*")
CHOICE = re.compile(
    r"(?:ui_length\s*\(\s*)?if\b[^{};]*\{\s*(?P<first>[^{};]*)\}"
    r"\s*else\s*\{\s*(?P<second>[^{};]*)\}"
)
LITERAL = re.compile(
    r"(?:ui_length\s*\(\s*)?(?:gpui_kit::)?(?:px|rems|units)\s*\(\s*"
    rf"(?:{NUMBER}\s*(?:\)|\*\s*[\w.]+\s*\))"
    rf"|if\b[^{{;]*\{{\s*{NUMBER}\s*\}}"
    rf"|if\b[^{{;]*\{{[^{{}};]*\}}\s*else\s*\{{\s*{NUMBER}\s*\}})"
)
SHORTHAND = re.compile(
    r"\.(?:(?:[pm][trblxy]?|gap(?:_[xy])?|[wh]|size)_[1-9]\d*"
    r"|text_(?:xs|sm|base|lg|xl|[2-9]xl)|rounded_(?:sm|md|lg|xl|[2-9]xl))\s*\("
)
LOCAL = re.compile(
    r"\bconst\s+(?:\w+_)?(?:GAP|GUTTER|PAD|PADDING|INSET|RADIUS|FONT_SIZE|TEXT_SIZE|"
    rf"LINE_HEIGHT|WIDTH|HEIGHT|ICON_SIZE)\s*:\s*(?:f32|Pixels)\s*=\s*(?:px\()?{NUMBER}\)?\s*;"
)


def positive(value):
    return type(value) is int and value > 0


def check_geometry(spec):
    for section in SECTIONS:
        values = spec[section]
        if not isinstance(values, dict) or not values:
            raise ValueError(f"missing geometry table {section}")
        for name, value in values.items():
            zero = (section, name) in {("space", "s0"), ("radius", "none")}
            valid = type(value) is int and value == 0 if zero else positive(value)
            if section == "component_size" and type(value) is float:
                valid = math.isfinite(value) and value > 0
            if not ROLE.fullmatch(name) or not valid:
                raise ValueError(f"invalid {section}.{name}")

    for name, value in spec["space"].items():
        if re.fullmatch(r"s\d+", name):
            expected = int(name[1:]) * 4
        else:
            expected = {"micro": 2, "tight": 6, "compact": 10}.get(name)
        if value != expected:
            raise ValueError(f"space.{name} is not on the spacing scale")
    for name in ("s0", "s1", "s2", "s3", "s4", "s5", "s6", "s8", "s12"):
        if name not in spec["space"]:
            raise ValueError(f"missing space.{name}")

    def ordered(table, keys):
        values = [spec[table][key] for key in keys]
        if any(a >= b for a, b in zip(values, values[1:])):
            raise ValueError(f"{table} must increase in this order: {', '.join(keys)}")

    ordered("radius", ["none", "chip", "control", "panel", "floating"])
    ordered("breakpoints", ["filter_one_column", "filter_two_columns", "resource_inner"])
    ordered("breakpoints", ["short_height", "compact_height"])
    ordered("breakpoints", ["detail_width", "compact_width"])
    ordered("breakpoints", ["compact_width", "settings_columns"])
    ordered("breakpoints", ["library_scene", "scene_width"])
    ordered("layout_measure", ["detail_side_min", "detail_side_max", "detail_panel_preferred"])
    ordered("layout_measure", ["detail_side_max", "detail_column_min", "detail_column_max"])
    ordered("layout_measure", ["island_compact_min", "island_min"])
    ordered("component_size", ["sidebar_rail", "sidebar"])

    if "android" in spec or "main_padding" in spec["desktop"]:
        raise ValueError("define layout metrics in layout.compact or layout.regular")
    for name in ("compact", "regular"):
        size = spec["layout"][name]["main_padding"]
        if size not in spec["space"]:
            raise ValueError(f"unknown layout.{name}.main_padding")
    phone = spec["layout"]["compact"]["phone_viewport"]
    initial = spec["desktop"]["initial_client_area"]
    for viewport in (phone, initial):
        if not isinstance(viewport, list) or len(viewport) != 2 or not all(map(positive, viewport)):
            raise ValueError("expected a positive window width and height")
    if any(minimum > size for minimum, size in zip(phone, initial)):
        raise ValueError("phone viewport exceeds initial window size")

    typography = spec["typography"]
    for name, style in typography.items():
        if name == "inline_center":
            continue
        size, line = style["metrics"]
        weight = style["weight"]
        if not (ROLE.fullmatch(name) and positive(size) and positive(line) and size <= line):
            raise ValueError(f"invalid typography.{name} metrics")
        if not positive(weight) or not 100 <= weight <= 900 or style["family"] not in ("ui", "mono"):
            raise ValueError(f"invalid typography.{name} face")
    for name in ("body", "label", "caption", "action", "h1", "h2", "h3"):
        if name not in typography:
            raise ValueError(f"missing typography.{name}")

    controls = spec["controls"]
    heights = controls["height"]
    if any(not positive(heights[key]) for key in ("small", "medium", "large", "list_row")):
        raise ValueError("invalid controls.height")
    if not controls["min_target"] <= heights["small"] < heights["medium"] < heights["large"]:
        raise ValueError("inconsistent controls.height")
    if not positive(controls["touch_min_target"]) or controls["touch_min_target"] < 48:
        raise ValueError("touch targets must be at least 48 logical pixels")
    if "touch_hit" in spec["component_size"]:
        raise ValueError("use controls.touch_min_target for touch hit areas")
    home = spec["layout"]["home"]
    if not positive(home["recent_tile_limit"]):
        raise ValueError("recent history limit must be positive")
    if "recent_compact_columns" in home or "recent_touch_columns" in home:
        raise ValueError("the recent row computes its columns from the available width")
    ordered("component_size", ["recent_compact_art_height", "recent_compact_height"])
    tile_min = home["recent_tile_min_height"]
    if not positive(tile_min) or not (
        controls["touch_min_target"] <= tile_min <= spec["component_size"]["recent_compact_height"]
    ):
        raise ValueError("recent tile minimum must fit the touch target and compact card")
    ordered("component_size", [
        "recent_art_height", "recent_trio_height", "recent_wide_height", "recent_height",
    ])

    install = spec["layout"]["install"]
    breaks = spec["breakpoints"]
    if not breaks["install_min_body"] < breaks["install_short"]:
        raise ValueError("installation controls must fit inside the short layout")
    if install["max_width"] < breaks["install_split"]:
        raise ValueError("installation split view cannot fit")
    if install["task_row_height"] < heights["medium"]:
        raise ValueError("installation step shorter than compact row")
    if "desktop_height" in controls or "android_height" in controls:
        raise ValueError("use controls.height across platforms")
    components = spec["components"]
    # Short groups clamp to half the measured height in Curve::trace.
    radius = spec["radius"]
    if not radius["panel"] <= radius["group_outer"] <= radius["dialog"]:
        raise ValueError("group radius must stay between panel and dialog")
    if 2 * radius["group_outer"] > spec["component_size"]["settings_row_supporting"]:
        raise ValueError("group corners must fit a supporting row")
    ordered("component_size", ["settings_row", "settings_row_supporting"])
    if spec["component_size"]["settings_row"] < controls["touch_min_target"]:
        raise ValueError("a grouped row must contain its touch target")

    switch = components["switch"]
    if not (
        0 < switch["thumb_off_size"] <= switch["thumb_size"] < switch["thumb_pressed_size"]
        <= switch["track_height"] - 2 * switch["outline_width"]
        < switch["track_height"] < switch["track_width"]
    ):
        raise ValueError("all switch thumb states must fit inside the outline")
    checkbox = components["checkbox"]
    if not (0 < 2 * max(checkbox["radius"], checkbox["stroke"]) < checkbox["size"]
            and min(checkbox["radius"], checkbox["stroke"]) > 0):
        raise ValueError("checkbox corners and stroke must fit the box")

    pager = components["page_control"]
    sizes = spec["component_size"]
    if not (
        positive(pager["visible_dots"])
        and 0 < pager["edge_scale"] < 1
        and 0 < pager["inactive_alpha"] < 1
        and 0 < pager["track_light_alpha"] <= pager["track_dark_alpha"] < 1
        and sizes["page_dot"] < sizes["page_active"]
        and sizes["page_active"] + sizes["page_dot"] < 2 * sizes["page_pitch"]
        and sizes["page_track"] >= sizes["page_active"]
        and 1 < pager["scrub_scale"] <= sizes["library_pager"] / sizes["page_track"]
    ):
        raise ValueError("page control dots and the enlarged track must fit their slots")

    sweep = components["linear_track"]["sweep_fraction"]
    if not isinstance(sweep, float) or not 0 < sweep < 1:
        raise ValueError("the progress sweep must leave room to move")

    wave = components["wave"]
    if not (
        all(positive(wave[k]) for k in ("stroke", "amplitude", "wavelength", "gap"))
        and wave["wavelength"] > 2 * wave["stroke"]
    ):
        raise ValueError("the wave needs positive lengths and a full stroke at each end")
    motion = spec["motion"]
    if any(not positive(motion[key]) for key in (
        "settle_ms", "fade_in_ms", "fade_out_ms", "wave_ms", "morph_ms", "morph_rotation_ms",
        "loading_spinner_ms", "skeleton_pulse_ms", "progress_sweep_ms",
        "page_scrub_hold_ms", "haptic_tick_gap_ms",
    )):
        raise ValueError("animation durations must be positive")
    for preset in (
        "page", "present", "pop", "control", "press_down", "press_release", "settle", "bounce"
    ):
        pair = motion.get("spring", {}).get(preset)
        if not (
            isinstance(pair, list) and len(pair) == 2
            and all(type(v) is float and math.isfinite(v) and v > 0 for v in pair)
            and pair[1] <= 1
        ):
            raise ValueError(f"invalid spring response or damping for {preset}")

    slider = components["slider"]
    if not (
        0 < components["linear_track"]["height"] < slider["track_height"]
        < slider["handle_height"] <= heights.get(slider["hit_height"], 0)
        and 0 < slider["handle_pressed_width"] <= slider["handle_width"] < slider["handle_height"]
        and 0 < slider["stop_size"] <= slider["track_height"]
        and 0 < 2 * slider["track_inside_radius"] <= slider["track_height"]
        and slider["handle_gap"] > 0
    ):
        raise ValueError("the slider handle must fit the hit area and clear both tracks")
    if not 0 < spec["layout"]["alert_width"] <= spec["layout"]["dialog_width"]:
        raise ValueError("a short confirmation must fit inside a regular dialog")
    if not (
        components["field"]["single_line_height"]
        == components["button"]["default_size"]
        == spec["layout"]["resource_toolbar"]["control_height"]
        == "medium"
    ):
        raise ValueError("buttons, search fields and filters must share the standard height")
    for item in ("field", "icon_button", "linear_track", "switch"):
        if components[item]["radius"] not in spec["radius"]:
            raise ValueError(f"unknown components.{item}.radius")


def rust_issues(source, *, layout_constants=True):
    """Scan style calls in all branches, including Android-only code on a desktop host."""
    code = TRIVIA.sub(lambda m: " " * len(m[0]), source)
    offsets = {m.start() for m in SHORTHAND.finditer(code)}
    if layout_constants:
        offsets.update(m.start() for m in LOCAL.finditer(code))
    for pattern in (CALL, SECOND_PADDING):
        for call in pattern.finditer(code):
            choice = CHOICE.match(code, call.end())
            if LITERAL.match(code, call.end()) or (
                choice and any(LITERAL.match(branch) for branch in choice.groups())
            ):
                offsets.add(call.start())
    for pos in sorted(offsets):
        line = source.count("\n", 0, pos) + 1
        excerpt = source[pos:].split("\n", 1)[0][:72]
        yield line, excerpt


# Page code may compose controls. Keep existing special artwork and platform adapters
# scoped to their current files and functions, so they cannot exempt unrelated pages.
BOUNDARIES = Path(__file__).with_name("component_exceptions.txt")
FUNCTION = re.compile(r"\bfn\s+(\w+)\s*(?:<|\()")
DRAW = re.compile(r"\bButton\s*::\s*animated\s*\(")
COLOR = re.compile(r"\b(?:rgb|rgba|hsla|hsl)\s*\(\s*(?:0x[0-9a-fA-F_]+|[\d.]+\s*[,)]|if\b)")
BINDING = re.compile(
    r"\blet\s+(\w+)\s*(?::\s*(?:Pixels|f32))?\s*=\s*"
    rf"(?:(?:px|units|rems)\s*\(\s*{NUMBER}\s*\)|{NUMBER})\s*;"
)
USE_KIT = re.compile(r"\bgpui_kit\s*::\s*\{([^;]*)\}\s*;")


def kit_path(code, start, prefix):
    """Include the imported members so an existing slider cannot exempt a new button."""
    path = re.compile(r"(?:\s*::\s*(?:\w+|\*))*").match(code, start)
    suffix = re.sub(r"\s+", "", path[0])
    group = re.compile(r"\s*::\s*\{").match(code, path.end())
    if group:
        depth = 1
        for end in range(group.end(), len(code)):
            if code[end] == "{":
                depth += 1
            elif code[end] == "}":
                depth -= 1
                if not depth:
                    members = re.sub(r"\s+as\s+\w+", "", code[group.end():end])
                    members = re.sub(r"\s+", "", members).rstrip(",")
                    suffix += "::{" + members + "}"
                    break
    return prefix + suffix


def component_uses(source, forbidden):
    """Yield line and exception key. Ignore examples in comments and string literals."""
    code = TRIVIA.sub(lambda m: " " * len(m[0]), source)
    scopes = list(FUNCTION.finditer(code))

    def record(pos, kind):
        scope = next((m[1] for m in reversed(scopes) if m.start() < pos), "module")
        return source.count("\n", 0, pos) + 1, f"{kind} {scope}"

    aliases = re.findall(r"\bButton\s+as\s+(\w+)", code)
    draw = DRAW
    if aliases:
        names = "|".join(["Button", *aliases])
        draw = re.compile(rf"\b(?:{names})\s*::\s*animated\s*\(")
    for kind, pattern in (("animated", draw), ("color", COLOR)):
        for match in pattern.finditer(code):
            yield record(match.start(), kind)

    for path in forbidden:
        module, name = path.split("::")
        token = rf"\b{re.escape(name)}\b"
        direct = rf"\b{re.escape(module)}\s*::\s*{token}"
        for match in re.finditer(direct, code):
            line = source.count("\n", 0, match.start()) + 1
            yield line, kit_path(code, match.end(), path)
        for group in USE_KIT.finditer(code):
            for match in re.finditer(rf"(?:^|,)\s*({token})", group[1]):
                pos = group.start(1) + match.start(1)
                line = source.count("\n", 0, pos) + 1
                yield line, kit_path(code, group.start(1) + match.end(1), path)

    # Only follow a direct literal binding within the same function. Geometry derived
    # from measurements, proportions or text width stays dynamic.
    for match in BINDING.finditer(code):
        end = next((m.start() for m in scopes if m.start() > match.end()), len(code))
        name = re.escape(match[1])
        use = rf"\.(?:{PROPERTY})\s*\(\s*(?:(?:px|units|rems)\s*\(\s*)?{name}\s*\)"
        for call in re.compile(use).finditer(code, match.end(), end):
            yield record(call.start(), "local-size")


def component_issues(path, source, forbidden, exceptions):
    existing = Counter(exceptions)
    for line, key in component_uses(source, forbidden):
        entry = f"{path} {key}"
        if existing[entry]:
            existing[entry] -= 1
        else:
            yield line, key
    for key in existing:
        if existing[key]:
            yield 1, f"remove obsolete exception {key}"


def page_source(path):
    return path.parts[:2] not in {("crates", "design"), ("crates", "ui-widgets")}


def recent_shelf_issues(path, source):
    """Recent games use one card rail at every breakpoint, including tablet widths."""
    shelf = Path("ui/src/desktop/home/shelf")
    if path == Path("ui/src/desktop/home.rs"):
        pattern = r"\bsync_tablet\b"
    elif path == shelf.with_suffix(".rs") or path.is_relative_to(shelf):
        pattern = r"\b(?:uniform_list|TableRow|view_switch|sync_tablet)\b"
    elif path.is_relative_to("crates/ui-widgets/src/list"):
        pattern = r"\b(?:struct\s+TableRow|fn\s+view_switch)\b"
    else:
        return

    code = TRIVIA.sub(lambda match: " " * len(match[0]), source)
    for match in re.finditer(pattern, code):
        line = source.count("\n", 0, match.start()) + 1
        yield line, f"use the recent card rail instead of the old table ({match[0]})"


def rust_files(root):
    for directory in (
        root / "ui/src",
        root / "ui/examples",
        root / "crates/design/src",
        *root.glob("crates/ui-*/src"),
    ):
        yield from sorted(directory.rglob("*.rs"))


def main():
    try:
        spec = read_contract(DEFAULT_SPEC)
        check_geometry(spec)
        if not check_contract(spec):
            return 1
    except (KeyError, TypeError, ValueError) as error:
        print(f"{DEFAULT_SPEC.name}: {error}", file=sys.stderr)
        return 1

    errors = 0
    files = sorted(rust_files(ROOT))
    forbidden = spec["rules"]["launcher_ui_forbidden_style_imports"]
    exceptions = {}
    for entry in BOUNDARIES.read_text(encoding="utf-8").splitlines():
        if entry and not entry.startswith("#"):
            exceptions.setdefault(entry.split()[0], []).append(entry)
    for path in files:
        # World-space measurements describe scenery; GPUI expressions are still checked there.
        terrain = path.is_relative_to(ROOT / "crates/ui-home/src/terrain")
        source = path.read_text(encoding="utf-8")
        for line, text in rust_issues(source, layout_constants=not terrain):
            print(f"{path.relative_to(ROOT)}:{line}: use a design token for {text}", file=sys.stderr)
            errors += 1
        relative = path.relative_to(ROOT)
        for line, message in recent_shelf_issues(relative, source):
            print(f"{relative}:{line}: {message}", file=sys.stderr)
            errors += 1
        if page_source(relative):
            allowed = exceptions.pop(relative.as_posix(), [])
            for line, key in component_issues(relative.as_posix(), source, forbidden, allowed):
                print(f"{relative}:{line}: shared component boundary: {key}", file=sys.stderr)
                errors += 1
    for path in exceptions:
        print(f"remove obsolete component exceptions for {path}", file=sys.stderr)
        errors += 1
    print(f"Design tokens: {len(files)} Rust files, {errors} inline style violations")
    return int(errors != 0)


if __name__ == "__main__":
    sys.exit(main())

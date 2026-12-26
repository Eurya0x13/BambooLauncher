"""Verify the shared Bamboo design contract and reject inline GPUI styling literals."""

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
    ordered("breakpoints", ["library_pair", "library_scene", "scene_width"])
    ordered("layout_measure", ["detail_panel_min", "detail_panel_preferred", "detail_panel_max"])
    ordered("layout_measure", ["card_min_height", "card_height"])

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
    if not controls["desktop_min_target"] <= heights["small"] < heights["medium"] < heights["large"]:
        raise ValueError("inconsistent controls.height")
    if controls["android_min_target_dp"] < 48:
        raise ValueError("Android minimum target must be at least 48 dp")
    home = spec["layout"]["home"]
    slots = home["recent_touch_columns"]
    limit = home["recent_tile_limit"]
    if not positive(slots) or not positive(limit) or slots > limit:
        raise ValueError("touch columns must fit within the history limit")
    ordered("component_size", ["recent_touch_art_height", "recent_touch_height"])
    ordered("component_size", [
        "recent_art_height", "recent_trio_height", "recent_wide_height", "recent_height",
    ])

    install = spec["layout"]["install"]
    breaks = spec["breakpoints"]
    if not breaks["install_min_body"] < breaks["install_short"]:
        raise ValueError("installation controls must fit inside the short layout")
    if install["desktop_max_width"] < breaks["install_split"]:
        raise ValueError("installation split view cannot fit")
    if install["task_row_height"] < heights["medium"]:
        raise ValueError("installation step shorter than compact row")
    if "desktop_height" in controls or "android_height" in controls:
        raise ValueError("use controls.height across platforms")
    components = spec["components"]
    if not (
        components["field"]["desktop_single_line_height"]
        == components["button"]["default_size"]
        == spec["layout"]["resource_toolbar"]["control_height"]
        == "medium"
    ):
        raise ValueError("buttons, search fields and filters must share the standard height")
    for item in ("field", "icon_button", "linear_track", "switch"):
        if components[item]["radius"] not in spec["radius"]:
            raise ValueError(f"unknown components.{item}.radius")
    for name, size in spec["android"]["padding"].items():
        if size not in spec["space"]:
            raise ValueError(f"unknown android.padding.{name}")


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


def rust_files(root):
    for directory in (root / "ui/src", root / "crates/design/src", *root.glob("crates/ui-*/src")):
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
    for path in files:
        # World-space measurements describe scenery; GPUI expressions are still checked there.
        terrain = path.is_relative_to(ROOT / "crates/ui-home/src/terrain")
        source = path.read_text(encoding="utf-8")
        for line, text in rust_issues(source, layout_constants=not terrain):
            print(f"{path.relative_to(ROOT)}:{line}: use a design token for {text}", file=sys.stderr)
            errors += 1
    print(f"Design tokens: {len(files)} Rust files, {errors} inline style violations")
    return int(errors != 0)


if __name__ == "__main__":
    sys.exit(main())

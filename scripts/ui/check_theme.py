"""Check the design token palettes and declared contrast pairs."""

import argparse
import re
import sys
import tomllib
from pathlib import Path


DEFAULT_SPEC = Path(__file__).resolve().parents[2] / "ui/assets/design/tokens.toml"


def read_contract(path):
    with path.open("rb") as tokens:
        return tomllib.load(tokens)


def srgb_to_linear(channel):
    if channel <= 0.04045:
        return channel / 12.92
    return ((channel + 0.055) / 1.055) ** 2.4


def luminance(color):
    if len(color) != 7:
        raise ValueError(f"contrast pairs require opaque colors, got {color}")

    red, green, blue = (
        srgb_to_linear(int(color[index:index + 2], 16) / 255)
        for index in (1, 3, 5)
    )
    return 0.2126 * red + 0.7152 * green + 0.0722 * blue


def contrast(palette, foreground, background):
    low, high = sorted((luminance(palette[foreground]), luminance(palette[background])))
    return (high + 0.05) / (low + 0.05)


def read_palettes(theme):
    if theme["dark"].keys() != theme["light"].keys():
        raise ValueError("dark and light themes must define the same roles")

    palettes = {name: theme[name] for name in ("dark", "light")}
    alpha_roles = {"scrim", "shadow", "secondary_label", "tertiary_fill"}
    for name, palette in palettes.items():
        for role, color in palette.items():
            digits = 8 if role in alpha_roles else 6
            if not re.fullmatch(rf"#[0-9A-Fa-f]{{{digits}}}", color):
                raise ValueError(f"{name}.{role} must have {digits} hex digits")

    return palettes


def contrast_groups(rules):
    surfaces = rules["active_surfaces"]
    text_pairs = [
        (foreground, background)
        for foreground in rules["text_on_active_surfaces"]
        for background in surfaces
    ]
    text_pairs.extend(
        (pair["fg"], background)
        for pair in rules["text_pairs"]
        for background in pair["bg"]
    )
    non_text_pairs = [
        (foreground, background)
        for foreground in rules["non_text_on_active_surfaces"]
        for background in surfaces
    ]
    non_text_pairs.extend(
        (pair["fg"], background)
        for pair in rules.get("non_text_pairs", [])
        for background in pair["bg"]
    )

    return {
        "text": (rules["text_min"], text_pairs),
        "non-text": (rules["non_text_min"], non_text_pairs),
    }


def wallpaper_surfaces(palette, opacity, backdrop):
    composite = palette.copy()
    for role in ("surface", "surface_selected"):
        channels = bytes.fromhex(palette[role][1:])
        fill = bytes(round(channel * opacity + backdrop * (1 - opacity)) for channel in channels)
        composite[role] = "#" + fill.hex()

    return composite


def check_contract(contract):
    if contract["schema_version"] not in (1, 2):
        raise ValueError("unsupported design contract schema")

    palettes = read_palettes(contract["theme"])
    groups = contrast_groups(contract["contrast"])
    violations = 0

    for name, palette in palettes.items():
        for category, (threshold, pairs) in groups.items():
            if not pairs or not 1 <= threshold <= 21:
                raise ValueError(f"invalid {category} contrast group")

            ratios = [(contrast(palette, fg, bg), fg, bg) for fg, bg in pairs]
            minimum, foreground, background = min(ratios)
            print(f"{name} {category}: {len(pairs)} pairs, "
                  f"lowest {minimum:.3f}:1 ({foreground} on {background})")

            for ratio, foreground, background in ratios:
                if ratio < threshold:
                    violations += 1
                    print(
                        f"{name} {category}: {foreground} on {background} "
                        f"is {ratio:.3f}:1, requires {threshold}:1",
                        file=sys.stderr,
                    )

        if (opacity := contract["theme"].get("wallpaper_control_opacity")) is not None:
            if not 0 <= opacity <= 1:
                raise ValueError("wallpaper_control_opacity must be between 0 and 1")

            checks = (
                ("text", "surface", "text_min"),
                ("text_muted", "surface", "text_min"),
                ("on_selected", "surface_selected", "text_min"),
                ("border_control", "surface", "non_text_min"),
            )

            for backdrop in (0, 255):
                composite = wallpaper_surfaces(palette, opacity, backdrop)
                for fg, bg, threshold in checks:
                    ratio = contrast(composite, fg, bg)
                    if ratio < contract["contrast"][threshold]:
                        violations += 1
                        print(
                            f"{name} wallpaper {backdrop}: {fg} on {bg} is {ratio:.3f}:1",
                            file=sys.stderr,
                        )

    return violations == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("spec", type=Path, nargs="?", default=DEFAULT_SPEC)
    args = parser.parse_args()
    try:
        return 0 if check_contract(read_contract(args.spec)) else 1
    except (KeyError, OSError, TypeError, ValueError) as error:
        print(f"{args.spec}: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())

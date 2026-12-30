"""Extract the wordmark outlines from the launcher's bundled Google Sans fonts."""

import json
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont


FONTS = Path(__file__).resolve().parents[3] / "ui/assets/fonts/google-sans"


def glyphs(weight, letters):
    face = {}
    with TTFont(FONTS / f"GoogleSans-{weight}.ttf") as font:
        glyph_set = font.getGlyphSet()
        cmap = font.getBestCmap()
        for letter in letters:
            name = cmap[ord(letter)]
            pen = SVGPathPen(glyph_set)
            glyph_set[name].draw(pen)
            face[letter] = [font["hmtx"][name][0], pen.getCommands()]

    return face


if __name__ == "__main__":
    outlines = {"SemiBold": glyphs("SemiBold", "ambo"), "Medium": glyphs("Medium", "Launcher")}
    print(json.dumps(outlines))

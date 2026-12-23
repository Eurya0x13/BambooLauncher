// A basalt caldera with an eroded lip and a winding lava run. Keep its cone
// behind the camp, the grazing ledge and the drainage to the west.
bool caldera() {
    return mode == 5 && layout == ALPINE && shape.form % 2;
}
void volcano() {
    const int cx = 72 + site.bank * 4, cy = 110;
    const int peak = 96 + site.variant * 2;
    for (int i = 10; i < 33; i++)
        for (int j = 21; j < 35; j++) {
            int x = 4 * i, y = 4 * j;
            int dx = x + 2 - cx, dy = y + 2 - cy;
            float d = hypot(dx, dy);
            if (passage(x + 2, y + 2, 4) || d >= 36 || gap[i][j] < 0 || site.pasture(x + 2, y + 2))
                continue;
            int level = peak - int(max(d - 13, 0.f) * 1.84f) + rr(5) - 2;
            int original = hmap[i][j];
            if (d > 24 && level < original)
                continue;
            if (d < 11)
                level = peak - 6;
            const int base = min(level - 4, max(16, original - 6));
            current = ROCK;
            box(x, y, base, 4, 4, H - base, 0);
            for (int k = base; k < level; k += 4) {
                int belt = k / 4 % 3;
                int c = belt == 1 ? 0x534652 : 0x433f51;
                box(x, y, k, 4, 4, min(4, level - k), tint(c, .88f + rn() * .35f));
            }
            current = ROCK;
            box(x, y, level - 3, 4, 4, 3, tint(0x332f3c, .96f + rn() * .39f));
            if (d < 11) {
                current = GLOW;
                box(x, y, level - 2, 4, 4, 2, rr(3) ? 0xff6620 : 0xffad2d);
                box(x, y + 2, level - 1, 2, 2, 1, rr(3) ? 0xff9223 : 0xd84211);
            } else if (rr(6) == 0) {
                current = GLOW;
                box(x + 2, y + 1, level - 1, 1, 2, 1, 0xff6021);
            }
            hmap[i][j] = level;
        }
    // March from the rim one cell at a time. Wet cells and ledges are hard barriers.
    // Commit each excavated height so later details and shadows follow the new surface.
    int last = peak - 6;
    int i = cx / 4 + 1, j = cy / 4 - 1;
    for (int k = 0; k < 11; k++) {
        const bool east = k % 3 != 1;
        if (east)
            i++;
        else
            j--;
        if (gap[i][j] < 0 || hmap[i][j] < 28)
            break;
        const int x = i * 4, y = j * 4;
        if (passage(x + 2, y + 2, 4) || site.pasture(x + 2, y + 2))
            break;
        int top = min(last, hmap[i][j] - 1);
        current = ROCK;
        box(x, y, top, 4, 4, H - top, 0);
        current = GLOW;
        box(x, y, top - 1, 4, 4, 2, 0xeb4816);
        box(x, y + (east ? 0 : 3), top, east ? 1 : 4, east ? 4 : 1, last - top + 1, 0xf9781d);
        box(x + 1, y + 1, top, 2, 2, 1, 0xffb02b);
        hmap[i][j] = top + 1;
        last = top;
    }
}

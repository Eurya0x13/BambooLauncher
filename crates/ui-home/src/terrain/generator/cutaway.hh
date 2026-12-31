// Coordinates are local to the rim until the entire field is reflected.
struct Cavern {
    static constexpr int floor = 6;
    static constexpr int cover = 8;
    static constexpr int minRoof = floor + cover + 14;

    int start, width, height, depth;
    bool east;
    struct Light {
        int x, y, z, tone;
    } lights[2];

    int x(int u, int d) const {
        return east ? S - 1 - d : start + u;
    }

    int y(int u, int d) const {
        return east ? start + u : d;
    }

    // The falling-diagonal reflection swaps both camera-facing rims.
    void reflect() {
        start = S - start - width;
        east = !east;
        for (auto &l : lights) {
            if (!l.tone)
                continue;
            int old = l.x;
            l.x = S - l.y;
            l.y = S - old;
        }
    }

    bool contains(int i, int j, int z) const {
        int u = (east ? j : i) - start;
        int d = east ? S - 1 - i : j;
        return width && u >= 0 && u < width && d >= 0 && d < depth && z >= 5 && z < height + floor;
    }

    // Collapse each strip to its lowest contiguous rock ceiling once. The
    // six-cell water halo includes waterfalls even above the proposed arch.
    int search(unsigned seed) {
        int roof[S], wet[S];
        for (int u = 0; u < S; u++) {
            roof[u] = 28 + cover;
            wet[u] = H;
            for (int d = 0; d < 26; d++) {
                int i = x(u, d);
                int j = y(u, d);
                if (d <= depth) {
                    int top = gap[i / 4][j / 4] < 0 ? 0 : hmap[i / 4][j / 4];
                    roof[u] = min(roof[u], top);
                    for (int z = 0; z < roof[u]; z++) {
                        if (!work->a[z][j][i] || work->kinds[z][j][i] == WATER)
                            roof[u] = z;
                    }
                }
                for (int z = 0; z < H; z++) {
                    if (work->kinds[z][j][i] == WATER && work->a[z][j][i]) {
                        wet[u] = d;
                        break;
                    }
                }
                if (wet[u] == d)
                    break;
            }
        }

        int best = 0;
        for (int left = 8; left <= S - 40; left += 4) {
            int cap = 28 + cover;
            int water = H;
            for (int u = left - 6; u < left; u++)
                water = min(water, wet[u]);
            for (int w = 0; w <= 48 && left + w + 6 <= S; w++) {
                cap = min(cap, roof[left + w - 1]);
                water = min(water, wet[left + w]);
                if (cap < minRoof || water < depth + 6)
                    break;
                if (w < 32 || w % 4)
                    continue;
                int back = wet[left + w];
                for (int j = 1; j < 6; j++)
                    back = min(back, wet[left + w + j]);
                int h = (min(cap, roof[left + w]) - floor - cover) & ~1;
                if (h < 14 || back < depth + 6)
                    continue;

                int score = h * 10 + w + int((seed ^ (left * 73u)) % 9);
                if (score > best) {
                    best = score;
                    start = left;
                    width = w;
                    height = mode == 1 || mode == 3 ? h : min(h, mode == 2 ? 14 : 16);
                }
            }
        }
        return best;
    }

    void boxAt(int u, int d, int z, int w, int b, int h, int color, int kind) const {
        for (int v = u; v < u + w; v++) {
            for (int k = d; k < d + b; k++) {
                for (int l = z; l < z + h; l++) {
                    work->a[l][y(v, k)][x(v, k)] = color;
                    work->kinds[l][y(v, k)][x(v, k)] = kind;
                }
            }
        }
    }

    Light source(int u, int d, int z, int tone = 1) const {
        return {x(u, d) + (east ? 0 : 1), y(u, d) + 1, z, tone};
    }

    // Only whole cliff tiles meet the opening. The low shelf on the left
    // shelters the lantern, leaving the higher vault for the crystal group.
    int lintel(int u) const {
        int edge = min(u, width - 1 - u);
        int top = floor + height;
        if (mode != 1 && mode != 3)
            return top - (edge < 4 ? 4 : edge < 8 ? 2 : 0);

        int peak = (width * 5 / 8) & ~3;
        int tile = u & ~3;
        if (tile < peak)
            return max(tile == 0 ? 16 : 20, top - 2 * ((peak - tile) / 4));
        return max(14, top - 4 * ((tile - peak) / 4));
    }

    void carve(unsigned seed) const {
        int w = width;
        int h = height;
        for (int u = 0; u < w; u += 2) {
            for (int d = 0; d < depth; d += 2) {
                int step = u < 12 || u >= w - 4 || d >= depth - 4 ? 8 : floor;
                int top = lintel(u);
                if (d >= 10) {
                    unsigned noise = seed ^ (u * 374761393u) ^ (d * 668265263u);
                    noise = (noise ^ (noise >> 13)) * 1274126177u;
                    top -= (d - 8) + 2 * int(noise >> 31);
                }
                if (top <= step)
                    continue;

                int pillar = (w / 3) & ~3;
                bool spine = w >= 36 && d >= 8 && d < 12;
                if (spine && u >= pillar && u < pillar + 4)
                    continue;
                if (spine && u == pillar - 2) {
                    step += 2;
                    top -= 2;
                }
                if (top > step)
                    boxAt(u, d, step, 2, 2, top - step, 0, ROCK);
            }
        }

        // Recolor solid neighbors only. Never paint over the outer cliff.
        for (int u = 0; u < w; u++) {
            for (int d = 1; d < depth; d++) {
                for (int z = 5; z < h + floor; z++) {
                    int i = x(u, d);
                    int j = y(u, d);
                    if (!work->a[z][j][i])
                        continue;
                    int strata = z / 4;
                    int rock = strata % 3 == 1 ? 0x655955 : 0x626471;
                    if (mode == 2)
                        rock = strata % 2 ? 0xb05b3d : 0x823c31;
                    if (mode == 1)
                        rock = strata % 2 ? 0x668ba7 : 0x859bb5;
                    int k = (u / 4 * 7 + d / 4 * 13 + strata * 3 + seed) % 5;
                    work->a[z][j][i] = tint(rock, .86f + .04f * k);
                    work->kinds[z][j][i] = ROCK;
                }
            }
        }
    }

    void roots() const {
        for (int u : {4, width / 2, width - 8}) {
            int d = u == 4 ? 8 : 6;
            int top = lintel(u);
            int z = top - (u == 4 ? 3 : 5);
            boxAt(u, d, z, 2, 2, top - z, 0x633927, LOG);
            boxAt(u + 1, d, z - 1, 2, 2, 2, 0x70452d, LOG);
            boxAt(u + 1, d, z - 2, 1, 1, 1, 0xff95bf, PROP);
        }
    }

    // Replace rock at the first exposed wall, never attach cubes to its face.
    void minerals(bool gold) const {
        for (int u = 4; u < width - 3; u += 6) {
            int z = 10 + (u / 6 % 3) * 2;
            int d = 1;
            while (d < depth && !work->a[z][y(u, d)][x(u, d)])
                d++;
            if (d == depth)
                continue;

            bool amber = u % 12 == 4;
            int color = amber ? 0xbe8440 : gold ? 0xa3452c : 0x377668;
            for (int k = 0; k < 4; k++) {
                int v = u + k / 2;
                int l = z + k % 2;
                int i = x(v, d);
                int j = y(v, d);
                if (work->a[l][j][i] && work->kinds[l][j][i] == ROCK)
                    work->a[l][j][i] = tint(color, k == 1 ? 1.26f : .84f);
            }
        }
    }

    void lantern(int u, int d, int z, int index) {
        boxAt(u, d, z, 2, 2, 1, 0x3e3833, METAL);
        boxAt(u, d, z + 1, 2, 2, 2, 0xffb243, LAMP);
        boxAt(u, d, z + 3, 2, 2, 1, 0x423938, METAL);
        lights[index] = source(u, d, z + 2);
    }

    void hanging(int u, int d, int beam, int index) {
        boxAt(u, d, beam - 1, 1, 1, 1, 0x403530, METAL);
        lantern(u, d, beam - 5, index);
    }

    void mine() {
        minerals(false);
        int left = width / 2 - 2;
        int right = width - 8;
        int beam = floor + height - 2;
        for (int d : {0, 7}) {
            for (int u : {left, right}) {
                boxAt(u, d, floor, 2, 2, beam - floor, 0x965533, LOG);
                boxAt(u, d, beam - 2, 2, 2, 1, 0x525160, METAL);
            }
            boxAt(left, d, beam, right - left + 2, 2, 2, 0xb77a48, TIMBER);
        }

        // Keep the side light clear of the post and the high shelf.
        boxAt(7, 2, 8, 4, 3, 1, 0x655752, ROCK);
        lantern(8, 2, 9, 1);
        int cart = (left + right - 2) / 2;
        hanging(cart + 1, 0, beam, 0);

        for (int d : {3, 6}) {
            boxAt(left + 2, d, floor, right - left - 2, 1, 1, 0x766a5c, METAL);
            for (int u : {cart, cart + 3})
                boxAt(u, d, floor + 1, 1, 1, 1, 0x39343a, METAL);
        }
        boxAt(cart - 1, 3, floor + 2, 6, 4, 2, 0x72737b, METAL);
        boxAt(cart - 1, 3, floor + 4, 6, 4, 1, 0xaaa196, METAL);
        boxAt(cart, 4, floor + 5, 4, 2, 1, 0x423c40, ROCK);

        for (int u : {2, 6, width - 4}) {
            int top = lintel(u);
            boxAt(u, 6, top - 3, 2, 2, 3, 0x623c2a, LOG);
        }
    }

    void grotto(bool ice) {
        int mid = width / 2;
        int shore = ice ? 0xbdd8e6 : 0x73904d;
        int water = ice ? 0x2487cb : 0x399f92;
        // The pool occupies z=6,7. Its floor sits above five untouched strata.
        boxAt(mid, 1, 5, 10, 7, 3, shore, ROCK);
        boxAt(mid + 1, 3, 6, 8, 3, 2, water, WATER);
        boxAt(mid + 3, 2, 6, 4, 1, 2, water, WATER);
        if (!ice) {
            boxAt(mid + 3, 3, 6, 2, 2, 3, shore, ROCK);
            boxAt(mid + 6, 4, 6, 2, 2, 3, shore, ROCK);
        }

        int core = ice ? 0x348ed9 : 0x8051d2;
        int tip = ice ? 0x86faff : 0xf5a4ff;
        const int clusters[][3] = {
            {-3, 2, 10}, {-2, 5, 12}, {0, 8, 11}, {3, 6, 14}, {6, 8, 13}, {8, 8, 10}
        };
        for (auto &cluster : clusters) {
            int u = mid + cluster[0];
            int d = cluster[1];
            int z = min(cluster[2], lintel(u) - 3);
            bool primary = cluster[0] == 3;
            if (primary) {
                boxAt(u - 1, d, floor, 4, 2, 4, core, PROP);
                lights[0] = source(u, d, z, ice ? -1 : -2);
            }
            boxAt(u, d, floor, 2, 2, z - floor, core, PROP);
            boxAt(u, d, z, 2, 2, 1, tip, primary ? GLOW : PROP);
            boxAt(u, d, z + 1, 1, 1, 1, tip, primary ? GLOW : PROP);
        }

        if (ice) {
            const int icefalls[][3] = {
                {4, 5, 2}, {12, 1, 4}, {15, 3, 2}, {mid + 1, 2, 3}, {width - 5, 6, 5}
            };
            for (auto &tip : icefalls) {
                int u = tip[0];
                int d = tip[1];
                int z = lintel(u) - tip[2];
                boxAt(u, d, z, 2, 2, tip[2], 0x74b7db, PROP);
                boxAt(u, d, z - 1, 1, 1, 1, 0xc2e5f2, PROP);
            }
            boxAt(7, 1, 8, 4, 4, 1, 0xaac6de, ROCK);
            lantern(8, 2, 9, 1);
        } else {
            roots();
            boxAt(6, 0, 8, 6, 5, 1, shore, ROCK);
            boxAt(7, 0, 9, 4, 4, 1, 0x898d83, ROCK);
            boxAt(8, 1, 10, 2, 2, 2, 0x777b71, ROCK);
            lantern(8, 1, 12, 1);
            boxAt(7, 0, 15, 4, 4, 1, 0x535866, ROCK);
            boxAt(8, 1, 16, 2, 2, 1, 0x98968c, ROCK);
        }
    }

    void mesa() {
        minerals(true);
        // The low ledge exposes a broken seam flush with its vertical riser.
        for (int u : {2, 4, width - 4}) {
            boxAt(u, 0, 7, 2, 1, 1, 0x98502c, ROCK);
            boxAt(u + 1, 0, 6, 1, 1, 1, 0xc78943, ROCK);
        }

        int mid = width / 2;
        for (int u : {mid, width - 6})
            boxAt(u, 4, floor, 2, 5, 5, 0x613523, LOG);
        boxAt(mid, 4, 11, mid - 4, 5, 1, 0xbf7944, PLANK);
        int ladder = mid + (width >= 40 ? 4 : 2);
        for (int u : {ladder, ladder + 4})
            boxAt(u, 2, floor, 1, 2, 7, 0x9f5532, LOG);
        for (int z = 7; z <= 11; z += 2)
            boxAt(ladder + 1, 2, z, 3, 1, 1, 0xefab60, TIMBER);

        int beam = lintel(mid) - 2;
        boxAt(mid - 2, 0, beam, mid - 4, 2, 2, 0x724330, TIMBER);
        for (int u : {mid - 2, width - 8})
            boxAt(u, 0, floor, 2, 2, beam - floor, 0x764228, LOG);
        hanging(min(mid + 11, width - 11), 0, beam, 1);

        // Recess the coals inside a continuous iron rim.
        boxAt(5, 1, 8, 6, 5, 3, 0x484044, METAL);
        boxAt(6, 2, 10, 4, 3, 1, 0x9f4127, ROCK);
        boxAt(6, 3, 11, 3, 2, 1, 0xd96129, LAMP);
        boxAt(7, 3, 12, 2, 1, 1, 0xffb23e, LAMP);
        lights[0] = source(7, 2, 12);
    }
};

Cavern cave;

void cutaway(unsigned code) {
    Cavern sides[2]{};
    int preferred = ((code >> 27) & 1) ^ plan.mirror;
    int best = 0;
    cave = {};
    for (int side : {preferred, 1 - preferred}) {
        auto &slot = sides[side];
        slot.east = side != 0;
        slot.depth = 14 + 2 * ((code >> 25) & 3);
        int score = slot.search(code);
        if (!score && slot.depth > 14) {
            slot.depth = 14;
            score = slot.search(code);
        }
        if (score > best) {
            cave = slot;
            best = score;
        }
        if (best && side == preferred)
            break;
    }
    if (!best)
        return;

    cave.carve(code);
    if (mode == 1 || mode == 3)
        cave.grotto(mode == 1);
    else if (mode == 2)
        cave.mesa();
    else
        cave.mine();
}

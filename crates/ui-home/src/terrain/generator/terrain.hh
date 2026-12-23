// Work on full height fields before emitting the solid columns. Keep the river
// bed, quay, bridge and foundations rigid. Relax the shoulders on either side.
struct Tile {
    int z, shore;
    float peaks, noise;
};
Tile surface[36][36];

bool fixedShore(int u, int v) {
    if (protectedSite(u, v) || site.channel(u, v))
        return true;
    if (layout == FALLS && abs(u - site.x) <= 28 && abs(v - site.y) <= 11)
        return true;
    if (layout == CAPE && v <= 38 && u >= 26 && u <= 88)
        return true;
    if (layout == LAKE && u < 80 && u >= 44 && v >= 36 && v < 56)
        return true;
    return false;
}
void terraces() {
    for (int j = 0; j < 36; j++)
        for (int i = 0; i < 36; i++) {
            auto [z, shore, p, n] = surface[i][j];
            int u = i * 4 + 2, v = j * 4 + 2;
            if (z && shore >= 0 && !fixedShore(u, v)) {
                // A single spike shouldn't decide the skyline. Respect the drop on a cliff,
                // but bring loose rock towards an adjacent shelf instead of adding scree.
                int sum = 0, weight = 0, hi = 0, lo = H;
                for (int y = max(0, j - 2); y <= min(j + 2, 35); y++)
                    for (int x = max(0, i - 2); x <= min(i + 2, 35); x++) {
                        Tile t = surface[x][y];
                        if (!t.z || t.shore < 0 || (i == x && j == y))
                            continue;
                        int r = abs(x - i) + abs(y - j);
                        if (r == 1) {
                            lo = min(lo, t.z);
                            hi = max(hi, t.z);
                        }
                        int w = r == 1 ? 9 : r == 2 ? 4 : 1;
                        if (abs(t.z - z) > 15)
                            w /= 4;
                        sum += w * t.z;
                        weight += w;
                    }
                if (weight > 0 && hi > 0) {
                    int limit = p > 25 ? 6 : 3;
                    int h = clamp(z, lo - limit, hi + limit);
                    float height = h * .36f + .64f * sum / weight;
                    if (z > 64)
                        height += clamp((z - 64) * .11f, 0.f, 4.f);
                    int step = height >= 48 ? 8 : 4;
                    z = clamp(int((height + step * .5f) / step) * step, 16, 116);
                }
            }
            hmap[i][j] = z;
            gap[i][j] = z ? shore : -99;
        }
}

// Merge the approaches into the contour field. A broad apron lets animals reach
// different levels without cutting a narrow artificial staircase through the hill.
void shelves() {
    for (int i = 0; i < 36; i++)
        for (int j = 0; j < 36; j++) {
            auto [edge, level, guest] = corridor[i][j];
            if (edge > 12)
                continue;
            int x = i * 4 + 2, y = j * 4 + 2;
            if (layout == FALLS && abs(x - site.x) < 22 && abs(y - site.y) <= 10)
                continue;
            if (site.channel(x, y))
                continue;
            if (layout == CAPE && x <= 88 && y <= 38)
                continue;
            if (layout == ALPINE && x >= 80 && x < 116 && y >= 20 && y <= 50)
                continue;
            if (built && abs(x - plan.cabin) < 18 && abs(y - plan.yard + 3) < 20)
                continue;
            int &z = hmap[i][j];
            int &bank = gap[i][j];
            float rim = 1.4f * sin(x * .12f + shape.phase) + 1.1f * cos(y * .17f);
            float apron = layout == ALPINE ? 3.5f : 2.4f;
            if (edge <= max(apron, rim)) {
                z = level;
                bank = level == 15 ? -12 : level == 16 ? 1 : 12;
                surface[i][j].peaks = level > 42 ? 16 : 0;
                continue;
            }
            if (bank < 0 || level == 15 || fixedShore(x, y))
                continue;
            float w = clamp((edge - rim) / 11.f, 0.f, 1.f);
            float slope = w * w * (3 - 2 * w);
            z = max(16, level + 4 * int(slope * (z - level) / 4));
        }
}

// Preserve broad, level footing where a seated animal turns or a herd takes off.
void restAreas() {
    for (int i = 0; i < 36; i++)
        for (int j = 0; j < 36; j++) {
            int x = 4 * i + 2, y = 4 * j + 2;
            int level = 0;
            if (lowerPath.count && layout != FALLS) {
                int r = site.species == PANDA ? 13 : 12;
                int depth = site.species == PANDA ? 12 : 8;
                if (abs(x - site.x) <= r && abs(y - site.y) <= depth)
                    level = site.z;
            }
            if (upperPath.count && abs(x - site.gx) <= 9 && abs(y - site.gy) <= 6)
                level = site.gz;
            if (!level)
                continue;
            hmap[i][j] = level;
            gap[i][j] = level == 16 ? 1 : 12;
        }
}

// Join solitary blocks to the ledge with the longest shared contour. Do this
// after the walking shelves are set so the change stays outside the footpaths.
// Two alternating passes let a thin stair merge without swapping its two ends.
void joinLedges() {
    constexpr int offsets[4][2] = {{-1, 0}, {1, 0}, {0, -1}, {0, 1}};
    for (int pass = 0; pass < 2; pass++) {
        for (int j = 0; j < 36; j++)
            for (int i = (j + pass) & 1; i < 36; i += 2) {
                int u = i * 4 + 2, v = j * 4 + 2;
                int &z = hmap[i][j];
                if (!z || gap[i][j] < 0)
                    continue;
                // The outer lip of a path can trap one block at its old elevation.
                // Level that lip only if most of the surrounding bank agrees.
                bool locked = fixedShore(u, v);
                if (locked && (passage(u, v) || !passage(u, v, 3.5f)))
                    continue;
                int choices[4], n = 0, same = 0;
                for (auto &d : offsets) {
                    int x = i + d[0], y = j + d[1];
                    if (unsigned(x) >= 36 || unsigned(y) >= 36 || !hmap[x][y])
                        continue;
                    if (gap[x][y] < 0)
                        continue;
                    choices[n++] = hmap[x][y];
                    same += choices[n - 1] == z;
                }
                if (same > 1 || n <= same + 1)
                    continue;
                int best = same * 12 + 2, result = z;
                for (int k = 0; k < n; k++) {
                    int candidate = choices[k];
                    int delta = abs(candidate - z);
                    if (!delta)
                        continue;
                    int ties = 0;
                    for (int r = 0; r < n; r++)
                        ties += choices[r] == candidate;
                    if (locked && (same || ties < 3))
                        continue;
                    int limit = ties >= 3 && !same ? 12 : z > 44 ? 8 : 4;
                    if (delta > limit)
                        continue;
                    int score = 12 * ties - delta;
                    for (int y = max(0, j - 1); y <= min(j + 1, 35); y++) {
                        for (int x = max(0, i - 1); x <= min(i + 1, 35); x++) {
                            if (x != i && y != j && hmap[x][y] == candidate)
                                score += 3;
                        }
                    }
                    if (score <= best)
                        continue;
                    result = candidate;
                    best = score;
                }
                z = result;
            }
    }
}

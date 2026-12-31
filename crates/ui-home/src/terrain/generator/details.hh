// Retain an open centre on the crossing so the animal remains readable at thumbnail size.
void crossing(int x, int y) {
    const bool red = pink || plan.landmark == 1;
    const bool stone = !red && (dry || plan.shape == 2 || plan.shape == 3);
    if (!red && !stone)
        return;
    const int rail = red ? 0xb72516 : dry ? 0xc98351 : 0x707778;
    const int trim = red ? 0x492327 : dry ? 0xffc780 : 0xc6c8bf;
    for (int side : {-bridgeSide, bridgeSide}) {
        const int v = y + side;
        current = stone ? ROCK : TIMBER;
        for (int i = -23; i <= 23; i++) {
            int u = x + i;
            const int h = abs(i) > 16 ? 0 : abs(i) > 9 ? 1 : 2;
            int depth = stone ? 1 + i * i / 62 : 1;
            box(u, v, 28 - depth, 1, 2, depth + 1, rail);
            box(u, v, 29, 1, 2, 6, 0);
            box(u, v, 30 + h, 1, 2, 2, rail);
            if (stone)
                box(u, v, 32 + h, 1, 2, 1, trim);
            if ((i + 20) % 8 == 0) {
                box(u, v, 28, 2, 2, 6 + h, rail);
                box(u, v, 34 + h, 2, 2, 1, trim);
            }
        }
        for (int dir : {-1, 1}) {
            int u = x + dir * 19;
            box(u, v, 28, 2, 2, 7, rail);
            if (side < 0)
                continue;
            current = METAL;
            box(u - 1, v, 35, 4, 4, 1, 0x41333b);
            current = LAMP;
            box(u, v + 1, 36, 2, 2, 3, 0xffac53);
            current = METAL;
            box(u - 1, v, 39, 4, 4, 1, 0x41333b);
            current = stone ? ROCK : TIMBER;
        }
    }
}

// A little glasshouse with copper ribs and a stepped glass gable.
void nursery(int x, int y, int z) {
    current = TIMBER;
    box(x - 13, y - 10, z, 26, 20, 4, 0x795138);
    for (int i = -12; i <= 12; i += 6) {
        for (int j : {-9, 9}) {
            current = METAL;
            box(x + i, y + j, z + 4, 1, 1, 12, 0x244d46);
            if (i == 12)
                continue;
            current = PROP;
            box(x + i + 1, y + j, z + 4, 5, 1, 12, 0x65cabc);
            current = LEAVES;
            box(x + i + 1, y + j - 1, z + 4, 4, 2, 3 + rr(4), 0x52933d);
            current = BLOOM;
            box(x + i + 1, y + j - 1, z + 7, 2, 1, 2, 0xffc443);
        }
    }
    for (int d : {-12, 12}) {
        current = SIDING;
        box(x + d, y - 9, z + 4, 1, 18, 11, 0x75bfa5);
        for (int j = -9; j < 10; j += 6) {
            current = METAL;
            box(x + d, y + j, z + 4, 2, 1, 12, 0x244d46);
        }
    }
    for (int j = 0; j <= 9; j++) {
        current = ROOF;
        box(x - 14, y - 11 + j, z + 15 + j, 28, 22 - j * 2, 2, j ? 0x53a79b : 0x25453b);
        current = METAL;
        for (int i = -12; i <= 12; i += 6) {
            for (int d : {-1, 1})
                box(x + i, y + d * (10 - j), z + 16 + j, 1, 2, 2, 0x264f48);
        }
    }
    current = LOG;
    box(x - 3, y - 11, z + 2, 6, 3, 11, 0x65442d);
    current = LAMP;
    box(x - 2, y - 12, z + 7, 4, 1, 4, 0xffd76a);
}
void landmark(int X, int Y, int Z, int kind) {
    const int slate = mode == 5 ? 0x2c6676 : 0x37404e;
    const int trim = 0x56372b;
    const int tile = snow ? 0xeffaff : dry ? 0xcc522e : slate;
    auto roof = [&](int h, int r, int col) {
        for (int k = 0; k < r; k += 2) {
            int s = r - k;
            current = ROOF;
            box(X - s, Y - s, h + k, 2 * s + 1, 2 * s + 1, 2, k ? col : trim);
            box(X - s, Y - s, h + k + 2, 2 * s + 1, 2 * s + 1, 1, col);
        }
    };
    auto window = [&](int radius, int h, int span, int high) {
        current = LAMP;
        box(X - span, Y - radius - 1, Z + h, span * 2 + 1, 2, high, 0xffc46b);
        box(X + radius, Y - span, Z + h, 2, span * 2 + 1, high, 0xffc46b);
        current = TIMBER;
        for (int i = -span; i <= span; i += 4) {
            box(X + i, Y - radius - 2, Z + h, 1, 2, high, trim);
            box(X + radius + 1, Y + i, Z + h, 2, 1, high, trim);
        }
    };
    if (kind == 0 || kind == 4) {
        if (!pink && !dry) {
            current = TIMBER;
            for (int i : {-5, 1, 7})
                box(X + 11, Y + i, Z + 4, 1, 1, 7, trim);
            box(X + 11, Y - 8, Z + 7, 1, 16, 1, trim);
            for (int i : {-10, 7}) {
                current = SOIL;
                box(X + i, Y - 14, Z, 4, 3, 2, 0xa66843);
                current = LEAVES;
                box(X + i, Y - 14, Z + 2, 4, 3, 2, 0x598233);
                current = BLOOM;
                box(X + i, Y - 13, Z + 4, 2, 1, 1, 0xffc849);
            }
        }
        return;
    }
    current = ROCK;
    box(X - 17, Y - 21, Z, 35, 36, H - Z, 0);
    if (!pink && !dry) {
        current = LOG;
        for (int dx : {-11, 11}) {
            for (int dy : {-18, -14, -10})
                box(X + dx, Y + dy, Z, 2, 2, 5, trim);
            box(X + dx, Y - 18, Z + 4, 2, 9, 1, 0xae7240);
            int u = X + (dx < 0 ? -11 : 5);
            box(u, Y - 18, Z + 4, 7, 1, 1, 0xaf713d);
            box(u + 3, Y - 18, Z, 1, 1, 5, trim);
            current = LAMP;
            box(X + dx, Y - 18, Z + 5, 2, 2, 2, 0xffcb6f);
            current = LOG;
        }
    }
    box(X - 12, Y - 10, Z, 25, 21, 2, dry ? 0xb57743 : 0x686873);
    if (kind == 6) {
        nursery(X, Y, Z);
    } else if (kind == 1) {
        // Three graduated copper eaves with upturned corners.
        for (int level = 0; level < 3; level++) {
            const int r = 9 - level * 2, h = Z + 2 + level * 14;
            current = SIDING;
            box(X - r, Y - r, h, 2 * r + 1, 2 * r + 1, 11, 0xa33b24);
            window(r, h - Z + 3, r - 2, 5);
            for (int i : {-1, 1})
                for (int j : {-1, 1}) {
                    current = LOG;
                    box(X + i * r - 1, Y + j * r - 1, h, 3, 3, 10, 0x793523);
                    current = ROOF;
                    box(X + i * (r + 4) - 1, Y + j * (r + 4) - 1, h + 11, 3, 3, 3, tile);
                }
            roof(h + 9, r + 5, tile);
        }
        current = METAL;
        box(X - 1, Y - 1, Z + 47, 3, 3, 7, 0xf8bb46);
        box(X, Y, Z + 54, 1, 1, 4, 0xe9a943);
    } else if (kind == 2) {
        // Striped coastal beacon.
        for (int j = 0; j < 6; j++) {
            const int r = 9 - j / 2;
            current = SIDING;
            box(X - r, Y - r, Z + 2 + j * 6, 2 * r + 1, 2 * r + 1, 6, j % 2 ? 0xffefd2 : 0xcb4226);
            current = METAL;
            box(X - 1, Y - r - 1, Z + 3 + j * 6, 3, 1, 4, 0x382d30);
        }
        current = METAL;
        box(X - 11, Y - 11, Z + 38, 23, 23, 2, 0x353346);
        current = LAMP;
        box(X - 6, Y - 6, Z + 40, 13, 13, 9, 0xffc149);
        current = METAL;
        for (int i : {-7, 6})
            for (int j : {-7, 6})
                box(X + i, Y + j, Z + 40, 2, 2, 9, 0x252736);
        for (int i = -10; i <= 10; i += 5) {
            box(X + i, Y - 10, Z + 40, 1, 1, 4, slate);
            box(X + 10, Y + i, Z + 40, 1, 1, 4, slate);
        }
        box(X - 10, Y - 10, Z + 44, 21, 1, 1, slate);
        box(X + 10, Y - 10, Z + 44, 1, 21, 1, slate);
        roof(Z + 49, 9, 0xb33827);
    } else if (kind == 3) {
        // Sandstone lookout and a striped market awning.
        current = SAND;
        box(X - 11, Y - 10, Z + 2, 23, 20, 16, 0xe9ad6b);
        box(X - 8, Y - 6, Z + 18, 16, 15, 14, 0xffdfa3);
        window(10, 5, 6, 8);
        window(6, 22, 4, 7);
        current = TIMBER;
        box(X - 12, Y - 11, Z + 17, 25, 22, 2, 0x84462a);
        box(X - 10, Y - 8, Z + 32, 20, 18, 2, 0xb05538);
        for (int j = 0; j < 8; j++) {
            box(X - 11 + j * 3, Y - 16, Z + 13, 3, 6, 1, j % 2 ? 0xffe7ac : 0xcd4727);
            box(X - 11 + j * 3, Y - 16, Z + 12, 3, 1, 1, j % 2 ? 0xffe7ac : 0xcd4727);
        }
        for (int u : {-10, 10})
            box(X + u, Y - 16, Z - 7, 1, 1, 20, trim);
        for (int i = -8; i <= 8; i += 5) {
            box(X + i, Y - 8, Z + 34, 3, 3, 3, 0xf6cf95);
            box(X + 7, Y + i, Z + 34, 3, 3, 3, 0xf6cf95);
        }
        box(X, Y, Z + 34, 1, 1, 15, trim);
        box(X + 1, Y, Z + 43, 10, 1, 6, 0x258699);
    } else {
        // Half-timbered mill with four linen sails.
        current = SIDING;
        box(X - 10, Y - 9, Z + 2, 21, 19, 16, 0xffde9f);
        box(X - 8, Y - 7, Z + 18, 17, 15, 10, 0xe6b373);
        window(9, 6, 6, 7);
        current = TIMBER;
        for (int i : {-10, 9})
            for (int j : {-9, 8})
                box(X + i, Y + j, Z, 2, 2, 18, trim);
        for (int h : {4, 15})
            box(X - 11, Y - 10, Z + h, 23, 21, 2, trim);
        roof(Z + 27, 12, snow ? tile : 0x9c4229);
        box(X - 2, Y - 16, Z + 21, 5, 10, 5, trim);
        if (animated)
            return;
        for (int sign : {-1, 1})
            for (int r = 0; r < 23; r++) {
                int d = sign * r, e = sign * (r / 2);
                current = TIMBER;
                box(X + d, Y - 17, Z + 23 + e, 2, 2, 2, trim);
                box(X - e, Y - 17, Z + 23 + d, 2, 2, 2, trim);
                if (r < 6)
                    continue;
                current = SIDING;
                const int col = r == 21 || r == 7 ? 0xc4592b : 0xfff3d1;
                box(X + d, Y - 16, Z + 23 + e + (sign < 0 ? -5 : 1), 2, 1, 6, col);
                box(X - e + (sign > 0 ? -5 : 1), Y - 16, Z + 23 + d, 6, 1, 2, col);
            }
        current = METAL;
        box(X - 2, Y - 19, Z + 21, 5, 4, 5, 0x502f24);
    }
}
#include "localities.hh"
#include "boundaries.hh"
#include "cutaway.hh"
#include "porch.hh"
#include "market.hh"

void decorate(const int (*shop)[8], int count) {
    int x = plan.cabin, y = plan.yard;
    int z = platform;
    int kind = plan.landmark;
    if (dry && kind == 1)
        kind = 0;
    if (pink && kind == 5)
        kind = 1;
    if (mode == 5 && kind == 0)
        kind = 2;
    if (mode == 5 && kind == 2 && plan.shape == 2)
        kind = 5;
    if (dry && kind == 2 && plan.shape == 4)
        kind = 1;
    if (plan.landmark == 0 && plan.shape == 5 && !dry && !pink)
        kind = 6;
    if (plan.landmark == 4 && plan.shape == 2 && !snow)
        kind = 6;
    if (snow && kind == 5 && plan.shape == 3)
        kind = 0;
    if (!dry && kind == 3)
        kind = 5;
    if (layout == CAPE)
        kind = 2;
    if (layout == GARDEN && kind == 2)
        kind = pink ? 1 : 6;
    if (layout == GARDEN && plan.landmark == 4 && plan.shape != 5)
        kind = 6;
    if (layout == GARDEN && plan.landmark == 5 && snow)
        kind = 0;
    if (layout == FARMS)
        kind = plan.shape % 2 ? 5 : dry ? 3 : 0;
    if (layout == LAKE)
        kind = pink ? 0 : dry ? 3 : 4;
    if (built) {
        site.home = kind;
        landmark(x, y, z, kind);
    }
    int by = plan.bridge, bx = river(by);
    if (layout == FALLS) {
        crossing(bx, by);
    }
    const int flowers[] = {0xffd339, 0xff5533, 0xffffcf, 0xf7abce, 0x8f87ff};
    for (int k = 0; k < 248; k++) {
        int i = 1 + rr(34), j = 1 + rr(34);
        int u = i * 4 + 2, v = j * 4 + 2, h = hmap[i][j];
        if (site.home == 5 && abs(u - x) < 25 && abs(v - y + 19) < 6)
            continue;
        if (passage(u, v, 5))
            continue;
        float patch = sin(u * .102 + v * .038 + plan.phase) + cos(v * .153 - u * .026);
        if (patch < -.25f)
            continue;
        if (h == 0 || site.meadow(u, v) || site.pasture(u, v) || site.channel(u, v))
            continue;
        if (layout == CAPE && u >= 26 && u <= 88 && v < 42)
            continue;
        if (built && abs(u - x) < 17 && abs(v - y) < 22)
            continue;
        if (layout == FARMS && v < 80)
            continue;
        if (layout == GROVE && hypot(u - 72, v - 72) < 28)
            continue;
        if (layout == GARDEN && abs(u - plan.cabin) < 16 && v < plan.yard)
            continue;
        if (layout == ALPINE && u > 74 && v < 55)
            continue;
        if (layout == CAPE && h == 15)
            continue;
        if (layout == FALLS && abs(u - bx) < 26 && abs(v - by) < bridgeSide + 3)
            continue;
        if (work->a[h][v][u] || work->a[h + 2][v][u] || !work->a[h - 1][v][u])
            continue;
        int mat = work->kinds[h - 1][v][u];
        if (mat == WATER) {
            if (gap[i][j] < -6 || snow || dry || v > by || rr(3))
                continue;
            current = LEAVES;
            box(u - 2, v - 1, h, 4, 3, 1, 0x5e994f);
            current = BLOOM;
            if (rr(2))
                box(u - 1, v - 1, h + 1, 2, 2, 1, 0xff92aa);
        } else if (mat == GRASS || mat == SAND || mat == SNOW) {
            if (snow || dry) {
                if (rr(23))
                    continue;
                current = ROCK;
                box(u - 2, v - 1, h, 4, 3, 2, snow ? 0xb5d4dc : 0xc67a3f);
                if (snow)
                    box(u - 2, v - 1, h + 2, 3, 3, 1, 0xf3ffff);
                continue;
            }
            if (u < 48 && v > 25 && v < 74 && rr(10) == 0) {
                for (int d = 0; d < 3; d++) {
                    int m = 3 + rr(4);
                    for (int t = 0; t < m; t++) {
                        current = LOG;
                        box(u + d * 2, v + d, h + t * 4, 1, 1, 4, t % 2 ? 0x9da743 : 0x748733);
                        if (t > 0) {
                            current = LEAVES;
                            box(u + d * 2 - rr(4), v + d, h + t * 4 + 2, 5, 1, 1, 0x89b740);
                        }
                    }
                }
                continue;
            }
            current = LEAVES;
            for (int d = -1; d <= 1; d++) {
                int k = v + rr(2), height = 1 + rr(3);
                if (layout != CAPE && height > 1)
                    box(u + d, k, h, 1, 1, height, d ? 0x7ead38 : 0x638b2b);
            }
            if (rr(4) == 0 && mat == GRASS) {
                current = BLOOM;
                box(u, v, h, 1, 1, 2, 0x698844);
                const int petals = 1 + rr(2);
                box(u, v, h + 2, 2, 2, petals, flowers[rr(5)]);
            }
        }
    }
    localities();
    prune();
    porch::build();
    market::build(shop, count);
}

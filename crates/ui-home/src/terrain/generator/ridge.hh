struct V {
    float x, y, z;
    V operator+(V b) const {
        return {x + b.x, y + b.y, z + b.z};
    }
    V operator-(V b) const {
        return {x - b.x, y - b.y, z - b.z};
    }
    V operator*(V b) const {
        return {x * b.x, y * b.y, z * b.z};
    }
    V operator*(float n) const {
        return {x * n, y * n, z * n};
    }
    float dot(V b) const {
        return x * b.x + y * b.y + z * b.z;
    }
    V unit() const {
        return *this * (1 / sqrtf(dot(*this)));
    }
};
V rgb(int c) {
    return {float(c >> 16 & 255), float(c >> 8 & 255), float(c & 255)};
}
constexpr int S = 144, H = 164;
int a[H][S][S], mode;
unsigned char kinds[H][S][S];
enum Surface {
    ROCK,
    WATER,
    LAMP,
    LEAVES,
    MOTES,
    CREATURE,
    GRASS,
    TIMBER,
    SIDING,
    ROOF,
    LOG,
    SNOW,
    SAND,
    HERB,
    NEEDLES,
    FOAM,
    METAL,
    SOIL,
    PLANK,
    EMBER,
    GLOW,
    PROP,
    CACTUS,
    BLOOM
};
Surface current = ROCK;
uint32_t seed = 234982;
inline float rn() {
    seed ^= seed << 13;
    seed ^= seed >> 17;
    seed ^= seed << 5;
    return seed * 2.3283064e-10f;
}
int rr(int m) {
    return int(rn() * m) % m;
}
int tint(int c, float f) {
    V v = rgb(c) * f;
    return min(255, int(v.x)) * 65536 + min(255, int(v.y)) * 256 + min(255, int(v.z));
}
int mix(int c, int d, float f) {
    V v = rgb(c) * (1 - f) + rgb(d) * f;
    return int(v.x) * 65536 + int(v.y) * 256 + int(v.z);
}
void box(int x, int y, int z, int w, int l, int h, int c) {
    for (int i = max(0, z); i < min(H, z + h); i++)
        for (int j = max(0, y); j < min(S, y + l); j++)
            for (int k = max(0, x); k < min(S, x + w); k++) {
                a[i][j][k] = c;
                kinds[i][j][k] = current;
            }
}
bool snow, dry, pink, autumn;
struct Plan {
    int bridge, upper, lower, channel, cabin, crest, yard, landmark, shape;
    float phase, curve, offset, amplitude, mountain;
    bool mirror;
} plan;
int river(int y) {
    const float t = plan.phase;
    return 69 + plan.offset + plan.curve * sin(y * .055 + t) + 7 * cos(y * .093 + t);
}
int water(int y) {
    return y < plan.lower ? 15 : y < plan.upper ? 23 : plan.crest;
}
int width(int y) {
    int radius = plan.channel + int(6 * sin(.082 * y + plan.phase)) + int(4 * cos(.041 * y + 1.4));
    if (abs(y - plan.bridge) < 10)
        return clamp(radius, 10, 16);
    if (y < 34)
        return max(radius, 13);
    if (y > plan.upper - 6)
        return max(radius, 12);
    return radius;
}
int hmap[36][36], gap[36][36];
float hill(float x, float y, float cx, float cy, float size) {
    float dx = x - cx, dy = y - cy;
    return max(0.f, 1.f - sqrtf(dx * dx + dy * dy) / size);
}
#include "layouts.hh"
#include "grove.hh"
#include "banks.hh"
#include "terrain.hh"
#include "vent.hh"
#include "biomes.hh"
void build(unsigned code) {
    seed = code ? code : 78;
    plan.phase = rn() * 6.28;
    plan.curve = 7 + rn() * 9;
    plan.offset = rr(15) - 7;
    plan.bridge = 57 + rr(19);
    plan.upper = (22 + rr(5)) * 4;
    plan.lower = (8 + rr(5)) * 4;
    plan.crest = 35 + rr(19);
    plan.channel = 11 + rr(7);
    plan.cabin = 100 + rr(22);
    plan.yard = max(plan.upper + 6, 96 + rr(20));
    plan.mountain = .68 + rn() * .44;
    plan.shape = rr(6);
    plan.landmark = rr(6);
    plan.mirror = rr(2);
    float cx = 13 + rr(25), cy = 74 + rr(50);
    float rise = 26 + rr(37);
    float ridge = 16 + rr(21);
    snow = mode == 1;
    dry = mode == 2;
    pink = mode == 3;
    autumn = mode == 4;
    planScene(code);
    int grass = snow ? 0xe6f5fe : dry ? 0xf3be79 : autumn ? 0xbca851 : pink ? 0x89ba62 : 0x83b54e;
    int rock = snow ? 0x96a9b8 : dry ? 0xd88051 : 0x929793;
    int soil = snow ? 0x637282 : dry ? 0xa44a29 : 0x895d40;
    int lake = snow ? 0x3f9dc9 : dry ? 0x309b8f : 0x138e91;
    if (mode == 5) {
        grass = 0x75aa93;
        rock = 0x515665;
        lake = 0x228cc5;
    }
    for (int j = 0; j < 36; j++)
        for (int i = 0; i < 36; i++) {
            int x = i * 4 + 2, y = j * 4 + 2;
            int shore = abs(x - river(y)) - max(7, width(y));
            if (plan.shape == 1)
                shore = min(shore, int(hypot(x - 95, y - 27)) - 22);
            if (plan.shape == 2)
                shore = min(shore, int(hypot(x - 43, y - 23)) - 20);
            if (plan.shape == 3 && y < plan.bridge - 8)
                shore = min(shore, abs(x - 34 + (y - 12) / 2) - 7);
            if (plan.shape == 4 && abs(y - plan.bridge) > 12)
                shore = min(shore, int(hypot(x - 96, y - 58)) - 16);
            float peaks = hill(x, y, plan.cabin, plan.yard, 44) * 44 +
                          hill(x, y, 132, 77, 32) * ridge + hill(x, y, cx, cy, 43) * rise +
                          hill(x, y, 38, 132, 27) * 24 + hill(x, y, 118, 23, 33) * 15;
            if (layout == FALLS)
                peaks += shape.spur(x, y);
            peaks *= plan.mountain;
            if (mode == 5)
                peaks += hill(x, y, 29, 101, 34) * 52;
            if (dry) {
                float mesa = hill(x, y, 32, 118, 36) * 114 + hill(x, y, 19, 74, 13) * 120 +
                             hill(x, y, 49, 98, 14) * 70;
                peaks = peaks * .8 + min(mesa, 54.f);
            }
            if (pink)
                peaks = peaks * .56;
            if (autumn)
                peaks = peaks * .7;

            if (snow)
                peaks = peaks * 1.12 + hill(x, y, 35, 86, 39) * 56 + hill(x, y, 13, 112, 25) * 28;

            float n = 2.4 * sin(.082 * x + .071 * y) + 1.95 * cos(.125 * y - .05 * x) + rn() * .67;
            int z = water(y) + 1 +
                    int(clamp(shore * .29, 0., 10.) + (peaks + n) * clamp(shore / 14.f, 0.f, 1.f));
            z = shore < 0 ? water(y) : max(water(y) + 1, (z / 4) * 4);
            z = min(z, 104);
            // Keep the middle crossing and front pool visible from the oblique camera.
            if (x > 90 && y < plan.bridge + 5)
                z = min(z, 32 + 4 * max(0, (y - 21) / 9));
            if (x > plan.cabin && y < plan.yard + 16)
                z = min(z, plan.crest + 10 + 4 * int(1 + sin(x * .2 + y * .16)));
            if (y < plan.bridge - 8 && shore < 8 && shore >= 0)
                z = min(z, water(y) + 5);
            if (abs(y - plan.bridge) <= bridgeSide + 2 && abs(x - river(plan.bridge)) < 27) {
                if (abs(x - river(plan.bridge)) > 17)
                    shore = max(0, shore);
                z = shore < 0 ? 23 : 28;
            }
            if (abs(x - plan.cabin) < 20 && abs(y - plan.yard) < 18)
                z = min(z, plan.crest + 24);
            if (x > plan.cabin + 12 && y < plan.yard + 10) {
                z = min(z, plan.crest + 8 + 4 * int(1 + cos(.2 * x - .23 * y)));
            }

            if (dry && z > 50)
                z = z / 8 * 8;
            if (layout != FALLS)
                shapeLand(x, y, n, shore, z, peaks);
            if (layout == FALLS && shape.margin(x, y) < 0 && shore > 0)
                z = 0;
            if (layout == FALLS && site.channel(x, y)) {
                shore = -12;
                z = 15;
            }
            surface[i][j] = {z, shore, peaks, n};
        }
    terraces();
    shelves();
    restAreas();
    joinLedges();
    for (int j = 0; j < 36; j++)
        for (int i = 0; i < 36; i++) {
            int z = hmap[i][j], shore = gap[i][j];
            if (!z)
                continue;
            int x = i * 4 + 2, y = j * 4 + 2;
            float peaks = surface[i][j].peaks, n = surface[i][j].noise;
            for (int level = 0; level < z; level += 4) {
                int c = level <= 4 ? tint(rock, .62) : level < 11 ? rock : soil;
                if (level > 35)
                    c = rock;
                if (dry && level > 20)
                    c = (level / 8) % 3 ? rock : 0xe39857;
                if (!dry && level >= 12 && level <= 32) {
                    float strata = sin(.055 * x + .06 * y + plan.phase) * 3 + cos(.08 * y) * 2;
                    c = level + strata > 27 ? rock : soil;
                }
                current = (c == soil) ? SOIL : ROCK;
                box(i * 4, j * 4, level, 4, 4, min(4, z - level), tint(c, .956 + rn() * .088));
            }
            if (shore >= 0) {
                int c = grass;
                if (peaks > 15 && n < 1 && !snow)
                    c = rock;
                if (x > plan.cabin && y < plan.yard && peaks > 8 && n > -.8)
                    c = grass;
                if (shore < 3 && !dry && !snow)
                    c = rr(3) ? 0xe3d29c : 0xc0b9aa;
                bool cliff = peaks > 10 && shore > 4;
                current = cliff ? ROCK : SOIL;
                box(i * 4, j * 4, z - 4, 4, 4, 4, tint(cliff ? rock : soil, .9 + rn() * .2));
                current = (c == rock) ? ROCK : snow ? SNOW : (dry || shore < 3) ? SAND : GRASS;
                const int thickness = current == GRASS ? 1 : 2;
                if (current == GRASS && !cliff) {
                    current = HERB;
                    box(i * 4, j * 4, z - 2, 4, 4, 1, c);
                    current = GRASS;
                }
                const float tone = current == GRASS
                                       ? .982 + .045 * sin(.13 * x + .025 * y) +
                                             .035 * cos(.16 * y - .075 * x) + rn() * .05
                                       : .966 + rn() * .068;
                box(i * 4, j * 4, z - thickness, 4, 4, thickness, tint(c, tone));
            } else {
                current = WATER;
                float depth = clamp(shore * .031f + .55f, 0.f, .55f);
                int base = layout == CAPE ? mix(lake, 0x125887, .56) : lake;
                int c = mix(base, snow ? 0x9de9fa : 0x84ebc4, depth);
                if (layout == CAPE) {
                    float t = sin(x * .085 + y * .11 + plan.phase);
                    c = mix(c, 0x289db6, .10f + .08f * t);
                }
                box(i * 4, j * 4, z - 4, 4, 4, 4, tint(c, .96 + rn() * .09));
                if (layout == CAPE || !j || i == 0 || i == 35 || j == 35) {
                    int base = tint(lake, .87 + rn() * .12);
                    box(i * 4, j * 4, 0, 4, 4, z - 4, base);
                }
                if (rr(6) == 1)
                    box(x - 2, y, z - 1, rr(3) + 2, 1, 1, tint(c, 1.03));
            }
        }
    unsigned continuation = seed;
    detailsOnBanks();
    if (caldera())
        volcano();
    seed = continuation;
    int by = plan.bridge, bx = river(by);
    if (layout == FALLS) {
        for (int j : {plan.lower / 4, plan.upper / 4})
            for (int i = 0; i < 36; i++)
                if (gap[i][j] < 0 || gap[i][j - 1] < 0) {
                    int lo = water(j * 4 - 1), hi = water(j * 4);
                    for (int t = 0; t < 4; t++) {
                        int n = rr(2), c = tint(lake, .9 + rn() * .32);
                        current = WATER;
                        box(i * 4 + t, j * 4 - 2 - n, lo, 1, 7, hi - lo, c);
                        current = FOAM;
                        box(i * 4 + t, j * 4 - 2 - n, hi - rr(4) - 1, 1, 1, 2, 0x97e9dc);
                        box(i * 4 + t, j * 4 - 5 - n, lo, 1, 4, 1 + rr(3), 0xcaf6ef);
                    }
                }
        // Timber footbridge over the middle pool.
        current = TIMBER;
        for (int x = bx - 24; x < bx + 24; x += 3) {
            current = PLANK;
            box(x, by - bridgeSide, 27, 3, bridgeSide * 2, 2, tint(0xbc7844, .89 + rn() * .2));
            current = TIMBER;
            if (x % 12 == (bx - 24) % 12) {
                for (int dir : {-bridgeSide, bridgeSide})
                    box(x, by + dir, 19, 2, 2, 15, 0x865432);
            }
        }
        for (int dir : {-bridgeSide, bridgeSide})
            box(bx - 24, by + dir, 32, 48, 1, 1, 0xac6d36);

        // Observatory on a rocky terrace.
    }
    int X = plan.cabin, Y = plan.yard, Z = platform;
    if (built) {

        current = ROCK;
        for (int i = X - 13; i <= X + 13; i++)
            for (int j = Y - 11; j <= Y + 11; j++) {
                box(i, j, 20, 1, 1, Z - 20, tint(rock, 1 - ((i / 4 + j / 4) % 3) * .06));
                box(i, j, Z - 2, 1, 1, 2, grass);
                box(i, j, Z, 1, 1, H - Z, 0);
            }
        current = TIMBER;
        if (pink) {
            for (int h : {-8, 8}) {
                box(X + h, Y - 2, Z, 4, 4, 32, 0xdf3921);
                box(X + h - 1, Y - 3, Z, 6, 6, 5, 0x453737);
            }
            box(X - 12, Y - 2, Z + 21, 28, 4, 3, 0xd73719);
            box(X - 15, Y - 3, Z + 29, 34, 6, 3, 0xfc4922);
            box(X - 16, Y - 4, Z + 32, 36, 8, 2, 0x332d2f);
            current = LAMP;
            box(X - 1, Y - 2, Z + 23, 5, 4, 6, 0xffb43f);
        } else if (dry) {
            current = SAND;
            box(X - 11, Y - 8, Z, 21, 16, 13, 0xffc98d);
            box(X - 12, Y - 9, Z + 13, 23, 18, 3, 0xb5653f);
            box(X - 9, Y - 4, Z + 16, 12, 10, 9, 0xffebc2);
            box(X - 10, Y - 5, Z + 25, 14, 12, 2, 0xf1833a);
            for (int j = 0; j < 3; j++)
                box(X - 8 + 7 * j, Y - 9, Z + 5, 3, 2, 5, 0x644128);
            box(X + 9, Y - 4, Z, 2, 6, 10, 0x293d4f);
        } else {
            box(X - 12, Y - 10, Z, 24, 20, 2, 0x634837);
            current = SIDING;
            box(X - 10, Y - 8, Z + 2, 20, 16, 11, 0xb68559);
            current = LAMP;
            for (int k = 0; k < 3; k++) {
                box(X + 9, Y - 7 + k * 5, Z + 5, 2, 4, 6, 0xffbe67);
                box(X - 7 + k * 6, Y - 9, Z + 5, 5, 2, 6, 0xffbd47);
            }
            current = LOG;
            for (int i : {-10, 9})
                for (int j : {-8, 7})
                    box(X + i, Y + j, Z + 2, 2, 2, 12, 0x543c34);
            for (int k = 0; k < 10; k++) {
                current = TIMBER;
                box(X - 13, Y - 11 + k, Z + 13 + k, 26, 22 - k * 2, 2, 0x5c3c2b);
                current = snow ? SNOW : ROOF;
                box(X - 13, Y - 12 + k, Z + 14 + k, 26, 24 - k * 2, 1,
                    snow ? 0xf1ffff
                         : (mode == 5 ? 0x437582
                            : autumn  ? 0x225448
                                      : 0xce5025));
            }
            current = ROCK;
        }
    }
    // A sheltered grove and a few lone trees on the skyline. Clear a light path
    // to the bridge, upper terrace and lower pool from the starting camera.
    chooseOutcrop(code);
    Trees sites;
    auto plant = [&](int i, int j, int height) {
        int x = i * 4 + 2, y = j * 4 + 2;
        if (gap[i][j] < 9)
            return;
        if (built && abs(x - X) < 22 && abs(y - Y) < 23)
            return;
        if (reserve(x, y))
            return;
        if (caldera() && hypot(x - 72 - site.bank * 4, y - 110) < 40)
            return;
        if (feature.z && hypot(x - feature.x, y - feature.y) < 21)
            return;
        if (layout == FALLS) {
            if (x > X - 12 && y < Y && y > Y - 36)
                return;
            if (x > bx && y < by && x - bx < 32 && by - y < 24)
                return;
            if (abs(y - by) < 13 && abs(x - bx) < 39)
                return;
            if (x > 78 && y < 74 && !(dry && x > 106) && !(autumn && x > 121 && y < 32))
                return;
            if (x >= 131 && y >= 72 && y < 91 && (pink || autumn || snow))
                return;
            if (x > 47 && x < 86 && y > 78 && y < 115 && (pink || autumn))
                return;
            if (x > 44 && x < 64 && y < 70 && !dry)
                return;
            if (abs(y - 20) < 18 && abs(x - river(y)) < (dry ? 19 : 26))
                return;
        }
        if (hmap[i][j] > 63 && layout != FALLS)
            return;
        if (snow && hmap[i][j] > 88)
            return;
        if (dry && hmap[i][j] > 60)
            return;
        for (auto p : sites) {
            if (hypot(p.first - x, p.second - y) < (dry ? 20 : pink ? 25 : autumn ? 23 : 19))
                return;
        }
        sites.push_back({x, y});
        if (snow)
            height = max(23, height - 1);
        if (y < 39 || (abs(y - 66) < 24 && abs(x - bx) < 36))
            height = min(height, 20);
        tree(x, y, hmap[i][j], height);
    };

    seed = (code ^ 0x62876135u) | 1;
    // Keep draws in demo order. Function argument evaluation differs across compilers.
    if (!autumn) {
        const int i = 5 + rr(5);
        const int j = 30 + rr(4);
        plant(i, j, 34 + rr(10));
    } else {
        plant(10, 31, 32);
    }

    const int firstX = 2 + rr(4);
    const int firstY = 21 + rr(6);
    plant(firstX, firstY, 26 + rr(8));
    plant(9, 20, 31);
    plant(2, 17, 36);
    if (!dry && !snow && !pink && !autumn)
        plant(5, 27, 27);
    plant(7, 10, 26);
    plant(10, 13, 20);
    if (autumn)
        plant(32, 5, 20);
    if (!dry)
        plant(5, 15, 22);
    if (dry) {
        plant(29, 5, 14);
        plant(33, 13, 16);
        plant(3, 5, 15);
    }
    plant(27, 33, 34);
    plant(33, 27, 30);
    plant(15, 33, 30);
    plant(32, 32, 28);
    plant(4, 5, 21);
    for (int k = 0; k < 125; k++) {
        int i = 2 + rr(32), j = 2 + rr(32);
        plant(i, j, (j > 16 ? 24 : 17) + rr(12));
    }
    if (layout == FALLS) {
        // Sunken plank walk and lower beams. Trim the path before dressing the rail.
        current = TIMBER;
        for (int x = bx - 20; x <= bx + 20; x++) {
            for (int y = by - bridgeSide; y <= by + bridgeSide; y++) {
                if (abs(x - bx) < 19)
                    box(x, y, 29, 1, 1, 12, 0);
            }
        }
        for (int d : {-1, 1}) {
            int y = by + bridgeSide * d;
            current = TIMBER;
            box(bx - 23, y, 26, 46, 1, 2, 0x683829);
            box(bx - 23, y, 32, 46, 1, 1, 0xb06738);
            for (int k : {-23, -12, 0, 12, 22}) {
                const int x = bx + k;
                current = TIMBER;
                box(x, y, 24, 2, 2, 10, 0x925131);
                box(x, y, 34, 2, 2, 1, 0xcc8750);
                current = METAL;
                box(x, y, 31, 2, 2, 1, 0x543926);
            }
        }
        // Lamps sit back from the walking line.
        auto lantern = [](int x, int y, int z) {
            current = METAL;
            box(x - 1, y - 1, z, 3, 3, 1, 0x443235);
            current = LAMP;
            box(x - 1, y - 1, z + 1, 3, 3, 3, 0xffbf54);
            current = METAL;
            box(x - 1, y - 1, z + 4, 3, 3, 1, 0x563937);
            box(x, y, z + 5, 1, 1, 1, 0x715037);
        };
        for (int s : {-1, 1}) {
            int x = bx + s * 19;
            int y = by + bridgeSide;
            current = LOG;
            box(x, y, 24, 2, 2, 11, 0x644235);
            lantern(x, y + 1, 35);
        }
    }
    unsigned next = seed;
    summit();
    seed = next;
    if (!built)
        return;
    if (!pink && !dry) {
        current = TIMBER;
        box(X - 11, Y - 9, Z + 11, 22, 18, 2, 0x744435);
        box(X - 11, Y - 9, Z + 3, 22, 18, 1, 0x764938);
        box(X - 2, Y - 10, Z + 2, 6, 2, 10, 0x422e2a);
        current = SIDING;
        box(X - 1, Y - 11, Z + 2, 4, 2, 9, 0x99643b);
        current = EMBER;
        box(X, Y - 12, Z + 7, 2, 1, 2, 0xffbc55);
        box(X + 2, Y - 12, Z + 5, 1, 1, 1, 0xe5a650);
        for (int k : {-7, 5}) {
            current = TIMBER;
            box(X + k - 1, Y - 10, Z + 4, 6, 1, 1, 0x784125);
            box(X + k - 1, Y - 10, Z + 10, 6, 1, 1, 0x784125);
            current = LAMP;
            box(X + k, Y - 9, Z + 5, 4, 1, 5, 0xffca64);
        }
        current = ROOF;
        box(X - 9, Y + 2, Z + 19, 4, 4, 10, 0x855040);
        current = ROCK;
        box(X - 10, Y + 1, Z + 28, 6, 6, 1, 0x51464a);
        current = TIMBER;
        for (int s : {-1, 1})
            box(X + s * 12, Y - 11, Z + 3, 1, 20, 1, 0x936035);
        current = PLANK;
        for (int i = 0; i < 2; i++) {
            box(X - 3, Y - 13 - i * 2, Z + 1 - i, 8, 2, 1, 0xb56734);
            current = TIMBER;
        }
    } else if (pink) {
        current = ROOF;
        for (int d : {-1, 1}) {
            box(X + 1 + d * 14 - 2, Y - 4, Z + 34, 5, 8, 1, 0x392e35);
            current = LOG;
            box(X + d * 9 + 1, Y - 5, Z, 2, 10, 3, 0x83281f);
        }
        current = METAL;
        box(X - 2, Y - 3, Z + 28, 7, 6, 1, 0x674337);
    } else {
        current = LAMP;
        box(X - 6, Y - 5, Z + 19, 5, 2, 4, 0xffb232);
        current = TIMBER;
        box(X - 10, Y - 12, Z + 11, 20, 4, 1, 0x9e4531);
        for (int d : {-1, 1})
            box(X + d * 9, Y - 12, Z, 1, 1, 11, 0x844227);
    }

    // Broad front landings and supports read at both icon scale and close range.
    if (!dry && !pink) {
        current = TIMBER;
        {
            for (int dx : {-11, 10}) {
                box(X + dx, Y - 19, Z - 14, 2, 2, 14, 0x684631);
            }
            box(X - 12, Y - 19, Z - 2, 24, 1, 2, 0x67452f);
            box(X - 12, Y - 18, Z - 2, 24, 1, 2, 0x543a2a);
            box(X - 12, Y - 15, Z - 3, 24, 1, 2, 0x483427);
        }
        for (int side : {-1, 1}) {
            const int x = X + side * 11;
            for (int y : {-18, -14, -10}) {
                box(x, Y + y, Z, 1, 1, 4, 0x69452f);
                box(x, Y + y, Z + 4, 1, 1, 1, 0xbe8c54);
            }
            box(x, Y - 18, Z + 3, 1, 8, 1, 0x986138);
            const int p = side > 0 ? X + 5 : X - 11;
            box(p, Y - 18, Z + 3, 6, 1, 1, 0xaa7045);
            box(p, Y - 18, Z, 1, 1, 4, 0x855538);
            box(p + 5, Y - 18, Z, 1, 1, 4, 0x855538);
        }
        current = TIMBER;
        for (int j = 0; j < 8; j++) {
            box(X - 12, Y - 19 + j, Z - 1, 24, 1, 1, j % 2 ? 0xbf864e : 0xa77045);
        }
        current = LOG;
        for (int side : {-1, 1}) {
            int x = X + side * 11;
            box(x, Y - 9, Z + 3, 1, 1, 10, 0x654130);
            box(x, Y - 8, Z + 2, 1, 15, 1, 0x784526);
        }
        // Let the door sit in its frame, with a small amber transom.
        current = SIDING;
        box(X - 1, Y - 12, Z + 2, 4, 1, 9, 0x825439);
        current = LAMP;
        box(X, Y - 12, Z + 7, 2, 1, 2, 0xffbc55);
        current = TIMBER;
        box(X - 2, Y - 12, Z + 11, 6, 1, 1, 0x593321);
        current = ROOF;
        box(X - 3, Y - 13, Z + 12, 8, 4, 1, snow ? 0xf6ffff : 0x974933);
        current = TIMBER;
        box(X - 13, Y - 1, Z + 23, 26, 2, 1, snow ? 0xfffeff : 0x90442e);
        if (snow) {
            current = SNOW;
            for (int i : {-11, -10, -9, 9, 8}) {
                box(X + i, Y - 18, Z, 2, 2, 1, 0xedf7ff);
            }
        }
    } else if (pink) {
        current = ROCK;
        for (int n = 0; n < 4; n++) {
            box(X - 6, Y - 13 - 2 * n, Z - 6, 14, 2, 7 - n, n % 2 ? 0x9c9992 : 0x898983);
        }
        box(X - 6, Y - 11, Z, 14, 21, 1, 0x9e9c99);
        for (int d : {-1, 1}) {
            const int x = X + (d == 1 ? 10 : -10);
            box(x - 1, Y - 10, Z, 4, 4, 2, 0x615a54);
            box(x, Y - 9, Z + 2, 2, 2, 4, 0x756e65);
            box(x - 1, Y - 10, Z + 6, 4, 4, 1, 0x635d59);
            current = LAMP;
            box(x - 1, Y - 10, Z + 7, 4, 4, 4, 0xffc879);
            current = ROCK;
            box(x - 2, Y - 11, Z + 11, 6, 6, 1, 0x453d41);
            box(x - 1, Y - 10, Z + 12, 4, 4, 1, 0x574b46);
            box(x, Y - 9, Z + 13, 2, 2, 2, 0x554447);
        }
    } else {
        current = SAND;
        box(X - 12, Y - 14, Z - 5, 24, 4, 5, 0xcf824c);
        current = TIMBER;
        box(X - 10, Y - 9, Z, 5, 1, 10, 0x55382c);
        for (int j = 0; j < 10; j++) {
            current = SIDING;
            box(X - 10 + 2 * j, Y - 13, Z + 11, 2, 5, 1, j % 2 ? 0xa73e21 : 0xffdf98);
            box(X - 10 + 2 * j, Y - 13, Z + 10, 2, 1, 1, j % 2 ? 0xa73e21 : 0xffdf98);
        }
        current = LOG;
        for (int x : {X - 10, X + 9})
            box(x, Y - 10, Z + 1, 1, 1, 11, 0x784530);
        current = LAMP;
        for (int dx : {-2, 5})
            box(X + dx, Y - 9, Z + 5, 3, 1, 4, 0xffbe53);
        current = TIMBER;
        box(X - 8, Y - 5, Z + 18, 8, 1, 1, 0x884227);
        box(X - 8, Y - 5, Z + 23, 8, 1, 1, 0x884227);
    }
}

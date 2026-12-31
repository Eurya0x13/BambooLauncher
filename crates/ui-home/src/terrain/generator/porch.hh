// Finish the original landmark after the trails and railings have been placed.
// Both the static painter and the animated mesh use this same local geometry.
namespace porch {
constexpr int spacing = 8;
float places[17];

extern "C" const float *bamboo_island_porch() {
    return places;
}

void place(int slot, float x, float y, int z) {
    places[slot * 3] = plan.mirror ? S - y : x;
    places[slot * 3 + 1] = plan.mirror ? S - x : y;
    places[slot * 3 + 2] = z;
}

void lantern(int x, int y, int z, int trim, int glass) {
    current = METAL;
    int depth = site.home == 5 ? 4 : 5;
    box(x - 2, y - 2, z - 3, 5, depth, 1, trim);
    box(x - 2, y - 2, z + 2, 5, depth, 1, trim);
    box(x - 1, y - 1, z + 3, 3, 3, 1, 0xab773a);
    current = GLOW;
    box(x - 1, y - 1, z - 2, 3, 3, 4, glass);
    if (lampCount < 8) {
        lightX[lampCount] = x;
        lightY[lampCount] = y;
        lightZ[lampCount++] = z;
    }
}

// A recess with a lit rear wall and doors folded against the jambs. The mill
// needs its entire rotor plane clear, including the stationary painted sails.
void entrance(int x, int y, int z, int kind) {
    const bool gate = pink && (kind == 0 || kind == 4);
    const bool stone = kind == 2 || kind == 3 || dry;
    const int trim = kind == 1 || gate ? 0x952a1c : kind == 6 ? 0x205650 : 0x51302a;
    const int brass = 0xe9ab4e;
    if (gate) {
        current = ROCK;
        box(x - 4, y + 4, z, 9, 4, 4, 0x504b56);
        current = TIMBER;
        box(x - 5, y + 3, z + 4, 11, 6, 1, 0xb13726);
        for (int d : {-1, 1})
            lantern(x + d * 3, y + 5, z + 8, trim, 0xffc445);
        return;
    }

    int front = y - (kind == 6 || kind == 3 ? 10 : kind == 1 || kind == 2 ? 9 : 8);
    current = TIMBER;
    box(x - 4, y - 14, z + 1, 9, 14, 11, 0);
    box(x - 5, front - 2, z, 11, y - front + 2, 1, 0xb97544);
    box(x - 4, y, z + 1, 9, 1, 11, 0x482e29);
    box(x - 5, front - 2, z + 11, 11, 3, 1, trim);
    current = GLOW;
    box(x - 3, y - 1, z + 4, 7, 1, 6, kind == 6 ? 0xbce486 : 0xffbf57);
    current = TIMBER;
    for (int d : {-1, 1}) {
        box(x + d * 5 - 1, front - 2, z, 3, 3, 12, trim);
        box(x + d * 5 - 1, front - 2, z + 2, 3, 3, 1, brass);
        box(x + d * 2, y - 2, z + 4, 1, 1, 6, trim);
        box(x + d * 3, front - 1, z + 1, 1, 5, 9, stone ? 0x28626b : 0xb55130);
        box(x + d * 3, front - 2, z + 5, 1, 1, 1, brass);
    }
    box(x - 4, y - 2, z + 7, 9, 1, 1, trim);

    if (kind == 1) {
        // Shrine curtains and a suspended brass bell beneath the lowest eave.
        for (int d : {-1, 1}) {
            current = PROP;
            box(x + d * 2 - 1, y - 13, z + 8, 3, 1, 4, 0xe5482e);
            box(x + d * 2 - 1, y - 13, z + 9, 3, 1, 1, brass);
        }
        current = METAL;
        box(x, y - 14, z + 11, 1, 1, 4, trim);
        box(x - 1, y - 15, z + 10, 3, 3, 2, brass);
    } else if (kind == 2) {
        // Riveted lintel and two life rings on the beacon's masonry.
        current = METAL;
        box(x - 7, y - 12, z + 11, 15, 3, 2, 0x334655);
        for (int d : {-1, 1}) {
            int u = x + d * 8;
            current = PROP;
            for (int s : {-2, 2}) {
                box(u + s, y - 11, z + 5, 1, 1, 3, 0xffeee0);
                box(u - 1, y - 11, z + 6 + s, 3, 1, 1, 0xffeee0);
            }
            for (int s : {-1, 1})
                for (int t : {-1, 1})
                    box(u + s, y - 11, z + 6 + t, 1, 1, 1, 0xfd5221);
        }
    } else if (kind == 3 || (dry && kind == 0)) {
        // Wrap the original striped market awning around the side stalls.
        for (int i = -7; i <= 7; i++) {
            current = PROP;
            int cloth = i % 2 ? 0xd34825 : 0xffe2a1;
            box(x + 2 * i - 1, y - 16, z + 13, 2, 7, 1, cloth);
            box(x + 2 * i - 1, y - 16, z + 11, 2, 1, 2, cloth);
        }
    } else if (kind == 6 || kind == 5) {
        // Baskets of flowers at the nursery, sheaves at the mill.
        for (int d : {-1, 1}) {
            int u = x + d * 9;
            current = TIMBER;
            box(u - 2, y - 14, z, 5, 4, 3, 0x9d5e39);
            current = METAL;
            box(u - 2, y - 14, z + 2, 5, 4, 1, trim);
            for (int i = -2; i <= 2; i++) {
                current = HERB;
                box(u + i, y - 13, z + 3, 1, 2, 4 - abs(i), kind == 6 ? 0x587f36 : 0xd68128);
                current = BLOOM;
                box(u + i, y - 13, z + 7 - abs(i), 1, 2, 2, kind == 6 ? 0xff7788 : 0xffdc56);
            }
        }
    } else {
        // A shingled gable projects out from the cabin roof.
        for (int i = 0; i < 5; i++) {
            current = TIMBER;
            box(x - 5 + i, y - 14, z + 12 + i, 11 - 2 * i, 10, 1, 0x965236);
            current = snow ? SNOW : ROOF;
            for (int d : {-1, 1})
                box(x + d * (6 - i) - 1, y - 15, z + 12 + i, 3, 11, 1,
                    snow ? 0xeeffff : kind == 4 ? 0x236665 : 0xa93f23);
        }
        current = METAL;
        box(x - 1, y - 15, z + 16, 3, 11, 2, trim);
    }
}

void suspension(int x, int y, int z) {
    // Extend the planks into the two natural abutments. The support cables
    // curve down to the handrail behind the viewing platform.
    for (int i = -16; i <= 16; i++) {
        current = PLANK;
        box(x + 2 * i - 1, y - 3, z - 2, 2, 8, 2, i % 2 ? 0xa35f36 : 0xb07241);
        int rise = i * i / 18;
        current = TIMBER;
        box(x + 2 * i - 1, y + 4, z + 4 + rise, 3, 1, 2, 0x6f4839);
        if (i % 3 == 0)
            box(x + 2 * i, y + 4, z, 1, 1, 4 + rise, 0x534349);
    }
    for (int d : {-1, 1}) {
        current = LOG;
        int top = z + 21;
        while (top < 64 && !work->a[top][y + 8][x + d * 30])
            top++;
        box(x + d * 30 - 1, y + 3, z - 5, 3, 7, top - z + 5, 0x68402c);
        box(x + d * 30 - 2, y - 3, z - 4, 5, 12, 2, 0x49343a);
    }
}

void landing(int x, int y, int z, bool stone, int edge, int surface) {
    // Tie the outer beams into the slope, stopping at the first solid course.
    for (int dx : {-17, -6, 6, 17}) {
        int bottom = z - 3;
        while (bottom > 1 && !work->a[bottom - 1][y - 2][x + dx])
            bottom--;
        current = stone ? ROCK : LOG;
        box(x + dx - 1, y - 3, bottom, 3, 3, z - bottom, edge);
        box(x + dx - 2, y - 3, z - 5, 5, 4, 2, edge);
    }
    current = stone ? ROCK : TIMBER;
    box(x - 19, y - 4, z - 3, 39, 12, 2, edge);
    current = stone ? ROCK : PLANK;
    for (int i = 0; i < 6; i++) {
        int offset = i % 2 ? 3 : 0;
        for (int j = -19; j < 20;) {
            int w = min(20 - j, 9 + (j == -19 ? offset : 0));
            int color = tint(surface, .91f + .05f * ((j + 20 + i) % 4));
            box(x + j, y - 4 + i * 2, z - 1, w, 2, 1, color);
            j += w;
        }
    }
    for (int i = 0; i < 3; i++) {
        current = stone ? ROCK : TIMBER;
        box(x - 5 - i, y - 6 - i * 2, z - 5 - i, 11 + i * 2, 3, 4, edge);
        current = stone ? ROCK : PLANK;
        box(x - 5 - i, y - 6 - i * 2, z - 2 - i, 11 + i * 2, 2, 1, surface);
    }
}

void seat(int x, int y, int z, bool stone, int trim, int cushion) {
    if (layout == GROVE || site.home == 1) {
        // Inlaid stone stools echo the ruined pillars and the shrine plinths.
        current = ROCK;
        box(x - 4, y - 2, z, 9, 5, 1, trim);
        box(x - 3, y - 1, z + 1, 7, 3, 2, tint(trim, 1.32f));
        box(x - 4, y - 2, z + 3, 9, 5, 1, cushion);
        current = METAL;
        box(x - 1, y - 2, z + 1, 3, 1, 2, 0xdd9a38);
        return;
    }
    if (layout == ALPINE || site.home == 5) {
        // Split logs or stacked grain sacks tied with a pair of leather straps.
        int top = layout == ALPINE ? 0xd68a53 : 0xe7b953;
        current = TIMBER;
        box(x - 4, y - 1, z, 9, 3, 4, trim);
        box(x - 3, y - 2, z + 1, 7, 5, 2, tint(top, .84f));
        box(x - 3, y - 1, z + 3, 7, 3, 1, top);
        for (int d : {-2, 2}) {
            box(x + d, y - 2, z + 1, 1, 1, 2, trim);
            box(x + d, y - 1, z + 3, 1, 3, 1, trim);
        }
        return;
    }

    current = stone ? ROCK : TIMBER;
    for (int d : {-1, 1}) {
        box(x + d * 3 - 1, y - 1, z, 2, 4, 3, trim);
        box(x + d * 3, y + 2, z + 3, 1, 1, 4, trim);
    }
    box(x - 4, y - 2, z + 2, 9, 5, 1, trim);
    box(x - 4, y + 2, z + 5, 9, 1, 2, trim);
    current = PROP;
    box(x - 3, y - 2, z + 3, 7, 4, 1, cushion);
    box(x - 3, y + 2, z + 6, 7, 1, 1, cushion);
    if (site.home == 2 || site.home == 3) {
        for (int d : {-2, 2}) {
            box(x + d, y - 2, z + 3, 1, 4, 1, 0xffe6c6);
            box(x + d, y + 2, z + 5, 1, 1, 2, 0xffe6c6);
        }
    }
}

void build() {
    int x = plan.cabin, y = plan.yard - 18, z = platform;
    int kind = site.home;
    bool stone = dry || pink || kind == 1 || kind == 2 || kind == 3;
    int trim = stone ? 0x645554 : 0x623d2b;
    int surface = dry ? 0xedb873 : stone ? 0xb6aaa1 : 0xbf844b;
    int cushion = kind == 6 ? 0xeeb243 : pink ? 0xc63b29 : dry ? 0x21918c : 0xc94d34;
    int glass = 0xffc252;
    if (kind == 2) {
        trim = 0x324453;
        cushion = 0x28708f;
    } else if (kind == 6) {
        trim = 0x245452;
        glass = 0xdbf69a;
    } else if (kind == 4) {
        cushion = snow ? 0x5187a5 : 0x449481;
    }

    if (layout == GROVE) {
        // Reuse the front pair of broken pillar plinths as seats. The central
        // bronze fire bowl and the songbird's perch stay in the original ring.
        x = 72;
        y = 48;
        z = 33;
        stone = true;
        trim = 0x364957;
        surface = snow ? 0xb2daed : dry ? 0xe39463 : 0x73938c;
        cushion = 0xd49b48;
        glass = snow || mode == 5 ? 0x8cfbfa : 0xffbd62;
        for (int d : {-1, 1})
            box(x + d * 7 - 6, y - 6, z, 12, 13, 40, 0);
    } else if (layout == ALPINE) {
        x = 96;
        y = 14;
        z = 26;
        stone = false;
        trim = 0x53372d;
        surface = 0xad7248;
        cushion = 0xe57832;
    } else if (layout == ARCH) {
        x = 72;
        y = 58;
        z = 32;
        stone = false;
        trim = 0x4d3733;
        cushion = 0x2a8980;
    } else if (kind == 5) {
        y = plan.yard - 25;
    } else if (kind == 3 || kind == 6) {
        y = plan.yard - 21;
    }

    // Replace the short rail across the original entrance, leaving room for
    // five full bodies and keeping the mill platform in front of the sails.
    current = ROCK;
    int depth = kind == 5 ? 9 : layout == ALPINE ? 10 : layout == ARCH ? 8 : 12;
    box(x - 19, y - 4, z, 39, depth, 16, 0);

    // Taper the edge of a higher terrace into the front step. Do not level
    // adjacent trees, the river crossing or the shore under the suspended deck.
    if (built) {
        for (int i = 0; i < 5; i++) {
            int v = y - 5 - i;
            for (int u = x - 19; u <= x + 19; u++) {
                for (int h = z + i / 3; h < z + 15; h++) {
                    int m = work->kinds[h][v][u];
                    bool fringe = i < 2 && (m == LEAVES || m == NEEDLES);
                    if (fringe || m == ROCK || m == GRASS || m == SOIL || m == SNOW || m == HERB)
                        work->a[h][v][u] = 0;
                }
            }
        }
    }

    if (layout == ARCH)
        suspension(x, y, z);
    else
        landing(x, y, z, stone, trim, surface);

    if (built) {
        entrance(x, plan.yard, z, kind);
    } else if (layout == ALPINE) {
        // Fold the two flaps back to reveal a warm-lit canvas interior.
        current = LOG;
        box(x - 4, 25, z, 9, 11, 8, 0);
        box(x - 2, 25, z + 8, 5, 11, 3, 0);
        box(x - 4, 25, z - 1, 9, 11, 1, 0x77452c);
        current = GLOW;
        box(x - 2, 35, z + 3, 5, 1, 5, 0xffbf4f);
        current = PROP;
        for (int d : {-1, 1})
            for (int i = 0; i < 6; i++)
                box(x + d * (7 - i) - 1, 24, z + 2 * i, 3, 2, 2, 0xffb359);
    }

    places[15] = plan.mirror ? 1.f : 0.f;
    places[16] = spacing;
    place(0, x + .5f, y + .5f, z);
    for (int d : {-1, 1}) {
        int u = x + d * spacing;
        seat(u, y + 1, z, stone, trim, cushion);
        place(d < 0 ? 1 : 2, u + .5f, y + 1.5f, z + 4);
        place(d < 0 ? 3 : 4, x + d * spacing * 2 + .5f, y + .5f, z);

        int post = x + d * 18;
        int v = y + (kind == 5 ? 3 : 5);
        int height = layout == ALPINE || kind == 5 ? 6 : kind == 1 || kind == 6 ? 15 : 7;
        current = stone ? ROCK : TIMBER;
        box(post - 1, v - 1, z - 2, 3, 3, height - 1, trim);
        box(post - 2, v - 2, z + 1, 5, 5, 2, trim);
        lantern(post, v, z + height, trim, glass);
    }
}
} // namespace porch

// Fixed poses for the instance cards. The animated renderer uses the same habitat anchors.
void panda(int x, int y, int z) {
    const int ink = 0x282532, white = 0xfff8e9;
    current = CREATURE;
    box(x - 6, y - 4, z + 1, 12, 10, 10, white);
    box(x - 6, y - 4, z + 7, 12, 10, 5, ink);
    box(x - 4, y - 5, z + 5, 8, 2, 5, white);
    for (int s : {-1, 1}) {
        int foot = x + s * 4;
        box(foot - 2, y - 7, z, 4, 6, 4, ink);
        box(foot - 1, y - 8, z + 1, 2, 1, 2, 0x655159);
        box(x + s * 6 - 2, y - 6, z + 5, 4, 6, 4, ink);
    }
    box(x - 6, y - 6, z + 10, 12, 10, 10, white);
    for (int s : {-1, 1}) {
        int eye = x + s * 3;
        box(x + s * 5 - 2, y - 3, z + 19, 4, 3, 3, ink);
        box(eye - 1, y - 7, z + 13, 3, 1, 4, ink);
        box(eye + s - 1, y - 7, z + 13, 2, 1, 2, ink);
        box(eye, y - 8, z + 15, 1, 1, 1, 0xe5faff);
    }
    box(x - 2, y - 8, z + 11, 4, 2, 3, 0xede4d6);
    box(x - 1, y - 9, z + 13, 2, 1, 1, ink);
    for (int i = 0; i < 7; i++) {
        box(x - 7 + 2 * i, y - 9, z + 6 + i, 2, 2, 2, i % 2 ? 0x789631 : 0xa9d547);
    }
    box(x + 6, y - 8, z + 13, 4, 2, 1, 0x53953c);
    box(x + 6, y - 8, z + 14, 1, 2, 3, 0x72a338);
}
void bird(int x, int y, int z, bool small) {
    int c = small ? 0xffca35 : 0xfff9e8;
    int r = small ? 2 : 3;
    box(x - r, y - 2, z, r * 2, 4, 3, c);
    box(x + r - 2, y - 2, z + 2, 4, 4, 4, c);
    box(x + r + 1, y - 2, z + 2, 3, 3, 1, 0xff8e27);
    box(x + r, y - 2, z + 4, 1, 1, 1, 0x292329);
    box(x - r, y - 3, z + 1, r, 1, 2, small ? 0xef9e26 : 0xe5deca);
}
void companion(int x, int y, int z, int animal) {
    current = CREATURE;
    if (animal == PANDA)
        return panda(x, y, z);
    const int ink = 0x302934, cream = 0xffefd2;
    if (animal == TURTLE || animal == FROG) {
        const bool frog = animal == FROG;
        int hue = frog ? 0x89ae41 : 0x42b379;
        box(x - 4, y - 3, z, 8, 6, 3, hue);
        box(x - 3, y - 3, z + 2, 6, 6, 2, frog ? hue : 0x277248);
        box(x + 3, y - 2, z + 1, 4, 4, 3, hue);
        for (int side : {-1, 1}) {
            box(x + 5, y + side * 2, z + 3, 1, 1, 1, ink);
            for (int i : {-3, 2})
                box(x + i, y + side * 4 - 1, z, 2, 3, 1, hue);
        }
        return;
    }
    if (animal == CHICK) {
        bird(x, y, z + 1, false);
        bird(x - 5, y - 4, z, true);
        return;
    }
    if (animal == FINCH) {
        box(x - 3, y - 2, z + 1, 6, 4, 4, 0x176999);
        box(x + 1, y - 2, z + 4, 3, 4, 3, 0x245680);
        box(x + 2, y - 2, z + 5, 1, 1, 1, ink);
        box(x + 4, y - 1, z + 4, 2, 2, 1, 0xff991c);
        box(x - 1, y - 1, z, 2, 2, 1, 0xa45823);
        return;
    }
    bool rabbit = animal == HARE, cat = animal == CAT;
    bool sheep = animal == SHEEP, cow = animal == COW;
    bool goat = animal == GOAT, pig = animal == PIG;
    bool foal = animal == FOAL;

    int coat = rabbit             ? 0xf7d3bd
               : sheep            ? cream
               : cow              ? 0x633324
               : foal             ? 0xd48b56
               : goat             ? 0xefe7d3
               : pig              ? 0xff9a92
               : animal == ARCTIC ? 0xecf6ff
               : animal == FENNEC ? 0xf3ad59
               : animal == WOLF   ? 0x8c94a2
                                  : 0xe96a21;
    int len = rabbit ? 3 : 5;
    int width = rabbit || cat ? 2 : 3;
    for (int u : {-len, len - 2})
        for (int v : {-width, width - 2}) {
            box(x + u, y + v, z, 2, 2, 4, sheep || cow ? ink : coat);
        }
    box(x - len, y - width, z + 3, len * 2, width * 2, sheep || cow ? 7 : 5, coat);
    if (cow) {
        box(x - 3, y - width, z + 4, 3, width * 2, 6, cream);
        box(x + 1, y - width, z + 7, 2, width * 2, 3, cream);
    }
    int h = rabbit ? 6 : 5;
    box(x + len - 3, y - 4, z + h, 6, 6, 5, sheep ? 0x735045 : coat);
    for (int u : {len - 3, len + 1}) {
        box(x + u, y - 5, z + h + 2, 1, 1, 1, ink);
        int ear = rabbit ? 6 : animal == FENNEC || goat ? 4 : 2;
        box(x + u, y - 3, z + h + 5, 2, 2, ear, goat ? 0x514132 : coat);
        if (!sheep)
            box(x + u, y - 3, z + h + 4 + ear, 2, 2, 1, rabbit ? 0xf7989e : ink);
    }
    box(x + len - 2, y - 6, z + h, 4, 2, 2, pig || cow ? 0xe17f7b : cream);
    box(x + len - 1, y - 6, z + h + 1, 2, 1, 1, ink);
    if (foal) {
        const int mane = 0x563432;
        box(x + len - 1, y - 5, z + h + 2, 2, 1, 3, cream);
        box(x + len - 2, y - 4, z + h + 5, 3, 5, 1, mane);
        box(x - len - 2, y - 1, z + 2, 3, 2, 6, mane);
    } else if (sheep || rabbit || cow || goat || pig) {
        box(x - len - 2, y - 1, z + 6, 3, 3, 3, cream);
    } else {
        box(x - len - 5, y - 1, z + 4, 6, 4, 4, coat);
        box(x - len - 7, y - 1, z + 5, 3, 4, 4, cream);
    }
}
void populate(bool asleep) {
    if (animated)
        return;
    current = CREATURE;
    if (site.species == OTTER) {
        const int x = site.x, y = site.y, z = site.z;
        const int h = asleep ? 2 : 4;
        const int coat = 0x885237, cream = 0xffdeb0, ink = 0x34222a;
        box(x - 2, y - 1, z, 5, 3, h, coat);
        box(x - 1, y - 2, z + 1, 3, 2, h - 1, cream);
        box(x - 2, y - 2, z + h, 5, 4, 4, coat);
        box(x - 2, y - 3, z + h, 5, 1, 3, cream);
        for (int side : {-1, 1}) {
            box(x + side * 2, y - 1, z + h + 3, 1, 2, 2, 0x593426);
            box(x + side, y - 4, z + h + (asleep ? 1 : 2), 1, 1, 1, ink);
            box(x + side * 2, y - 2, z, 1, 2, 1, 0x58352b);
        }
        box(x, y - 4, z + h, 1, 1, 1, ink);
        if (!asleep)
            box(x - 1, y - 3, z + 1, 3, 1, 2, 0xf49883);
    } else if (site.species != DUCK) {
        companion(site.x, site.y, site.z, site.species);
    }
    if (site.swim) {
        for (int i = 0; i < (site.swim > 6 ? 3 : 2); i++) {
            bird(site.pondX + 5 - i * 6, site.pondY - 4 + i * 4, 15, i > 0);
        }
    }
    if (site.guest >= 0)
        companion(site.gx, site.gy, site.gz, site.guest);
}

// Space for feet, wings and swimming is reserved before plants and buildings are placed.
enum Species {
    PANDA,
    ARCTIC,
    FENNEC,
    HARE,
    SHEEP,
    RED,
    OTTER,
    DUCK,
    FINCH,
    GOAT,
    COW,
    PIG,
    CHICK,
    FROG,
    TURTLE,
    CAT,
    WOLF,
    FOAL
};
constexpr int bridgeSide = 8;
struct Habitat {
    int x, y, z, species, roam;
    int pondX, pondY, swim;
    int home, variant;
    int guest, gx, gy, gz;
    int trail, crest, bank;
    bool pasture(int u, int v) const {
        return guest >= 0 && abs(gx - u) <= 10 && abs(gy - v) <= 9;
    }
    bool meadow(int u, int v) const {
        return (species < OTTER || species >= GOAT) && layout != FALLS && abs(x - u) <= roam + 10 &&
               abs(y - v) <= 11;
    }
    bool channel(int u, int v) const {
        int reach = swim == 6 ? 11 : 6;
        return swim && abs(u - pondX) <= swim + reach && abs(v - pondY) <= 11;
    }
} site;
bool animated;
void locate(unsigned code) {
    int species = snow ? ARCTIC : dry ? FENNEC : pink ? HARE : autumn ? RED : SHEEP;
    site = {};
    site.home = -1;
    site.variant = (code >> 12) % 7;
    site.trail = 20 + (code >> 4) % 15;
    site.crest = 43 + (code >> 8) % 18;
    site.bank = (code >> 16) % 4;
    site.guest = -1;
    auto guest = [](int id, int x, int y, int z) {
        site.guest = id;
        site.gx = x;
        site.gy = y;
        site.gz = z;
    };
    site.species = species;
    site.roam = 5;
    switch (layout) {
    case GARDEN:
        site.x = min(96, plan.cabin + 22);
        site.y = 42;
        site.z = 28;
        if (mode == 0)
            site.species = PANDA;
        guest((pink || site.variant % 2) ? CAT : HARE, min(113, plan.cabin + 32), 68, 28);
        break;
    case GROVE:
        site.species = FINCH;
        site.x = 72;
        site.y = 95;
        site.z = 69;
        guest(snow ? ARCTIC : site.variant % 2 ? HARE : RED, 87, 29, 32);
        break;
    case ALPINE:
        site.x = 63;
        site.y = 23;
        site.species = snow ? ARCTIC : dry ? FENNEC : site.variant % 2 ? WOLF : GOAT;
        guest((dry || site.species == GOAT) ? HARE : GOAT, 98, 76, 56);
        site.z = 24;
        break;
    case ARCH:
        site.x = 100;
        guest(snow ? ARCTIC : dry ? HARE : GOAT, 33, 49, 24);
        site.y = 37;
        site.z = 20;
        break;
    case FARMS:
        site.x = 32;
        site.y = 44;
        site.z = 24;
        // Share the farm trail and resolve the same herd in both renderers.
        site.species = site.variant % 2 ? COW : SHEEP;
        if (site.species == COW && code % 3 == 1)
            site.species = FOAL;

        guest(site.variant % 3 ? CHICK : PIG, 105, 39, 24);
        break;
    case CAPE:
        site.species = OTTER;
        // The pup sits on the foredeck of the sailboat, away from the mast.
        site.x = 72;
        site.y = 24;
        site.z = 18;
        guest(snow ? ARCTIC : TURTLE, 112, 42, 16);
        break;
    case LAKE:
        site.species = DUCK;
        site.pondX = site.x = 78;
        site.pondY = site.y = 66;
        site.z = 15;
        site.swim = 11;
        guest(snow ? WOLF : dry ? HARE : FROG, 105, 45, 16);
        break;
    case FALLS:
        site.x = river(plan.bridge);
        site.y = plan.bridge;
        site.z = 29;
        site.roam = 8;
        site.species = plan.shape % 2 ? RED : SHEEP;
        if (snow)
            site.species = ARCTIC;
        if (dry)
            site.species = FENNEC;
        site.pondX = river(17);
        site.pondY = 17;
        site.swim = 6;
        break;
    }
}

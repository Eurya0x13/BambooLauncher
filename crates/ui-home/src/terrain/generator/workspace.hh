constexpr int S = 144, H = 164;
constexpr int W = 768, T = 720, SS = 2;
using OccWord = unsigned long long;

// One bit per exposed cell. Iterate the voxel storage once in row order,
// then enumerate only visible cells in the same plane order as the demo.
struct Row {
    using Word = unsigned long long;
    Word bits[(H + 63) / 64];

    void set(int u) {
        bits[u / 64] |= Word(1) << (u % 64);
    }

    bool test(int u) const {
        return bits[u / 64] & (Word(1) << (u % 64));
    }

    void erase(int u) {
        bits[u / 64] &= ~(Word(1) << (u % 64));
    }
};

// The camera stays above the horizon. Keep cave roofs in the voxel field
// for lighting, but never build their downward-facing surfaces.
struct Exposure {
    Row sides[4][S][H];
    Row roof[H][S];

    void collect();
};

// Anonymous pages start zeroed. Mesh generation and painting touch different
// members, so avoid value-initializing the entire mapping on either path.
struct Workspace {
    int a[H][S][S];
    unsigned char kinds[H][S][S];
    unsigned char sunMap[3][340][310];
    int tops[S][S];
    OccWord occ[H][S][3];
    Exposure visible;
    unsigned char packed[180000 * 17];
    unsigned buffer[T * W * SS * SS];
    unsigned pixels[T * W];
};

static Workspace *work;

extern "C" bool bamboo_island_begin() {
#ifdef _WIN32
    void *data = VirtualAlloc(nullptr, sizeof(Workspace), MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    if (!data)
        return false;
#else
    void *data = mmap(nullptr, sizeof(Workspace), PROT_READ | PROT_WRITE,
                      MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (data == MAP_FAILED)
        return false;
#endif
    work = new (data) Workspace;
    return true;
}

extern "C" void bamboo_island_end() {
#ifdef _WIN32
    VirtualFree(work, 0, MEM_RELEASE);
#else
    munmap(work, sizeof(Workspace));
#endif
    work = nullptr;
}

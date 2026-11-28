#include "PackedTextureUpload.h"
#include "TextureUploadBoxes.h"

#include <cassert>
#include <iostream>
#include <vector>

namespace packed = MobileGL::MG_Backend::DirectGLES::TextureImpl::PackedTextureUpload;
namespace boxes = MobileGL::MG_Backend::DirectGLES::TextureImpl::TextureUploadBoxes;

static void atlasReplay() {
    constexpr int atlasWidth = 1024;
    constexpr int atlasHeight = 512;
    constexpr int levels = 5;
    const int rects[][4] = {
        {272, 416, 16, 16},
        {80, 288, 16, 16},
        {64, 480, 32, 16},
        {512, 128, 16, 16},
    };
    std::array<std::vector<std::uint8_t>, levels> shadow;
    std::array<std::vector<std::uint8_t>, levels> original;
    std::array<std::vector<std::uint8_t>, levels> expected;
    packed::Batch batch;
    std::uint64_t unionTexels = 0;
    for (int level = 0; level < levels; ++level) {
        const auto pitch = packed::BytesPerTexel * (atlasWidth >> level);
        const auto size = pitch * (atlasHeight >> level);
        shadow[level].resize(size);
        for (std::size_t i = 0; i < size; ++i) {
            shadow[level][i] = static_cast<std::uint8_t>(i * 151 + (i / pitch) * 17 + level);
        }
        original[level].assign(size, 91);
        expected[level] = original[level];
        unionTexels += (464 >> level) * (368 >> level);
        for (const auto& rect : rects) {
            const int x = rect[0] >> level, y = rect[1] >> level;
            const int width = rect[2] >> level, height = rect[3] >> level;
            const auto offset = y * pitch + x * packed::BytesPerTexel;
            const auto* pixels = shadow[level].data() + offset;
            batch.regions[batch.count++] = {pixels, pitch, level, x, y, width, height};
            for (int row = 0; row < height; ++row) {
                std::memcpy(expected[level].data() + offset + row * pitch, pixels + row * pitch,
                            width * packed::BytesPerTexel);
            }
        }
    }

    assert(unionTexels * packed::BytesPerTexel == 909788);
    assert(packed::Pack(batch, unionTexels));
    assert(batch.ByteSize() >= 6820 && batch.ByteSize() <= 8192);
    std::vector<std::uint8_t> page(batch.ByteSize());
    std::vector<bool> occupied(batch.width * batch.height);
    packed::WritePage(batch, page.data());
    for (std::size_t i = 0; i < batch.count; ++i) {
        const auto& region = batch.regions[i];
        const auto offset = batch.offsets[i];
        assert(offset.x >= 0 && offset.x + region.width <= batch.width);
        assert(offset.y >= 0 && offset.y + region.height <= batch.height);
        const auto pitch = packed::BytesPerTexel * (atlasWidth >> region.level);
        auto* dest = original[region.level].data() + region.y * pitch + region.x * packed::BytesPerTexel;
        for (int row = 0; row < region.height; ++row) {
            const auto pixel = (offset.y + row) * batch.width + offset.x;
            std::memcpy(dest + row * pitch, page.data() + pixel * packed::BytesPerTexel,
                        region.width * packed::BytesPerTexel);
            for (int column = 0; column < region.width; ++column) {
                assert(!occupied[pixel + column]);
                occupied[pixel + column] = true;
            }
        }
    }
    assert(original == expected);
    std::cout << batch.count << " atlas regions packed into " << batch.ByteSize() << " bytes\n";
}

static void rejectsExpensiveOrUnsupportedBatches() {
    const std::uint8_t sample = 0;
    packed::Batch batch;
    batch.regions[0] = {&sample, 64, 0, 0, 0, 16, 16};
    batch.regions[1] = {&sample, 64, 0, 16, 0, 16, 16};
    batch.count = 2;
    assert(!packed::Pack(batch, 512));
    batch.count = 1;
    assert(!packed::Pack(batch, 65536));
    batch.count = 2;
    batch.regions[0].width = packed::PageSide + 1;
    assert(!packed::Pack(batch, 65536));
    batch.regions[0].width = packed::PageSide;
    batch.regions[0].height = packed::PageSide;
    assert(!packed::Pack(batch, 65536));
}

static void splitMipUploads() {
    constexpr int atlasWidth = 1024;
    constexpr int atlasHeight = 512;
    // Eight sprite writes across five mips exceed the shared page's region cap.
    // The two groups are separated vertically and overlap on X.
    constexpr boxes::Box sprites[] = {
        {68, 304, 84, 320}, {224, 16, 240, 32}, {80, 0, 96, 16}, {192, 384, 224, 400},
        {96, 32, 112, 48}, {60, 336, 76, 352}, {192, 16, 208, 32}, {112, 352, 128, 368},
    };
    constexpr std::size_t count = std::size(sprites);
    static_assert(count * 5 > packed::MaxRegions);
    for (int level = 0; level < 5; ++level) {
        const int width = atlasWidth >> level, height = atlasHeight >> level;
        std::vector<std::uint32_t> before(static_cast<std::size_t>(width) * height);
        for (std::size_t i = 0; i < before.size(); ++i) before[i] = 0x7fcc4321u ^ (i * 513);
        auto shadow = before;
        auto actual = before;
        std::array<boxes::Box, boxes::MaxRegions> footprint;
        const auto shift = [level](boxes::Box rect) {
            return boxes::Box{rect.left >> level, rect.top >> level, rect.right >> level, rect.bottom >> level};
        };
        auto bounds = shift(sprites[0]);
        for (std::size_t i = 0; i < count; ++i) {
            const auto rect = shift(sprites[i]);
            footprint[i] = rect;
            bounds = boxes::Union(bounds, rect);
            for (int y = rect.top; y < rect.bottom; ++y) {
                for (int x = rect.left; x < rect.right; ++x) {
                    shadow[y * width + x] ^= (0xffeedd11u + i);
                }
            }
        }

        const auto plan = boxes::Split(bounds, footprint, count);
        const auto upload = [&](boxes::Box rect) {
            assert(rect.left >= 0 && rect.top >= 0 && rect.right <= width && rect.bottom <= height);
            for (int y = rect.top; y < rect.bottom; ++y) {
                const auto offset = y * width + rect.left;
                std::copy_n(shadow.data() + offset, rect.right - rect.left, actual.data() + offset);
            }
        };
        if (level < 2) {
            assert(plan);
            const auto& [first, second] = *plan;
            assert(first.bottom < second.top);
            assert(first.Texels() + second.Texels() <= bounds.Texels() / 2);
            upload(first);
            upload(second);
        } else {
            assert(!plan);
            upload(bounds);
        }
        assert(actual == shadow);
    }
}

static void splitForSeparatedWritesOnly() {
    std::array<boxes::Box, boxes::MaxRegions> footprint;
    const boxes::Box full{0, 0, 1024, 512};
    footprint[0] = {0, 0, 16, 512};
    footprint[1] = {1008, 0, 1024, 512};
    footprint[2] = footprint[0]; // Repeated writes to the same sprite.
    auto plan = boxes::Split(full, footprint, 3);
    assert(plan && (*plan)[0].Texels() + (*plan)[1].Texels() == 32 * 512);

    footprint[0] = {0, 0, 512, 512};
    footprint[1] = {512, 0, 1024, 512};
    assert(!boxes::Split(full, footprint, 2));
    footprint[0] = {0, 0, 600, 512};
    footprint[1] = {400, 0, 1024, 512};
    assert(!boxes::Split(full, footprint, 2));
    assert(!boxes::Split(full, footprint, 0));
    assert(!boxes::Split(full, footprint, boxes::MaxRegions + 1));
}

int main() {
    atlasReplay();
    rejectsExpensiveOrUnsupportedBatches();
    splitMipUploads();
    splitForSeparatedWritesOnly();
}

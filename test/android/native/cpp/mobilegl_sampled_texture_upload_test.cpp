#include "DrawTextureReads.h"

#include <cassert>

using MobileGL::MG_Backend::DirectGLES::TextureImpl::DrawTextureReads;

int main() {
    constexpr auto atlasLifetime = 0x10000005cULL;
    constexpr auto recreatedAtlasLifetime = 0x20000005cULL;
    constexpr auto unrelatedLifetime = 7u;
    DrawTextureReads reads;

    assert(!reads.NeedsSamplerWalk(0, 0));
    assert(!reads.WasRead(atlasLifetime));

    // Initial uploads and textures that only became bound can use the unpack ring.
    reads.BindFramebuffer(3);
    assert(reads.NeedsSamplerWalk(0, 0));
    assert(!reads.WasRead(atlasLifetime));
    reads.NoteRead(atlasLifetime);
    reads.RecordSamplerWalk(0, 0);
    assert(!reads.NeedsSamplerWalk(0, 0));
    assert(reads.WasRead(atlasLifetime));
    assert(!reads.WasRead(unrelatedLifetime));
    assert(!reads.WasRead(recreatedAtlasLifetime));

    // Changing shader bindings does not discard reads from older draws in the batch.
    assert(reads.NeedsSamplerWalk(0, 1));
    reads.NoteRead(unrelatedLifetime);
    reads.RecordSamplerWalk(0, 1);
    assert(reads.WasRead(atlasLifetime));
    assert(reads.WasRead(unrelatedLifetime));

    // Driver binding shadows can be re-established, without switching draw targets.
    reads.BindFramebuffer(3);
    reads.DeleteFramebuffer(6);
    assert(!reads.NeedsSamplerWalk(0, 1));
    assert(reads.WasRead(atlasLifetime));
    assert(reads.NeedsSamplerWalk(1, 1));

    DrawTextureReads otherContext;
    otherContext.BindFramebuffer(3);
    assert(!otherContext.WasRead(atlasLifetime));
    assert(otherContext.NeedsSamplerWalk(0, 1));

    reads.EndBatch();
    assert(reads.NeedsSamplerWalk(0, 1));
    assert(!reads.WasRead(atlasLifetime));
    reads.NoteRead(recreatedAtlasLifetime);
    assert(reads.WasRead(recreatedAtlasLifetime));
    assert(!reads.WasRead(atlasLifetime));

    reads.BindFramebuffer(6);
    assert(!reads.WasRead(recreatedAtlasLifetime));
    reads.NoteRead(recreatedAtlasLifetime);
    reads.DeleteFramebuffer(6);
    assert(!reads.NeedsSamplerWalk(0, 1));
    assert(!reads.WasRead(recreatedAtlasLifetime));
    reads.BindFramebuffer(6);
    assert(reads.NeedsSamplerWalk(0, 1));
    assert(!reads.WasRead(recreatedAtlasLifetime));
}

#include "DrawTextureReads.h"

#include <cassert>

using MobileGL::MG_Backend::DirectGLES::TextureImpl::DrawTextureReads;

int main() {
    constexpr auto atlas = 92u;
    constexpr auto unrelated = 7u;
    DrawTextureReads reads;
    assert(!reads.NeedsSamplerWalk(0, 0));
    assert(!reads.WasRead(atlas, 1));

    // Initial uploads and textures that only became bound can use the unpack ring.
    reads.BindFramebuffer(3);
    assert(reads.NeedsSamplerWalk(0, 0));
    assert(!reads.WasRead(atlas, 1));
    reads.NoteRead(atlas, 1);
    reads.RecordSamplerWalk(0, 0);
    assert(!reads.NeedsSamplerWalk(0, 0));
    assert(reads.WasRead(atlas, 1));
    assert(!reads.WasRead(unrelated, 1));
    assert(!reads.WasRead(atlas, 2));

    // Changing shader bindings does not discard reads from older draws in the batch.
    assert(reads.NeedsSamplerWalk(0, 1));
    reads.NoteRead(unrelated, 1);
    reads.RecordSamplerWalk(0, 1);
    assert(reads.WasRead(atlas, 1));
    assert(reads.WasRead(unrelated, 1));

    // Driver binding shadows can be re-established, without switching draw targets.
    reads.BindFramebuffer(3);
    reads.DeleteFramebuffer(6);
    assert(!reads.NeedsSamplerWalk(0, 1));
    assert(reads.WasRead(atlas, 1));
    assert(reads.NeedsSamplerWalk(1, 1));

    DrawTextureReads otherContext;
    otherContext.BindFramebuffer(3);
    assert(!otherContext.WasRead(atlas, 1));
    assert(otherContext.NeedsSamplerWalk(0, 1));

    reads.EndBatch();
    assert(reads.NeedsSamplerWalk(0, 1));
    assert(!reads.WasRead(atlas, 1));
    reads.NoteRead(atlas, 2);
    assert(reads.WasRead(atlas, 2));
    assert(!reads.WasRead(atlas, 1));

    reads.BindFramebuffer(6);
    assert(!reads.WasRead(atlas, 2));
    reads.NoteRead(atlas, 2);
    reads.DeleteFramebuffer(6);
    assert(!reads.NeedsSamplerWalk(0, 1));
    assert(!reads.WasRead(atlas, 2));
    reads.BindFramebuffer(6);
    assert(reads.NeedsSamplerWalk(0, 1));
    assert(!reads.WasRead(atlas, 2));
}

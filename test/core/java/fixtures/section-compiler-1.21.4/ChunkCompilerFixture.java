import java.nio.ByteBuffer;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.HexFormat;

/** Executes the official 1.21.4 section compiler with synthetic block and model data. */
public final class ChunkCompilerFixture {
    private static final int SIZE = 16 * 16 * 16;
    private static final int MIN_X = -32;
    private static final int MIN_Y = -64;
    private static final int MIN_Z = 16;

    private static final class Region extends gpk {
        final dwy[] states = new dwy[SIZE];
        final boolean mixed;
        final duh chest;
        int visited;

        Region(boolean mixed) {
            super(null, 0, 0, new gpj[0]);
            this.mixed = mixed;
            Arrays.fill(states, djp.a.m());
            for (int index = 0; index < SIZE; index += 7) {
                states[index] = index % 2 == 0 ? djp.nD.m() : djp.nE.m();
            }
            if (mixed) {
                for (int z = 0; z < 16; z++) {
                    for (int y = 0; y < 16; y++) {
                        states[y * 256 + z * 16 + 8] = djp.b.m();
                    }
                }
                states[1] = djp.J.m();
                states[2] = djp.aX.m();
                states[3] = djp.cD.m();
            }
            chest = mixed ? new duh(new ji(MIN_X + 3, MIN_Y, MIN_Z), states[3]) : null;
        }

        @Override
        public dwy a_(ji pos) {
            int index = visited++;
            if (pos.u() != MIN_X + (index & 15) || pos.v() != MIN_Y + (index >> 4 & 15)
                    || pos.w() != MIN_Z + (index >> 8)) {
                throw new AssertionError("block traversal order at index " + index);
            }
            return states[(pos.u() & 15) + (pos.v() & 15) * 256 + (pos.w() & 15) * 16];
        }

        @Override
        public dua c_(ji pos) {
            return mixed && pos.u() == MIN_X + 3 && pos.v() == MIN_Y && pos.w() == MIN_Z ? chest : null;
        }
    }

    private static final class Renderer extends gnd {
        int blocks;
        int fluids;

        Renderer() {
            super(null, () -> null, null);
        }

        @Override
        public void a(dwy state, ji pos, dfl level, ffv pose, ffz out, boolean cull, azh random) {
            blocks++;
            quad(pos, out, 255);
        }

        @Override
        public void a(ji pos, dfl level, ffz out, dwy state, eta fluid) {
            fluids++;
            quad(pos, out, 100);
        }

        private void quad(ji pos, ffz out, int color) {
            for (int i = 0; i < 4; i++) {
                out.a((float) (pos.u() + i / 2), (float) pos.v(), (float) (pos.w() + i % 2))
                        .a(color, color, color, 255).a(0.5f, 0.5f).b(240, 240).b(0.0f, 1.0f, 0.0f);
            }
        }
    }

    private static final class EntityRenderer extends gok {
        EntityRenderer() {
            super(null, () -> null, null, null, null, null);
        }

        @Override
        public <E extends dua> gol<E> a(E entity) {
            return (value, tickDelta, pose, buffers, light, overlay) -> {};
        }
    }

    public static void main(String[] args) throws Exception {
        ab.a();
        akx.a();
        verifySection(false);
        verifySection(true);
    }

    private static void verifySection(boolean mixed) throws Exception {
        var renderer = new Renderer();
        var section = new gpm(renderer, new EntityRenderer());
        var region = new Region(mixed);
        try (var buffers = new gmm()) {
            var result = section.a(kk.a(MIN_X / 16, MIN_Y / 16, MIN_Z / 16), region, fgd.a, buffers);
            try {
                check(region.visited == SIZE, "visited " + region.visited + " of " + SIZE + " blocks");
                check(result.a.size() + result.b.size() == (mixed ? 1 : 0), "block entity result");
                check(mixed ? renderer.blocks >= 257 : renderer.blocks == 0, "model render calls: " + renderer.blocks);
                check(renderer.fluids == (mixed ? 1 : 0), "fluid render calls");
                check(result.c.isEmpty() != mixed, "mesh result");
                var hash = MessageDigest.getInstance("SHA-256");
                for (var layer : gmj.Q()) {
                    ffu mesh = result.c.get(layer);
                    if (mesh != null) {
                        ByteBuffer vertices = mesh.a().duplicate();
                        check(vertices.remaining() % 32 == 0, "unexpected block vertex format");
                        while (vertices.hasRemaining()) {
                            // The block format ends with an unused, uninitialized padding byte.
                            for (int i = 0; i < 31; i++) hash.update(vertices.get());
                            vertices.get();
                        }
                        ByteBuffer indices = mesh.b();
                        if (indices != null) hash.update(indices.duplicate());
                    }
                }
                for (var first : jn.values()) {
                    for (var second : jn.values()) hash.update((byte) (result.d.a(first, second) ? 1 : 0));
                }
                akx.a("CHUNK_OUTPUT mixed=" + mixed + " blocks=" + renderer.blocks + " fluids=" + renderer.fluids
                        + " entities=" + (result.a.size() + result.b.size()) + " meshes=" + result.c.size()
                        + " hash=" + HexFormat.of().formatHex(hash.digest()));
            } finally {
                result.a();
            }
        }
    }

    private static void check(boolean value, String message) {
        if (!value) throw new AssertionError(message);
    }
}

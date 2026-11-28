import java.io.DataOutputStream;
import java.lang.reflect.Proxy;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.ArrayList;
import net.minecraft.client.renderer.state.level.QuadParticleRenderState;
import org.joml.Quaternionf;
import com.mojang.blaze3d.vertex.VertexConsumer;
import com.mojang.blaze3d.vertex.BufferBuilder;
import com.mojang.blaze3d.vertex.ByteBufferBuilder;
import com.mojang.blaze3d.vertex.DefaultVertexFormat;
import com.mojang.blaze3d.vertex.MeshData;

/** Compares both the packed buffer and the fallback consumer on the official client. */
public final class ParticleQuadVerticesTest {
    public static void main(String[] args) throws Exception {
        var renderer = new QuadParticleRenderState();
        boolean patched = Arrays.stream(BufferBuilder.class.getDeclaredMethods())
                .anyMatch(method -> method.getName().equals("bamboo$reserveParticleQuad"));
        if (patched != Boolean.parseBoolean(args[0])) throw new AssertionError("Unexpected particle patch state");
        var render = renderer.getClass().getDeclaredMethod("renderRotatedQuad", VertexConsumer.class,
                float.class, float.class, float.class, float.class, float.class, float.class, float.class,
                float.class, float.class, float.class, float.class, float.class, int.class, int.class);
        render.setAccessible(true);
        try (var stream = new DataOutputStream(Files.newOutputStream(Path.of(args[1])));
                var storage = new ByteBufferBuilder(32)) {
            var constructor = BufferBuilder.class.getConstructors()[0];
            Object quads = constructor.getParameterTypes()[1].getField("QUADS").get(null);
            var packed = (BufferBuilder) constructor.newInstance(storage, quads, DefaultVertexFormat.class.getField("PARTICLE").get(null));
            if (patched) {
                var scratch = BufferBuilder.class.getDeclaredField("bamboo$particleScratch");
                scratch.setAccessible(true);
                if (scratch.get(packed) == null) throw new AssertionError("Particle buffer fell back");
            }
            VertexConsumer fallback = (VertexConsumer) Proxy.newProxyInstance(VertexConsumer.class.getClassLoader(),
                    new Class<?>[] { VertexConsumer.class }, (proxy, method, parameters) -> {
                        stream.writeUTF(method.getName());
                        for (Object value : parameters) {
                            stream.writeInt(value instanceof Float f ? Float.floatToRawIntBits(f) : (int) value);
                        }
                        return proxy;
                    });
            var camera = new Quaternionf().rotationYXZ(-.57f, .742f, 0f);
            var roll = new Quaternionf(camera).rotateZ(.377f);
            var orientations = new ArrayList<>(Arrays.asList(new Quaternionf(),
                    new Quaternionf(-0f, 0f, 0f, 1f), new Quaternionf(.13f, -.49f, .212f, .71f), camera, roll, camera, roll));
            for (int i = 0; i < 24; i++) orientations.add(new Quaternionf(camera).rotateZ(i * .07f));
            for (var rotation : orientations) {
                for (float[] pos : new float[][] {{0f, -0f, 0f}, {.01934f, -12.7f, 4.2f}, {1_000f, 271f, -24f}}) {
                    for (var writer : new VertexConsumer[] {packed, fallback}) {
                        render.invoke(renderer, writer, pos[0], pos[1], pos[2], rotation.x, rotation.y, rotation.z,
                                rotation.w, .781f, .135f, .859f, .375f, .971f, 0x81a4bf0f, 0xf00023);
                    }
                }
            }
            try (MeshData mesh = packed.buildOrThrow()) {
                int vertices = orientations.size() * 3 * 4;
                int count = mesh.drawState().vertexCount();
                var data = mesh.vertexBuffer();
                if (count != vertices || data.remaining() != count * 28) throw new AssertionError("Incomplete particle buffer");
                var bytes = new byte[data.remaining()];
                data.get(bytes);
                stream.write(bytes);
            }
        }
    }
}

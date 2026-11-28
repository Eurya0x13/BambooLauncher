import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.blaze3d.vertex.VertexConsumer;
import com.mojang.blaze3d.vertex.BufferBuilder;
import com.mojang.blaze3d.vertex.ByteBufferBuilder;
import com.mojang.blaze3d.vertex.DefaultVertexFormat;
import com.mojang.blaze3d.vertex.MeshData;
import java.io.DataOutputStream;
import java.lang.reflect.Proxy;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.EnumSet;
import java.util.List;
import java.util.Set;
import java.util.function.Consumer;
import net.minecraft.client.model.geom.ModelPart;
import net.minecraft.core.Direction;
import org.joml.Quaternionf;

/** Compare the exact vertex stream from an official named client with and without the agent. */
public final class CubeCornerVerticesTest {
    public static void main(String[] args) throws Exception {
        boolean patched = false;
        for (var field : ModelPart.Vertex.class.getDeclaredFields()) {
            if (field.isSynthetic() && field.getName().startsWith("bamboo$corner")) patched = true;
        }
        if (patched != Boolean.parseBoolean(args[0])) throw new AssertionError("Unexpected corner patch state");
        if (patched && java.util.Arrays.stream(ModelPart.Cube.class.getDeclaredMethods())
                .noneMatch(method -> method.getName().equals("bamboo$prepareCubeCorners"))) {
            throw new AssertionError("Missing the shared corner table");
        }
        try (var stream = new DataOutputStream(Files.newOutputStream(Path.of(args[1])))) {
            for (boolean mirror : new boolean[] { false, true }) {
                for (float width : new float[] { 4.125f, 0f, -0f }) {
                    for (Set<Direction> faces : List.of(EnumSet.allOf(Direction.class),
                            EnumSet.of(Direction.NORTH, Direction.UP), EnumSet.of(Direction.SOUTH),
                            EnumSet.noneOf(Direction.class))) {
                        ModelPart.Cube cube = cube(mirror, width, faces);
                        for (PoseStack pose : new PoseStack[] { new PoseStack(), transformed() }) {
                            int[] count = { 0 };
                            cube.compile(pose.last(), recorder(stream, values -> count[0]++),
                                    0x01023344, 0x12345678, 0x91abcdef);
                            if (count[0] != 4 * faces.size()) throw new AssertionError("Incorrect vertex count");
                            stream.writeInt(count[0]);
                            recordBuffer(stream, cube, pose, count[0]);
                        }
                    }
                }
            }
            checkNestedAndExceptionalCalls(stream);
        }
    }

    private static void recordBuffer(DataOutputStream stream, ModelPart.Cube cube, PoseStack pose, int vertices)
            throws Exception {
        try (var storage = new ByteBufferBuilder(32)) {
            var constructor = BufferBuilder.class.getConstructors()[0];
            Object quads = constructor.getParameterTypes()[1].getField("QUADS").get(null);
            var builder = (BufferBuilder) constructor.newInstance(storage, quads, DefaultVertexFormat.class.getField("ENTITY").get(null));
            cube.compile(pose.last(), builder, 0x01023344, 0x12345678, 0x91abcdef);
            try (MeshData mesh = builder.build()) {
                if (vertices == 0 && mesh == null) return;
                if (mesh == null || mesh.drawState().vertexCount() != vertices) {
                    throw new AssertionError("Incorrect native vertex count");
                }
                var data = mesh.vertexBuffer();
                var bytes = new byte[data.remaining()];
                data.get(bytes);
                stream.write(bytes);
            }
        }
    }

    private static ModelPart.Cube cube(boolean mirror, float width, Set<Direction> faces) {
        return new ModelPart.Cube(7, 13, -0f, 6.25f, -19.375f, width, 2.375f, 11.625f,
                -.09375f, .0625f, .1875f, mirror, 64, 128, faces);
    }

    private static PoseStack transformed() {
        var pose = new PoseStack();
        pose.translate(-.023f, -1.019f, 4.733f);
        pose.rotate(new Quaternionf().rotationXYZ(.2f, -.6f, 1.4f));
        pose.scale(-.75f, 2.17f, .081f);
        return pose;
    }

    private static VertexConsumer recorder(DataOutputStream stream, Consumer<Object[]> handler) {
        return (VertexConsumer) Proxy.newProxyInstance(VertexConsumer.class.getClassLoader(),
                new Class<?>[] { VertexConsumer.class }, (proxy, method, values) -> {
                    if (!method.getName().equals("addVertex") || values.length != 11) {
                        throw new AssertionError("Unexpected vertex sink " + method);
                    }
                    handler.accept(values);
                    for (Object value : values) {
                        stream.writeInt(value instanceof Float position ? Float.floatToRawIntBits(position) : (int) value);
                    }
                    return null;
                });
    }

    private static void checkNestedAndExceptionalCalls(DataOutputStream stream) {
        ModelPart.Cube outer = cube(false, 4f, EnumSet.allOf(Direction.class));
        ModelPart.Cube inner = cube(true, 7f, EnumSet.of(Direction.NORTH));
        var first = new boolean[] { true };
        outer.compile(transformed().last(), recorder(stream, values -> {
            if (first[0]) {
                first[0] = false;
                inner.compile(new PoseStack().last(), recorder(stream, ignored -> {}), 1, 2, 3);
            }
        }), 4, 5, 6);
        var stop = new IllegalStateException("synthetic consumer failure");
        try {
            outer.compile(new PoseStack().last(), recorder(stream, values -> { throw stop; }), 7, 8, 9);
            throw new AssertionError("Consumer exception disappeared");
        } catch (IllegalStateException failure) {
            if (failure != stop) throw failure;
        }
        outer.compile(transformed().last(), recorder(stream, ignored -> {}), 10, 11, 12);
    }
}

package dev.bamboo.qa;

import static dev.bamboo.terrain.asm.Opcodes.*;
import dev.bamboo.terrain.asm.ClassWriter;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import org.joml.Quaternionf;

/** Uses the official 1.21.4 render method with a synthetic particle's fixed attributes. */
public final class LegacyParticleVertices {
    public static void main(String[] args) throws Exception {
        Class<?> base = Class.forName("gjv");
        Class<?> particle = Class.forName("gji");
        Class<?> consumer = Class.forName("ffz");
        Class<?> buffer = Class.forName("ffq");
        Class<?> storage = Class.forName("ffs");
        Class<?> format = Class.forName("fft");
        Class<?> mode = Class.forName("fga$c");
        Object emitter = fixture().getConstructor().newInstance();
        setFloat(base, emitter, "D", .813f);
        Method render = base.getDeclaredMethod("a", consumer, Quaternionf.class, float.class, float.class, float.class, float.class);
        render.setAccessible(true);
        Object writerBacking = storage.getConstructor(int.class).newInstance(32);
        try (var memory = (AutoCloseable) writerBacking) {
            Object builder = buffer.getConstructors()[0].newInstance(writerBacking, mode.getField("h").get(null), format.getField("d").get(null));
            if (Boolean.parseBoolean(args[0])) {
                Field scratch = buffer.getDeclaredField("bamboo$particleScratch");
                scratch.setAccessible(true);
                if (scratch.get(builder) == null) throw new AssertionError("Particle writer fell back");
            }
            for (int i = 0; i < 30; i++) {
                setFloat(particle, emitter, "v", i / 29f);
                setFloat(particle, emitter, "w", i % 6 * .239f);
                setFloat(particle, emitter, "x", i - 2.7f);
                setFloat(particle, emitter, "y", i * -.031f);
                render.invoke(emitter, builder, new Quaternionf().rotationXYZ(i*.013f, -.35f, .82f),
                        i*.03f, -.27f, 0.3f, .11f);
            }
            Object mesh = buffer.getDeclaredMethod("b").invoke(builder);
            try (var handle = (AutoCloseable) mesh) {
                ByteBuffer bytes = (ByteBuffer) mesh.getClass().getDeclaredMethod("a").invoke(mesh);
                if (bytes.remaining() != 30 * 4 * 28) throw new AssertionError("Incomplete particle quad");
                byte[] output = new byte[bytes.remaining()];
                bytes.get(output);
                Files.write(Path.of(args[1]), output);
            }
        }
    }

    private static Class<?> fixture() throws IllegalAccessException {
        var bytecode = new ClassWriter(ClassWriter.COMPUTE_MAXS);
        bytecode.visit(V17, ACC_PUBLIC | ACC_FINAL, "dev/bamboo/qa/FixtureParticle", null, "gjv", null);
        var init = bytecode.visitMethod(ACC_PUBLIC, "<init>", "()V", null, null);
        init.visitVarInsn(ALOAD, 0);
        init.visitInsn(ACONST_NULL);
        for (int axis = 0; axis < 3; axis++) init.visitInsn(DCONST_0);
        init.visitMethodInsn(INVOKESPECIAL, "gjv", "<init>", "(Lgga;DDD)V", false);
        init.visitInsn(RETURN);
        init.visitMaxs(0, 0);
        init.visitEnd();
        for (int i = 0; i < 4; i++) {
            var attribute = bytecode.visitMethod(ACC_PUBLIC, String.valueOf((char) ('c' + i)), "()F", null, null);
            attribute.visitLdcInsn(i * .257f);
            attribute.visitInsn(FRETURN);
            attribute.visitMaxs(0, 0);
            attribute.visitEnd();
        }
        var light = bytecode.visitMethod(ACC_PUBLIC, "a", "(F)I", null, null);
        light.visitLdcInsn(0x12349967);
        light.visitInsn(IRETURN);
        light.visitMaxs(0, 0);
        light.visitEnd();
        bytecode.visitEnd();
        return MethodHandles.lookup().defineClass(bytecode.toByteArray());
    }

    private static void setFloat(Class<?> type, Object object, String field, float value) throws Exception {
        Field attribute = type.getDeclaredField(field);
        attribute.setAccessible(true);
        attribute.setFloat(object, value);
    }
}

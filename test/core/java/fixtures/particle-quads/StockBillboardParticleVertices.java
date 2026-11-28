package dev.bamboo.qa;

import static org.objectweb.asm.Opcodes.*;

import java.io.InputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.Arrays;
import java.util.Properties;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;

/** Runs the stock pre-quaternion particle writer with and without Bamboo's Java agent. */
public final class StockBillboardParticleVertices {
    private final Properties symbols = new Properties();

    public static void main(String[] args) throws Exception {
        StockBillboardParticleVertices fixture = new StockBillboardParticleVertices();
        try (InputStream input = Files.newInputStream(Paths.get(args[0]))) {
            fixture.symbols.load(input);
        }
        Files.write(Paths.get(args[2]), fixture.render(Boolean.parseBoolean(args[1])));
    }

    private byte[] render(boolean patched) throws Exception {
        Class<?> particle = type("particle");
        Class<?> buffer = type("buffer");
        Class<?> format = type("format");
        Class<?> camera = type("camera");
        Class<?> vector = type("vector");
        Object emitter = emitter(particle);
        Object writer = buffer.getConstructor(int.class).newInstance(65536);
        Object particleFormat = field(type("formats"), "formats.particle").get(null);
        buffer.getMethod(symbol("buffer.begin"), int.class, format).invoke(writer, 7, particleFormat);
        Method render = particle.getMethod(symbol("particle.render"), buffer, camera,
                float.class, float.class, float.class, float.class, float.class, float.class);
        String[] coordinates = {"prevX", "prevY", "prevZ", "x", "y", "z"};
        String[] colors = {"red", "green", "blue", "alpha"};
        field(particle, "particle.eye").set(null, vector.getConstructor(double.class, double.class, double.class)
                .newInstance(0.0, 0.6, 0.8));
        field(particle, "particle.offsetX").setDouble(null, 10.25);
        field(particle, "particle.offsetY").setDouble(null, -45.5);
        field(particle, "particle.offsetZ").setDouble(null, 7.125);
        float[] scratch = scratch();
        float[] rolls = {0f, -.5f, -0f, .825f};
        for (int sample = 0; sample < 96; sample++) {
            for (int i = 0; i < coordinates.length; i++) {
                field(particle, "particle." + coordinates[i]).setDouble(emitter, .0375 * sample * (i - 2.75));
            }
            for (int i = 0; i < colors.length; i++) {
                field(particle, "particle." + colors[i]).setFloat(emitter, ((sample + i * 7) % 37) / 36f);
            }
            field(particle, "particle.textureX").setInt(emitter, sample % 16);
            field(particle, "particle.textureY").setInt(emitter, sample / 16);
            field(particle, "particle.scale").setFloat(emitter, sample == 0 ? -0f : sample * .158f);
            field(particle, "particle.lastRoll").setFloat(emitter, -.137f + sample * .003f);
            float roll = rolls[sample % rolls.length];
            field(particle, "particle.roll").setFloat(emitter, roll);
            Arrays.fill(scratch, Float.NaN);
            render.invoke(emitter, writer, null, (sample % 8) * .125f, .2f - sample * .01f, .57f,
                    -.31f, sample * .007f, -.77f);
            if (Float.isNaN(scratch[0]) == (patched && roll == 0f)) {
                throw new AssertionError("Unexpected particle fast path at sample " + sample);
            }
        }
        buffer.getMethod(symbol("buffer.finish")).invoke(writer);
        ByteBuffer bytes = (ByteBuffer) buffer.getMethod(symbol("buffer.bytes")).invoke(writer);
        if (bytes.remaining() != 96 * 4 * 28) throw new AssertionError("Incomplete particle output");
        byte[] output = new byte[bytes.remaining()];
        bytes.get(output);
        return output;
    }

    private Object emitter(Class<?> particle) throws Exception {
        ClassWriter writer = new ClassWriter(ClassWriter.COMPUTE_MAXS);
        String name = "StockBillboardParticleFixture";
        writer.visit(V1_8, ACC_PUBLIC | ACC_FINAL, name, null, particle.getName().replace('.', '/'), null);
        MethodVisitor light = writer.visitMethod(ACC_PUBLIC, symbol("particle.light"), "(F)I", null, null);
        light.visitLdcInsn(0x00340076);
        light.visitInsn(IRETURN);
        light.visitMaxs(0, 0);
        light.visitEnd();
        writer.visitEnd();
        byte[] bytes = writer.toByteArray();
        Class<?> fixture = new ClassLoader(particle.getClassLoader()) {
            Class<?> define() { return defineClass(name, bytes, 0, bytes.length); }
        }.define();
        Class<?> unsafe = Class.forName("sun.misc.Unsafe");
        Field access = unsafe.getDeclaredField("theUnsafe");
        access.setAccessible(true);
        return unsafe.getMethod("allocateInstance", Class.class).invoke(access.get(null), fixture);
    }

    private static float[] scratch() throws ReflectiveOperationException {
        Class<?> type = Class.forName("dev.bamboo.terrain.ParticleQuadScratch");
        Field positioned = type.getDeclaredField("positioned");
        positioned.setAccessible(true);
        return (float[]) positioned.get(type.getMethod("current").invoke(null));
    }

    private Class<?> type(String key) throws ClassNotFoundException {
        return Class.forName(symbol(key));
    }

    private Field field(Class<?> type, String key) throws ReflectiveOperationException {
        Field field = type.getDeclaredField(symbol(key));
        field.setAccessible(true);
        return field;
    }

    private String symbol(String key) {
        String value = symbols.getProperty(key);
        if (value == null) throw new IllegalArgumentException("Missing symbol " + key);
        return value;
    }
}

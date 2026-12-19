package dev.bamboo.terrain;

import dev.bamboo.agent.FrameLimitHook;
import java.util.jar.JarFile;
import org.objectweb.asm.*;
import org.objectweb.asm.tree.*;

public final class FrameLimitHookTest extends ClassLoader implements Opcodes {
    private static final String MODERN = "net/minecraft/client/FramerateLimiter";
    private static boolean enabled, poll;

    public static boolean limitDisplayFps(int fps, boolean events) {
        if (fps != 90) throw new AssertionError();
        poll = events;
        return enabled;
    }

    private void check(String owner) throws Exception {
        ClassWriter writer = new ClassWriter(0);
        writer.visit(V1_8, ACC_PUBLIC, owner, null, "java/lang/Object", null);
        writer.visitField(ACC_PUBLIC | ACC_STATIC, "original", "I", null, null);
        MethodVisitor m = writer.visitMethod(ACC_PUBLIC | ACC_STATIC, "limitDisplayFPS", "(I)V",
                null, null);
        m.visitCode();
        m.visitVarInsn(ILOAD, 0);
        m.visitFieldInsn(PUTSTATIC, owner, "original", "I");
        m.visitInsn(RETURN);
        m.visitMaxs(1, 1);
        m.visitEnd();
        writer.visitEnd();
        byte[] patched = FrameLimitHook.transform(writer.toByteArray(), false);
        assert FrameLimitHook.transform(patched, false) == null;
        ClassNode node = new ClassNode();
        new ClassReader(patched).accept(node, 0);

        for (AbstractInsnNode insn : node.methods.get(0).instructions) {
            if (insn instanceof MethodInsnNode call && call.owner.equals(FrameLimitHook.BRIDGE))
                call.owner = Type.getInternalName(FrameLimitHookTest.class);
        }

        writer = new ClassWriter(0);
        node.accept(writer);
        byte[] code = writer.toByteArray();
        Class<?> c = defineClass(null, code, 0, code.length);
        enabled = true;
        c.getMethod("limitDisplayFPS", int.class).invoke(null, 90);
        assert poll == owner.equals(FrameLimitHook.RENDER);
        assert c.getField("original").getInt(null) == 0;
        enabled = false;
        c.getMethod("limitDisplayFPS", int.class).invoke(null, 90);
        assert c.getField("original").getInt(null) == 90;
    }

    public static void main(String[] args) throws Exception {
        assert !FrameLimiter.limitDisplayFps(60, false);
        FrameLimitHookTest test = new FrameLimitHookTest();
        test.check(MODERN);
        test.check(FrameLimitHook.RENDER);

        for (String file : args) {
            try (JarFile jar = new JarFile(file)) {
                int count = 0;
                for (String name : new String[]{MODERN, FrameLimitHook.RENDER}) {
                    var entry = jar.getEntry(name + ".class");
                    if (entry == null) continue;

                    try (var stream = jar.getInputStream(entry)) {
                        if (FrameLimitHook.transform(stream.readAllBytes(), true) != null) count++;
                    }
                }

                assert count == 1 : file;
            }
        }

        System.out.println("Frame limiter hooks passed, client jars=" + args.length);
    }
}

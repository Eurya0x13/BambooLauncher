package dev.bamboo.probe;

import java.io.InputStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.MessageDigest;
import java.security.ProtectionDomain;
import java.util.HashMap;
import java.util.HexFormat;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Handle;
import org.objectweb.asm.Opcodes;

/** Trace the verified vanilla 1.21.4 frame boundaries in an explicit QA launch. */
public final class FrameLifecycle {
    private static final String PROBE = "dev/bamboo/probe/FrameLifecycle";
    private static final String PACING = "dev/bamboo/probe/FramePacing";
    private static final String RENDER_SYSTEM = "com/mojang/blaze3d/systems/RenderSystem";
    private static final String CLIENT = "flk";
    private static final String RENDERER = "glq";
    private static final Map<String, String> CLASS_HASHES = Map.of(
            CLIENT, "d0249be7cb4ad6c325c3fc20f9cb0b603677e1d599494275f53c31a2b96dacc6",
            RENDERER, "0f48ef2950622e3bd97a0cda04497f167f7f0ad915d20c465def9c65419378ac");
    private static final int TICK_BEGIN = 0, TICK_END = 1;
    private static final int RENDER_BEGIN = 2, RENDER_END = 3;
    private static final int DRAW_READY = 4, FPS_LIMIT = 5;
    static final int PACING_CAP = 6, PACING_RECEIPT = 7;
    static final int LIMITER_ENTRY_US = 8, LIMITER_RETURN_US = 9;

    private FrameLifecycle() {}

    private static native int nativeVersion();

    private static native void enablePresentationTarget(boolean enabled);

    public static native void record(int event, int value);

    public static void recordLimit(int fps) {
        record(FPS_LIMIT, fps);
    }

    public static void premain(String unused, Instrumentation instrumentation) {
        try {
            ClassLoader gameLoader = ClassLoader.getSystemClassLoader();
            Map<String, byte[]> originals = new HashMap<>();
            Map<String, byte[]> replacements = new HashMap<>();
            boolean handoff = Boolean.getBoolean("bamboo.probe.pacingHandoff");
            boolean limiterTiming = Boolean.getBoolean("bamboo.probe.limiterTiming");

            if (limiterTiming && (!handoff || !Boolean.getBoolean("bamboo.probe.gameOwnsLimiter")))
                throw new IllegalArgumentException(
                        "limiter timing requires the game-owned pacing probe");

            Map<String, String> hashes = new HashMap<>(CLASS_HASHES);
            if (handoff) {
                hashes.put(RENDER_SYSTEM,
                        "693865bfa04ce30804e89659ce403cf92eab2b824503350007fee9896bd47730");
                hashes.put("fem",
                        "98ce4efc0db57bc3ff35dedb4c970bc7afacdd4f32371a74e5a5569dc6119888");
            }

            for (var entry : hashes.entrySet()) {
                String owner = entry.getKey();
                try (InputStream resource = gameLoader.getResourceAsStream(owner + ".class")) {
                    if (resource == null) {
                        throw new IllegalArgumentException("missing game class " + owner);
                    }

                    byte[] bytes = resource.readAllBytes();
                    byte[] hash = MessageDigest.getInstance("SHA-256").digest(bytes);

                    if (!HexFormat.of().formatHex(hash).equals(entry.getValue())) {
                        throw new IllegalArgumentException("unrecognized game class " + owner);
                    }

                    if (!owner.equals("fem")) {
                        originals.put(owner, bytes);
                        replacements.put(owner,
                                owner.equals(RENDER_SYSTEM) ? instrumentPacing(bytes, limiterTiming)
                                : instrument(owner, bytes, handoff));
                    }
                }
            }

            System.load(System.getProperty("org.lwjgl.glfw.libname"));

            if (nativeVersion() != 1) {
                throw new IllegalStateException("incompatible native frame probe");
            }

            boolean apply = Boolean.getBoolean("bamboo.probe.applyPresentationTarget");
            if (handoff && apply)
                throw new IllegalArgumentException("select only one presentation controller");

            if (handoff) FramePacing.checkNative();

            enablePresentationTarget(apply);
            System.err.println("Bamboo frame context: applyPresentationTarget=" + apply);
            instrumentation.addTransformer(new ClassFileTransformer() {
                @Override
                public byte[] transform(ClassLoader loader, String name, Class<?> type,
                                        ProtectionDomain domain, byte[] bytes) {
                    byte[] original = originals.get(name);
                    if (original == null || loader != gameLoader || type != null) {
                        return null;
                    }

                    if (!MessageDigest.isEqual(original, bytes)) {
                        System.err.println("Bamboo frame context: unexpected class at load time " +
                                name);
                        return null;
                    }

                    return replacements.get(name);
                }
            });

            if (handoff)
                System.err.println("Bamboo frame context: same-frame pacing handoff armed");

            System.err.println("Bamboo frame context: vanilla 1.21.4 probe armed");
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo frame context: probe unavailable (" + error + ")");
        }
    }

    static byte[] instrument(String owner, byte[] bytes, boolean handoff) {
        boolean client = CLIENT.equals(owner);
        ClassReader reader = new ClassReader(bytes);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        int[] found = new int[3];

        reader.accept(new ClassVisitor(Opcodes.ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String descriptor,
                                             String signature, String[] exceptions) {
                MethodVisitor target = super.visitMethod(access, name, descriptor, signature,
                        exceptions);

                if (!(client ? name.equals("c") && descriptor.equals("(Z)V")
                             : name.equals("a") && descriptor.equals("(Lfla;Z)V"))) {
                    return target;
                }

                found[0]++;

                return new MethodVisitor(Opcodes.ASM9, target) {
                    private void marker(int event) {
                        mv.visitLdcInsn(event);
                        mv.visitInsn(Opcodes.ICONST_0);
                        mv.visitMethodInsn(Opcodes.INVOKESTATIC, PROBE, "record", "(II)V", false);
                    }

                    @Override
                    public void visitCode() {
                        super.visitCode();
                        marker(client ? TICK_BEGIN : RENDER_BEGIN);
                    }

                    @Override
                    public void visitMethodInsn(int opcode, String targetOwner, String method,
                                                String type, boolean isInterface) {
                        if (client && opcode == Opcodes.INVOKEVIRTUAL && method.equals("a")
                                && targetOwner.equals("fey") && type.equals("(Lfdg;)V")) {
                            found[1]++;
                            marker(DRAW_READY);

                            if (handoff) {
                                mv.visitVarInsn(Opcodes.ALOAD, 0);
                                mv.visitVarInsn(Opcodes.ALOAD, 0);
                                mv.visitFieldInsn(Opcodes.GETFIELD, CLIENT, "bh", "Lfem;");
                                mv.visitLdcInsn(new Handle(Opcodes.H_INVOKEVIRTUAL, "fem", "a",
                                        "()I", false));
                                mv.visitVarInsn(Opcodes.ALOAD, 0);
                                mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, CLIENT, "aO", "()Lfey;",
                                        false);
                                mv.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "fey", "h", "()J", false);
                                mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "arm",
                                        "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/invoke/" +
                                        "MethodHandle;J)V",
                                        false);
                            }
                        }

                        super.visitMethodInsn(opcode, targetOwner, method, type, isInterface);

                        if (client && opcode == Opcodes.INVOKEVIRTUAL && method.equals("a")
                                && targetOwner.equals("fem") && type.equals("()I")) {
                            found[2]++;

                            if (handoff)
                                mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "effectiveLimit",
                                        "(I)I", false);

                            mv.visitInsn(Opcodes.DUP);
                            mv.visitMethodInsn(Opcodes.INVOKESTATIC, PROBE, "recordLimit", "(I)V",
                                    false);
                        }
                    }

                    @Override
                    public void visitInsn(int opcode) {
                        if (opcode == Opcodes.RETURN) {
                            if (client && handoff)
                                mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "finish", "()V",
                                        false);

                            marker(client ? TICK_END : RENDER_END);
                        }

                        super.visitInsn(opcode);
                    }
                };
            }
        }, 0);

        if (!owner.equals(reader.getClassName()) || found[0] != 1
                || (client && (found[1] != 1 || found[2] != 1))) {
            throw new IllegalArgumentException("unrecognized frame boundaries in " + owner);
        }

        return writer.toByteArray();
    }

    private static byte[] instrumentPacing(byte[] bytes, boolean limiterTiming) {
        ClassReader reader = new ClassReader(bytes);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        int[] found = new int[5];

        reader.accept(new ClassVisitor(Opcodes.ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String descriptor,
                                             String signature, String[] exceptions) {
                MethodVisitor target = super.visitMethod(access, name, descriptor, signature,
                        exceptions);
                boolean flip = name.equals("flipFrame") && descriptor.equals("(JLfdg;)V");
                boolean limit = name.equals("limitDisplayFPS") && descriptor.equals("(I)V");

                if (!flip && !limit) return target;

                return new MethodVisitor(Opcodes.ASM9, target) {
                    @Override
                    public void visitMethodInsn(int opcode, String owner, String method,
                            String type, boolean itf) {
                        boolean glfw = opcode == Opcodes.INVOKESTATIC &&
                                owner.equals("org/lwjgl/glfw/GLFW");
                        boolean swap = flip && glfw && method.equals("glfwSwapBuffers") &&
                                type.equals("(J)V");

                        if (swap) {
                            found[0]++;
                            mv.visitInsn(Opcodes.DUP2);
                            mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "beforeSwap", "(J)V",
                                    false);
                        }

                        if (limit && glfw && method.equals("glfwWaitEventsTimeout") &&
                                type.equals("(D)V")) {
                            found[2]++;
                            mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "waited", "()V",
                                    false);
                        }

                        super.visitMethodInsn(opcode, owner, method, type, itf);

                        if (limit && glfw && method.equals("glfwGetTime") && type.equals("()D")) {
                            if (found[4]++ == 0 && limiterTiming)
                                mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "initialClock",
                                        "(D)D", false);
                        }

                        if (swap) {
                            mv.visitVarInsn(Opcodes.LLOAD, 0);
                            mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "afterSwap", "(J)V",
                                    false);
                        }
                    }

                    @Override
                    public void visitFieldInsn(int opcode, String owner, String field,
                            String type) {
                        if (limit && opcode == Opcodes.PUTSTATIC && owner.equals(RENDER_SYSTEM)
                                && field.equals("lastDrawTime") && type.equals("D")) {
                            found[3]++;
                            mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "updatedClock", "(D)D",
                                    false);
                        }

                        super.visitFieldInsn(opcode, owner, field, type);
                    }

                    @Override
                    public void visitVarInsn(int opcode, int variable) {
                        if (limit && opcode == Opcodes.DSTORE && variable == 1) {
                            found[1]++;
                            mv.visitMethodInsn(Opcodes.INVOKESTATIC, PACING, "deadline", "(D)D",
                                    false);
                        }

                        super.visitVarInsn(opcode, variable);
                    }
                };
            }
        }, 0);

        if (found[0] != 1 || found[1] != 1 || found[2] != 1 || found[3] != 1 || found[4] != 2)
            throw new IllegalArgumentException("unrecognized RenderSystem pacing boundaries");

        return writer.toByteArray();
    }
}

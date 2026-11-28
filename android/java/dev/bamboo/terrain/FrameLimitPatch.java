package dev.bamboo.terrain;

import java.io.InputStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.MessageDigest;
import java.security.ProtectionDomain;
import java.util.HexFormat;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Handle;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

final class FrameLimitPatch implements Opcodes {
    private static final String RENDER_SYSTEM = "com/mojang/blaze3d/systems/RenderSystem";
    private static final String LIMITER = "dev/bamboo/terrain/FrameLimiter";
    private static final String CLIENT = "flk";
    private static final String LIMIT_TRACKER = "fem";
    private static final Handle READ_LIMIT = new Handle(H_INVOKEVIRTUAL, LIMIT_TRACKER, "a", "()I", false);
    private record Patch(byte[] original, byte[] replacement) {}

    private FrameLimitPatch() {}

    static void install(Instrumentation instrumentation, ClassLoader loader) throws Exception {
        // The explicit QA handoff transforms these same bytecode boundaries.
        if (Boolean.getBoolean("bamboo.probe.pacingHandoff")) return;
        byte[] render = verifiedClass(loader, RENDER_SYSTEM,
                "693865bfa04ce30804e89659ce403cf92eab2b824503350007fee9896bd47730");
        if (render == null || !FrameLimiter.connect()) return;
        byte[] client = Boolean.getBoolean("bamboo.probe.applyPresentationTarget") ? null
                : verifiedClass(loader, CLIENT, "d0249be7cb4ad6c325c3fc20f9cb0b603677e1d599494275f53c31a2b96dacc6");
        boolean handoff = client != null && verifiedClass(loader, LIMIT_TRACKER,
                "98ce4efc0db57bc3ff35dedb4c970bc7afacdd4f32371a74e5a5569dc6119888") != null;
        boolean filament = handoff && Boolean.getBoolean("bamboo.pacing.filament") && FrameLimiter.connectFilament();
        String drawHook = filament ? "beforeFilamentDraw"
                : handoff && FrameLimiter.connectDraw() ? "beforeDraw" : null;
        Patch limiter = new Patch(render, transform(render));
        Map<String, Patch> patches = handoff ? Map.of(RENDER_SYSTEM, limiter,
                CLIENT, new Patch(client, transformClient(client, drawHook))) : Map.of(RENDER_SYSTEM, limiter);
        instrumentation.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader definingLoader, String name, Class<?> type,
                                    ProtectionDomain domain, byte[] bytes) {
                if (definingLoader != loader || type != null || name == null) return null;
                Patch patch = patches.get(name);
                if (patch == null || !MessageDigest.isEqual(patch.original(), bytes)) return null;
                if (name.equals(RENDER_SYSTEM)) {
                    System.err.println("Bamboo frame pacing: display-aware compensation enabled, handoff=" + handoff);
                }
                if (filament && name.equals(CLIENT)) {
                    System.err.println("Bamboo frame pacing: Filament pre-draw hook enabled for Minecraft 1.21.4");
                } else if (drawHook != null && name.equals(CLIENT)) {
                    System.err.println("Bamboo frame pacing: system EGL pre-draw hook enabled for Minecraft 1.21.4");
                }
                return patch.replacement();
            }
        });
    }

    private static byte[] verifiedClass(ClassLoader loader, String name, String hex) throws Exception {
        try (InputStream input = loader.getResourceAsStream(name + ".class")) {
            if (input == null) return null;
            byte[] bytes = input.readAllBytes();
            byte[] hash = MessageDigest.getInstance("SHA-256").digest(bytes);
            return MessageDigest.isEqual(HexFormat.of().parseHex(hex), hash) ? bytes : null;
        }
    }

    static byte[] transformClient(byte[] original, String drawHook) {
        ClassReader reader = new ClassReader(original);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        int[] updates = new int[2];
        reader.accept(new ClassVisitor(ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String descriptor,
                                             String signature, String[] exceptions) {
                MethodVisitor method = super.visitMethod(access, name, descriptor, signature, exceptions);
                if (!name.equals("c") || !descriptor.equals("(Z)V")) return method;
                return new MethodVisitor(ASM9, method) {
                    private void callLimiter(String hook) {
                        mv.visitVarInsn(ALOAD, 0);
                        mv.visitFieldInsn(GETFIELD, CLIENT, "bh", "Lfem;");
                        mv.visitLdcInsn(READ_LIMIT);
                        mv.visitMethodInsn(INVOKESTATIC, LIMITER, hook,
                                "(Ljava/lang/Object;Ljava/lang/invoke/MethodHandle;)V", false);
                    }

                    @Override
                    public void visitMethodInsn(int opcode, String owner, String name, String type, boolean itf) {
                        if (opcode == INVOKEVIRTUAL && owner.equals("fey") && name.equals("a") && type.equals("(Lfdg;)V")) {
                            updates[0]++;
                            callLimiter("request");
                        }
                        if (drawHook != null && opcode == INVOKESTATIC && owner.equals(RENDER_SYSTEM)
                                && name.equals("clear") && type.equals("(I)V")) {
                            updates[1]++;
                            callLimiter(drawHook);
                        }
                        super.visitMethodInsn(opcode, owner, name, type, itf);
                    }
                };
            }
        }, 0);
        if (updates[0] != 1) throw new IllegalArgumentException("unexpected Minecraft display update");
        if (drawHook != null && updates[1] != 1) throw new IllegalArgumentException("unexpected Minecraft pre-draw boundary");
        return writer.toByteArray();
    }

    static byte[] transform(byte[] original) {
        ClassReader reader = new ClassReader(original);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        int[] found = new int[3];
        reader.accept(new ClassVisitor(ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String descriptor,
                                             String signature, String[] exceptions) {
                MethodVisitor method = super.visitMethod(access, name, descriptor, signature, exceptions);
                if (name.equals("flipFrame") && descriptor.equals("(JLfdg;)V")) {
                    return new MethodVisitor(ASM9, method) {
                        @Override
                        public void visitMethodInsn(int opcode, String owner, String name, String type, boolean itf) {
                            if (opcode == INVOKESTATIC && owner.equals("org/lwjgl/glfw/GLFW")
                                    && name.equals("glfwSwapBuffers") && type.equals("(J)V")) {
                                found[0]++;
                                mv.visitInsn(DUP2);
                                mv.visitMethodInsn(INVOKESTATIC, LIMITER, "beforeSwap", "(J)V", false);
                                mv.visitMethodInsn(opcode, owner, name, type, itf);
                                mv.visitVarInsn(LLOAD, 0);
                                mv.visitMethodInsn(INVOKESTATIC, LIMITER, "afterSwap", "(J)V", false);
                                return;
                            }
                            super.visitMethodInsn(opcode, owner, name, type, itf);
                        }
                    };
                }
                if (!name.equals("limitDisplayFPS") || !descriptor.equals("(I)V")) return method;
                return new MethodVisitor(ASM9, method) {
                    @Override
                    public void visitVarInsn(int opcode, int variable) {
                        if (opcode == DSTORE && variable == 1) {
                            found[1]++;
                            mv.visitVarInsn(ILOAD, 0);
                            mv.visitMethodInsn(INVOKESTATIC, LIMITER, "deadline", "(DI)D", false);
                        }
                        super.visitVarInsn(opcode, variable);
                    }

                    @Override
                    public void visitFieldInsn(int opcode, String owner, String field, String type) {
                        if (opcode == PUTSTATIC && owner.equals(RENDER_SYSTEM)
                                && field.equals("lastDrawTime") && type.equals("D")) {
                            found[2]++;
                            mv.visitMethodInsn(INVOKESTATIC, LIMITER, "completed", "(D)D", false);
                        }
                        super.visitFieldInsn(opcode, owner, field, type);
                    }
                };
            }
        }, 0);
        if (found[0] != 1 || found[1] != 1 || found[2] != 1) {
            throw new IllegalArgumentException("unexpected RenderSystem limiter");
        }
        return writer.toByteArray();
    }
}

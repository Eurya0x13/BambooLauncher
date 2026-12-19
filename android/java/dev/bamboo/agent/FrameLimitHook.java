package dev.bamboo.agent;

import org.objectweb.asm.*;
import org.objectweb.asm.tree.*;

/** Shared by the Java 8 and modular agents. Keep the original method as the fallback. */
public final class FrameLimitHook implements Opcodes {
    public static final String RENDER = "com/mojang/blaze3d/systems/RenderSystem";
    public static final String BRIDGE = "dev/bamboo/terrain/FrameLimiter";

    private FrameLimitHook() {}

    public static boolean matches(String name) {
        return RENDER.equals(name) || "net/minecraft/client/FramerateLimiter".equals(name);
    }

    public static byte[] transform(byte[] bytes, boolean swapHook) {
        ClassReader reader = new ClassReader(bytes);
        if (!matches(reader.getClassName())) return null;

        boolean glfw = RENDER.equals(reader.getClassName());
        ClassNode node = new ClassNode();
        reader.accept(node, 0);
        boolean found = false;
        for (MethodNode method : node.methods) {
            if ((method.access & (ACC_PUBLIC | ACC_STATIC | ACC_NATIVE |
                    ACC_ABSTRACT)) != (ACC_PUBLIC | ACC_STATIC))
                continue;

            if (method.name.equals("limitDisplayFPS") && method.desc.equals("(I)V")) {
                for (AbstractInsnNode insn : method.instructions)
                    if (insn instanceof MethodInsnNode &&
                            BRIDGE.equals(((MethodInsnNode)insn).owner))
                        return null;

                InsnList prefix = new InsnList();
                prefix.add(new VarInsnNode(ILOAD, 0));
                prefix.add(new InsnNode(glfw ? ICONST_1 : ICONST_0));
                prefix.add(new MethodInsnNode(INVOKESTATIC, BRIDGE, "limitDisplayFps", "(IZ)Z",
                        false));
                LabelNode original = new LabelNode();
                prefix.add(new JumpInsnNode(IFEQ, original));
                prefix.add(new InsnNode(RETURN));
                prefix.add(original);
                prefix.add(new FrameNode(F_SAME, 0, null, 0, null));

                // Keep a possible existing loop-header frame at a distinct bytecode offset.
                prefix.add(new InsnNode(NOP));
                method.instructions.insert(prefix);
                found = true;
            } else if (swapHook && glfw && method.name.equals("flipFrame")) {
                for (AbstractInsnNode insn : method.instructions.toArray()) {
                    if (!(insn instanceof MethodInsnNode)) continue;

                    MethodInsnNode call = (MethodInsnNode)insn;
                    if (call.getOpcode() == INVOKESTATIC && call.owner.equals("org/lwjgl/glfw/GLFW")
                            && call.name.equals("glfwSwapBuffers") && call.desc.equals("(J)V")) {
                        method.instructions.insertBefore(call, new InsnNode(DUP2));
                        method.instructions.insertBefore(call, new MethodInsnNode(INVOKESTATIC,
                                BRIDGE, "beforeSwap", "(J)V", false));
                    }
                }
            }
        }

        if (!found) return null;

        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        node.accept(writer);

        return writer.toByteArray();
    }
}

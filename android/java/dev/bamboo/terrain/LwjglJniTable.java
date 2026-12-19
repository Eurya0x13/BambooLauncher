package dev.bamboo.terrain;

import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.IntInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;

/** Keep LWJGL's per-thread JNIEnv copy the same size as the running BambooJDK. */
final class LwjglJniTable implements ClassFileTransformer {
    static final String OWNER = "org/lwjgl/system/ThreadLocalUtil";

    @Override
    public byte[] transform(ClassLoader loader, String name, Class<?> redefining,
                            ProtectionDomain domain, byte[] bytes) {
        if (redefining != null || !OWNER.equals(name)) return null;
        return patch(bytes, Runtime.version().feature());
    }

    static byte[] patch(byte[] bytes, int java) {
        // Includes four reserved words. Older LWJGL ends at GetModule, missing
        // IsVirtualThread (JNI 21) and GetStringUTFLengthAsLong (JNI 24).
        int slots = switch (java) {
            case 21 -> 235;
            case 25 -> 236;
            default -> 0;
        };
        if (slots == 0) return null;

        ClassNode type = new ClassNode();
        new ClassReader(bytes).accept(type, 0);
        if (!OWNER.equals(type.name)) return null;
        for (var method : type.methods) {
            for (var insn : method.instructions) {
                if (insn instanceof MethodInsnNode call &&
                        call.getOpcode() == Opcodes.INVOKESTATIC && OWNER.equals(call.owner) &&
                        call.name.equals("nsetupEnvData") && call.desc.equals("(I)J") &&
                        call.getPrevious() instanceof FieldInsnNode count &&
                        count.getOpcode() == Opcodes.GETSTATIC && OWNER.equals(count.owner) &&
                        count.name.equals("JNI_NATIVE_INTERFACE_FUNCTION_COUNT") &&
                        count.desc.equals("I")) {
                    // Only the legacy wrapper. New LWJGL setupEnvData(int) already
                    // uses the correct count and has a different native contract.
                    method.instructions.set(count, new IntInsnNode(Opcodes.SIPUSH, slots));
                    ClassWriter writer = new ClassWriter(0);
                    type.accept(writer);

                    return writer.toByteArray();
                }
            }
        }

        return null;
    }
}

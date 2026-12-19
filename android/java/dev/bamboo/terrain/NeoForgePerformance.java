package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.util.Map;
import java.util.Set;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;

final class NeoForgePerformance {
    static final String DISPLAY = "net/neoforged/fml/earlydisplay/PerformanceInfo";
    private static final String OS = "com/sun/management/OperatingSystemMXBean";
    private static final String CPU = "dev/bamboo/terrain/NeoForgeCpu";
    private static final String FORMAT =
            "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;";

    private NeoForgePerformance() {}

    static void install(Instrumentation agent) throws ClassNotFoundException {
        Module helper = Class.forName(CPU.replace('/', '.'), false, null).getModule();
        agent.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(Module module, ClassLoader loader, String name, Class<?> type,
                    ProtectionDomain domain, byte[] input) {
                if (type != null || !DISPLAY.equals(name)) return null;
                try {
                    byte[] patched = patch(input);
                    if (patched == null) return null;

                    agent.redefineModule(module, Set.of(helper), Map.of(), Map.of(), Set.of(),
                            Map.of());
                    System.err.println("Bamboo: NeoForge startup CPU sampling active");

                    return patched;
                } catch (Exception | LinkageError error) {
                    System.err.println("Bamboo: NeoForge startup CPU sampling unavailable (" +
                            error + ")");
                    return null;
                }
            }
        });
    }

    static byte[] patch(byte[] bytes) {
        ClassReader reader = new ClassReader(bytes);
        if (!DISPLAY.equals(reader.getClassName())) return null;

        ClassNode type = new ClassNode();
        reader.accept(type, 0);

        for (MethodNode update : type.methods) {
            if (!update.name.equals("update") || !update.desc.equals("()V")) continue;

            MethodInsnNode process = null;
            MethodInsnNode systemFormat = null;

            for (AbstractInsnNode instruction : update.instructions) {
                if (!(instruction instanceof MethodInsnNode call) ||
                        call.getOpcode() != INVOKEINTERFACE || !call.owner.equals(OS) ||
                        !call.desc.equals("()D"))
                    continue;

                if (call.name.equals("getProcessCpuLoad")) {
                    if (process != null) return null;
                    process = call;
                } else if (call.name.equals("getCpuLoad") || call.name.equals("getSystemCpuLoad")) {
                    if (systemFormat != null) return null;
                    systemFormat = formatInBlock(call);
                    if (systemFormat == null) return null;
                }
            }

            if (process == null || systemFormat == null) return null;

            update.instructions.set(process, new MethodInsnNode(INVOKESTATIC, CPU, "processLoad",
                    "(L" + OS + ";)D", false));
            update.instructions.set(systemFormat, new MethodInsnNode(INVOKESTATIC, CPU,
                    "formatSystemLoad", FORMAT, false));
            ClassWriter writer = new ClassWriter(reader, 0);
            type.accept(writer);

            return writer.toByteArray();
        }

        return null;
    }

    private static MethodInsnNode formatInBlock(MethodInsnNode sample) {
        for (AbstractInsnNode insn = sample.getNext(); insn != null; insn = insn.getNext()) {
            if (insn instanceof JumpInsnNode || insn.getOpcode() == ARETURN ||
                    insn.getOpcode() == RETURN)
                break;

            if (insn instanceof MethodInsnNode call && call.getOpcode() == INVOKESTATIC &&
                    call.owner.equals("java/lang/String") && call.name.equals("format") &&
                    call.desc.equals(FORMAT)) {
                return call;
            }
        }

        return null;
    }
}

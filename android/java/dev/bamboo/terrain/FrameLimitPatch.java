package dev.bamboo.terrain;

import dev.bamboo.agent.FrameLimitHook;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.security.ProtectionDomain;
import java.util.Map;
import java.util.Set;
import org.objectweb.asm.*;
import org.objectweb.asm.tree.*;

final class FrameLimitPatch implements Opcodes {
    private FrameLimitPatch() {}

    static void install(Instrumentation instrumentation, ClassLoader system, String mode,
            String path) {
        if (Boolean.getBoolean("bamboo.probe.pacingHandoff")) return;

        String client = null;
        if ("vanilla".equals(mode) && path != null &&
                !Boolean.getBoolean("bamboo.probe.applyPresentationTarget")) {
            try {
                client = GpuHudPatch.findClient(Path.of(path), system);
            } catch (Exception | LinkageError ignored) {
                // The optional pre-draw handoff is independent of the frame-tail hook.
            }
        }

        String owner = client;
        Module helper = FrameLimiter.class.getModule();
        instrumentation.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(Module module, ClassLoader loader, String name, Class<?> type,
                                    ProtectionDomain domain, byte[] bytes) {
                if (type != null || name == null || !(FrameLimitHook.matches(name) ||
                        name.equals(owner)) ||
                        !LauncherAgent.isGameLoader(mode, loader, module, system))
                    return null;

                try {
                    byte[] result = name.equals(owner) ? transformClient(bytes,
                            Boolean.getBoolean("bamboo.pacing.filament") ? "beforeFilamentDraw"
                            : "beforeDraw") : FrameLimitHook.transform(bytes, owner != null);
                    if (result == null) return null;
                    if (module != null && module.isNamed() && !module.canRead(helper))
                        instrumentation.redefineModule(module, Set.of(helper), Map.of(), Map.of(),
                                Set.of(), Map.of());

                    System.err.println("Bamboo frame pacing: installed " + name + " (" + mode +
                            ")");

                    return result;
                } catch (RuntimeException | LinkageError error) {
                    System.err.println("Bamboo frame pacing: keeping original " + name + " (" +
                            error + ")");
                    return null;
                }
            }
        });
    }

    // Recognize the vanilla tracker handoff only where the display update immediately
    // precedes a guarded limit read. A different loop still gets the generic tail hook.
    static byte[] transformClient(byte[] original, String drawHook) {
        ClassReader reader = new ClassReader(original);
        ClassNode node = new ClassNode();
        reader.accept(node, 0);
        boolean found = false;
        for (MethodNode method : node.methods) {
            if (!method.desc.equals("(Z)V") || (method.access & ACC_STATIC) != 0) continue;

            var ops = java.util.Arrays.stream(method.instructions.toArray()).filter(i ->
                    i.getOpcode() >= 0).toList();
            MethodInsnNode clear = null;
            int clears = 0;

            for (int i = 0; i < ops.size(); ++i) {
                if (!(ops.get(i) instanceof MethodInsnNode call) || call.getOpcode() != INVOKESTATIC
                        || !call.owner.equals(FrameLimitHook.RENDER)) continue;

                if (call.name.equals("clear") && call.desc.equals("(I)V")) {
                    clear = call;
                    ++clears;
                }

                if (!call.name.equals("limitDisplayFPS") || !call.desc.equals("(I)V") ||
                        i < 9 || !(ops.get(i-9) instanceof MethodInsnNode swap) ||
                        swap.getOpcode() != INVOKEVIRTUAL || !swap.desc.startsWith("(L") ||
                        !swap.desc.endsWith(";)V") || !(ops.get(i-8) instanceof VarInsnNode self) ||
                        self.getOpcode() != ALOAD ||
                        self.var != 0 || !(ops.get(i-7) instanceof FieldInsnNode field) ||
                        field.getOpcode() != GETFIELD || !field.owner.equals(node.name) ||
                        !(ops.get(i-6) instanceof MethodInsnNode read) ||
                        read.getOpcode() != INVOKEVIRTUAL || !read.desc.equals("()I") ||
                        !field.desc.equals("L" + read.owner + ";") ||
                        !(ops.get(i-5) instanceof VarInsnNode store) ||
                        store.getOpcode() != ISTORE ||
                        !(ops.get(i-4) instanceof VarInsnNode check) ||
                        check.getOpcode() != ILOAD || check.var != store.var ||
                        !(ops.get(i-3) instanceof IntInsnNode max) || max.operand != 260 ||
                        ops.get(i-2).getOpcode() != IF_ICMPGE ||
                        !(ops.get(i-1) instanceof VarInsnNode arg) || arg.getOpcode() != ILOAD ||
                        arg.var != store.var)
                    continue;

                if (found) return null;

                found = true;
                insert(method, swap, field, read, "request");
                if (drawHook != null && clears == 1) insert(method, clear, field, read, drawHook);
            }
        }

        if (!found) return null;

        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        node.accept(writer);

        return writer.toByteArray();
    }

    private static void insert(MethodNode method, AbstractInsnNode at, FieldInsnNode field,
            MethodInsnNode read, String hook) {
        InsnList calls = new InsnList();
        calls.add(new VarInsnNode(ALOAD, 0));
        calls.add(field.clone(null));
        calls.add(new LdcInsnNode(new Handle(H_INVOKEVIRTUAL, read.owner, read.name, read.desc,
                false)));
        calls.add(new MethodInsnNode(INVOKESTATIC, FrameLimitHook.BRIDGE, hook,
                "(Ljava/lang/Object;Ljava/lang/invoke/MethodHandle;)V", false));
        method.instructions.insertBefore(at, calls);
    }
}

package dev.bamboo.terrain;

import dev.bamboo.agent.ClientPatches;
import java.io.IOException;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.security.ProtectionDomain;
import java.util.Arrays;
import java.util.Set;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LdcInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TypeInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Keeps the vanilla profiling pair and samples the HUD's GPU reading independently. */
final class GpuHudPatch implements Opcodes {
    private static final String MAIN = "net/minecraft/client/main/Main";
    private static final String RENDER_SYSTEM = "com/mojang/blaze3d/systems/RenderSystem";
    private static final String SAMPLER = "dev/bamboo/terrain/GpuHudSampler";

    private GpuHudPatch() {}

    static boolean install(Path jar, ClassLoader loader,
            Instrumentation instrumentation) throws IOException {
        String client = findClient(jar, loader);
        if (client == null) return false;

        byte[] expected = ClientPatches.patchClasses(jar, loader, Set.of(client), (name, bytes) ->
                bytes).get(client);
        if (transform(expected) == null) return false;

        instrumentation.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader definingLoader, String name, Class<?> type,
                    ProtectionDomain domain, byte[] bytes) {
                if (definingLoader != loader || !client.equals(name) || type != null) return null;
                // The frame limiter can already have transformed the same vanilla client.
                return GpuHudPatch.transform(bytes);
            }
        });

        return true;
    }

    static void installModded(Path jar, String mode, Instrumentation instrumentation)
            throws IOException, ClassNotFoundException {
        String original = findClient(jar, null);
        if (original == null || transform(ClientPatches.patchClasses(jar, null, Set.of(original),
                (name, bytes) -> bytes).get(original)) == null) return;

        Module helper = Class.forName(SAMPLER.replace('/', '.'), false, null).getModule();
        ClassLoader system = ClassLoader.getSystemClassLoader();
        boolean neoforge = "neoforge".equals(mode);

        instrumentation.addTransformer(new ClassFileTransformer() {
            private volatile Target target;

            @Override
            public byte[] transform(Module module, ClassLoader loader, String name,
                    Class<?> redefining, ProtectionDomain domain, byte[] bytes) {
                if (redefining != null || name == null) return null;
                try {
                    if (neoforge) {
                        if (!StartupNames.NAMED.client().equals(name) ||
                                !LauncherAgent.isGameLoader(mode, loader, module, system))
                            return null;
                    } else {
                        if (MAIN.equals(name) &&
                                LauncherAgent.isGameLoader(mode, loader, module, system)) {
                            String owner = findClient(bytes);
                            if (owner != null) target = new Target(loader, owner);
                            return null;
                        }

                        Target current = target;
                        if (current == null || loader != current.loader() ||
                                !name.equals(current.name()))
                            return null;
                    }

                    byte[] patched = GpuHudPatch.transform(bytes);
                    if (patched == null) {
                        System.err.println("Bamboo F3: using original GPU sampling " +
                                "(unsupported loaded client)");
                        return null;
                    }

                    if (module != null && module.isNamed() && !module.canRead(helper)) {
                        instrumentation.redefineModule(module, Set.of(helper), java.util.Map.of(),
                                java.util.Map.of(), Set.of(), java.util.Map.of());
                    }

                    System.err.println("Bamboo F3: GPU HUD sampling enabled (1 Hz)");

                    return patched;
                } catch (RuntimeException | LinkageError error) {
                    System.err.println("Bamboo F3: using original GPU sampling (" + error + ")");
                }

                return null;
            }
        });
    }

    private record Target(ClassLoader loader, String name) {}

    static String findClient(Path jar, ClassLoader loader) throws IOException {
        byte[] original = ClientPatches.patchClasses(jar, loader, Set.of(MAIN), (name, bytes) ->
                bytes).get(MAIN);
        return findClient(original);
    }

    private static String findClient(byte[] main) {
        ClassNode entry = new ClassNode(ASM9);
        new ClassReader(main).accept(entry, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);

        for (MethodNode method : entry.methods) {
            if (!method.name.equals("main") || !method.desc.equals("([Ljava/lang/String;)V"))
                continue;

            boolean initialized = false;
            for (AbstractInsnNode insn : method.instructions) {
                // Vanilla Main constructs Minecraft after initializing the render thread.
                if (initialized && insn instanceof TypeInsnNode creation &&
                        creation.getOpcode() == NEW) {
                    return creation.desc;
                }

                if (insn instanceof MethodInsnNode call && call.getOpcode() == INVOKESTATIC
                        && call.owner.equals(RENDER_SYSTEM) && call.name.equals("initRenderThread")
                        && call.desc.equals("()V")) initialized = true;
            }
        }

        return null;
    }

    static byte[] transform(byte[] bytes) {
        ClassReader reader = new ClassReader(bytes);
        ClassNode type = new ClassNode(ASM9);
        reader.accept(type, 0);

        for (MethodNode method : type.methods) {
            if (method.desc.equals("(Z)V") && (method.access & ACC_STATIC) == 0 &&
                    patch(method, type.name)) {
                ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
                type.accept(writer);
                return writer.toByteArray();
            }
        }

        return null;
    }

    private static boolean patch(MethodNode method, String client) {
        AbstractInsnNode[] ops = Arrays.stream(method.instructions.toArray())
                .filter(insn -> insn.getOpcode() >= 0).toArray(AbstractInsnNode[]::new);
        int fpsUpdate = -1;
        int hud = -1;

        for (int i = 0; i < ops.length; i++) {
            if (ops[i] instanceof LdcInsnNode constant && "fpsUpdate".equals(constant.cst))
                fpsUpdate = i;

            if (hudCondition(ops, i, client)) {
                if (hud >= 0) return false;
                hud = i;
            }
        }

        if (fpsUpdate < 0 || hud < 0) return false;

        FieldInsnNode duration = null;
        FieldInsnNode utilization = null;
        AbstractInsnNode zero = null;
        int flag = -1;

        // The result is GPU ns * 100 / the frame's wall time.
        for (int i = fpsUpdate + 1; i + 2 < ops.length; i++) {
            if (ops[i] instanceof FieldInsnNode field && field.getOpcode() == GETFIELD &&
                    field.owner.equals(client) && field.desc.equals("J") && ops[i + 1]
                    .getOpcode() == L2D && ops[i + 2].getOpcode() == DDIV && i + 3 < ops.length &&
                    ops[i + 3] instanceof FieldInsnNode result && result.getOpcode() == PUTFIELD &&
                    result.owner.equals(client) && result.desc.equals("D")) {
                if (duration != null) return false;
                duration = field;
                utilization = result;
            }
        }

        if (duration == null) return false;
        for (int i = 1; i < fpsUpdate; i++) {
            if (ops[i] instanceof FieldInsnNode field && field.getOpcode() == PUTFIELD
                    && sameField(field, utilization) && ops[i - 1].getOpcode() == DCONST_0) {
                if (zero != null) return false;
                zero = ops[i - 1];
            }
        }

        if (zero == null) return false;
        for (int i = hud + 2; i + 4 < fpsUpdate; i++) {
            if (ops[i] instanceof VarInsnNode local &&
                    local.getOpcode() == ISTORE && ops[i + 1] instanceof VarInsnNode check &&
                    check.getOpcode() == ILOAD && check.var == local.var &&
                    ops[i + 2].getOpcode() == IFEQ && ops[i + 3] instanceof MethodInsnNode lookup &&
                    lookup.getOpcode() == INVOKESTATIC &&
                    hasProfileBranch(ops, i + 4, fpsUpdate, local.var, lookup)) {
                flag = local.var;
                break;
            }
        }

        if (flag < 0) return false;

        FieldInsnNode durationStore = null;
        for (int i = 0; i < ops.length; i++) {
            if (ops[i] instanceof FieldInsnNode field && field.getOpcode() == PUTFIELD
                    && sameField(field, duration)) durationStore = field;
        }

        if (durationStore == null) return false;

        method.instructions.insert(ops[hud], hook("request", "(Z)Z"));
        InsnList value = new InsnList();
        value.add(new VarInsnNode(ALOAD, 0));
        value.add(new FieldInsnNode(GETFIELD, client, utilization.name, "D"));
        value.add(hook("idleValue", "(D)D"));
        method.instructions.insertBefore(zero, value);
        method.instructions.remove(zero);
        InsnList end = new InsnList();
        end.add(new VarInsnNode(ILOAD, flag));
        end.add(new VarInsnNode(ALOAD, 0));
        end.add(new FieldInsnNode(GETFIELD, client, duration.name, "J"));
        end.add(hook("endFrame", "(ZJ)V"));
        method.instructions.insert(durationStore, end);
        method.instructions.insert(duration, hook("duration", "(J)J"));

        return true;
    }

    private static boolean hudCondition(AbstractInsnNode[] ops, int i, String client) {
        if (i < 1 || i + 5 >= ops.length ||
                !(ops[i] instanceof MethodInsnNode call) || call.getOpcode() != INVOKEVIRTUAL ||
                !(ops[i + 1] instanceof JumpInsnNode debugBranch) ||
                debugBranch.getOpcode() != IFNE || !(ops[i + 2] instanceof VarInsnNode load) ||
                load.getOpcode() != ALOAD || load.var != 0 ||
                !(ops[i + 3] instanceof FieldInsnNode recorder) ||
                recorder.getOpcode() != GETFIELD || !recorder.owner.equals(client) ||
                !(ops[i + 4] instanceof MethodInsnNode recording) ||
                recording.getOpcode() != INVOKEINTERFACE || !recording.desc.equals("()Z") ||
                !recorder.desc.equals("L" + recording.owner + ";") ||
                !(ops[i + 5] instanceof JumpInsnNode recordingBranch))
            return false;

        if (recordingBranch.getOpcode() != IFEQ && (recordingBranch.getOpcode() != IFNE ||
                recordingBranch.label != debugBranch.label))
            return false;

        if (call.desc.equals("()Z") && ops[i - 1] instanceof MethodInsnNode getter
                && getter.getOpcode() == INVOKEVIRTUAL && getter.owner.equals(client)
                && getter.desc.equals("()L" + call.owner + ";")) return true;

        // Newer clients ask the debug-entry list about the GPU utilization entry.
        return ops[i - 1] instanceof FieldInsnNode entry && entry.getOpcode() == GETSTATIC
                && entry.desc.startsWith("L") && call.desc.equals("(" + entry.desc + ")Z");
    }

    private static boolean hasProfileBranch(AbstractInsnNode[] ops, int start, int end, int slot,
            MethodInsnNode lookup) {
        for (int i = start; i + 3 < end; i++) {
            if (ops[i] instanceof VarInsnNode load && load.getOpcode() == ILOAD && load.var == slot
                    && ops[i + 1].getOpcode() == IFEQ) {
                int call = ops[i + 2].getOpcode() == ALOAD ? i + 3 : i + 2;
                if (ops[call] instanceof MethodInsnNode endLookup &&
                        endLookup.getOpcode() == INVOKESTATIC &&
                        endLookup.owner.equals(lookup.owner) &&
                        endLookup.name.equals(lookup.name) && endLookup.desc.equals(lookup.desc))
                    return true;
            }
        }

        return false;
    }

    private static boolean sameField(FieldInsnNode first, FieldInsnNode second) {
        return first.owner.equals(second.owner) && first.name.equals(second.name) &&
                first.desc.equals(second.desc);
    }

    private static MethodInsnNode hook(String name, String descriptor) {
        return new MethodInsnNode(INVOKESTATIC, SAMPLER, name, descriptor, false);
    }
}

package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.io.InputStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.util.Map;
import java.util.Set;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.tree.*;

/** Reads the parallel mod-construction meter owned by NeoForge's ModLoader. */
final class StartupModProgress {
    private static final String LOADER = "net/neoforged/fml/ModLoader";
    private static final String EARLY_WINDOW = "net/neoforged/fml/earlydisplay/DisplayWindow";
    private static final String PROGRESS = "net/neoforged/fml/loading/progress/";
    private static final String METER = PROGRESS + "ProgressMeter";
    private static final String SIGNALS = "dev/bamboo/startup/StartupSignals";
    private static final String PUBLISH = "bamboo$publishConstructionCount";
    private static final String METER_ARG = "(L" + METER + ";)V";
    private static final String EXECUTORS =
            "(Ljava/util/concurrent/Executor;Ljava/util/concurrent/Executor;Ljava/lang/Runnable;)V";
    private static final String PARALLEL =
            "(Ljava/lang/String;Ljava/util/concurrent/Executor;Ljava/lang/Runnable;Ljava/util/" +
            "function/Consumer;)V";

    private StartupModProgress() {}

    static void install(Instrumentation agent) {
        agent.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(Module module, ClassLoader loader, String name, Class<?> type,
                    ProtectionDomain domain, byte[] input) {
                if (type != null || (!LOADER.equals(name) && !EARLY_WINDOW.equals(name)))
                    return null;

                try {
                    Class<?> signals = Class.forName(SIGNALS.replace('/', '.'), false, loader);
                    byte[] patched;

                    if (EARLY_WINDOW.equals(name)) {
                        patched = patchPrompt(input);
                    } else {
                        try (InputStream definition = loader.getResourceAsStream(METER +
                                ".class")) {
                            patched = patch(input,
                                    definition == null ? null : definition.readAllBytes());
                        }
                    }

                    if (patched != null && module.isNamed() &&
                            !module.canRead(signals.getModule())) {
                        agent.redefineModule(module, Set.of(signals.getModule()), Map.of(),
                                Map.of(), Set.of(), Map.of());
                    }

                    return patched;
                } catch (Exception | LinkageError ignored) {
                    return null;
                }
            }
        });
    }

    static byte[] patchPrompt(byte[] input) {
        ClassReader reader = new ClassReader(input);
        ClassNode owner = new ClassNode();
        reader.accept(owner, 0);
        if (!EARLY_WINDOW.equals(owner.name)) return null;

        boolean found = false;
        for (MethodNode method : owner.methods) {
            if (!method.name.equals("crashElegantly") &&
                    !method.name.startsWith("lambda$crashElegantly$"))
                continue;

            for (AbstractInsnNode insn : method.instructions.toArray()) {
                if (insn instanceof MethodInsnNode call && call.getOpcode() == INVOKESTATIC &&
                        call.owner.equals("org/lwjgl/util/tinyfd/TinyFileDialogs") &&
                        call.name.equals("tinyfd_messageBox") &&
                        call.desc.equals("(Ljava/lang/CharSequence;Ljava/lang/CharSequence;" +
                            "Ljava/lang/CharSequence;Ljava/lang/CharSequence;Z)Z")) {
                    // Window creation can have failed: a blocking dialog may be the only UI
                    // available.
                    method.instructions.insertBefore(call, new MethodInsnNode(INVOKESTATIC, SIGNALS,
                            "showGamePrompt", "()V", false));
                    found = true;
                }
            }
        }

        if (!found) return null;

        ClassWriter writer = new ClassWriter(reader, 0);
        owner.accept(writer);

        return writer.toByteArray();
    }

    static byte[] patch(byte[] input, byte[] meterBytes) {
        ClassReader reader = new ClassReader(input);
        ClassNode owner = new ClassNode();
        reader.accept(owner, 0);

        if (!LOADER.equals(owner.name) || owner.methods.stream().anyMatch(m ->
                m.name.equals(PUBLISH)))
            return null;

        MethodNode gather = method(owner, "gatherAndInitializeMods", EXECUTORS, true);
        if (gather == null) return null;

        gather.instructions.insert(signal());

        MethodNode construct = method(owner, "constructMods", EXECUTORS, true);
        MethodNode parallel = method(owner, "dispatchParallelTask", PARALLEL, true);
        AbstractInsnNode finish = construct == null ? null : constructionTask(construct);

        if (finish != null && parallel != null && usableMeter(meterBytes) &&
                addCounts(owner, parallel)) {
            // Deferred work and subsequent lifecycle events have their own unit of work.
            construct.instructions.insert(finish, signal());
        }

        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        owner.accept(writer);

        return writer.toByteArray();
    }

    private static MethodInsnNode constructionTask(MethodNode construct) {
        boolean named = false;
        for (AbstractInsnNode insn : construct.instructions) {
            if (insn instanceof LdcInsnNode literal && "Mod Construction".equals(literal.cst))
                named = true;

            if (named && insn instanceof MethodInsnNode call && call.owner.equals(LOADER) &&
                    call.name.equals("dispatchParallelTask") && call.desc.equals(PARALLEL))
                return call;
        }

        return null;
    }

    private static boolean usableMeter(byte[] bytes) {
        if (bytes == null) return false;

        ClassNode meter = new ClassNode();
        new ClassReader(bytes).accept(meter, ClassReader.SKIP_CODE);

        return METER.equals(meter.name) && (meter.access & ACC_PUBLIC) != 0
                && publicGetter(meter, "name", "()Ljava/lang/String;")
                && publicGetter(meter, "current", "()I") && publicGetter(meter, "steps", "()I");
    }

    private static boolean publicGetter(ClassNode owner, String name, String desc) {
        MethodNode getter = method(owner, name, desc, false);
        return getter != null && (getter.access & ACC_PUBLIC) != 0;
    }

    private static boolean addCounts(ClassNode owner, MethodNode parallel) {
        MethodInsnNode create = null;
        for (AbstractInsnNode insn : parallel.instructions) {
            if (insn instanceof MethodInsnNode call &&
                    call.owner.equals(PROGRESS + "StartupNotificationManager") &&
                    call.name.equals("addProgressBar") &&
                    call.desc.equals("(Ljava/lang/String;I)L" + METER + ";")) {
                AbstractInsnNode previous = insn.getPrevious();
                while (previous != null && previous.getOpcode() < 0)
                    previous = previous.getPrevious();

                if (create != null || !(previous instanceof MethodInsnNode size) ||
                        !size.owner.equals("net/neoforged/fml/ModList") ||
                        !size.name.equals("size") || !size.desc.equals("()I"))
                    return false;

                create = call;
            }
        }

        if (create == null) return false;

        boolean increments = false;
        for (MethodNode worker : owner.methods) {
            if ((worker.access & ACC_SYNTHETIC) == 0 ||
                    !worker.name.startsWith("lambda$dispatchParallelTask$") ||
                    !worker.desc.contains("L" + METER + ";"))
                continue;

            for (AbstractInsnNode insn : worker.instructions.toArray()) {
                if (insn instanceof MethodInsnNode call && call.getOpcode() == INVOKEVIRTUAL &&
                        call.owner.equals(METER) && call.name.equals("increment") &&
                        call.desc.equals("()V")) {
                    worker.instructions.insertBefore(insn, new InsnNode(DUP));
                    worker.instructions.insert(insn, publish());
                    increments = true;
                }
            }
        }

        if (!increments) return false;

        InsnList start = new InsnList();
        start.add(new InsnNode(DUP));
        start.add(publish());
        parallel.instructions.insert(create, start);
        owner.methods.add(publisher());

        return true;
    }

    private static MethodNode publisher() {
        MethodNode method = new MethodNode(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC, PUBLISH,
                METER_ARG, null, null);
        LabelNode done = new LabelNode();
        InsnList code = method.instructions;

        code.add(new LdcInsnNode("Mod Construction"));
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, METER, "name", "()Ljava/lang/String;", false));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/String", "equals",
                "(Ljava/lang/Object;)Z", false));
        code.add(new JumpInsnNode(IFEQ, done));
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, METER, "current", "()I", false));
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, METER, "steps", "()I", false));
        code.add(new MethodInsnNode(INVOKESTATIC, SIGNALS, "mods", "(II)V", false));
        code.add(done);
        code.add(new FrameNode(F_SAME, 0, null, 0, null));
        code.add(new InsnNode(RETURN));

        return method;
    }

    private static MethodNode method(ClassNode owner, String name, String desc, boolean isStatic) {
        return owner.methods.stream().filter(m -> m.name.equals(name) && m.desc.equals(desc) &&
                ((m.access & ACC_STATIC) != 0) == isStatic &&
                (m.access & (ACC_ABSTRACT | ACC_NATIVE)) == 0).findFirst().orElse(null);
    }

    private static MethodInsnNode publish() {
        return new MethodInsnNode(INVOKESTATIC, LOADER, PUBLISH, METER_ARG, false);
    }

    private static MethodInsnNode signal() {
        return new MethodInsnNode(INVOKESTATIC, SIGNALS, "mods", "()V", false);
    }
}

package dev.bamboo.legacy;

import static org.objectweb.asm.Opcodes.*;

import java.io.InputStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.tree.*;

/** Publishes Forge's construction-event bar after each mod has received the event. */
final class StartupModProgress {
    private static final String FML = "net/minecraftforge/fml/common/";
    private static final String LOADER = FML + "Loader";
    private static final String CONTROLLER = FML + "LoadController";
    private static final String CLIENT = "net/minecraftforge/fml/client/";
    private static final String CLIENT_HANDLER = CLIENT + "FMLClientHandler";
    private static final String QUERY = FML + "StartupQuery";
    private static final String EVENT = FML + "event/FMLEvent";
    private static final String MANAGER = FML + "ProgressManager";
    private static final String BAR = MANAGER + "$ProgressBar";
    private static final String SIGNALS = "dev/bamboo/startup/StartupSignals";
    private static final String PUBLISH = "bamboo$publishConstructionCount";
    private static final String PUBLISH_ARGS = "(L" + EVENT + ";L" + BAR + ";)V";

    private StartupModProgress() {}

    static void install(Instrumentation agent) {
        agent.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> type,
                    ProtectionDomain domain, byte[] input) {
                if (type != null || (!LOADER.equals(name) && !CONTROLLER.equals(name) &&
                        !CLIENT_HANDLER.equals(name)))
                    return null;

                try {
                    Class.forName(SIGNALS.replace('/', '.'), false, loader);
                    if (!CONTROLLER.equals(name)) return patch(name, input, null);

                    try (InputStream resource = loader.getResourceAsStream(BAR + ".class")) {
                        if (resource == null) return null;

                        ClassNode bar = new ClassNode();
                        new ClassReader(resource).accept(bar, ClassReader.SKIP_CODE);
                        return patch(name, input, bar);
                    }
                } catch (Exception | LinkageError ignored) {
                    return null;
                }
            }
        });
    }

    static byte[] patch(String name, byte[] input, ClassNode bar) {
        ClassReader reader = new ClassReader(input);
        ClassNode owner = new ClassNode();
        reader.accept(owner, 0);
        if (!name.equals(owner.name)) return null;
        if (LOADER.equals(name)) {
            MethodNode load = method(owner, "loadMods", "(Ljava/util/List;)V");
            if (load == null) load = method(owner, "loadMods", "()V");
            if (load == null) return null;

            load.instructions.insert(new MethodInsnNode(INVOKESTATIC, SIGNALS, "mods", "()V",
                    false));
        } else if (CLIENT_HANDLER.equals(name)) {
            MethodNode query = method(owner, "queryUser", "(L" + QUERY + ";)V");
            if (query == null || (query.access & (ACC_STATIC | ACC_PUBLIC)) != ACC_PUBLIC ||
                    !isClientPrompt(query))
                return null;

            // The synchronous query pumps its own loading screen until the user answers.
            query.instructions.insert(new MethodInsnNode(INVOKESTATIC, SIGNALS, "showGamePrompt",
                    "()V", false));
        } else if (CONTROLLER.equals(name)) {
            if (bar == null || !BAR.equals(bar.name) || (bar.access & ACC_PUBLIC) == 0
                    || !publicGetter(bar, "getStep") || !publicGetter(bar, "getSteps")
                    || method(owner, PUBLISH, PUBLISH_ARGS) != null) return null;

            // Forge spells the method "propogate" in its binary API.
            MethodNode dispatch = method(owner, "propogateStateMessage", "(L" + EVENT + ";)V");
            if (dispatch == null || (dispatch.access & ACC_STATIC) != 0 || !addCounts(dispatch))
                return null;

            owner.methods.add(publisher());
        } else {
            return null;
        }

        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        owner.accept(writer);

        return writer.toByteArray();
    }

    private static boolean isClientPrompt(MethodNode method) {
        boolean opensScreen = false, checksQuery = false;
        for (AbstractInsnNode insn : method.instructions) {
            if (!(insn instanceof MethodInsnNode)) continue;

            MethodInsnNode call = (MethodInsnNode) insn;
            if (call.getOpcode() == INVOKESPECIAL && call.name.equals("<init>") &&
                    call.desc.equals("(L" + QUERY + ";)V") &&
                    (call.owner.equals(CLIENT + "GuiNotification") ||
                        call.owner.equals(CLIENT + "GuiConfirmation")))
                opensScreen = true;

            if (call.getOpcode() == INVOKEVIRTUAL && call.owner.equals(QUERY) &&
                    call.name.equals("isSynchronous") && call.desc.equals("()Z"))
                checksQuery = true;
        }

        return opensScreen && checksQuery;
    }

    private static boolean addCounts(MethodNode dispatch) {
        VarInsnNode storedBar = null;
        MethodInsnNode delivery = null;
        MethodInsnNode pop = null;
        boolean stepped = false;

        for (AbstractInsnNode insn : dispatch.instructions) {
            if (!(insn instanceof MethodInsnNode)) continue;

            MethodInsnNode call = (MethodInsnNode) insn;
            if (call.owner.equals(MANAGER) && call.name.equals("push")
                    && (call.desc.equals("(Ljava/lang/String;IZ)L" + BAR + ";")
                    || call.desc.equals("(Ljava/lang/String;I)L" + BAR + ";"))) {
                AbstractInsnNode size = previous(call);
                if (call.desc.startsWith("(Ljava/lang/String;IZ")) size = previous(size);
                if (!(size instanceof MethodInsnNode)) return false;

                MethodInsnNode count = (MethodInsnNode) size;
                if (!count.owner.equals("java/util/List") || !count.name.equals("size") ||
                        !count.desc.equals("()I"))
                    return false;

                AbstractInsnNode source = previous(size);
                if (!(source instanceof FieldInsnNode)) return false;

                FieldInsnNode list = (FieldInsnNode) source;
                if (!list.owner.equals(CONTROLLER) || !list.name.equals("activeModList")
                        || list.getOpcode() != GETFIELD) return false;

                AbstractInsnNode next = insn.getNext();
                while (next != null && next.getOpcode() < 0) next = next.getNext();
                if (storedBar != null || !(next instanceof VarInsnNode) ||
                        next.getOpcode() != ASTORE)
                    return false;

                storedBar = (VarInsnNode) next;
            } else if (call.owner.equals(BAR) && call.name.equals("step") &&
                    call.desc.equals("(Ljava/lang/String;)V")) {
                if (storedBar == null || stepped) return false;
                stepped = true;
            } else if (call.owner.equals(CONTROLLER) && call.name.equals("sendEventToModContainer")
                    && call.desc.equals("(L" + EVENT + ";L" + FML + "ModContainer;)V")) {
                if (!stepped || delivery != null) return false;
                delivery = call;
            } else if (call.owner.equals(MANAGER) && call.name.equals("pop") &&
                    call.desc.equals("(L" + BAR + ";)V")) {
                AbstractInsnNode bar = previous(call);
                if (delivery == null || pop != null || !(bar instanceof VarInsnNode) ||
                        bar.getOpcode() != ALOAD || ((VarInsnNode) bar).var != storedBar.var)
                    return false;

                pop = call;
            }
        }

        if (pop == null) return false;

        dispatch.instructions.insert(storedBar, publish(storedBar.var));
        dispatch.instructions.insert(delivery, publish(storedBar.var));
        dispatch.instructions.insert(pop, publish(-1));

        return true;
    }

    private static AbstractInsnNode previous(AbstractInsnNode insn) {
        if (insn == null) return null;

        AbstractInsnNode before = insn.getPrevious();
        while (before != null && before.getOpcode() < 0) before = before.getPrevious();

        return before;
    }

    private static InsnList publish(int barSlot) {
        InsnList code = new InsnList();
        code.add(new VarInsnNode(ALOAD, 1));
        code.add(barSlot < 0 ? new InsnNode(ACONST_NULL) : new VarInsnNode(ALOAD, barSlot));
        code.add(new MethodInsnNode(INVOKESTATIC, CONTROLLER, PUBLISH, PUBLISH_ARGS, false));

        return code;
    }

    private static MethodNode publisher() {
        MethodNode method = new MethodNode(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC, PUBLISH,
                PUBLISH_ARGS, null, null);
        LabelNode done = new LabelNode();
        LabelNode counted = new LabelNode();
        InsnList code = method.instructions;

        // Compare the actual event type; its description can be localized, and later events reuse
        // this bar.
        code.add(new LdcInsnNode("net.minecraftforge.fml.common.event.FMLConstructionEvent"));
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/Object", "getClass",
                "()Ljava/lang/Class;", false));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/Class", "getName",
                "()Ljava/lang/String;", false));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/String", "equals",
                "(Ljava/lang/Object;)Z", false));
        code.add(new JumpInsnNode(IFEQ, done));
        code.add(new VarInsnNode(ALOAD, 1));
        code.add(new JumpInsnNode(IFNONNULL, counted));
        code.add(new MethodInsnNode(INVOKESTATIC, SIGNALS, "mods", "()V", false));
        code.add(new InsnNode(RETURN));
        code.add(counted);
        code.add(new FrameNode(F_SAME, 0, null, 0, null));
        code.add(new VarInsnNode(ALOAD, 1));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, BAR, "getStep", "()I", false));
        code.add(new VarInsnNode(ALOAD, 1));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, BAR, "getSteps", "()I", false));
        code.add(new MethodInsnNode(INVOKESTATIC, SIGNALS, "mods", "(II)V", false));
        code.add(done);
        code.add(new FrameNode(F_SAME, 0, null, 0, null));
        code.add(new InsnNode(RETURN));

        return method;
    }

    private static boolean publicGetter(ClassNode owner, String name) {
        MethodNode result = method(owner, name, "()I");
        return result != null && (result.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC;
    }

    private static MethodNode method(ClassNode owner, String name, String desc) {
        for (MethodNode method : owner.methods) {
            if (method.name.equals(name) && method.desc.equals(desc)
                    && (method.access & (ACC_ABSTRACT | ACC_NATIVE)) == 0) return method;
        }

        return null;
    }
}

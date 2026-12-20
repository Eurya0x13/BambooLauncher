package dev.bamboo.input;

import dev.bamboo.startup.StartupSignals;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Announces successful text-widget clicks without changing the game's editor. */
public final class TextWidgetPatch implements Opcodes {
    private static final String SIGNALS = "dev/bamboo/startup/StartupSignals";
    private static final byte[] SINGLE = token("gui.narrate.editBox");
    private static final byte[] MULTILINE = token("gui.multiLineEditBox.character_limit");
    private static final byte[] SUBSTRING = token("substring");
    private static final byte[] LEGACY_CLICK = token("(III)");
    private static final byte[] DOUBLE_CLICK = token("(DDI)Z");

    private TextWidgetPatch() {}

    public static void install(Instrumentation agent, String client) {
        if (!StartupSignals.available() || client == null) return;

        agent.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefining,
                    ProtectionDomain domain, byte[] bytes) {
                if (loader == null || name == null || redefining != null ||
                        (name.indexOf('/') != -1 && !name.startsWith("net/minecraft/")))
                    return null;

                try {
                    return TextWidgetPatch.transform(bytes);
                } catch (RuntimeException | LinkageError unsupported) {
                    return null;
                }
            }
        });
    }

    public static byte[] transform(byte[] bytes) {
        boolean multiline = contains(bytes, MULTILINE);
        boolean namedEditor = multiline || contains(bytes, SINGLE);

        if (!namedEditor && (!contains(bytes, SUBSTRING) ||
                (!contains(bytes, LEGACY_CLICK) && !contains(bytes, DOUBLE_CLICK)))) return null;

        ClassReader reader = new ClassReader(bytes);
        ClassNode widget = new ClassNode(ASM9);
        reader.accept(widget, 0);
        FieldInsnNode editable = editableField(widget, multiline);
        if (editable == null && !(multiline && delegatesTextInsertion(widget))) return null;

        MethodNode click = null;
        AbstractInsnNode placedCaret = null;
        int legacyHitSlot = -1;

        for (MethodNode method : widget.methods) {
            if ((method.access & (ACC_PUBLIC | ACC_STATIC)) != ACC_PUBLIC) continue;

            List<AbstractInsnNode> ops = instructions(method);
            boolean boundedClick = method.desc.equals("(III)V") || method.desc.equals("(III)Z")
                    || method.desc.equals("(DDI)Z");
            AbstractInsnNode caret = boundedClick ? cursorPlacement(widget, ops, multiline) : null;

            if (caret == null && (boundedClick || !namedEditor || !widgetClick(method, ops)))
                continue;

            if (click != null) return null;

            click = method;
            placedCaret = caret;

            if (method.desc.equals("(III)V")) {
                // Pre-boolean GuiTextField clicks store the hit-test result before deciding focus.
                legacyHitSlot = hitTestSlot(ops);
                if (legacyHitSlot < 0) return null;
            }
        }

        if (click == null) return null;
        if (placedCaret != null) {
            click.instructions.insert(placedCaret, notifyClick(editable, legacyHitSlot));
        } else {
            // The caller has already passed the hit test when it dispatches onClick.
            // Use the entry frame, since an obfuscated return can omit the receiver.
            click.instructions.insert(notifyClick(editable, -1));
        }

        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        widget.accept(writer);

        return writer.toByteArray();
    }

    // Newer multiline widgets delegate insertion to a text model without an
    // editable flag. Only accept the direct, unconditional insertion path.
    private static boolean delegatesTextInsertion(ClassNode widget) {
        for (MethodNode method : widget.methods) {
            Type[] args = Type.getArgumentTypes(method.desc);
            if (args.length != 1 || args[0].getSort() != Type.OBJECT ||
                    Type.getReturnType(method.desc).getSort() != Type.BOOLEAN) continue;

            List<AbstractInsnNode> ops = instructions(method);
            int i = ops.size() - 7;

            if (i < 0 || ops.get(i).getOpcode() != ALOAD ||
                    ops.get(i + 1).getOpcode() != GETFIELD || ops.get(i + 2).getOpcode() != ALOAD ||
                    !(ops.get(i + 3) instanceof MethodInsnNode) ||
                    !(ops.get(i + 4) instanceof MethodInsnNode) ||
                    ops.get(i + 5).getOpcode() != ICONST_1 ||
                    ops.get(i + 6).getOpcode() != IRETURN) continue;

            FieldInsnNode model = (FieldInsnNode) ops.get(i + 1);
            MethodInsnNode text = (MethodInsnNode) ops.get(i + 3);
            MethodInsnNode insert = (MethodInsnNode) ops.get(i + 4);

            if (model.owner.equals(widget.name) && model.desc.equals("L" + insert.owner + ";") &&
                    text.owner.equals(args[0].getInternalName()) &&
                    text.desc.equals("()Ljava/lang/String;") &&
                    insert.desc.equals("(Ljava/lang/String;)V")) return true;
        }

        return false;
    }

    private static FieldInsnNode editableField(ClassNode widget, boolean multiline) {
        FieldInsnNode found = null;
        for (MethodNode method : widget.methods) {
            if ((method.access & (ACC_PUBLIC | ACC_STATIC)) != ACC_PUBLIC ||
                    Type.getReturnType(method.desc).getSort() != Type.BOOLEAN) continue;

            Type[] args = Type.getArgumentTypes(method.desc);
            if (!method.desc.equals("(CI)Z") &&
                    !(args.length == 1 && args[0].getSort() == Type.OBJECT)) continue;

            List<AbstractInsnNode> ops = instructions(method);
            for (int i = 1; i + 2 < ops.size(); i++) {
                if (!(ops.get(i) instanceof MethodInsnNode)) continue;

                MethodInsnNode text = (MethodInsnNode) ops.get(i);
                if (!(text.owner.equals("java/lang/Character") &&
                        text.desc.equals("(C)Ljava/lang/String;")) &&
                        !(args.length == 1 && text.owner.equals(args[0].getInternalName()) &&
                            text.desc.equals("()Ljava/lang/String;")))
                    continue;

                if (!(ops.get(i + 1) instanceof MethodInsnNode) ||
                        !((MethodInsnNode) ops.get(i + 1)).desc.equals("(Ljava/lang/String;)V"))
                    continue;

                if (ops.get(i + 2).getOpcode() != ICONST_1) {
                    // Read-only fields can still return true after ignoring a typed character.
                    if (ops.get(i + 2).getOpcode() != GOTO) continue;
                }

                int guard = multiline ? 1 : i - 4;
                if (guard < 0 || !(ops.get(guard) instanceof FieldInsnNode)) continue;

                FieldInsnNode field = (FieldInsnNode) ops.get(guard);
                if (field.getOpcode() != GETFIELD || !field.desc.equals("Z")
                        || ops.get(guard + 1).getOpcode() != IFEQ) continue;

                if (found != null) return null;

                found = field;
            }
        }

        return found;
    }

    private static AbstractInsnNode cursorPlacement(ClassNode widget,
            List<AbstractInsnNode> ops, boolean multiline) {
        boolean insideBounds = false;
        AbstractInsnNode result = null;

        for (AbstractInsnNode insn : ops) {
            if (!(insn instanceof MethodInsnNode)) continue;

            MethodInsnNode call = (MethodInsnNode) insn;
            if (multiline && call.owner.equals(widget.name) && call.desc.equals("(DD)V"))
                return call;

            if (call.owner.equals("java/lang/String") && call.name.equals("substring"))
                insideBounds = true;

            if (insideBounds && call.owner.equals(widget.name) && call.desc.equals("(I)V"))
                result = call;
        }

        return result;
    }

    private static boolean widgetClick(MethodNode method, List<AbstractInsnNode> ops) {
        Type[] args = Type.getArgumentTypes(method.desc);
        if (Type.getReturnType(method.desc).getSort() != Type.VOID || args.length != 2)
            return false;

        if (method.desc.equals("(DD)V")) return true;
        if (args[0].getSort() != Type.OBJECT || args[1].getSort() != Type.BOOLEAN) return false;

        // MouseButtonEvent supplies coordinates as doubles. A focus setter has no event argument.
        for (AbstractInsnNode insn : ops) {
            if (insn instanceof MethodInsnNode) {
                MethodInsnNode call = (MethodInsnNode) insn;
                if (call.owner.equals(args[0].getInternalName()) &&
                        (call.desc.equals("()D") || call.desc.equals("()Z"))) return true;
            }
        }

        return false;
    }

    private static int hitTestSlot(List<AbstractInsnNode> ops) {
        for (int i = 1; i < ops.size(); i++)
            if (ops.get(i).getOpcode() == ISTORE && ops.get(i - 1).getOpcode() == ICONST_0)
                return ((VarInsnNode) ops.get(i)).var;

        return -1;
    }

    private static InsnList notifyClick(FieldInsnNode field, int hitSlot) {
        InsnList hook = new InsnList();
        if (field == null) {
            hook.add(new InsnNode(ICONST_1));
        } else {
            hook.add(new VarInsnNode(ALOAD, 0));
            hook.add(new FieldInsnNode(GETFIELD, field.owner, field.name, field.desc));
        }

        if (hitSlot >= 0) {
            hook.add(new VarInsnNode(ILOAD, hitSlot));
            hook.add(new InsnNode(IAND));
        }

        hook.add(new MethodInsnNode(INVOKESTATIC, SIGNALS, "textInputClicked", "(Z)V", false));

        return hook;
    }

    private static List<AbstractInsnNode> instructions(MethodNode method) {
        List<AbstractInsnNode> ops = new ArrayList<>();
        for (AbstractInsnNode insn : method.instructions)
            if (insn.getOpcode() >= 0) ops.add(insn);

        return ops;
    }

    private static byte[] token(String text) {
        return text.getBytes(StandardCharsets.US_ASCII);
    }

    private static boolean contains(byte[] code, byte[] token) {
        for (int i = 0; i <= code.length - token.length; i++) {
            int n = 0;
            while (n < token.length && code[i + n] == token[n]) n++;
            if (n == token.length) return true;
        }

        return false;
    }
}

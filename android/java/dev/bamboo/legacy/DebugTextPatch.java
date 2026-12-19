package dev.bamboo.legacy;

import dev.bamboo.agent.ClientPatches;
import java.io.IOException;
import java.nio.file.Path;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.function.Predicate;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.LdcInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Resolves the stock F3 list renderers and their font's immediate-mode glyphs. */
final class DebugTextPatch implements Opcodes {
    private static final String DISPLAY = "Display: %dx%d (%s)";
    private static final String ALLOCATED = "Allocated: % 2d%% %03dMB";
    private static final String GL11 = "org/lwjgl/opengl/GL11";
    private static final String TEXT = "org/lwjgl/opengl/BambooDebugText";
    private static final String DRAW = "(Ljava/lang/String;III)I";
    private static final String BATCHED_LINE = "bamboo$drawDebugLine";
    private static final String[] GL_CALLS = {"glBegin", "glTexCoord2f", "glVertex3f", "glEnd"};
    private static final String[] HOOKS = {"beginGlyph", "texCoord", "vertex", "endGlyph"};
    private static final String[] SIGNATURES = {"(I)V", "(FF)V", "(FFF)V", "()V"};
    private static final int[] GLYPH_ORDER = {0, 1, 2, 1, 2, 1, 2, 1, 2, 3};

    private DebugTextPatch() {}

    static Map<String, byte[]> prepare(Path client, LegacyClientClasses classes, ClassLoader loader)
            throws IOException {
        List<ClassNode> overlays = new ArrayList<>();
        for (ClassNode candidate : classes.referencing(DISPLAY)) {
            if (candidate.methods.stream().anyMatch(m -> m.desc.equals("()Ljava/util/List;")
                    && hasString(m, DISPLAY) && hasString(m, ALLOCATED))) {
                overlays.add(candidate);
            }
        }

        // Earlier clients (including 1.7.10) draw their debug HUD inline.
        if (overlays.isEmpty()) return Collections.emptyMap();

        require(overlays.size() == 1, "debug overlay");
        ClassNode overlay = overlays.get(0);
        List<MethodInsnNode> lines = lineDraws(overlay);
        require(lines.size() == 2 && sameCall(lines.get(0), lines.get(1)), "left and right text");
        MethodInsnNode draw = lines.get(0);
        require(!overlay.name.equals(draw.owner) && classes.has(draw.owner), "font class");

        return ClientPatches.patchClasses(client, loader, Arrays.asList(draw.owner, overlay.name),
                (name, bytes) -> name.equals(draw.owner) ? patchFont(bytes, classes)
                : patchOverlay(name, bytes, draw));
    }

    private static List<MethodInsnNode> lineDraws(ClassNode overlay) {
        List<MethodInsnNode> draws = new ArrayList<>();
        for (MethodNode method : overlay.methods) {
            if (method.desc.endsWith(")V") && !calls(method, call ->
                    call.owner.equals("java/util/List") && call.name.equals("get")
                            && call.desc.equals("(I)Ljava/lang/Object;")).isEmpty()) {
                draws.addAll(calls(method,
                        call -> call.getOpcode() == INVOKEVIRTUAL && call.desc.equals(DRAW)));
            }
        }

        return draws;
    }

    private static byte[] patchFont(byte[] bytes, LegacyClientClasses classes) {
        ClassReader reader = new ClassReader(bytes);
        ClassNode font = read(reader);
        patchGlyph(font, classes, "(IZ)F");
        patchGlyph(font, classes, "(CZ)F");

        return write(reader, font);
    }

    private static void patchGlyph(ClassNode font, LegacyClientClasses classes, String signature) {
        List<MethodInsnNode> glyph = null;
        for (MethodNode method : font.methods) {
            if (!method.desc.equals(signature)) continue;

            List<MethodInsnNode> calls = calls(method, call -> call.getOpcode() == INVOKESTATIC);
            if (!isTriangleStrip(calls, classes)) continue;

            require(glyph == null, "unique glyph " + signature);
            glyph = calls;
        }

        require(glyph != null, "triangle strip glyph " + signature);

        for (int i = 0; i < GLYPH_ORDER.length; i++) {
            MethodInsnNode call = glyph.get(i);
            call.owner = TEXT;
            call.name = HOOKS[GLYPH_ORDER[i]];
        }
    }

    private static boolean isTriangleStrip(
            List<MethodInsnNode> calls, LegacyClientClasses classes) {
        if (calls.size() != GLYPH_ORDER.length) return false;

        AbstractInsnNode mode = previousOpcode(calls.get(0));
        if (mode == null || mode.getOpcode() != ICONST_5) return false;
        for (int i = 0; i < GLYPH_ORDER.length; i++) {
            int operation = GLYPH_ORDER[i];
            if (!isGlCall(calls.get(i), classes, operation)) return false;
        }

        return true;
    }

    private static boolean isGlCall(MethodInsnNode call, LegacyClientClasses classes,
            int operation) {
        if (call.itf || !call.desc.equals(SIGNATURES[operation])) return false;
        if (call.owner.equals(GL11)) return call.name.equals(GL_CALLS[operation]);
        if (!classes.has(call.owner)) return false;

        // Newer legacy clients pass these calls through GlStateManager.
        for (MethodNode wrapper : classes.get(call.owner).methods) {
            if ((wrapper.access & ACC_STATIC) == 0 || !sameMethod(wrapper, call)) continue;

            Type[] arguments = Type.getArgumentTypes(call.desc);
            if (wrapper.instructions.size() != arguments.length + 2 ||
                    !wrapper.tryCatchBlocks.isEmpty())
                return false;

            for (int i = 0; i < arguments.length; i++) {
                AbstractInsnNode load = wrapper.instructions.get(i);
                if (!(load instanceof VarInsnNode) || ((VarInsnNode) load).var != i
                        || load.getOpcode() != arguments[i].getOpcode(ILOAD)) return false;
            }

            AbstractInsnNode target = wrapper.instructions.get(arguments.length);
            if (!(target instanceof MethodInsnNode) || target.getOpcode() != INVOKESTATIC)
                return false;

            MethodInsnNode gl = (MethodInsnNode) target;

            return gl.owner.equals(GL11) && gl.name.equals(GL_CALLS[operation]) &&
                    gl.desc.equals(call.desc) &&
                    wrapper.instructions.getLast().getOpcode() == RETURN;
        }

        return false;
    }

    private static byte[] patchOverlay(String name, byte[] bytes, MethodInsnNode draw) {
        // Preserve the pinned 1.12.2 usage lines in the same class replacement.
        byte[] hardware;
        try {
            hardware = LegacyHardwareAgent.patch(name, bytes);
        } catch (NoSuchAlgorithmException error) {
            throw new IllegalStateException(error);
        }

        ClassReader reader = new ClassReader(hardware != null ? hardware : bytes);
        ClassNode overlay = read(reader);
        List<MethodInsnNode> lines = lineDraws(overlay);

        require(lines.size() == 2 && lines.stream().allMatch(line -> sameCall(line, draw)),
                "draw calls");
        String descriptor = "(L" + draw.owner + ";" + draw.desc.substring(1);
        for (MethodInsnNode line : lines) {
            line.setOpcode(INVOKESTATIC);
            line.owner = overlay.name;
            line.name = BATCHED_LINE;
            line.desc = descriptor;
        }

        addDrawLine(overlay, draw, descriptor);

        return write(reader, overlay);
    }

    private static ClassNode read(ClassReader reader) {
        ClassNode node = new ClassNode(ASM9);
        reader.accept(node, 0);
        return node;
    }

    private static byte[] write(ClassReader reader, ClassNode node) {
        ClassWriter writer = new ClassWriter(reader, 0);
        node.accept(writer);
        return writer.toByteArray();
    }

    private static void require(boolean condition, String role) {
        if (!condition)
            throw new IllegalStateException("missing or ambiguous vanilla F3 hook: " + role);
    }

    private static void addDrawLine(ClassNode overlay, MethodInsnNode draw, String descriptor) {
        MethodVisitor method = overlay.visitMethod(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC,
                BATCHED_LINE, descriptor, null, null);
        Label start = new Label();
        Label end = new Label();
        Label failed = new Label();

        method.visitCode();
        method.visitTryCatchBlock(start, end, failed, null);
        method.visitVarInsn(ALOAD, 1);
        method.visitMethodInsn(INVOKESTATIC, TEXT, "beginLine", "(Ljava/lang/String;)V", false);
        method.visitLabel(start);
        method.visitVarInsn(ALOAD, 0);
        method.visitVarInsn(ALOAD, 1);
        method.visitVarInsn(ILOAD, 2);
        method.visitVarInsn(ILOAD, 3);
        method.visitVarInsn(ILOAD, 4);
        method.visitMethodInsn(INVOKEVIRTUAL, draw.owner, draw.name, draw.desc, false);
        method.visitLabel(end);
        method.visitMethodInsn(INVOKESTATIC, TEXT, "endLine", "()V", false);
        method.visitInsn(IRETURN);
        method.visitLabel(failed);
        method.visitFrame(F_SAME1, 0, null, 1, new Object[]{"java/lang/Throwable"});
        method.visitMethodInsn(INVOKESTATIC, TEXT, "cancelLine", "()V", false);
        method.visitInsn(ATHROW);
        method.visitMaxs(5, 5);
        method.visitEnd();
    }

    private static AbstractInsnNode previousOpcode(AbstractInsnNode node) {
        AbstractInsnNode previous = node.getPrevious();
        while (previous != null && previous.getOpcode() < 0) previous = previous.getPrevious();

        require(previous != null, "preceding operand");
        return previous;
    }

    private static boolean hasString(MethodNode method, String literal) {
        for (AbstractInsnNode insn : method.instructions) {
            if (insn instanceof LdcInsnNode && literal.equals(((LdcInsnNode) insn).cst))
                return true;
        }

        return false;
    }

    private static boolean sameMethod(MethodNode method, MethodInsnNode call) {
        return method.name.equals(call.name) && method.desc.equals(call.desc);
    }

    private static boolean sameCall(MethodInsnNode call, MethodInsnNode other) {
        return call.getOpcode() == other.getOpcode() && call.owner.equals(other.owner)
                && call.name.equals(other.name) && call.desc.equals(other.desc);
    }

    private static List<MethodInsnNode> calls(MethodNode method,
            Predicate<MethodInsnNode> predicate) {
        List<MethodInsnNode> matches = new ArrayList<>();
        for (AbstractInsnNode insn : method.instructions) {
            if (insn instanceof MethodInsnNode && predicate.test((MethodInsnNode) insn)) {
                matches.add((MethodInsnNode) insn);
            }
        }

        return matches;
    }
}

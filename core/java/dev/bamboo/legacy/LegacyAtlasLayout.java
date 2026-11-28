package dev.bamboo.legacy;

import static org.objectweb.asm.Opcodes.*;

import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Predicate;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.IntInsnNode;
import org.objectweb.asm.tree.LdcInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TypeInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

/** Resolves the vanilla LWJGL 2 atlas and chunk renderer from their bytecode. */
final class LegacyAtlasLayout {
    static final String UPLOAD = "([[IIIIIZZ)V";
    private static final String FUTURE = "Lcom/google/common/util/concurrent/ListenableFuture;";

    private LegacyAtlasLayout() {}

    static LegacyAtlasPatch resolve(Path client, LegacyClientClasses classes) {
        ClassNode atlas = one(classes.referencing("textures/atlas/blocks.png"),
                c -> c.methods.stream().anyMatch(m -> hasString(m, "Stitching texture atlas")), "block atlas");
        boolean displayLists = atlas.methods.stream().anyMatch(m -> hasString(m, "textures/atlas/items.png"));
        MethodNode stitch = one(atlas.methods, m -> hasString(m, "Stitching texture atlas"), "atlas stitch");
        require((stitch.access & ACC_STATIC) == 0 && Type.getReturnType(stitch.desc).equals(Type.VOID_TYPE),
                "instance atlas stitch returning void");
        MethodNode reload = one(atlas.methods,
                m -> hasCall(m, call -> call.owner.equals(atlas.name) && sameMethod(stitch, call)), "atlas reload");
        MethodNode tick = one(atlas.methods, m -> m.desc.equals("()V")
                && hasCall(m, call -> call.owner.equals("java/util/List") && call.name.equals("iterator")), "atlas tick");
        FieldNode animations = one(atlas.fields, f -> f.desc.equals("Ljava/util/List;"), "atlas animations");
        MethodInsnNode update = one(calls(tick, call -> call.getOpcode() == INVOKEVIRTUAL
                && call.desc.equals("()V") && classes.has(call.owner)), m -> true, "sprite animation update");
        MethodInsnNode bind = one(calls(tick, call -> call.getOpcode() == INVOKESTATIC
                && call.desc.equals("(I)V") && classes.has(call.owner)), m -> true, "atlas bind");
        MethodInsnNode texture = one(calls(tick,
                call -> call.getOpcode() == INVOKEVIRTUAL && call.desc.equals("()I")), m -> true, "texture id");

        ClassNode sprite = classes.get(update.owner);
        List<MethodNode> animation = new ArrayList<>();
        for (MethodNode method : sprite.methods) {
            if (hasCall(method, call -> call.getOpcode() == INVOKESTATIC && call.owner.equals(bind.owner)
                    && call.desc.equals(UPLOAD))) animation.add(method);
        }
        require(animation.size() == (displayLists ? 1 : 2) && animation.stream().anyMatch(m -> sameMethod(m, update)),
                "sprite animation uploads");
        MethodNode keyframe = one(animation, m -> sameMethod(m, update), "sprite keyframe");
        MethodInsnNode upload = one(calls(keyframe,
                call -> call.owner.equals(bind.owner) && call.desc.equals(UPLOAD)), m -> true, "mip upload");
        require(animation.stream().allMatch(m -> calls(m, call -> sameCall(upload, call)).size() == 1),
                "matching mip upload in every animation method");
        MethodNode interpolation = displayLists ? null
                : one(animation, m -> m != keyframe && m.desc.equals("()V")
                        && (m.access & (ACC_PRIVATE | ACC_STATIC)) == ACC_PRIVATE, "sprite interpolation");
        List<MethodNode> uv = new ArrayList<>();
        for (MethodNode method : sprite.methods) {
            if ((method.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC
                    && (method.desc.equals("()F") || method.desc.equals("(D)F") || method.desc.equals("(F)F"))) {
                uv.add(method);
            }
        }
        require(uv.size() == 6 || uv.size() == 8, "sprite UV accessors");

        LegacyAtlasPatch.MeshClasses mesh = displayLists ? null : meshes(classes);
        LegacyAtlasPatch.AtlasClasses textures = new LegacyAtlasPatch.AtlasClasses(
                atlas.name, sprite.name, animations.name, stitch, reload, tick, bind, texture,
                upload, mesh == null ? null : mesh.vbosEnabled, uv, keyframe, interpolation,
                displayLists ? blockAtlasType(atlas) : null);
        if (displayLists) {
            return new LegacyAtlasPatch(version(client), textures, displayLists(classes));
        }
        return new LegacyAtlasPatch(version(client), textures, quads(classes, sprite.name), mesh);
    }

    private static String blockAtlasType(ClassNode atlas) {
        MethodNode constructor = one(atlas.methods, m -> m.name.equals("<init>")
                && m.desc.equals("(ILjava/lang/String;)V"), "block and item atlas constructor");
        List<FieldInsnNode> candidates = new ArrayList<>();
        for (AbstractInsnNode insn : constructor.instructions) {
            if (insn.getOpcode() != PUTFIELD) continue;
            FieldInsnNode field = (FieldInsnNode) insn;
            if (field.owner.equals(atlas.name) && field.desc.equals("I")
                    && local(previousOpcode(insn), ILOAD, 1)) candidates.add(field);
        }
        return one(candidates, field -> true, "block atlas type field").name;
    }

    private static LegacyAtlasPatch.DisplayListClasses displayLists(LegacyClientClasses classes) {
        Predicate<MethodNode> beginsChunk = m -> m.desc.equals("(I)V")
                && hasCall(m, call -> gl(call, "glNewList", "(II)V"))
                && hasCall(m, call -> gl(call, "glPushMatrix", "()V"));
        ClassNode chunk = one(classes.referencing("glNewList"),
                c -> c.methods.stream().anyMatch(beginsChunk), "display-list chunk");
        MethodNode begin = one(chunk.methods, beginsChunk, "chunk list start");
        MethodNode end = one(chunk.methods, m -> hasCall(m, call -> gl(call, "glEndList", "()V"))
                && hasCall(m, call -> gl(call, "glPopMatrix", "()V")), "chunk list end");
        MethodNode rebuild = one(chunk.methods, m -> hasCall(m, call -> call.owner.equals(chunk.name) && sameMethod(begin, call))
                && hasCall(m, call -> call.owner.equals(chunk.name) && sameMethod(end, call))
                && hasCall(m, call -> call.owner.equals("java/util/List") && call.name.equals("clear")),
                "full chunk rebuild");
        Type[] args = Type.getArgumentTypes(rebuild.desc);
        require(args.length == 1 && args[0].getSort() == Type.OBJECT
                && Type.getReturnType(rebuild.desc).equals(Type.VOID_TYPE), "chunk rebuild signature");

        MethodInsnNode newList = one(calls(begin, call -> gl(call, "glNewList", "(II)V")), m -> true, "new chunk list");
        AbstractInsnNode mode = previousOpcode(newList);
        AbstractInsnNode add = previousOpcode(mode);
        AbstractInsnNode layer = previousOpcode(add);
        AbstractInsnNode base = previousOpcode(layer);
        require(mode instanceof IntInsnNode && ((IntInsnNode) mode).operand == 0x1300
                && add.getOpcode() == IADD && local(layer, ILOAD, 1) && base.getOpcode() == GETFIELD,
                "chunk list name and compile mode");
        FieldInsnNode field = (FieldInsnNode) base;
        require(field.owner.equals(chunk.name) && field.desc.equals("I")
                && local(previousOpcode(base), ALOAD, 0), "chunk list base field");

        ClassNode batches = one(classes.referencing("glCallLists"), c -> c.methods.stream().anyMatch(m ->
                hasCall(m, call -> gl(call, "glCallLists", "(Ljava/nio/IntBuffer;)V"))), "chunk list batches");
        MethodNode draw = one(batches.methods, m ->
                hasCall(m, call -> gl(call, "glCallLists", "(Ljava/nio/IntBuffer;)V")), "batch terrain draw");
        require(classes.referencing("glListBase").stream().noneMatch(c -> c.methods.stream()
                .anyMatch(m -> hasCall(m, call -> gl(call, "glListBase", "(I)V")))), "default list base");
        Map<String, Integer> deletes = new HashMap<>();
        for (ClassNode owner : classes.referencing("glDeleteLists")) {
            for (MethodNode method : owner.methods) {
                int count = calls(method, call -> gl(call, "glDeleteLists", "(II)V")).size();
                if (count != 0) deletes.merge(owner.name, count, Integer::sum);
            }
        }
        return new LegacyAtlasPatch.DisplayListClasses(chunk.name, begin, end, rebuild, field.name,
                batches.name, draw, deletes);
    }

    private static boolean gl(MethodInsnNode call, String name, String descriptor) {
        return call.getOpcode() == INVOKESTATIC && call.owner.equals("org/lwjgl/opengl/GL11")
                && call.name.equals(name) && call.desc.equals(descriptor);
    }

    static AbstractInsnNode previousOpcode(AbstractInsnNode node) {
        AbstractInsnNode previous = node.getPrevious();
        while (previous != null && previous.getOpcode() < 0) previous = previous.getPrevious();
        require(previous != null, "preceding list operand");
        return previous;
    }

    private static boolean local(AbstractInsnNode insn, int opcode, int index) {
        return insn.getOpcode() == opcode && ((VarInsnNode) insn).var == index;
    }

    private static LegacyAtlasPatch.QuadClasses quads(LegacyClientClasses classes, String sprite) {
        String spriteType = ref(sprite);
        ClassNode retextured = one(classes.referencing(spriteType + ")V"),
                c -> c.methods.stream().anyMatch(m -> m.name.equals("<init>")
                        && m.desc.equals("(" + ref(c.superName) + spriteType + ")V")), "retextured quad");
        ClassNode quad = classes.get(retextured.superName);
        MethodNode vertices = one(quad.methods, m -> m.desc.equals("()[I") && (m.access & ACC_PUBLIC) != 0,
                "quad vertices");
        FieldNode replacement = one(retextured.fields, f -> f.desc.equals(spriteType), "replacement sprite");
        FieldNode original = null;
        for (FieldNode field : quad.fields) {
            if (!field.desc.equals(spriteType)) continue;
            require(original == null, "one original quad sprite");
            original = field;
        }
        if (original != null) {
            return new LegacyAtlasPatch.QuadClasses(quad.name, retextured.name, vertices,
                    original.name, replacement.name, null, null);
        }

        // Early baked quads only store UVs. Retain the sprite passed to the factory.
        String result = ")" + ref(quad.name);
        ClassNode bakery = one(classes.referencing(result), c -> c.methods.stream()
                .anyMatch(m -> bakes(m, quad.name, sprite)), "quad bakery");
        MethodNode bake = one(bakery.methods, m -> bakes(m, quad.name, sprite), "face bake");
        return new LegacyAtlasPatch.QuadClasses(quad.name, retextured.name, vertices,
                null, replacement.name, bakery.name, bake);
    }

    private static boolean bakes(MethodNode method, String quad, String sprite) {
        return (method.access & ACC_STATIC) == 0 && method.desc.endsWith(")" + ref(quad))
                && argumentsOfType(method, sprite) == 1 && constructs(method, quad);
    }

    private static LegacyAtlasPatch.MeshClasses meshes(LegacyClientClasses classes) {
        ClassNode dispatcher = one(classes.referencing(FUTURE), c -> c.methods.stream()
                .anyMatch(m -> queuesUpload(c, m)), "chunk upload dispatcher");
        MethodNode queue = one(dispatcher.methods, m -> queuesUpload(dispatcher, m), "chunk upload queue");
        Type[] args = Type.getArgumentTypes(queue.desc);
        String layer = args[0].getInternalName();
        String chunk = args[2].getInternalName();
        String compiled = args[3].getInternalName();
        MethodInsnNode upload = one(calls(queue, call -> isUpload(dispatcher, args[1], call)),
                m -> true, "vertex buffer upload");
        String buffer = Type.getArgumentTypes(upload.desc)[1].getInternalName();
        MethodInsnNode vbosEnabled = one(calls(queue, call -> call.getOpcode() == INVOKESTATIC
                && call.desc.equals("()Z") && classes.has(call.owner)), m -> true, "VBO setting");
        MethodNode rebuild = one(classes.get(chunk).methods, m -> {
            Type[] types = Type.getArgumentTypes(m.desc);
            return m.desc.endsWith(")V") && types.length == 4 && types[0].equals(Type.FLOAT_TYPE)
                    && types[1].equals(Type.FLOAT_TYPE) && types[2].equals(Type.FLOAT_TYPE)
                    && types[3].getSort() == Type.OBJECT && constructs(m, compiled);
        }, "chunk rebuild");
        String task = Type.getArgumentTypes(rebuild.desc)[3].getInternalName();
        MethodNode compiledResult = one(classes.get(task).methods, m -> m.desc.equals("()" + ref(compiled)),
                "compiled chunk result");

        String layerDraw = "(" + ref(layer) + ")V";
        ClassNode vboList = one(classes.referencing(layerDraw), c -> c.methods.stream().anyMatch(m ->
                m.desc.equals(layerDraw) && hasCall(m, call -> call.owner.equals(buffer)
                        && call.getOpcode() == INVOKEVIRTUAL && call.desc.equals("(I)V"))), "VBO render list");
        MethodNode draw = one(vboList.methods, m -> m.desc.equals(layerDraw) && hasCall(m,
                call -> call.owner.equals(buffer) && call.getOpcode() == INVOKEVIRTUAL
                        && call.desc.equals("(I)V")), "VBO layer draw");
        MethodInsnNode drawBuffer = one(calls(draw, call -> call.owner.equals(buffer)
                && call.getOpcode() == INVOKEVIRTUAL && call.desc.equals("(I)V")), m -> true, "vertex buffer draw");
        ClassNode displayList = one(classes.referencing(layerDraw), c -> c != vboList
                && c.superName.equals(vboList.superName) && c.methods.stream().anyMatch(m ->
                        m.name.equals(draw.name) && m.desc.equals(layerDraw)), "display list fallback");
        return new LegacyAtlasPatch.MeshClasses(chunk, task, compiled, buffer, dispatcher.name,
                vboList.name, displayList.name, draw, drawBuffer, rebuild, compiledResult, queue, upload, vbosEnabled);
    }

    private static boolean queuesUpload(ClassNode owner, MethodNode method) {
        if (!method.desc.endsWith(")" + FUTURE) || (method.access & ACC_STATIC) != 0) return false;
        Type[] args = Type.getArgumentTypes(method.desc);
        if (args.length != 4 && (args.length != 5 || !args[4].equals(Type.DOUBLE_TYPE))) return false;
        for (int i = 0; i < 4; i++) {
            if (args[i].getSort() != Type.OBJECT || args[i].getInternalName().contains("/")) return false;
        }
        return hasCall(method, call -> isUpload(owner, args[1], call));
    }

    private static boolean isUpload(ClassNode owner, Type builder, MethodInsnNode call) {
        if (call.getOpcode() != INVOKESPECIAL || !call.owner.equals(owner.name) || !call.desc.endsWith(")V")) return false;
        Type[] args = Type.getArgumentTypes(call.desc);
        return args.length == 2 && args[0].equals(builder) && args[1].getSort() == Type.OBJECT;
    }

    private static long argumentsOfType(MethodNode method, String type) {
        long count = 0;
        for (Type argument : Type.getArgumentTypes(method.desc)) {
            if (argument.getDescriptor().equals(ref(type))) count++;
        }
        return count;
    }

    private static boolean constructs(MethodNode method, String type) {
        for (AbstractInsnNode insn : method.instructions) {
            if (insn.getOpcode() == NEW && ((TypeInsnNode) insn).desc.equals(type)) return true;
        }
        return false;
    }

    static boolean hasString(MethodNode method, String literal) {
        for (AbstractInsnNode insn : method.instructions) {
            if (insn instanceof LdcInsnNode && literal.equals(((LdcInsnNode) insn).cst)) return true;
        }
        return false;
    }

    static boolean sameMethod(MethodNode method, MethodInsnNode call) {
        return method.name.equals(call.name) && method.desc.equals(call.desc);
    }

    static boolean sameCall(MethodInsnNode call, MethodInsnNode other) {
        return call.getOpcode() == other.getOpcode() && call.owner.equals(other.owner)
                && call.name.equals(other.name) && call.desc.equals(other.desc);
    }

    static List<MethodInsnNode> calls(MethodNode method, Predicate<MethodInsnNode> predicate) {
        List<MethodInsnNode> matches = new ArrayList<>();
        for (AbstractInsnNode insn : method.instructions) {
            if (insn instanceof MethodInsnNode && predicate.test((MethodInsnNode) insn)) {
                matches.add((MethodInsnNode) insn);
            }
        }
        return matches;
    }

    private static boolean hasCall(MethodNode method, Predicate<MethodInsnNode> predicate) {
        for (AbstractInsnNode insn : method.instructions) {
            if (insn instanceof MethodInsnNode && predicate.test((MethodInsnNode) insn)) return true;
        }
        return false;
    }

    private static <T> T one(List<T> values, Predicate<T> matches, String role) {
        T found = null;
        for (T value : values) {
            if (!matches.test(value)) continue;
            require(found == null, "unambiguous " + role);
            found = value;
        }
        require(found != null, role);
        return found;
    }

    private static void require(boolean condition, String role) {
        if (!condition) throw new IllegalStateException("missing or ambiguous vanilla atlas hook: " + role);
    }

    static String ref(String owner) {
        return "L" + owner + ";";
    }

    private static String version(Path client) {
        String file = client.getFileName().toString();
        return file.endsWith(".jar") ? file.substring(0, file.length() - 4) : file;
    }
}

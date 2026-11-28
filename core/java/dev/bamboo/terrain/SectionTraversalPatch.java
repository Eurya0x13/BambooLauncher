package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.tree.*;

/**
 * Uses integer coordinates for the compiler's fixed section loop, in the game's original order.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/compile/tasks/ChunkBuilderMeshingTask.java#L89-L122">Sodium's fixed section traversal</a>
 */
final class SectionTraversalPatch {
    private static final String CHUNK = "net/minecraft/client/renderer/chunk/";
    private static final String POSITION = "net/minecraft/core/BlockPos";
    private static final String CURSOR = POSITION + "$MutableBlockPos";
    private static final List<String> COMPILERS = List.of("SectionCompiler",
            "SectionRenderDispatcher$RenderSection$RebuildTask", "ChunkRenderDispatcher$RenderChunk$RebuildTask");
    private static final int EDGE = 16;

    private record Loop(MethodNode method, VarInsnNode min, VarInsnNode iterator, VarInsnNode test,
                        JumpInsnNode exit, VarInsnNode read, VarInsnNode position) {}

    private SectionTraversalPatch() {}

    static boolean apply(AtlasMappings names, AtlasPatch.Classes classes, Map<String, AtlasPatch.Replacement> patches)
            throws IOException {
        String position = names.type(POSITION);
        for (String name : COMPILERS) {
            String owner = names.type(CHUNK + name);
            AtlasPatch.Replacement earlier = patches.get(owner);
            byte[] original = earlier == null ? classes.read(owner) : earlier.original();
            if (original == null) continue;
            var reader = new ClassReader(earlier == null ? original : earlier.patched());
            var compiler = new ClassNode();
            reader.accept(compiler, ClassReader.EXPAND_FRAMES);
            if (!owner.equals(compiler.name)) continue;
            Loop loop = null;
            for (MethodNode method : compiler.methods) {
                if (!"compile".equals(names.member(owner, method.name, method.desc))) continue;
                Loop match = findLoop(names, method, position);
                if (match == null) continue;
                if (loop != null) return false;
                loop = match;
            }
            if (loop == null) continue;

            String cursor = names.type(CURSOR);
            ClassNode mutable = read(classes, cursor);
            ClassNode blockPos = read(classes, position);
            String vectorName = names.type("net/minecraft/core/Vec3i");
            ClassNode vector = read(classes, vectorName);
            if (mutable == null || blockPos == null || vector == null
                    || !position.equals(mutable.superName) || !vectorName.equals(blockPos.superName)) return false;
            MethodNode set = publicMethod(names, mutable, "set", "(III)L" + cursor + ";");
            MethodNode constructor = publicMethod(names, mutable, "<init>", "()V");
            var coordinates = new ArrayList<MethodNode>();
            for (String coordinate : List.of("getX", "getY", "getZ")) {
                MethodNode getter = publicMethod(names, vector, coordinate, "()I");
                if (getter == null) return false;
                coordinates.add(getter);
            }
            if (set == null || constructor == null) return false;
            replaceLoop(loop, vectorName, cursor, set, coordinates);
            var writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
            compiler.accept(writer);
            patches.put(owner, new AtlasPatch.Replacement(original, writer.toByteArray()));
            return true;
        }
        return false;
    }

    private static Loop findLoop(AtlasMappings names, MethodNode method, String position) {
        Loop found = null;
        String boundsType = "(L" + position + ";L" + position + ";)Ljava/lang/Iterable;";
        for (AbstractInsnNode node : method.instructions) {
            if (!(node instanceof MethodInsnNode bounds) || bounds.getOpcode() != INVOKESTATIC
                    || !bounds.owner.equals(position) || !bounds.desc.equals(boundsType)
                    || !"betweenClosed".equals(names.member(position, bounds.name, bounds.desc))
                    || !(previous(bounds) instanceof VarInsnNode max) || max.getOpcode() != ALOAD
                    || !(previous(max) instanceof VarInsnNode min) || min.getOpcode() != ALOAD
                    || !sectionEnd(names, position, min, max.var)) continue;
            if (!interfaceCall(next(bounds), "java/lang/Iterable", "iterator", "()Ljava/util/Iterator;")
                    || !(next(next(bounds)) instanceof VarInsnNode store) || store.getOpcode() != ASTORE
                    || !(next(store) instanceof VarInsnNode test) || !load(test, store.var)
                    || !interfaceCall(next(test), "java/util/Iterator", "hasNext", "()Z")
                    || !(next(next(test)) instanceof JumpInsnNode exit) || exit.getOpcode() != IFEQ
                    || !(next(exit) instanceof VarInsnNode read) || !load(read, store.var)
                    || !interfaceCall(next(read), "java/util/Iterator", "next", "()Ljava/lang/Object;")
                    || !(next(next(read)) instanceof TypeInsnNode cast) || cast.getOpcode() != CHECKCAST
                    || !cast.desc.equals(position)
                    || !(next(cast) instanceof VarInsnNode save) || save.getOpcode() != ASTORE
                    || !readsSectionState(names, position, save) || !canReplaceIterator(method, store, test, read, exit)) {
                continue;
            }
            if (found != null) return null;
            found = new Loop(method, min, store, test, exit, read, save);
        }
        return found;
    }

    private static boolean sectionEnd(AtlasMappings names, String position, VarInsnNode min, int maxSlot) {
        String descriptor = "(III)L" + position + ";";
        for (AbstractInsnNode node = previous(min); node != null; node = previous(node)) {
            if (!(node instanceof VarInsnNode end) || end.var != maxSlot || end.getOpcode() != ASTORE) continue;
            if (!(previous(end) instanceof MethodInsnNode offset) || offset.getOpcode() != INVOKEVIRTUAL
                    || !offset.owner.equals(position) || !offset.desc.equals(descriptor)
                    || !"offset".equals(names.member(position, offset.name, descriptor))) return false;
            AbstractInsnNode argument = previous(offset);
            for (int axis = 0; axis < 3; axis++) {
                if (!(argument instanceof IntInsnNode coordinate) || coordinate.getOpcode() != BIPUSH
                        || coordinate.operand != EDGE - 1) return false;
                argument = previous(argument);
            }
            return load(argument, min.var);
        }
        return false;
    }

    private static boolean readsSectionState(AtlasMappings names, String position, VarInsnNode saved) {
        String state = names.type("net/minecraft/world/level/block/state/BlockState");
        AbstractInsnNode region = next(saved);
        AbstractInsnNode cursor = next(region);
        if (!load(cursor, saved.var) || !(next(cursor) instanceof MethodInsnNode call)
                || call.getOpcode() != INVOKEVIRTUAL || !call.desc.equals("(L" + position + ";)L" + state + ";")) return false;
        return (call.owner.equals(names.type(CHUNK + "RenderChunkRegion"))
                || call.owner.equals(names.type(CHUNK + "RenderSectionRegion")))
                && "getBlockState".equals(names.member(call.owner, call.name, call.desc));
    }

    private static boolean canReplaceIterator(MethodNode method, VarInsnNode store, VarInsnNode test, VarInsnNode read,
            JumpInsnNode exit) {
        int end = method.instructions.indexOf(exit.label);
        if (end <= method.instructions.indexOf(read)) return false;
        boolean loop = false;
        for (AbstractInsnNode node = store.getNext(); node != null; node = node.getNext()) {
            if (node instanceof VarInsnNode variable && variable.var == store.var && node != test && node != read) {
                if (method.instructions.indexOf(node) > end && variable.getOpcode() == ASTORE) break;
                return false;
            }
            if (node instanceof JumpInsnNode jump && jump.getOpcode() == GOTO && next(jump.label) == test) loop = true;
        }
        return loop;
    }

    private static void replaceLoop(Loop loop, String vector, String cursor, MethodNode set,
            List<MethodNode> coordinates) {
        int index = loop.method.maxLocals;
        int firstOrigin = index + 1;
        int cursorSlot = index + 4;
        loop.method.maxLocals = cursorSlot + 1;
        var locals = new InsnList();
        for (int slot = index; slot < cursorSlot; slot++) {
            locals.add(new InsnNode(ICONST_0));
            locals.add(new VarInsnNode(ISTORE, slot));
        }
        locals.add(new InsnNode(ACONST_NULL));
        locals.add(new VarInsnNode(ASTORE, cursorSlot));
        // These locals are initialized on method entry, including paths that never enter the region loop.
        for (AbstractInsnNode node : loop.method.instructions) {
            if (!(node instanceof FrameNode frame)) continue;
            int slots = 0;
            for (Object local : frame.local) slots += local == LONG || local == DOUBLE ? 2 : 1;
            while (slots++ < index) frame.local.add(TOP);
            frame.local.addAll(List.of(INTEGER, INTEGER, INTEGER, INTEGER, cursor));
        }
        loop.method.instructions.insert(locals);

        var setup = new InsnList();
        for (int axis = 0; axis < coordinates.size(); axis++) {
            setup.add(new VarInsnNode(ALOAD, loop.min.var));
            setup.add(new MethodInsnNode(INVOKEVIRTUAL, vector, coordinates.get(axis).name, "()I", false));
            setup.add(new VarInsnNode(ISTORE, firstOrigin + axis));
        }
        setup.add(new TypeInsnNode(NEW, cursor));
        setup.add(new InsnNode(DUP));
        setup.add(new MethodInsnNode(INVOKESPECIAL, cursor, "<init>", "()V", false));
        setup.add(new VarInsnNode(ASTORE, cursorSlot));
        // Preserve the original Iterator local's stack-map type until that slot is reused.
        setup.add(new InsnNode(ACONST_NULL));
        replace(loop.method, loop.min, loop.iterator, setup);

        var limit = new InsnList();
        limit.add(new VarInsnNode(ILOAD, index));
        limit.add(new IntInsnNode(SIPUSH, EDGE * EDGE * EDGE));
        limit.add(new JumpInsnNode(IF_ICMPGE, loop.exit.label));
        replace(loop.method, loop.test, next(loop.exit), limit);

        var move = new InsnList();
        move.add(new VarInsnNode(ALOAD, cursorSlot));
        for (int axis = 0; axis < coordinates.size(); axis++) {
            move.add(new VarInsnNode(ILOAD, firstOrigin + axis));
            move.add(new VarInsnNode(ILOAD, index));
            if (axis != 0) {
                move.add(new IntInsnNode(BIPUSH, axis * 4));
                move.add(new InsnNode(IUSHR));
            }
            if (axis != 2) {
                move.add(new IntInsnNode(BIPUSH, EDGE - 1));
                move.add(new InsnNode(IAND));
            }
            move.add(new InsnNode(IADD));
        }
        move.add(new MethodInsnNode(INVOKEVIRTUAL, cursor, set.name, set.desc, false));
        move.add(new IincInsnNode(index, 1));
        replace(loop.method, loop.read, loop.position, move);
    }

    private static void replace(MethodNode method, AbstractInsnNode first, AbstractInsnNode end, InsnList code) {
        method.instructions.insertBefore(first, code);
        for (AbstractInsnNode node = first; node != end;) {
            AbstractInsnNode following = node.getNext();
            if (node.getOpcode() >= 0) method.instructions.remove(node);
            node = following;
        }
    }

    private static ClassNode read(AtlasPatch.Classes classes, String owner) throws IOException {
        byte[] bytes = classes.read(owner);
        if (bytes == null) return null;
        var type = new ClassNode();
        new ClassReader(bytes).accept(type, ClassReader.SKIP_CODE);
        return owner.equals(type.name) ? type : null;
    }

    private static MethodNode publicMethod(AtlasMappings names, ClassNode type, String name, String descriptor) {
        for (MethodNode method : type.methods) {
            if (method.desc.equals(descriptor) && (method.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC
                    && (name.equals("<init>") ? name.equals(method.name)
                            : name.equals(names.member(type.name, method.name, descriptor)))) return method;
        }
        return null;
    }

    private static boolean load(AbstractInsnNode node, int slot) {
        return node instanceof VarInsnNode variable && variable.getOpcode() == ALOAD && variable.var == slot;
    }

    private static boolean interfaceCall(AbstractInsnNode node, String owner, String name, String descriptor) {
        return node instanceof MethodInsnNode call && call.getOpcode() == INVOKEINTERFACE
                && call.owner.equals(owner) && call.name.equals(name) && call.desc.equals(descriptor);
    }

    private static AbstractInsnNode next(AbstractInsnNode node) {
        if (node == null) return null;
        do { node = node.getNext(); } while (node != null && node.getOpcode() < 0);
        return node;
    }

    private static AbstractInsnNode previous(AbstractInsnNode node) {
        if (node == null) return null;
        do { node = node.getPrevious(); } while (node != null && node.getOpcode() < 0);
        return node;
    }
}

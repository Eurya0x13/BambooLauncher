package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/** Annotates the eight original vertices and shares the cache across one cube's faces. */
final class CubeCornerHooks {
    static final String MODEL = "net/minecraft/client/model/geom/ModelPart";
    static final String SCRATCH = "dev/bamboo/terrain/CubeCornerScratch";
    static final String OWNER = "bamboo$cornerOwner";
    static final String CORNER = "bamboo$cornerIndex";
    static final String OBJECT = "Ljava/lang/Object;";

    private CubeCornerHooks() {}

    static List<VarInsnNode> corners(MethodNode constructor, String vertex) {
        List<AbstractInsnNode> code = code(constructor);
        List<VarInsnNode> stores = new ArrayList<>();
        for (int i = 7; i + 1 < code.size(); i++) {
            if (!(code.get(i) instanceof MethodInsnNode)) continue;
            MethodInsnNode call = (MethodInsnNode) code.get(i);
            if (call.getOpcode() != INVOKESPECIAL || !vertex.equals(call.owner) || !"<init>".equals(call.name)) continue;
            AbstractInsnNode allocation = code.get(i - 7);
            AbstractInsnNode store = code.get(i + 1);
            if (!"(FFFFF)V".equals(call.desc) || !(allocation instanceof TypeInsnNode)
                    || allocation.getOpcode() != NEW || !((TypeInsnNode) allocation).desc.equals(vertex)
                    || code.get(i - 6).getOpcode() != DUP || store.getOpcode() != ASTORE) return Collections.emptyList();
            for (AbstractInsnNode op : code.subList(i - 5, i)) {
                int opcode = op.getOpcode();
                if (opcode != FLOAD && opcode != FCONST_0 && opcode != FCONST_1 && opcode != FCONST_2
                        && !(op instanceof LdcInsnNode && ((LdcInsnNode) op).cst instanceof Float)) {
                    return Collections.emptyList();
                }
            }
            stores.add((VarInsnNode) store);
        }
        return stores;
    }

    static MethodNode remap(AtlasMappings names, ClassNode vertex) {
        if (vertex.fields.stream().anyMatch(field -> OWNER.equals(field.name) || CORNER.equals(field.name))) return null;
        return vertex.methods.stream().filter(method -> method.desc.equals("(FF)L" + vertex.name + ";")
                && "remap".equals(names.member(vertex.name, method.name, method.desc))
                && copiesPosition(method, vertex)).findFirst().orElse(null);
    }

    private static boolean copiesPosition(MethodNode method, ClassNode vertex) {
        List<AbstractInsnNode> code = code(method);
        if ((code.size() != 8 && code.size() != 12) || !(code.get(0) instanceof TypeInsnNode)
                || code.get(0).getOpcode() != NEW || !vertex.name.equals(((TypeInsnNode) code.get(0)).desc)
                || code.get(1).getOpcode() != DUP || !method.tryCatchBlocks.isEmpty()) return false;
        int end = code.size() - 4;
        StringBuilder descriptor = new StringBuilder("(");
        List<FieldInsnNode> position = new ArrayList<>();
        for (int i = 2; i < end; i += 2) {
            if (!load(code.get(i), 0, ALOAD) || !(code.get(i + 1) instanceof FieldInsnNode)) return false;
            FieldInsnNode field = (FieldInsnNode) code.get(i + 1);
            if (field.getOpcode() != GETFIELD || !field.owner.equals(vertex.name)
                    || field.desc.equals("F") != (code.size() == 12)) return false;
            position.add(field);
            descriptor.append(field.desc);
        }
        if (!load(code.get(end), 1, FLOAD) || !load(code.get(end + 1), 2, FLOAD)
                || !(code.get(end + 2) instanceof MethodInsnNode) || code.get(end + 3).getOpcode() != ARETURN) return false;
        MethodInsnNode init = (MethodInsnNode) code.get(end + 2);
        return init.getOpcode() == INVOKESPECIAL && init.owner.equals(vertex.name) && "<init>".equals(init.name)
                && init.desc.equals(descriptor.append("FF)V").toString())
                && vertex.methods.stream().anyMatch(ctor -> ctor.name.equals(init.name) && ctor.desc.equals(init.desc)
                        && assignsPosition(ctor, vertex, position));
    }

    private static boolean assignsPosition(MethodNode ctor, ClassNode vertex, List<FieldInsnNode> fields) {
        List<AbstractInsnNode> instructions = code(ctor);
        if (instructions.size() != 3 * (fields.size() + 2) + 3 || !ctor.tryCatchBlocks.isEmpty()
                || !load(instructions.get(0), 0, ALOAD) || !(instructions.get(1) instanceof MethodInsnNode)
                || instructions.get(instructions.size() - 1).getOpcode() != RETURN) return false;
        MethodInsnNode init = (MethodInsnNode) instructions.get(1);
        if (init.getOpcode() != INVOKESPECIAL || !init.owner.equals(vertex.superName)
                || !"<init>".equals(init.name) || !"()V".equals(init.desc)) return false;
        Type[] args = Type.getArgumentTypes(ctor.desc);
        for (int i = 0; i < args.length; i++) {
            int at = 2 + i * 3;
            if (!load(instructions.get(at), 0, ALOAD) || !load(instructions.get(at + 1), 1 + i, args[i].getOpcode(ILOAD))
                    || !(instructions.get(at + 2) instanceof FieldInsnNode)) return false;
            FieldInsnNode store = (FieldInsnNode) instructions.get(at + 2);
            if (store.getOpcode() != PUTFIELD || !store.owner.equals(vertex.name)
                    || !store.desc.equals(args[i].getDescriptor())) return false;
            if (i < fields.size() && !store.name.equals(fields.get(i).name)) return false;
            if (i >= fields.size() && fields.stream().anyMatch(field -> field.name.equals(store.name))) return false;
        }
        return true;
    }

    static void tagVertex(ClassNode vertex, MethodNode remap, int access) {
        vertex.fields.add(new FieldNode(access | ACC_SYNTHETIC, OWNER, OBJECT, null, null));
        vertex.fields.add(new FieldNode(access | ACC_SYNTHETIC, CORNER, "I", null, null));
        InsnList tag = new InsnList();
        for (String field : new String[] {OWNER, CORNER}) {
            String desc = field.equals(OWNER) ? OBJECT : "I";
            tag.add(new InsnNode(DUP));
            tag.add(new VarInsnNode(ALOAD, 0));
            tag.add(new FieldInsnNode(GETFIELD, vertex.name, field, desc));
            tag.add(new FieldInsnNode(PUTFIELD, vertex.name, field, desc));
        }
        List<AbstractInsnNode> original = code(remap);
        remap.instructions.insertBefore(original.get(original.size() - 1), tag);
    }

    static void tagCorners(MethodNode constructor, List<VarInsnNode> stores, String vertex) {
        for (int corner = 0; corner < stores.size(); corner++) {
            VarInsnNode store = stores.get(corner);
            InsnList tag = new InsnList();
            tag.add(new VarInsnNode(ALOAD, store.var));
            tag.add(new VarInsnNode(ALOAD, 0));
            tag.add(new FieldInsnNode(PUTFIELD, vertex, OWNER, OBJECT));
            tag.add(new VarInsnNode(ALOAD, store.var));
            tag.add(new IntInsnNode(BIPUSH, corner));
            tag.add(new FieldInsnNode(PUTFIELD, vertex, CORNER, "I"));
            constructor.instructions.insert(store, tag);
        }
    }

    static final class Scope {
        private final MethodNode method;
        final int scratch;
        final int index;
        private final int failure;
        private final LabelNode start = new LabelNode();

        Scope(MethodNode method) {
            this.method = method;
            scratch = method.maxLocals++;
            index = method.maxLocals++;
            failure = method.maxLocals++;
            InsnList acquire = new InsnList();
            acquire.add(new MethodInsnNode(INVOKESTATIC, SCRATCH, "acquire", "()L" + SCRATCH + ";", false));
            acquire.add(new VarInsnNode(ASTORE, scratch));
            acquire.add(start);
            method.instructions.insert(acquire);
        }

        void resetAfter(VarInsnNode cube) {
            InsnList reset = new InsnList();
            reset.add(new VarInsnNode(ALOAD, scratch));
            reset.add(new MethodInsnNode(INVOKESTATIC, SCRATCH, "reset", "(L" + SCRATCH + ";)V", false));
            method.instructions.insert(cube, reset);
        }

        void reuse(int cube, int vertex, int result, String vertexType, String vectorType,
                AbstractInsnNode transform, AbstractInsnNode output) {
            LabelNode compute = new LabelNode();
            LabelNode emit = new LabelNode();
            InsnList choose = new InsnList();
            choose.add(new InsnNode(ICONST_M1));
            choose.add(new VarInsnNode(ISTORE, index));
            choose.add(new VarInsnNode(ALOAD, scratch));
            choose.add(new JumpInsnNode(IFNULL, compute));
            choose.add(new VarInsnNode(ALOAD, vertex));
            choose.add(new FieldInsnNode(GETFIELD, vertexType, OWNER, OBJECT));
            choose.add(new VarInsnNode(ALOAD, cube));
            choose.add(new JumpInsnNode(IF_ACMPNE, compute));
            choose.add(new VarInsnNode(ALOAD, vertex));
            choose.add(new FieldInsnNode(GETFIELD, vertexType, CORNER, "I"));
            choose.add(new VarInsnNode(ISTORE, index));
            choose.add(new VarInsnNode(ALOAD, scratch));
            choose.add(new FieldInsnNode(GETFIELD, SCRATCH, "valid", "I"));
            bit(choose, index);
            choose.add(new InsnNode(IAND));
            choose.add(new JumpInsnNode(IFEQ, compute));
            arrayIndex(choose, scratch, index);
            choose.add(new InsnNode(AALOAD));
            choose.add(new TypeInsnNode(CHECKCAST, vectorType));
            choose.add(new VarInsnNode(ASTORE, result));
            choose.add(new JumpInsnNode(GOTO, emit));
            choose.add(compute);
            method.instructions.insertBefore(transform, choose);

            InsnList store = new InsnList();
            store.add(new VarInsnNode(ILOAD, index));
            store.add(new JumpInsnNode(IFLT, emit));
            arrayIndex(store, scratch, index);
            store.add(new VarInsnNode(ALOAD, result));
            store.add(new InsnNode(AASTORE));
            store.add(new VarInsnNode(ALOAD, scratch));
            store.add(new InsnNode(DUP));
            store.add(new FieldInsnNode(GETFIELD, SCRATCH, "valid", "I"));
            bit(store, index);
            store.add(new InsnNode(IOR));
            store.add(new FieldInsnNode(PUTFIELD, SCRATCH, "valid", "I"));
            store.add(emit);
            method.instructions.insertBefore(output, store);
        }

        void close() {
            LabelNode end = new LabelNode();
            LabelNode handler = new LabelNode();
            InsnList finish = new InsnList();
            finish.add(end);
            release(finish);
            List<AbstractInsnNode> instructions = code(method);
            method.instructions.insertBefore(instructions.get(instructions.size() - 1), finish);
            InsnList exceptional = new InsnList();
            exceptional.add(handler);
            exceptional.add(new VarInsnNode(ASTORE, failure));
            release(exceptional);
            exceptional.add(new VarInsnNode(ALOAD, failure));
            exceptional.add(new InsnNode(ATHROW));
            method.instructions.add(exceptional);
            method.tryCatchBlocks.add(new TryCatchBlockNode(start, end, handler, null));
        }

        private void release(InsnList code) {
            code.add(new VarInsnNode(ALOAD, scratch));
            code.add(new MethodInsnNode(INVOKESTATIC, SCRATCH, "release", "(L" + SCRATCH + ";)V", false));
        }
    }

    static void arrayIndex(InsnList code, int scratch, int index) {
        code.add(new VarInsnNode(ALOAD, scratch));
        code.add(new FieldInsnNode(GETFIELD, SCRATCH, "positions", "[Ljava/lang/Object;"));
        code.add(new VarInsnNode(ILOAD, index));
    }

    private static void bit(InsnList code, int index) {
        code.add(new InsnNode(ICONST_1));
        code.add(new VarInsnNode(ILOAD, index));
        code.add(new InsnNode(ISHL));
    }

    static boolean load(AbstractInsnNode op, int slot, int opcode) {
        return op instanceof VarInsnNode && ((VarInsnNode) op).var == slot && op.getOpcode() == opcode;
    }

    static List<AbstractInsnNode> code(MethodNode method) {
        List<AbstractInsnNode> code = new ArrayList<>();
        for (AbstractInsnNode op : method.instructions) if (op.getOpcode() >= 0) code.add(op);
        return code;
    }
}

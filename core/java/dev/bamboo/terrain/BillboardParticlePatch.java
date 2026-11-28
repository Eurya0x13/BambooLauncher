package dev.bamboo.terrain;

import static dev.bamboo.terrain.CubeCornerHooks.code;
import static dev.bamboo.terrain.CubeCornerHooks.load;
import static org.objectweb.asm.Opcodes.*;

import java.util.List;
import org.objectweb.asm.tree.*;

/** Reuses the five camera billboard coefficients in the pre-quaternion particle writer. */
final class BillboardParticlePatch {
    private static final String VEC = "net/minecraft/world/phys/Vec3";
    private static final String PARTICLE = "net/minecraft/client/particle/Particle";
    private static final String CAMERA = "net/minecraft/client/Camera";
    private static final String SCRATCH = "dev/bamboo/terrain/ParticleQuadScratch";
    private static final String[] AXES = {"x", "y", "z"};

    private BillboardParticlePatch() {}

    static boolean apply(AtlasMappings names, ClassNode particle) {
        String render = "(" + ChunkLayerFinish.ref(names, ChunkLayerFinish.BUILDER)
                + ChunkLayerFinish.ref(names, CAMERA) + "FFFFFF)V";
        MethodNode method = ChunkLayerFinish.method(names, particle, "render", render);
        if (method == null || (method.access & ACC_STATIC) != 0 || !method.tryCatchBlocks.isEmpty()) return false;
        String vector = names.type(VEC);
        List<AbstractInsnNode> instructions = code(method);
        if (instructions.size() < 160 || !load(instructions.get(0), 0, ALOAD)
                || !load(instructions.get(1), 3, FLOAD)
                || !ChunkLayerFinish.calls(instructions.get(2), particle.name,
                        names.runtimeMember(particle.name, "getQuadSize", "(F)F"), "(F)F")
                || !(instructions.get(3) instanceof VarInsnNode) || instructions.get(3).getOpcode() != FSTORE) return false;

        for (int i = 0; i + 132 < instructions.size(); i++) {
            AbstractInsnNode array = instructions.get(i + 1);
            if (instructions.get(i).getOpcode() != ICONST_4 || !(array instanceof TypeInsnNode)
                    || array.getOpcode() != ANEWARRAY || !((TypeInsnNode) array).desc.equals(vector)) continue;
            return install(names, particle, method, instructions, i, ((VarInsnNode) instructions.get(3)).var, vector);
        }
        return false;
    }

    private static boolean install(AtlasMappings names, ClassNode particle, MethodNode method,
            List<AbstractInsnNode> code, int start, int size, String vector) {
        int at = start + 2;
        for (int corner = 0; corner < 4; corner++) {
            if (code.get(at++).getOpcode() != DUP || code.get(at++).getOpcode() != ICONST_0 + corner
                    || code.get(at).getOpcode() != NEW || !((TypeInsnNode) code.get(at++)).desc.equals(vector)
                    || code.get(at++).getOpcode() != DUP) return false;
            for (int axis = 0; axis < 3; axis++) {
                boolean negative = axis == 1 ? corner == 0 || corner == 3 : corner < 2;
                at = product(code, at, 4 + axis, size, negative);
                if (at < 0) return false;
                if (axis != 1) {
                    at = product(code, at, axis == 0 ? 7 : 8, size, false);
                    if (at < 0 || code.get(at++).getOpcode() != (corner == 0 || corner == 3 ? FSUB : FADD)) return false;
                }
                if (code.get(at++).getOpcode() != F2D) return false;
            }
            if (!ChunkLayerFinish.calls(code.get(at++), vector, "<init>", "(DDD)V")
                    || code.get(at++).getOpcode() != AASTORE) return false;
        }
        if (!(code.get(at) instanceof VarInsnNode) || code.get(at).getOpcode() != ASTORE) return false;
        int vertices = ((VarInsnNode) code.get(at++)).var;
        int rollCheck = at;
        if (!load(code.get(at++), 0, ALOAD) || !(code.get(at) instanceof FieldInsnNode)) return false;
        FieldInsnNode roll = (FieldInsnNode) code.get(at++);
        if (roll.getOpcode() != GETFIELD || !roll.desc.equals("F")
                || !(roll.owner.equals(particle.name) || roll.owner.equals(particle.superName))
                || !roll.name.equals(names.runtimeMember(names.type(PARTICLE), "roll", "F"))
                || code.get(at++).getOpcode() != FCONST_0 || code.get(at++).getOpcode() != FCMPL
                || code.get(at).getOpcode() != IFEQ) return false;
        int firstVertex = code.indexOf(ChunkLayerFinish.next(((JumpInsnNode) code.get(at)).label));
        if (firstVertex <= at) return false;

        int position = 0;
        for (int i = firstVertex; i < code.size(); i++) {
            AbstractInsnNode op = code.get(i);
            if (op instanceof JumpInsnNode || op instanceof TableSwitchInsnNode || op instanceof LookupSwitchInsnNode
                    || op.getOpcode() == ATHROW || (op.getOpcode() == RETURN && i != code.size() - 1)) return false;
            if (!load(op, vertices, ALOAD)) continue;
            if (position == 12 || i + 4 >= code.size() || code.get(i + 1).getOpcode() != ICONST_0 + position / 3
                    || code.get(i + 2).getOpcode() != AALOAD || !(code.get(i + 3) instanceof FieldInsnNode)
                    || code.get(i + 4).getOpcode() != DADD) return false;
            FieldInsnNode coordinate = (FieldInsnNode) code.get(i + 3);
            if (coordinate.getOpcode() != GETFIELD || !coordinate.owner.equals(vector) || !coordinate.desc.equals("D")
                    || !AXES[position % 3].equals(names.member(vector, coordinate.name, coordinate.desc))) return false;
            position++;
        }
        if (position != 12 || code.get(code.size() - 1).getOpcode() != RETURN) return false;

        int saved = method.maxLocals;
        method.maxLocals += 13;
        insertFastPath(method, code, start, size, rollCheck, firstVertex, vertices, saved);
        return true;
    }

    private static void insertFastPath(MethodNode method, List<AbstractInsnNode> code, int start, int size, int rollCheck,
            int firstVertex, int vertices, int saved) {
        LabelNode original = new LabelNode();
        InsnList path = new InsnList();
        for (int i = 0; i < 4; i++) path.add(code.get(rollCheck + i).clone(null));
        path.add(new JumpInsnNode(IFNE, original));
        path.add(new MethodInsnNode(INVOKESTATIC, SCRATCH, "current", "()L" + SCRATCH + ";", false));
        for (int slot = 4; slot <= 8; slot++) path.add(new VarInsnNode(FLOAD, slot));
        path.add(new VarInsnNode(FLOAD, size));
        path.add(new MethodInsnNode(INVOKEVIRTUAL, SCRATCH, "billboard", "(FFFFFF)[F", false));
        path.add(new VarInsnNode(ASTORE, saved));
        for (int i = 0; i < 12; i++) {
            path.add(new VarInsnNode(ALOAD, saved));
            path.add(new IntInsnNode(BIPUSH, i));
            path.add(new InsnNode(FALOAD));
            path.add(new VarInsnNode(FSTORE, saved + 1 + i));
        }

        int position = 0;
        for (int i = firstVertex; i < code.size(); i++) {
            if (load(code.get(i), vertices, ALOAD)) {
                path.add(new VarInsnNode(FLOAD, saved + 1 + position++));
                path.add(new InsnNode(F2D));
                i += 3;
            } else {
                path.add(code.get(i).clone(null));
            }
        }
        path.add(original);
        method.instructions.insertBefore(code.get(start), path);
    }

    private static int product(List<AbstractInsnNode> code, int at, int axis, int size, boolean negative) {
        if (!load(code.get(at++), axis, FLOAD)) return -1;
        if (negative && code.get(at++).getOpcode() != FNEG) return -1;
        return load(code.get(at++), size, FLOAD) && code.get(at++).getOpcode() == FMUL ? at : -1;
    }
}

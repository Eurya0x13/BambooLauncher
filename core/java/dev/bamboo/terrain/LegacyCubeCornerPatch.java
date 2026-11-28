package dev.bamboo.terrain;

import static dev.bamboo.terrain.CubeCornerHooks.*;
import static org.objectweb.asm.Opcodes.*;

import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.tree.*;

/**
 * Adapts the same corner cache to the renderer that compiles a list of cubes in ModelPart.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc1.16.5-0.2.0/src/main/java/me/jellysquid/mods/sodium/mixin/features/entity/fast_render/MixinModelPart.java">Sodium's legacy ModelPart vertex writer</a>
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/common/src/main/java/net/caffeinemc/mods/sodium/client/render/immediate/model/EntityRenderer.java">Sodium's cuboid vertex preparation</a>
 */
final class LegacyCubeCornerPatch {
    private static final String BLAZE_VERTEX = "com/mojang/blaze3d/vertex/";
    private static final String MATH = "com/mojang/math/";
    private static final String[] AXES = {"x", "y", "z"};

    private LegacyCubeCornerPatch() {}

    static boolean apply(AtlasMappings names, ClassNode model, ClassNode cube, ClassNode vertex) {
        if (cube.nestHostClass != null || vertex.nestHostClass != null) return false;
        MethodNode remap = remap(names, vertex);
        if (remap == null) return false;
        Map<MethodNode, List<VarInsnNode>> constructors = new LinkedHashMap<>();
        for (MethodNode method : cube.methods) {
            if (!"<init>".equals(method.name)) continue;
            List<VarInsnNode> stores = corners(method, vertex.name);
            if (stores.size() == 8) constructors.put(method, stores);
        }
        if (constructors.isEmpty()) return false;
        String consumer = names.type(BLAZE_VERTEX + "VertexConsumer");
        String pose = names.type(BLAZE_VERTEX + "PoseStack$Pose");
        String desc = "(L" + pose + ";L" + consumer + ";IIFFFF)V";
        for (MethodNode method : model.methods) {
            if (!desc.equals(method.desc) || (method.access & ACC_STATIC) != 0
                    || !method.tryCatchBlocks.isEmpty() || !"compile".equals(names.member(model.name, method.name, desc))) continue;
            if (!compile(names, method, pose, consumer, cube.name, vertex.name)) return false;
            tagVertex(vertex, remap, 0);
            constructors.forEach((ctor, stores) -> tagCorners(ctor, stores, vertex.name));
            return true;
        }
        return false;
    }

    private static boolean compile(AtlasMappings names, MethodNode method, String pose,
            String consumer, String cube, String vertex) {
        List<AbstractInsnNode> code = code(method);
        if (code.size() < 40 || code.get(code.size() - 1).getOpcode() != RETURN
                || code.stream().filter(insn -> insn.getOpcode() == RETURN).count() != 1) return false;
        String matrix = names.type(MATH + "Matrix4f");
        String point = names.type(MATH + "Vector4f");
        String position = names.type(MATH + "Vector3f");
        String polygon = names.type(MODEL + "$Polygon");
        if (!load(code.get(0), 1, ALOAD) || !call(names, code.get(1), pose, "pose", "()L" + matrix + ";")
                || code.get(2).getOpcode() != ASTORE) return false;
        int transformMatrix = ((VarInsnNode) code.get(2)).var;

        VarInsnNode cubeStore = null;
        VarInsnNode vertexStore = null;
        int first = -1;
        int output = -1;
        int transformed = -1;
        for (int i = 1; i + 32 < code.size(); i++) {
            AbstractInsnNode store = code.get(i);
            if (store.getOpcode() != ASTORE) continue;
            AbstractInsnNode source = code.get(i - 1);
            if (source.getOpcode() == CHECKCAST && cube.equals(((TypeInsnNode) source).desc)) {
                VarInsnNode target = (VarInsnNode) store;
                if (cubeStore != null || !load(code.get(i + 1), target.var, ALOAD)
                        || !(code.get(i + 2) instanceof MethodInsnNode)) return false;
                MethodInsnNode faces = (MethodInsnNode) code.get(i + 2);
                if (faces.getOpcode() != INVOKESTATIC || !faces.owner.equals(cube)
                        || !faces.desc.equals("(L" + cube + ";)[L" + polygon + ";")) return false;
                cubeStore = target;
            }
            if (source.getOpcode() != AALOAD || i < 4 || !(code.get(i - 3) instanceof FieldInsnNode)) continue;
            FieldInsnNode array = (FieldInsnNode) code.get(i - 3);
            if (array.getOpcode() != GETFIELD || !array.owner.equals(polygon) || !array.desc.equals("[L" + vertex + ";")) continue;
            if (cubeStore == null || vertexStore != null) return false;

            VarInsnNode target = (VarInsnNode) store;
            int at = i + 1;
            int[] coords = new int[3];
            for (int axis = 0; axis < 3; axis++, at += 6) {
                if (!load(code.get(at), target.var, ALOAD) || !(code.get(at + 1) instanceof FieldInsnNode)) return false;
                FieldInsnNode field = (FieldInsnNode) code.get(at + 1);
                if (field.getOpcode() != GETFIELD || !field.owner.equals(vertex) || !field.desc.equals("L" + position + ";")
                        || !"pos".equals(names.member(vertex, field.name, field.desc))
                        || !call(names, code.get(at + 2), position, AXES[axis], "()F")
                        || !(code.get(at + 3) instanceof LdcInsnNode)
                        || !Float.valueOf(16).equals(((LdcInsnNode) code.get(at + 3)).cst)
                        || code.get(at + 4).getOpcode() != FDIV || code.get(at + 5).getOpcode() != FSTORE) return false;
                coords[axis] = ((VarInsnNode) code.get(at + 5)).var;
            }
            if (code.get(at).getOpcode() != NEW || !((TypeInsnNode) code.get(at)).desc.equals(point)
                    || code.get(at + 1).getOpcode() != DUP) return false;
            for (int axis = 0; axis < 3; axis++) if (!load(code.get(at + 2 + axis), coords[axis], FLOAD)) return false;
            if (code.get(at + 5).getOpcode() != FCONST_1
                    || !call(names, code.get(at + 6), point, "<init>", "(FFFF)V")
                    || code.get(at + 7).getOpcode() != ASTORE) return false;
            int to = ((VarInsnNode) code.get(at + 7)).var;
            if (!load(code.get(at + 8), to, ALOAD) || !load(code.get(at + 9), transformMatrix, ALOAD)
                    || !call(names, code.get(at + 10), point, "transform", "(L" + matrix + ";)V")
                    || !load(code.get(at + 11), 2, ALOAD)) return false;
            int emit = at + 11;
            if (emit + 7 >= code.size()) return false;
            for (int axis = 0; axis < 3; axis++) {
                int read = emit + 1 + axis * 2;
                if (!load(code.get(read), to, ALOAD) || !call(names, code.get(read + 1), point, AXES[axis], "()F")) return false;
            }
            int end = emit + 7;
            while (end < code.size() && !(code.get(end) instanceof MethodInsnNode)) {
                if (code.get(end) instanceof JumpInsnNode || code.get(end) instanceof IincInsnNode) return false;
                end++;
            }
            if (end == code.size() || !call(names, code.get(end), consumer, "vertex", "(FFFFFFFFFIIFFF)V")) return false;
            vertexStore = target;
            transformed = to;
            first = i + 1;
            output = emit;
        }
        if (cubeStore == null || vertexStore == null) return false;
        Scope scope = new Scope(method);
        scope.resetAfter(cubeStore);
        scope.reuse(cubeStore.var, vertexStore.var, transformed, vertex, point, code.get(first), code.get(output));
        scope.close();
        return true;
    }

    private static boolean call(AtlasMappings names, AbstractInsnNode insn, String owner, String symbol, String desc) {
        if (!(insn instanceof MethodInsnNode)) return false;
        MethodInsnNode call = (MethodInsnNode) insn;
        return call.owner.equals(owner) && call.desc.equals(desc)
                && (symbol.equals("<init>") ? symbol.equals(call.name) : symbol.equals(names.member(owner, call.name, desc)));
    }
}

package dev.bamboo.terrain;

import static dev.bamboo.terrain.CubeCornerHooks.*;
import static org.objectweb.asm.Opcodes.*;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.Label;
import org.objectweb.asm.tree.*;

/** Reuses scaled cuboid corners while the stock display list is compiled. */
final class DisplayListCubePatch {
    static final String CUBE = "net/minecraft/client/model/geom/Cube";
    static final String FACE = "net/minecraft/client/model/Polygon";
    static final String VERTEX = "net/minecraft/client/model/Vertex";
    private static final String TESSELATOR = "com/mojang/blaze3d/vertex/Tesselator";
    private static final String VECTOR = "net/minecraft/world/phys/Vec3";
    private static final String INTERLEAVED = "(DDDDD)V";
    private static final String PREPARE = "bamboo$scaleCubeCorners";
    private static final String RENDER = "bamboo$drawWithScaledCorners";
    private static final String[] AXES = {"x", "y", "z"};

    private DisplayListCubePatch() {}

    static boolean apply(AtlasMappings names, ClassNode cube, ClassNode face, ClassNode vertex) {
        if (cube.methods.stream().anyMatch(method -> PREPARE.equals(method.name))
                || face.methods.stream().anyMatch(method -> RENDER.equals(method.name))
                || vertex.fields.stream().anyMatch(field -> OWNER.equals(field.name) || CORNER.equals(field.name))) return false;
        String sink = names.type(ChunkLayerFinish.BUILDER);
        String draw = "(L" + sink + ";F)V";
        MethodNode compile = ChunkLayerFinish.method(names, cube, "compile", draw);
        if (compile == null) {
            sink = names.type(TESSELATOR);
            draw = "(L" + sink + ";F)V";
            compile = ChunkLayerFinish.method(names, cube, "compile", draw);
        }
        MethodNode render = ChunkLayerFinish.method(names, face, "render", draw);
        String vector = ChunkLayerFinish.ref(names, VECTOR);
        String pos = names.runtimeMember(vertex.name, "pos", vector);
        FieldNode vectorField = vertex.fields.stream().filter(field -> field.name.equals(pos)
                && field.desc.equals(vector) && (field.access & ACC_STATIC) == 0).findFirst().orElse(null);
        if (vectorField == null) return false;
        boolean mutablePosition = (vectorField.access & ACC_FINAL) == 0;
        MethodNode remap = copiedVertex(names, vertex, vectorField);
        if (compile == null || render == null || remap == null || !compile.tryCatchBlocks.isEmpty()
                || !render.tryCatchBlocks.isEmpty() || (compile.access & ACC_STATIC) != 0
                || (render.access & ACC_STATIC) != 0) return false;
        MethodInsnNode drawFace = null;
        List<AbstractInsnNode> compiler = code(compile);
        if (compiler.isEmpty() || compiler.get(compiler.size() - 1).getOpcode() != RETURN
                || compiler.stream().filter(op -> op.getOpcode() == RETURN).count() != 1) return false;
        for (AbstractInsnNode op : compiler) {
            if (!ChunkLayerFinish.calls(op, face.name, render.name, draw)) continue;
            if (drawFace != null || op.getOpcode() != INVOKEVIRTUAL) return false;
            drawFace = (MethodInsnNode) op;
        }
        if (drawFace == null) return false;

        String array = "[L" + vertex.name + ";";
        String vertices = names.runtimeMember(cube.name, "vertices", array);
        if (vertices == null || cube.fields.stream().noneMatch(field -> field.name.equals(vertices)
                && field.desc.equals(array) && (field.access & (ACC_PRIVATE | ACC_STATIC)) == ACC_PRIVATE)) return false;
        Map<MethodNode, List<VarInsnNode>> tags = new LinkedHashMap<>();
        for (MethodNode constructor : cube.methods) {
            if (!"<init>".equals(constructor.name)) continue;
            List<VarInsnNode> corners = corners(constructor, vertex.name);
            if (corners.isEmpty()) continue;
            if (corners.size() != 8 || !storesCorners(constructor, cube.name, vertices, array, corners)) return false;
            tags.put(constructor, corners);
        }
        if (tags.isEmpty()) return false;
        for (MethodNode method : cube.methods) {
            if (!tags.containsKey(method) && code(method).stream().anyMatch(
                    op -> field(op, PUTFIELD, cube.name, vertices, array))) return false;
        }

        String renderDesc = "(L" + sink + ";F" + OBJECT + "[D"
                + (mutablePosition ? "L" + SCRATCH + ";" : "") + ")V";
        MethodNode optimized = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC | (render.access & ACC_STRICT),
                RENDER, renderDesc, null, null);
        render.accept(optimized);
        Position position = patchPositions(names, optimized, vertex.name, vectorField, sink, mutablePosition);
        if (position == null) return false;
        face.methods.add(optimized);
        tagVertex(vertex, remap, ACC_PUBLIC);
        tags.forEach((constructor, corners) -> tagCorners(constructor, corners, vertex.name));

        MethodNode prepare = prepare(cube.name, vertices, array, position, mutablePosition, render.access);
        cube.methods.add(prepare);
        Scope scope = new Scope(compile);
        int scaled = compile.maxLocals++;
        InsnList calculate = new InsnList();
        calculate.add(new VarInsnNode(ALOAD, 0));
        calculate.add(new VarInsnNode(FLOAD, 2));
        calculate.add(new VarInsnNode(ALOAD, scope.scratch));
        calculate.add(new MethodInsnNode(INVOKESTATIC, cube.name, PREPARE, prepare.desc, false));
        calculate.add(new VarInsnNode(ASTORE, scaled));
        compile.instructions.insertBefore(compiler.get(0), calculate);
        InsnList args = new InsnList();
        args.add(new VarInsnNode(ALOAD, 0));
        args.add(new VarInsnNode(ALOAD, scaled));
        if (mutablePosition) args.add(new VarInsnNode(ALOAD, scope.scratch));
        compile.instructions.insertBefore(drawFace, args);
        compile.instructions.set(drawFace, new MethodInsnNode(INVOKEVIRTUAL, face.name, RENDER, renderDesc, false));
        scope.close();
        return true;
    }

    private static MethodNode copiedVertex(AtlasMappings names, ClassNode vertex, FieldNode position) {
        String desc = "(FF)L" + vertex.name + ";";
        MethodNode remap = ChunkLayerFinish.method(names, vertex, "remap", desc);
        if (remap == null || (remap.access & ACC_STATIC) != 0 || !remap.tryCatchBlocks.isEmpty()) return null;
        String copy = "(L" + vertex.name + ";FF)V";
        List<AbstractInsnNode> body = code(remap);
        if (body.size() != 7 || body.get(0).getOpcode() != NEW || !((TypeInsnNode) body.get(0)).desc.equals(vertex.name)
                || body.get(1).getOpcode() != DUP || !load(body.get(2), 0, ALOAD)
                || !load(body.get(3), 1, FLOAD) || !load(body.get(4), 2, FLOAD)
                || !ChunkLayerFinish.calls(body.get(5), vertex.name, "<init>", copy)
                || body.get(6).getOpcode() != ARETURN) return null;
        for (MethodNode constructor : vertex.methods) {
            if (!constructor.name.equals("<init>") || !constructor.desc.equals(copy)) continue;
            List<AbstractInsnNode> code = code(constructor);
            if (code.size() == 13 && constructor.tryCatchBlocks.isEmpty()
                    && load(code.get(2), 0, ALOAD) && load(code.get(3), 1, ALOAD)
                    && field(code.get(4), GETFIELD, vertex.name, position.name, position.desc)
                    && field(code.get(5), PUTFIELD, vertex.name, position.name, position.desc)) return remap;
        }
        return null;
    }

    private static boolean storesCorners(MethodNode init, String owner, String field, String desc,
            List<VarInsnNode> corners) {
        int seen = 0;
        boolean allocated = false;
        List<AbstractInsnNode> code = code(init);
        for (int i = 1; i + 3 < code.size(); i++) {
            if (field(code.get(i), PUTFIELD, owner, field, desc)) {
                if (allocated || i < 3 || !load(code.get(i - 3), 0, ALOAD) || !constant(code.get(i - 2), 8)
                        || code.get(i - 1).getOpcode() != ANEWARRAY
                        || !((TypeInsnNode) code.get(i - 1)).desc.equals(desc.substring(2, desc.length() - 1))) {
                    return false;
                }
                allocated = true;
            }
            if (!field(code.get(i), GETFIELD, owner, field, desc)) continue;
            if (!allocated || seen == corners.size() || !load(code.get(i - 1), 0, ALOAD)
                    || !constant(code.get(i + 1), seen) || !load(code.get(i + 2), corners.get(seen).var, ALOAD)
                    || code.get(i + 3).getOpcode() != AASTORE) return false;
            seen++;
        }
        return seen == corners.size();
    }

    private static Position patchPositions(AtlasMappings names, MethodNode render, String vertex,
            FieldNode position, String sink, boolean mutablePosition) {
        String vector = names.type(VECTOR);
        String write = "(DDD)L" + sink + ";";
        String positionName = names.runtimeMember(sink, "vertex", write);
        String interleavedName = names.runtimeMember(sink, "vertex", INTERLEAVED);
        List<AbstractInsnNode> code = code(render);
        int emit = -1;
        boolean interleaved = false;
        for (int i = 0; i < code.size(); i++) {
            boolean hasUv = ChunkLayerFinish.calls(code.get(i), sink, interleavedName, INTERLEAVED);
            if (!hasUv && !ChunkLayerFinish.calls(code.get(i), sink, positionName, write)) continue;
            if (emit >= 0) return null;
            emit = i;
            interleaved = hasUv;
        }
        int end = emit - (interleaved ? 6 : 0);
        if (end < 19) return null;
        boolean floatScale = code.get(end - 1).getOpcode() == F2D;
        int stride = floatScale ? 7 : 6;
        int first = end - stride * 3;
        if (first <= 0 || !(code.get(first) instanceof VarInsnNode) || !load(code.get(first - 1), 1, ALOAD)) return null;
        int corner = ((VarInsnNode) code.get(first)).var;
        if (corner < 3) return null;
        FieldInsnNode[] fields = new FieldInsnNode[4];
        for (int axis = 0; axis < 3; axis++) {
            int start = first + axis * stride;
            if (!load(code.get(start), corner, ALOAD)
                    || !field(code.get(start + 1), GETFIELD, vertex, position.name, position.desc)
                    || !field(code.get(start + 2), GETFIELD, vector,
                            names.runtimeMember(vector, AXES[axis], "D"), "D")) return null;
            if (floatScale) {
                if (code.get(start + 3).getOpcode() != D2F || !load(code.get(start + 4), 2, FLOAD)
                        || code.get(start + 5).getOpcode() != FMUL || code.get(start + 6).getOpcode() != F2D) return null;
            } else if (!load(code.get(start + 3), 2, FLOAD) || code.get(start + 4).getOpcode() != F2D
                    || code.get(start + 5).getOpcode() != DMUL) return null;
            fields[0] = (FieldInsnNode) code.get(start + 1);
            fields[axis + 1] = (FieldInsnNode) code.get(start + 2);
        }
        if (interleaved) {
            for (int uv = end; uv < emit; uv += 3) {
                if (!load(code.get(uv), corner, ALOAD) || !(code.get(uv + 1) instanceof FieldInsnNode)
                        || code.get(uv + 1).getOpcode() != GETFIELD
                        || !((FieldInsnNode) code.get(uv + 1)).owner.equals(vertex)
                        || !((FieldInsnNode) code.get(uv + 1)).desc.equals("F")
                        || code.get(uv + 2).getOpcode() != F2D) return null;
            }
        }

        // Additional arguments precede the stock face temporaries.
        int extra = mutablePosition ? 3 : 2;
        for (AbstractInsnNode op : code) {
            if (op instanceof VarInsnNode && ((VarInsnNode) op).var >= 3) ((VarInsnNode) op).var += extra;
            if (op instanceof IincInsnNode && ((IincInsnNode) op).var >= 3) ((IincInsnNode) op).var += extra;
        }
        render.localVariables = null;
        int index = render.maxLocals + extra;
        render.maxLocals = index + 1;
        corner += extra;
        LabelNode original = new LabelNode();
        LabelNode writeVertex = new LabelNode();
        InsnList cache = new InsnList();
        cache.add(new VarInsnNode(ALOAD, 4));
        cache.add(new JumpInsnNode(IFNULL, original));
        cache.add(new VarInsnNode(ALOAD, corner));
        cache.add(new FieldInsnNode(GETFIELD, vertex, OWNER, OBJECT));
        cache.add(new VarInsnNode(ALOAD, 3));
        cache.add(new JumpInsnNode(IF_ACMPNE, original));
        cache.add(new VarInsnNode(ALOAD, corner));
        cache.add(new FieldInsnNode(GETFIELD, vertex, CORNER, "I"));
        if (mutablePosition) {
            cache.add(new VarInsnNode(ISTORE, index));
            arrayIndex(cache, 5, index);
            cache.add(new InsnNode(AALOAD));
            cache.add(new VarInsnNode(ALOAD, corner));
            cache.add(fields[0].clone(Collections.emptyMap()));
            cache.add(new JumpInsnNode(IF_ACMPNE, original));
            cache.add(new VarInsnNode(ILOAD, index));
        }
        cache.add(new InsnNode(ICONST_3));
        cache.add(new InsnNode(IMUL));
        cache.add(new VarInsnNode(ISTORE, index));
        for (int axis = 0; axis < 3; axis++) {
            cache.add(new VarInsnNode(ALOAD, 4));
            cache.add(new VarInsnNode(ILOAD, index));
            if (axis > 0) {
                cache.add(new InsnNode(ICONST_0 + axis));
                cache.add(new InsnNode(IADD));
            }
            cache.add(new InsnNode(DALOAD));
        }
        cache.add(new JumpInsnNode(GOTO, writeVertex));
        cache.add(original);
        render.instructions.insertBefore(code.get(first), cache);
        render.instructions.insertBefore(code.get(end), writeVertex);
        return new Position(fields, floatScale);
    }

    private static final class Position {
        final FieldInsnNode[] fields;
        final boolean floatScale;

        Position(FieldInsnNode[] fields, boolean floatScale) {
            this.fields = fields;
            this.floatScale = floatScale;
        }
    }

    private static MethodNode prepare(String cube, String vertices, String array, Position position,
            boolean mutablePosition, int renderAccess) {
        MethodNode out = new MethodNode(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC | (renderAccess & ACC_STRICT), PREPARE,
                "(L" + cube + ";FL" + SCRATCH + ";)[D", null, null);
        Label loop = new Label();
        Label done = new Label();
        Label fallback = new Label();
        out.visitVarInsn(ALOAD, 2);
        out.visitJumpInsn(IFNULL, fallback);
        out.visitVarInsn(ALOAD, 2);
        out.visitMethodInsn(INVOKEVIRTUAL, SCRATCH, "scaledPositions", "()[D", false);
        out.visitVarInsn(ASTORE, 3);
        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, cube, vertices, array);
        out.visitVarInsn(ASTORE, 4);
        out.visitInsn(ICONST_0);
        out.visitVarInsn(ISTORE, 5);
        out.visitLabel(loop);
        out.visitVarInsn(ILOAD, 5);
        out.visitIntInsn(BIPUSH, 8);
        out.visitJumpInsn(IF_ICMPGE, done);
        out.visitVarInsn(ALOAD, 4);
        out.visitVarInsn(ILOAD, 5);
        out.visitInsn(AALOAD);
        out.instructions.add(position.fields[0].clone(Collections.emptyMap()));
        out.visitVarInsn(ASTORE, 6);
        if (mutablePosition) {
            out.visitVarInsn(ALOAD, 6);
            out.visitJumpInsn(IFNULL, fallback);
            arrayIndex(out.instructions, 2, 5);
            out.visitVarInsn(ALOAD, 6);
            out.visitInsn(AASTORE);
        }
        for (int axis = 0; axis < 3; axis++) {
            out.visitVarInsn(ALOAD, 3);
            out.visitVarInsn(ILOAD, 5);
            out.visitInsn(ICONST_3);
            out.visitInsn(IMUL);
            if (axis > 0) {
                out.visitInsn(ICONST_0 + axis);
                out.visitInsn(IADD);
            }
            out.visitVarInsn(ALOAD, 6);
            out.instructions.add(position.fields[axis + 1].clone(Collections.emptyMap()));
            if (position.floatScale) out.visitInsn(D2F);
            out.visitVarInsn(FLOAD, 1);
            if (position.floatScale) out.visitInsn(FMUL);
            out.visitInsn(F2D);
            if (!position.floatScale) out.visitInsn(DMUL);
            out.visitInsn(DASTORE);
        }
        out.visitIincInsn(5, 1);
        out.visitJumpInsn(GOTO, loop);
        out.visitLabel(done);
        out.visitVarInsn(ALOAD, 3);
        out.visitInsn(ARETURN);
        out.visitLabel(fallback);
        out.visitInsn(ACONST_NULL);
        out.visitInsn(ARETURN);
        return out;
    }

    private static boolean field(AbstractInsnNode op, int opcode, String owner, String name, String desc) {
        if (!(op instanceof FieldInsnNode) || op.getOpcode() != opcode) return false;
        FieldInsnNode field = (FieldInsnNode) op;
        return field.owner.equals(owner) && field.name.equals(name) && field.desc.equals(desc);
    }

    private static boolean constant(AbstractInsnNode op, int value) {
        return value < 6 ? op.getOpcode() == ICONST_0 + value
                : op instanceof IntInsnNode && op.getOpcode() == BIPUSH && ((IntInsnNode) op).operand == value;
    }
}

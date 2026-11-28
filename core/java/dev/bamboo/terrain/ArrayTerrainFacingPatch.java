package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.tree.*;

/** Adapts queued opaque meshes whose vertex buffer is drawn with GL_QUADS and drawArrays. */
final class ArrayTerrainFacingPatch {
    private static final String CHUNK = "net/minecraft/client/renderer/chunk/ChunkRenderDispatcher$";
    private static final String SECTION = CHUNK + "RenderChunk";
    private static final String COMPILED = CHUNK + "CompiledChunk";
    private static final String COMPILER = SECTION + "$RebuildTask";
    private static final String LEVEL = "net/minecraft/client/renderer/LevelRenderer";
    private static final String VERTEX = "com/mojang/blaze3d/vertex/";
    private static final String VBO = VERTEX + "VertexBuffer";
    private static final String BUILDER = ChunkLayerFinish.BUILDER;
    private static final String STATE = BUILDER + "$DrawState";
    private static final String FORMAT = VERTEX + "VertexFormat";
    private static final String DEFAULT_FORMAT = VERTEX + "DefaultVertexFormat";
    private static final String ELEMENT = VERTEX + "VertexFormatElement";
    private static final String MATRIX = "com/mojang/math/Matrix4f";
    private static final String RENDER_SYSTEM = "com/mojang/blaze3d/systems/RenderSystem";
    private static final String ORIGIN = "net/minecraft/core/BlockPos";
    private static final String POSITION = "net/minecraft/core/Vec3i";
    private static final String LAYER = ChunkLayerFinish.LAYER;
    private static final String PAIR = "com/mojang/datafixers/util/Pair";
    private static final String BYTES = "Ljava/nio/ByteBuffer;";
    private static final String BOUNDS = "bamboo$faceBoundaries";
    private static final String MASK = "bamboo$terrainDrawMask";
    private static final String DRAW = "bamboo$drawOpaqueRange";
    private static final String RUNTIME = "dev/bamboo/terrain/TerrainFaceCulling";
    private static final int GL_QUADS = 0x0007;

    @FunctionalInterface
    interface Classes {
        byte[] read(String name) throws IOException;
    }

    private final AtlasMappings names;
    private final Classes classes;
    private final Map<ClassReader, ClassNode> inputs = new LinkedHashMap<>();

    private ArrayTerrainFacingPatch(AtlasMappings names, Classes classes) {
        this.names = names;
        this.classes = classes;
    }

    static Map<String, byte[]> prepare(AtlasMappings names, Classes classes) throws IOException {
        return new ArrayTerrainFacingPatch(names, classes).prepare();
    }

    private Map<String, byte[]> prepare() throws IOException {
        ClassNode state = read(STATE);
        if (state == null || method(state, "mode", "()I") == null) {
            return RawTerrainFacingPatch.prepare(names, classes);
        }
        ClassNode compiler = read(COMPILER);
        ClassNode builder = read(BUILDER);
        ClassNode buffer = read(VBO);
        ClassNode renderer = read(LEVEL);
        if (compiler == null || builder == null || buffer == null || renderer == null
                || !patchBuild(compiler, builder, state) || !patchDraw(renderer, buffer, state)) {
            return java.util.Collections.emptyMap();
        }
        Map<String, byte[]> output = new LinkedHashMap<>();
        inputs.forEach((reader, node) -> {
            ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
            node.accept(writer);
            output.put(node.name, writer.toByteArray());
        });
        return output;
    }

    private boolean patchBuild(ClassNode compiler, ClassNode builder, ClassNode state) {
        MethodNode end = method(builder, "end", "()V");
        MethodNode pop = method(builder, "popNextBuffer", "()" + ref(PAIR));
        String queue = names.runtimeMember(builder.name, "vertexCounts", "Ljava/util/List;");
        String written = names.runtimeMember(builder.name, "totalRenderedBytes", "I");
        String bytes = names.runtimeMember(builder.name, "buffer", BYTES);
        String solid = names.runtimeMember(names.type(LAYER), "solid", "()" + ref(LAYER));
        String format = names.runtimeMember(state.name, "format", "()" + ref(FORMAT));
        String count = names.runtimeMember(state.name, "vertexCount", "()I");
        String block = names.runtimeMember(names.type(DEFAULT_FORMAT), "BLOCK", ref(FORMAT));
        String elements = names.runtimeMember(names.type(FORMAT), "getElements", "()Lcom/google/common/collect/ImmutableList;");
        String position = names.runtimeMember(names.type(DEFAULT_FORMAT), "ELEMENT_POSITION", ref(ELEMENT));
        String width = names.runtimeMember(names.type(ELEMENT), "getByteSize", "()I");
        String kind = names.runtimeMember(names.type(ELEMENT), "getType", "()" + ref(ELEMENT + "$Type"));
        String floatType = names.runtimeMember(names.type(ELEMENT + "$Type"), "FLOAT", ref(ELEMENT + "$Type"));
        String stride = names.runtimeMember(names.type(FORMAT), "getVertexSize", "()I");
        if (end == null || pop == null || queue == null || written == null || bytes == null || solid == null
                || format == null || count == null || block == null || elements == null || position == null
                || width == null || kind == null || floatType == null || stride == null
                || state.fields.stream().anyMatch(field -> BOUNDS.equals(field.name))
                || !queueMatches(end, pop, builder.name, queue, state.name)
                || builder.methods.stream().anyMatch(m -> ChunkLayerFinish.GROUP.equals(m.name))
                || !ChunkLayerFinish.install(names, compiler, COMPILED, "end")) return false;

        addBounds(state);
        MethodNode out = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, ChunkLayerFinish.GROUP,
                "(" + ref(LAYER) + ")V", null, null);
        org.objectweb.asm.Label done = new org.objectweb.asm.Label();
        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, builder.name, written, "I");
        out.visitVarInsn(ISTORE, 2);
        out.visitVarInsn(ALOAD, 0);
        out.visitMethodInsn(INVOKEVIRTUAL, builder.name, end.name, end.desc, false);
        out.visitVarInsn(ALOAD, 1);
        out.visitMethodInsn(INVOKESTATIC, names.type(LAYER), solid, "()" + ref(LAYER), false);
        out.visitJumpInsn(IF_ACMPNE, done);

        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, builder.name, queue, "Ljava/util/List;");
        out.visitInsn(DUP);
        out.visitMethodInsn(INVOKEINTERFACE, "java/util/List", "size", "()I", true);
        out.visitInsn(ICONST_1);
        out.visitInsn(ISUB);
        out.visitMethodInsn(INVOKEINTERFACE, "java/util/List", "get", "(I)Ljava/lang/Object;", true);
        out.visitTypeInsn(CHECKCAST, state.name);
        out.visitVarInsn(ASTORE, 3);
        out.visitVarInsn(ALOAD, 3);
        out.visitMethodInsn(INVOKEVIRTUAL, state.name, method(state, "mode", "()I").name, "()I", false);
        out.visitIntInsn(BIPUSH, GL_QUADS);
        out.visitJumpInsn(IF_ICMPNE, done);

        out.visitVarInsn(ALOAD, 3);
        out.visitMethodInsn(INVOKEVIRTUAL, state.name, format, "()" + ref(FORMAT), false);
        out.visitVarInsn(ASTORE, 4);
        out.visitVarInsn(ALOAD, 4);
        out.visitFieldInsn(GETSTATIC, names.type(DEFAULT_FORMAT), block, ref(FORMAT));
        out.visitJumpInsn(IF_ACMPNE, done);
        out.visitVarInsn(ALOAD, 4);
        out.visitMethodInsn(INVOKEVIRTUAL, names.type(FORMAT), elements, "()Lcom/google/common/collect/ImmutableList;", false);
        out.visitInsn(ICONST_0);
        out.visitMethodInsn(INVOKEVIRTUAL, "com/google/common/collect/ImmutableList", "get", "(I)Ljava/lang/Object;", false);
        out.visitTypeInsn(CHECKCAST, names.type(ELEMENT));
        out.visitVarInsn(ASTORE, 5);
        out.visitVarInsn(ALOAD, 5);
        out.visitFieldInsn(GETSTATIC, names.type(DEFAULT_FORMAT), position, ref(ELEMENT));
        out.visitJumpInsn(IF_ACMPNE, done);
        out.visitVarInsn(ALOAD, 5);
        out.visitMethodInsn(INVOKEVIRTUAL, names.type(ELEMENT), kind, "()" + ref(ELEMENT + "$Type"), false);
        out.visitFieldInsn(GETSTATIC, names.type(ELEMENT + "$Type"), floatType, ref(ELEMENT + "$Type"));
        out.visitJumpInsn(IF_ACMPNE, done);
        out.visitVarInsn(ALOAD, 5);
        out.visitMethodInsn(INVOKEVIRTUAL, names.type(ELEMENT), width, "()I", false);
        out.visitIntInsn(BIPUSH, 12);
        out.visitJumpInsn(IF_ICMPNE, done);

        out.visitVarInsn(ALOAD, 3);
        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, builder.name, bytes, BYTES);
        out.visitVarInsn(ILOAD, 2);
        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, builder.name, written, "I");
        out.visitVarInsn(ALOAD, 4);
        out.visitMethodInsn(INVOKEVIRTUAL, names.type(FORMAT), stride, "()I", false);
        out.visitVarInsn(ALOAD, 3);
        out.visitMethodInsn(INVOKEVIRTUAL, state.name, count, "()I", false);
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "groupQueuedQuads", "(" + BYTES + "IIII)[I", false);
        out.visitFieldInsn(PUTFIELD, state.name, BOUNDS, "[I");
        out.visitLabel(done);
        out.visitFrame(F_NEW, 3, new Object[] {builder.name, names.type(LAYER), INTEGER}, 0, null);
        out.visitInsn(RETURN);
        builder.methods.add(out);
        return true;
    }

    private boolean queueMatches(MethodNode end, MethodNode pop, String builder, String queue, String state) {
        boolean createsState = false;
        int appends = 0;
        List<AbstractInsnNode> endCode = CubeCornerHooks.code(end);
        for (int i = 1; i + 1 < endCode.size(); i++) {
            AbstractInsnNode op = endCode.get(i);
            AbstractInsnNode after = endCode.get(i + 1);
            if (readsQueue(op, builder, queue) && after.getOpcode() == NEW
                    && ((TypeInsnNode) after).desc.equals(state)) createsState = true;
            if (!ChunkLayerFinish.calls(op, "java/util/List", "add", "(Ljava/lang/Object;)Z")) continue;
            if (!createsState || !(endCode.get(i - 1) instanceof MethodInsnNode)) return false;
            MethodInsnNode constructor = (MethodInsnNode) endCode.get(i - 1);
            if (constructor.getOpcode() != INVOKESPECIAL || !constructor.owner.equals(state)
                    || !constructor.name.equals("<init>")) return false;
            appends++;
        }
        List<AbstractInsnNode> code = CubeCornerHooks.code(pop);
        if (appends != 1 || code.size() < 3 || !readsQueue(code.get(1), builder, queue)) return false;
        for (int i = 2; i + 1 < code.size(); i++) {
            if (!ChunkLayerFinish.calls(code.get(i), "java/util/List", "get", "(I)Ljava/lang/Object;")) continue;
            AbstractInsnNode cast = code.get(i + 1);
            return cast.getOpcode() == CHECKCAST && ((TypeInsnNode) cast).desc.equals(state);
        }
        return false;
    }

    private static boolean readsQueue(AbstractInsnNode op, String owner, String name) {
        if (!(op instanceof FieldInsnNode) || op.getOpcode() != GETFIELD) return false;
        FieldInsnNode field = (FieldInsnNode) op;
        return field.owner.equals(owner) && field.name.equals(name) && field.desc.equals("Ljava/util/List;");
    }

    private boolean patchDraw(ClassNode renderer, ClassNode buffer, ClassNode state) {
        String chunkDraw = "(" + ref(MATRIX) + "I)V";
        MethodNode draw = method(buffer, "draw", chunkDraw);
        MethodNode upload = method(buffer, "upload_", "(" + ref(BUILDER) + ")V");
        MethodNode layer = method(renderer, "renderChunkLayer", "(" + ref(LAYER) + ref(VERTEX + "PoseStack") + "DDD)V");
        if (draw == null || upload == null || layer == null
                || buffer.fields.stream().anyMatch(f -> MASK.equals(f.name) || BOUNDS.equals(f.name))) return false;
        VarInsnNode pair = resultStore(upload, BUILDER, "popNextBuffer", "()" + ref(PAIR));
        VarInsnNode mesh = resultStore(layer, SECTION, "getBuffer", "(" + ref(LAYER) + ")" + ref(VBO));
        VarInsnNode origin = resultStore(layer, SECTION, "getOrigin", "()" + ref(ORIGIN));
        MethodInsnNode submit = callIn(draw, RENDER_SYSTEM, "drawArrays", "(III)V");
        MethodInsnNode drawChunk = callIn(layer, VBO, "draw", chunkDraw);
        if (pair == null || mesh == null || origin == null || submit == null || drawChunk == null
                || !drawsMesh(layer, drawChunk, mesh.var)
                || layer.instructions.indexOf(mesh) >= layer.instructions.indexOf(origin)
                || layer.instructions.indexOf(origin) >= layer.instructions.indexOf(drawChunk)) return false;
        String[] coords = new String[3];
        String[] axes = {"getX", "getY", "getZ"};
        for (int i = 0; i < coords.length; i++) {
            coords[i] = names.runtimeMember(names.type(POSITION), axes[i], "()I");
            if (coords[i] == null) return false;
        }
        AbstractInsnNode data = null;
        for (AbstractInsnNode op : upload.instructions) {
            if (ChunkLayerFinish.calls(op, PAIR, "getSecond", "()Ljava/lang/Object;")
                    && op.getPrevious() instanceof VarInsnNode && op.getPrevious().getOpcode() == ALOAD
                    && ((VarInsnNode) op.getPrevious()).var == pair.var
                    && next(op) instanceof TypeInsnNode && ((TypeInsnNode) next(op)).desc.equals("java/nio/ByteBuffer")
                    && next(next(op)) instanceof VarInsnNode && next(next(op)).getOpcode() == ASTORE) {
                if (data != null) return false;
                data = next(next(op));
            }
        }
        if (data == null) return false;

        addBounds(buffer);
        buffer.fields.add(new FieldNode(ACC_PUBLIC | ACC_SYNTHETIC, MASK, "I", null, null));
        InsnList transfer = new InsnList();
        transfer.add(new VarInsnNode(ALOAD, 0));
        transfer.add(new VarInsnNode(ALOAD, pair.var));
        transfer.add(new MethodInsnNode(INVOKEVIRTUAL, PAIR, "getFirst", "()Ljava/lang/Object;", false));
        transfer.add(new TypeInsnNode(CHECKCAST, state.name));
        transfer.add(new FieldInsnNode(GETFIELD, state.name, BOUNDS, "[I"));
        transfer.add(new FieldInsnNode(PUTFIELD, buffer.name, BOUNDS, "[I"));
        upload.instructions.insert(data, transfer);

        InsnList mask = new InsnList();
        mask.add(new VarInsnNode(ALOAD, mesh.var));
        for (int i = 0; i < coords.length; i++) mask.add(new VarInsnNode(DLOAD, 3 + i * 2));
        for (String coord : coords) {
            mask.add(new VarInsnNode(ALOAD, origin.var));
            mask.add(new MethodInsnNode(INVOKEVIRTUAL, names.type(POSITION), coord, "()I", false));
        }
        mask.add(new MethodInsnNode(INVOKESTATIC, RUNTIME, "hiddenFaces", "(DDDIII)I", false));
        mask.add(new FieldInsnNode(PUTFIELD, buffer.name, MASK, "I"));
        layer.instructions.insert(origin, mask);

        MethodNode range = drawRange(buffer, submit);
        buffer.methods.add(range);
        draw.instructions.insertBefore(submit, new VarInsnNode(ALOAD, 0));
        draw.instructions.set(submit, new MethodInsnNode(INVOKESTATIC, buffer.name, DRAW, range.desc, false));
        return true;
    }

    private static boolean drawsMesh(MethodNode layer, MethodInsnNode draw, int mesh) {
        List<AbstractInsnNode> code = CubeCornerHooks.code(layer);
        int at = code.indexOf(draw);
        if (at < 5 || !CubeCornerHooks.load(code.get(at - 5), mesh, ALOAD)
                || !CubeCornerHooks.load(code.get(at - 4), 2, ALOAD)) return false;
        AbstractInsnNode mode = code.get(at - 1);
        return mode instanceof IntInsnNode && mode.getOpcode() == BIPUSH && ((IntInsnNode) mode).operand == GL_QUADS;
    }

    private MethodNode drawRange(ClassNode buffer, MethodInsnNode submit) {
        MethodNode out = new MethodNode(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC, DRAW, "(III" + ref(VBO) + ")V", null, null);
        for (int i = 0; i < 3; i++) out.visitVarInsn(ILOAD, i);
        out.visitVarInsn(ALOAD, 3);
        out.visitFieldInsn(GETFIELD, buffer.name, BOUNDS, "[I");
        out.visitVarInsn(ALOAD, 3);
        out.visitFieldInsn(GETFIELD, buffer.name, MASK, "I");
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "visibleVertices", "(III[II)J", false);
        out.visitVarInsn(LSTORE, 4);
        out.visitVarInsn(ALOAD, 3);
        out.visitInsn(ICONST_0);
        out.visitFieldInsn(PUTFIELD, buffer.name, MASK, "I");
        out.visitVarInsn(ILOAD, 0);
        out.visitVarInsn(LLOAD, 4);
        out.visitIntInsn(BIPUSH, 32);
        out.visitInsn(LUSHR);
        out.visitInsn(L2I);
        out.visitVarInsn(LLOAD, 4);
        out.visitInsn(L2I);
        out.visitMethodInsn(submit.getOpcode(), submit.owner, submit.name, submit.desc, submit.itf);
        out.visitInsn(RETURN);
        return out;
    }

    private static void addBounds(ClassNode node) {
        node.fields.add(new FieldNode(ACC_PUBLIC | ACC_SYNTHETIC, BOUNDS, "[I", null, null));
    }

    private VarInsnNode resultStore(MethodNode method, String owner, String name, String desc) {
        AbstractInsnNode store = next(callIn(method, owner, name, desc));
        return store instanceof VarInsnNode && store.getOpcode() == ASTORE ? (VarInsnNode) store : null;
    }

    private MethodInsnNode callIn(MethodNode method, String owner, String name, String desc) {
        String type = names.type(owner);
        String actual = names.runtimeMember(type, name, desc);
        if (actual == null) return null;
        MethodInsnNode result = null;
        for (AbstractInsnNode op : method.instructions) {
            if (!ChunkLayerFinish.calls(op, type, actual, desc)) continue;
            if (result != null) return null;
            result = (MethodInsnNode) op;
        }
        return result;
    }

    private static AbstractInsnNode next(AbstractInsnNode op) {
        return ChunkLayerFinish.next(op);
    }

    private MethodNode method(ClassNode owner, String member, String desc) {
        return ChunkLayerFinish.method(names, owner, member, desc);
    }

    private String ref(String owner) {
        return ChunkLayerFinish.ref(names, owner);
    }

    private ClassNode read(String owner) throws IOException {
        String name = names.type(owner);
        byte[] content = classes.read(name);
        if (content == null) return null;
        ClassReader reader = new ClassReader(content);
        ClassNode node = new ClassNode();
        reader.accept(node, ClassReader.EXPAND_FRAMES);
        if (!node.name.equals(name)) return null;
        inputs.put(reader, node);
        return node;
    }
}

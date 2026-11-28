package dev.bamboo.terrain;

import static dev.bamboo.terrain.ChunkLayerFinish.calls;
import static dev.bamboo.terrain.CubeCornerHooks.code;
import static dev.bamboo.terrain.CubeCornerHooks.load;
import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Label;
import org.objectweb.asm.tree.*;

/** Carries opaque face ranges through the terrain uploader that passes a raw vertex buffer to the VBO. */
final class RawTerrainFacingPatch {
    private static final String RENDERER = "net/minecraft/client/renderer/";
    private static final String CHUNK = RENDERER + "chunk/RenderChunk";
    private static final String COMPILED = RENDERER + "chunk/CompiledChunk";
    private static final String RENDER_LIST = RENDERER + "ChunkRenderList";
    private static final String VBO_LIST = RENDERER + "VboRenderList";
    private static final String VERTEX = "com/mojang/blaze3d/vertex/";
    private static final String BUILDER = VERTEX + "BufferBuilder";
    private static final String BUFFER_UPLOADER = VERTEX + "BufferUploader";
    private static final String UPLOADER = VERTEX + "VertexBufferUploader";
    private static final String VBO = VERTEX + "VertexBuffer";
    private static final String FORMAT = VERTEX + "VertexFormat";
    private static final String DEFAULT_FORMAT = VERTEX + "DefaultVertexFormat";
    private static final String ELEMENT = VERTEX + "VertexFormatElement";
    private static final String LAYER = "net/minecraft/world/level/BlockLayer";
    private static final String ORIGIN = "net/minecraft/core/BlockPos";
    private static final String GL = "com/mojang/blaze3d/platform/GlStateManager";
    private static final String GLX = "com/mojang/blaze3d/platform/GLX";
    private static final String GL11 = "org/lwjgl/opengl/GL11";
    private static final String BYTES = "Ljava/nio/ByteBuffer;";
    private static final String RUNTIME = "dev/bamboo/terrain/TerrainFaceCulling";
    private static final String LEGACY_ATLAS = "dev/bamboo/legacy/LegacyAtlas";
    private static final String BOUNDS = "bamboo$faceBoundaries";
    private static final String FINISH = ChunkLayerFinish.GROUP;
    private static final String MASK = "bamboo$hiddenTerrainFaces";
    private static final String DRAW = "bamboo$drawTerrainRange";
    private static final int GL_QUADS = 0x0007;

    private final AtlasMappings names;
    private final ArrayTerrainFacingPatch.Classes classes;
    private final Map<ClassReader, ClassNode> inputs = new LinkedHashMap<>();

    private RawTerrainFacingPatch(AtlasMappings names, ArrayTerrainFacingPatch.Classes classes) {
        this.names = names;
        this.classes = classes;
    }

    static Map<String, byte[]> prepare(AtlasMappings names, ArrayTerrainFacingPatch.Classes classes) throws IOException {
        return new RawTerrainFacingPatch(names, classes).prepare();
    }

    private Map<String, byte[]> prepare() throws IOException {
        ClassNode vbo = read(VBO);
        if (vbo == null || method(vbo, "draw", "(I)V") == null) return Collections.emptyMap();
        MethodNode upload = method(vbo, "upload", "(" + BYTES + ")V");
        if (upload == null) upload = method(vbo, "upload", "(" + BYTES + "I)V");
        if (upload == null) return Collections.emptyMap();
        ClassNode builder = read(BUILDER);
        ClassNode uploader = read(UPLOADER);
        ClassNode chunk = read(CHUNK);
        ClassNode list = read(RENDER_LIST);
        ClassNode renderer = read(VBO_LIST);
        if (builder == null || uploader == null || chunk == null || list == null || renderer == null
                || !list.name.equals(renderer.superName)
                || !patchBuild(chunk, builder) || !patchUpload(uploader, builder, vbo, upload)
                || !patchRender(renderer, list, vbo, chunk)) return Collections.emptyMap();
        Map<String, byte[]> patches = new LinkedHashMap<>();
        inputs.forEach((reader, node) -> {
            ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
            node.accept(writer);
            patches.put(node.name, writer.toByteArray());
        });
        return patches;
    }

    private boolean patchBuild(ClassNode chunk, ClassNode builder) {
        MethodNode begin = method(builder, "begin", "(I" + ref(FORMAT) + ")V");
        boolean copiedFormat = begin == null;
        if (copiedFormat) begin = method(builder, "begin", "(I)V");
        MethodNode end = method(builder, "end", "()V");
        if (end == null) end = method(builder, "end", "()I");
        MethodNode preEnd = method(chunk, "preEndLayer", "(" + ref(LAYER) + "FFF" + ref(BUILDER) + ref(COMPILED) + ")V");
        MethodNode getVbo = method(chunk, "getBuffer", "(I)" + ref(VBO));
        if (begin == null || end == null || preEnd == null || getVbo == null || (preEnd.access & ACC_STATIC) != 0
                || builder.fields.stream().anyMatch(field -> BOUNDS.equals(field.name))
                || builder.methods.stream().anyMatch(m -> FINISH.equals(m.name))) return false;
        List<AbstractInsnNode> close = code(preEnd);
        int last = close.size() - 1;
        int endAt = last - (end.desc.equals("()I") ? 2 : 1);
        if (endAt < 1 || close.get(last).getOpcode() != RETURN
                || (endAt == last - 2 && close.get(last - 1).getOpcode() != POP)
                || !calls(close.get(endAt), builder.name, end.name, end.desc)
                || !load(close.get(endAt - 1), 5, ALOAD) || !keepChunkAndLayer(preEnd, chunk.name)) return false;

        String solid = names.runtimeMember(names.type(LAYER), "SOLID", ref(LAYER));
        String block = names.runtimeMember(names.type(DEFAULT_FORMAT), "BLOCK", ref(FORMAT));
        String position = names.runtimeMember(names.type(DEFAULT_FORMAT), "ELEMENT_POSITION", ref(ELEMENT));
        String elementCount = names.runtimeMember(names.type(FORMAT), "getElementCount", "()I");
        String isPosition = names.runtimeMember(names.type(ELEMENT), "isPosition", "()Z");
        String element = names.runtimeMember(names.type(FORMAT), "getElement", "(I)" + ref(ELEMENT));
        String width = names.runtimeMember(names.type(ELEMENT), "getByteSize", "()I");
        String kind = names.runtimeMember(names.type(ELEMENT), "getType", "()" + ref(ELEMENT + "$Type"));
        String floatType = names.runtimeMember(names.type(ELEMENT + "$Type"), "FLOAT", ref(ELEMENT + "$Type"));
        String stride = names.runtimeMember(names.type(FORMAT), "getVertexSize", "()I");
        MethodNode mode = method(builder, "getDrawMode", "()I");
        MethodNode count = method(builder, "getVertexCount", "()I");
        MethodNode format = method(builder, "getVertexFormat", "()" + ref(FORMAT));
        MethodNode bytes = method(builder, "getBuffer", "()" + BYTES);
        String glx = names.type(GLX);
        String useVbo = GLX.equals(glx) ? "useVbo" : names.runtimeMember(glx, "useVbo", "()Z");
        if (solid == null || block == null || useVbo == null || (position == null && (elementCount == null || isPosition == null))
                || element == null || width == null || kind == null
                || floatType == null || stride == null || mode == null || count == null || format == null || bytes == null) {
            return false;
        }

        addBounds(builder);
        clearBounds(begin, builder.name);
        MethodNode finish = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, FINISH,
                "(" + ref(LAYER) + ref(CHUNK) + ")V", null, null);
        Label done = new Label();
        finish.visitVarInsn(ALOAD, 0);
        finish.visitInsn(ACONST_NULL);
        finish.visitFieldInsn(PUTFIELD, builder.name, BOUNDS, "[I");
        finish.visitVarInsn(ALOAD, 1);
        finish.visitFieldInsn(GETSTATIC, names.type(LAYER), solid, ref(LAYER));
        finish.visitJumpInsn(IF_ACMPNE, done);
        finish.visitMethodInsn(INVOKESTATIC, glx, useVbo, "()Z", false);
        finish.visitJumpInsn(IFEQ, done);
        // Preserve the input bytes of actual display-list chunks across a VBO option change.
        finish.visitVarInsn(ALOAD, 2);
        finish.visitVarInsn(ALOAD, 1);
        finish.visitMethodInsn(INVOKEVIRTUAL, names.type(LAYER), "ordinal", "()I", false);
        invoke(finish, chunk.name, getVbo);
        finish.visitJumpInsn(IFNULL, done);
        finish.visitVarInsn(ALOAD, 0);
        invoke(finish, builder.name, mode);
        finish.visitIntInsn(BIPUSH, GL_QUADS);
        finish.visitJumpInsn(IF_ICMPNE, done);
        finish.visitVarInsn(ALOAD, 0);
        invoke(finish, builder.name, format);
        finish.visitVarInsn(ASTORE, 3);
        finish.visitFieldInsn(GETSTATIC, names.type(DEFAULT_FORMAT), block, ref(FORMAT));
        finish.visitVarInsn(ALOAD, 3);
        if (copiedFormat) {
            finish.visitMethodInsn(INVOKEVIRTUAL, names.type(FORMAT), "equals", "(Ljava/lang/Object;)Z", false);
            finish.visitJumpInsn(IFEQ, done);
        } else {
            finish.visitJumpInsn(IF_ACMPNE, done);
        }
        finish.visitVarInsn(ALOAD, 3);
        if (position == null) {
            finish.visitMethodInsn(INVOKEVIRTUAL, names.type(FORMAT), elementCount, "()I", false);
            finish.visitJumpInsn(IFLE, done);
            finish.visitVarInsn(ALOAD, 3);
        }
        finish.visitInsn(ICONST_0);
        finish.visitMethodInsn(INVOKEVIRTUAL, names.type(FORMAT), element, "(I)" + ref(ELEMENT), false);
        finish.visitVarInsn(ASTORE, 4);
        finish.visitVarInsn(ALOAD, 4);
        if (position != null) {
            finish.visitFieldInsn(GETSTATIC, names.type(DEFAULT_FORMAT), position, ref(ELEMENT));
            finish.visitJumpInsn(IF_ACMPNE, done);
        } else {
            finish.visitMethodInsn(INVOKEVIRTUAL, names.type(ELEMENT), isPosition, "()Z", false);
            finish.visitJumpInsn(IFEQ, done);
        }
        finish.visitVarInsn(ALOAD, 4);
        finish.visitMethodInsn(INVOKEVIRTUAL, names.type(ELEMENT), kind, "()" + ref(ELEMENT + "$Type"), false);
        finish.visitFieldInsn(GETSTATIC, names.type(ELEMENT + "$Type"), floatType, ref(ELEMENT + "$Type"));
        finish.visitJumpInsn(IF_ACMPNE, done);
        finish.visitVarInsn(ALOAD, 4);
        finish.visitMethodInsn(INVOKEVIRTUAL, names.type(ELEMENT), width, "()I", false);
        finish.visitIntInsn(BIPUSH, 12);
        finish.visitJumpInsn(IF_ICMPNE, done);
        finish.visitVarInsn(ALOAD, 0);
        finish.visitVarInsn(ALOAD, 0);
        invoke(finish, builder.name, bytes);
        finish.visitVarInsn(ALOAD, 3);
        finish.visitMethodInsn(INVOKEVIRTUAL, names.type(FORMAT), stride, "()I", false);
        finish.visitVarInsn(ALOAD, 0);
        invoke(finish, builder.name, count);
        finish.visitMethodInsn(INVOKESTATIC, RUNTIME, "groupRawQuads", "(" + BYTES + "II)[I", false);
        finish.visitFieldInsn(PUTFIELD, builder.name, BOUNDS, "[I");
        finish.visitLabel(done);
        finish.visitFrame(F_NEW, 3, new Object[] {builder.name, names.type(LAYER), chunk.name}, 0, null);
        finish.visitInsn(RETURN);
        builder.methods.add(finish);
        InsnList group = new InsnList();
        group.add(new VarInsnNode(ALOAD, 5));
        group.add(new VarInsnNode(ALOAD, 1));
        group.add(new VarInsnNode(ALOAD, 0));
        group.add(new MethodInsnNode(INVOKEVIRTUAL, builder.name, FINISH, finish.desc, false));
        preEnd.instructions.insertBefore(close.get(last), group);
        return true;
    }

    private boolean keepChunkAndLayer(MethodNode method, String chunk) {
        String layer = names.type(LAYER);
        for (AbstractInsnNode op : method.instructions) {
            if (op instanceof VarInsnNode && ((VarInsnNode) op).var <= 1
                    && op.getOpcode() >= ISTORE && op.getOpcode() <= ASTORE) return false;
            if (op instanceof IincInsnNode && ((IincInsnNode) op).var <= 1) return false;
            if (!(op instanceof FrameNode)) continue;
            FrameNode frame = (FrameNode) op;
            if (frame.type != F_NEW || frame.local.size() < 2) return false;
            Object receiverLocal = frame.local.get(0);
            Object layerLocal = frame.local.get(1);
            if ((!TOP.equals(receiverLocal) && !chunk.equals(receiverLocal))
                    || (!TOP.equals(layerLocal) && !layer.equals(layerLocal))) return false;
            // The stock frame can discard both locals once translucent sorting is finished.
            frame.local.set(0, chunk);
            frame.local.set(1, layer);
        }
        return true;
    }

    private boolean patchUpload(ClassNode uploader, ClassNode builder, ClassNode vbo, MethodNode upload) {
        boolean byteCount = upload.desc.equals("(" + BYTES + "I)V");
        String desc = "(" + ref(BUILDER) + (byteCount ? "I)I" : ")V");
        MethodNode end = ChunkLayerFinish.override(names, uploader, BUFFER_UPLOADER, "end", desc);
        MethodNode get = method(builder, "getBuffer", "()" + BYTES);
        if (!names.type(BUFFER_UPLOADER).equals(uploader.superName) || end == null || get == null || (upload.access & ACC_STATIC) != 0
                || (end.access & ACC_STATIC) != 0 || vbo.fields.stream().anyMatch(field -> BOUNDS.equals(field.name))) return false;
        List<AbstractInsnNode> code = code(end);
        int last = code.size() - 1;
        int uploadAt = last - (byteCount ? 2 : 1);
        int getAt = uploadAt - (byteCount ? 3 : 1);
        if (getAt < 3 || !calls(code.get(uploadAt), vbo.name, upload.name, upload.desc)
                || !calls(code.get(getAt), builder.name, get.name, get.desc) || !load(code.get(getAt - 1), 1, ALOAD)
                || !field(code.get(getAt - 2), GETFIELD, uploader.name, ref(VBO)) || !load(code.get(getAt - 3), 0, ALOAD)) {
            return false;
        }
        if (byteCount) {
            MethodNode count = method(builder, "getDrawnBytes", "()I");
            if (count == null || !load(code.get(getAt + 1), 1, ALOAD)
                    || !calls(code.get(getAt + 2), builder.name, count.name, count.desc)
                    || !load(code.get(last - 1), 2, ILOAD) || code.get(last).getOpcode() != IRETURN) return false;
        } else if (code.get(last).getOpcode() != RETURN) {
            return false;
        }

        // Keep the upload receiver on the stack until its ranges are attached.
        end.instructions.insert(code.get(getAt - 2), new InsnNode(DUP));
        InsnList attach = new InsnList();
        attach.add(new VarInsnNode(ALOAD, 1));
        attach.add(new FieldInsnNode(GETFIELD, builder.name, BOUNDS, "[I"));
        attach.add(new FieldInsnNode(PUTFIELD, vbo.name, BOUNDS, "[I"));
        attach.add(new VarInsnNode(ALOAD, 1));
        attach.add(new InsnNode(ACONST_NULL));
        attach.add(new FieldInsnNode(PUTFIELD, builder.name, BOUNDS, "[I"));
        end.instructions.insert(code.get(uploadAt), attach);
        addBounds(vbo);
        clearBounds(upload, vbo.name);
        return true;
    }

    private boolean patchRender(ClassNode renderer, ClassNode list, ClassNode vbo, ClassNode chunk) {
        MethodNode render = ChunkLayerFinish.override(names, renderer, RENDER_LIST, "render", "(" + ref(LAYER) + ")V");
        MethodNode draw = method(vbo, "draw", "(I)V");
        MethodNode get = method(chunk, "getBuffer", "(I)" + ref(VBO));
        MethodNode translate = method(list, "translateToRelativeChunkPosition", "(" + ref(CHUNK) + ")V");
        MethodNode getOrigin = method(chunk, "getOrigin", "()" + ref(ORIGIN));
        if (render == null || draw == null || get == null || translate == null || getOrigin == null
                || (render.access & ACC_STATIC) != 0 || (draw.access & ACC_STATIC) != 0
                || list.methods.stream().anyMatch(m -> MASK.equals(m.name))
                || vbo.methods.stream().anyMatch(m -> DRAW.equals(m.name))) return false;
        List<AbstractInsnNode> stock = code(draw);
        if (stock.size() != 6 || !load(stock.get(0), 1, ILOAD) || stock.get(1).getOpcode() != ICONST_0
                || !load(stock.get(2), 0, ALOAD) || !field(stock.get(3), GETFIELD, vbo.name, "I")
                || stock.get(4).getOpcode() != INVOKESTATIC || !(calls(stock.get(4), GL11, "glDrawArrays", "(III)V")
                || calls(stock.get(4), names.type(GL), names.runtimeMember(names.type(GL), "drawArrays", "(III)V"), "(III)V"))
                || stock.get(5).getOpcode() != RETURN) return false;

        List<AbstractInsnNode> layer = code(render);
        MethodInsnNode drawCall = null;
        int chunkSlot = -1;
        int meshSlot = -1;
        for (int i = 3; i + 1 < layer.size(); i++) {
            AbstractInsnNode op = layer.get(i);
            if (calls(op, chunk.name, get.name, get.desc) && local(layer.get(i - 3), ALOAD) >= 0
                    && load(layer.get(i - 2), 1, ALOAD) && calls(layer.get(i - 1), names.type(LAYER), "ordinal", "()I")) {
                if (meshSlot >= 0) return false;
                chunkSlot = local(layer.get(i - 3), ALOAD);
                meshSlot = local(layer.get(i + 1), ASTORE);
            }
            if (calls(op, vbo.name, draw.name, draw.desc)) {
                int mode = i - 1;
                if (i >= 5 && layer.get(i - 3).getOpcode() == DUP2 && layer.get(i - 2).getOpcode() == POP
                        && layer.get(i - 1).getOpcode() == INVOKESTATIC
                        && calls(layer.get(i - 1), LEGACY_ATLAS, "drawMesh", "(L" + LEGACY_ATLAS + "$Mesh;)V")) {
                    mode -= 3;
                }
                if (drawCall != null || meshSlot < 0 || !load(layer.get(mode - 1), meshSlot, ALOAD)
                        || !quadMode(layer.get(mode))) return false;
                drawCall = (MethodInsnNode) op;
            }
        }
        if (drawCall == null || chunkSlot < 0) return false;

        MethodNode mask = cameraMask(list, chunk, translate, getOrigin);
        if (mask == null) return false;
        list.methods.add(mask);
        MethodNode scoped = drawRange(vbo, list, mask, draw, (FieldInsnNode) stock.get(3), (MethodInsnNode) stock.get(4));
        vbo.methods.add(scoped);
        InsnList context = new InsnList();
        context.add(new VarInsnNode(ALOAD, 0));
        context.add(new VarInsnNode(ALOAD, chunkSlot));
        render.instructions.insertBefore(drawCall, context);
        render.instructions.set(drawCall, new MethodInsnNode(INVOKEVIRTUAL, vbo.name, DRAW, scoped.desc, false));
        return true;
    }

    private MethodNode cameraMask(ClassNode list, ClassNode chunk, MethodNode translate, MethodNode origin) {
        List<AbstractInsnNode> code = code(translate);
        if (code.size() != 26 || !load(code.get(0), 1, ALOAD) || !calls(code.get(1), chunk.name, origin.name, origin.desc)
                || !load(code.get(2), 2, ASTORE)
                || !calls(code.get(24), names.type(GL), names.runtimeMember(names.type(GL), "translatef", "(FFF)V"), "(FFF)V")
                || code.get(25).getOpcode() != RETURN) return null;
        for (int i = 0; i < 3; i++) {
            int at = 3 + 7 * i;
            if (!load(code.get(at), 2, ALOAD) || !(code.get(at + 1) instanceof MethodInsnNode)
                    || !((MethodInsnNode) code.get(at + 1)).desc.equals("()I")
                    || code.get(at + 2).getOpcode() != I2D || !load(code.get(at + 3), 0, ALOAD)
                    || !field(code.get(at + 4), GETFIELD, list.name, "D")
                    || code.get(at + 5).getOpcode() != DSUB || code.get(at + 6).getOpcode() != D2F) return null;
        }
        MethodNode out = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, MASK, "(" + ref(CHUNK) + ")I", null, null);
        out.visitVarInsn(ALOAD, 1);
        invoke(out, chunk.name, origin);
        out.visitVarInsn(ASTORE, 2);
        for (int i = 0; i < 3; i++) {
            out.visitVarInsn(ALOAD, 0);
            out.instructions.add(code.get(7 + 7 * i).clone(Collections.emptyMap()));
        }
        for (int i = 0; i < 3; i++) {
            out.visitVarInsn(ALOAD, 2);
            out.instructions.add(code.get(4 + 7 * i).clone(Collections.emptyMap()));
        }
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "hiddenFaces", "(DDDIII)I", false);
        out.visitInsn(IRETURN);
        return out;
    }

    private MethodNode drawRange(ClassNode vbo, ClassNode list, MethodNode mask, MethodNode stock,
            FieldInsnNode count, MethodInsnNode submit) {
        MethodNode out = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, DRAW, "(I" + ref(RENDER_LIST) + ref(CHUNK) + ")V", null, null);
        Label fallback = new Label();
        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, vbo.name, BOUNDS, "[I");
        out.visitVarInsn(ASTORE, 4);
        out.visitVarInsn(ALOAD, 4);
        out.visitJumpInsn(IFNULL, fallback);
        out.visitVarInsn(ILOAD, 1);
        out.visitInsn(ICONST_0);
        out.visitVarInsn(ALOAD, 0);
        out.instructions.add(count.clone(Collections.emptyMap()));
        out.visitVarInsn(ALOAD, 4);
        out.visitVarInsn(ALOAD, 2);
        out.visitVarInsn(ALOAD, 3);
        invoke(out, list.name, mask);
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "visibleVertices", "(III[II)J", false);
        out.visitVarInsn(LSTORE, 5);
        out.visitVarInsn(ILOAD, 1);
        out.visitVarInsn(LLOAD, 5);
        out.visitIntInsn(BIPUSH, 32);
        out.visitInsn(LUSHR);
        out.visitInsn(L2I);
        out.visitVarInsn(LLOAD, 5);
        out.visitInsn(L2I);
        out.instructions.add(submit.clone(Collections.emptyMap()));
        out.visitInsn(RETURN);
        out.visitLabel(fallback);
        out.visitFrame(F_NEW, 5, new Object[] {vbo.name, INTEGER, list.name, names.type(CHUNK), "[I"}, 0, null);
        out.visitVarInsn(ALOAD, 0);
        out.visitVarInsn(ILOAD, 1);
        invoke(out, vbo.name, stock);
        out.visitInsn(RETURN);
        return out;
    }

    private static void invoke(MethodNode out, String owner, MethodNode method) {
        out.visitMethodInsn(INVOKEVIRTUAL, owner, method.name, method.desc, false);
    }

    private static boolean field(AbstractInsnNode op, int opcode, String owner, String desc) {
        return op.getOpcode() == opcode && op instanceof FieldInsnNode && ((FieldInsnNode) op).owner.equals(owner)
                && ((FieldInsnNode) op).desc.equals(desc);
    }

    private static int local(AbstractInsnNode op, int opcode) {
        return op instanceof VarInsnNode && op.getOpcode() == opcode ? ((VarInsnNode) op).var : -1;
    }

    private static boolean quadMode(AbstractInsnNode op) {
        return op instanceof IntInsnNode && op.getOpcode() == BIPUSH && ((IntInsnNode) op).operand == GL_QUADS;
    }

    private static void addBounds(ClassNode node) {
        node.fields.add(new FieldNode(ACC_PUBLIC | ACC_SYNTHETIC, BOUNDS, "[I", null, null));
    }

    private static void clearBounds(MethodNode method, String owner) {
        InsnList clear = new InsnList();
        clear.add(new VarInsnNode(ALOAD, 0));
        clear.add(new InsnNode(ACONST_NULL));
        clear.add(new FieldInsnNode(PUTFIELD, owner, BOUNDS, "[I"));
        method.instructions.insert(clear);
    }

    private MethodNode method(ClassNode type, String member, String desc) {
        return ChunkLayerFinish.method(names, type, member, desc);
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

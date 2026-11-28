package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Handle;
import org.objectweb.asm.Label;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/**
 * Installs opaque face ranges on the shared-index terrain renderer when its layout matches.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/DefaultChunkRenderer.java">Sodium's terrain facing and draw ranges</a>
 */
final class TerrainFacingPatch {
    private static final String CHUNK = "net/minecraft/client/renderer/chunk/";
    private static final String LEVEL = "net/minecraft/client/renderer/LevelRenderer";
    private static final String COMPILER = CHUNK + "SectionCompiler";
    private static final String RESULTS = COMPILER + "$Results";
    private static final String COMPILED = CHUNK + "CompiledSectionMesh";
    private static final String LAYER = CHUNK + "ChunkSectionLayer";
    private static final String SECTION = CHUNK + "SectionRenderDispatcher$RenderSection";
    private static final String RENDER_CHUNK = CHUNK + "ChunkRenderDispatcher$RenderChunk";
    private static final String COMPILED_CHUNK = CHUNK + "ChunkRenderDispatcher$CompiledChunk";
    private static final String BUILDER_PACK = "net/minecraft/client/renderer/ChunkBufferBuilderPack";
    private static final String SECTION_MESH = CHUNK + "SectionMesh";
    private static final String SECTION_DRAW = SECTION_MESH + "$SectionDraw";
    private static final String SECTION_BUFFERS = CHUNK + "SectionBuffers";
    private static final String NESTED_SECTION_BUFFERS = CHUNK + "SectionRenderDispatcher$SectionBuffers";
    private static final String DRAW = "net/minecraft/client/renderer/DynamicGpuData$IndexedDraw";
    private static final String MESH = "com/mojang/blaze3d/vertex/MeshData";
    private static final String BUILDER = "com/mojang/blaze3d/vertex/BufferBuilder";
    private static final String RENDERED_BUFFER = BUILDER + "$RenderedBuffer";
    private static final String BUILDER_DRAW_STATE = BUILDER + "$DrawState";
    private static final String DRAW_STATE = MESH + "$DrawState";
    private static final String PIPELINE = "com/mojang/renderpearl/api/pipeline/RenderPipeline";
    private static final String TOPOLOGY = "com/mojang/renderpearl/api/pipeline/PrimitiveTopology";
    private static final String INDEX_TYPE = "com/mojang/renderpearl/api/pipeline/IndexType";
    private static final String FORMAT = "com/mojang/renderpearl/api/vertex/VertexFormat";
    private static final String ELEMENT = "com/mojang/renderpearl/api/vertex/VertexFormatElement";
    private static final String GPU_FORMAT = "com/mojang/renderpearl/api/GpuFormat";
    private static final String BLOCK = "net/minecraft/core/BlockPos";
    private static final String VEC = "net/minecraft/world/phys/Vec3";
    private static final String LEVEL_STATE = "net/minecraft/client/renderer/state/level/LevelRenderState";
    private static final String CAMERA = "net/minecraft/client/renderer/state/level/CameraRenderState";
    private static final String RUNTIME = "dev/bamboo/terrain/TerrainFaceCulling";
    private static final String BLAZE = "com/mojang/blaze3d/";
    private static final String BLAZE_FORMAT = BLAZE + "vertex/VertexFormat";
    private static final String BLAZE_ELEMENT = BLAZE + "vertex/VertexFormatElement";
    private static final String BLAZE_PIPELINE = BLAZE + "pipeline/RenderPipeline";
    private static final String BLAZE_TOPOLOGY = BLAZE + "PrimitiveTopology";
    private static final String DRAW_MODE = BLAZE_FORMAT + "$Mode";
    private static final String RENDER_PASS_DRAW = BLAZE + "systems/RenderPass$Draw";
    private static final String GPU_BUFFER = "L" + BLAZE + "buffers/GpuBuffer;";
    private static final String CHUNK_RENDER = CHUNK + "ChunkSectionsToRender";
    private static final String VERTEX_BUFFER = BLAZE + "vertex/VertexBuffer";
    private static final String RENDER_TYPE = "net/minecraft/client/renderer/RenderType";
    private static final String RENDER_SYSTEM = BLAZE + "systems/RenderSystem";
    private static final String GL_STATE = BLAZE + "platform/GlStateManager";
    private static final String DEFAULT_FORMAT = BLAZE + "vertex/DefaultVertexFormat";
    private static final String POSE_STACK = BLAZE + "vertex/PoseStack";
    private static final String FACTORY = "L" + RUNTIME + "$DrawFactory;";
    private static final String BOUNDS = "bamboo$faceBoundaries";
    private static final String BUILD = "bamboo$groupOpaqueFaces";
    private static final String FINISH_LAYER = "bamboo$finishTerrainLayer";
    private static final String APPEND = "bamboo$appendOpaqueRanges";
    private static final String MASK = "bamboo$hiddenTerrainFaces";
    private static final String RANGE = "bamboo$opaqueRange";
    private static final String VERTEX_MASK = "bamboo$terrainDrawMask";
    private static final String DRAW_RANGE = "bamboo$drawOpaqueRange";
    private static final String INDEXED_CTOR = "(IIIII)V";
    private static final String BYTE_BUFFER = "Ljava/nio/ByteBuffer;";
    private static final String PAIR = "com/mojang/datafixers/util/Pair";
    private static final String STREAM = "Ljava/util/stream/Stream;";
    private static final String CONSUMER = "Ljava/util/function/Consumer;";
    private static final String FUNCTION = "Ljava/util/function/Function;";
    private static final String COLLECT = "(ZLjava/util/List;Ljava/util/Map;)I";
    private static final Handle LAMBDA = new Handle(H_INVOKESTATIC, "java/lang/invoke/LambdaMetafactory", "metafactory",
            "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;"
                    + "Ljava/lang/invoke/MethodType;Ljava/lang/invoke/MethodHandle;Ljava/lang/invoke/MethodType;)"
                    + "Ljava/lang/invoke/CallSite;", false);

    private record Input(byte[] original, ClassReader reader, ClassNode node) {}
    private record BuildSite(MethodNode method, MethodInsnNode publish, int layer, int mesh) {}
    private record SectionBuild(String compiler, String results, String section, String mesh, String state, String finish) {
        boolean renderedBuffer() {
            return mesh.equals(RENDERED_BUFFER);
        }

        boolean queuedBuffer() {
            return mesh.equals(BUILDER);
        }
    }
    private record TransferSite(MethodNode method, MethodInsnNode construct) {}
    private record DrawSite(MethodNode method, TypeInsnNode allocation, MethodInsnNode construct,
                            MethodInsnNode add, int sectionDraw, int origin) {}
    private record BufferDrawSite(MethodNode method, AbstractInsnNode firstIndex, VarInsnNode sectionDraw,
                                  MethodInsnNode indexCount, int origin) {}
    private record Layout(String topology, String indexType, String format, String element, String gpuFormat) {
        String topologyAccessor() {
            return topology.equals(DRAW_MODE) ? "mode" : "primitiveTopology";
        }
    }

    private final AtlasMappings names;
    private final AtlasPatch.Classes classes;
    private final Map<String, AtlasPatch.Replacement> patches;
    private SectionBuild sectionBuild;
    private final Map<String, Input> inputs = new HashMap<>();
    private Layout layout;
    private String layer;

    private TerrainFacingPatch(AtlasMappings names, AtlasPatch.Classes classes,
            Map<String, AtlasPatch.Replacement> patches) {
        this.names = names;
        this.classes = classes;
        this.patches = patches;
    }

    static boolean apply(AtlasMappings names, AtlasPatch.Classes classes, Map<String, AtlasPatch.Replacement> patches)
            throws IOException {
        return new TerrainFacingPatch(names, classes, patches).install();
    }

    private boolean install() throws IOException {
        boolean records = classes.read(names.type(SECTION_DRAW)) != null;
        boolean separateBuffers = !records && classes.read(names.type(SECTION_BUFFERS)) != null;
        boolean nestedBuffers = !records && !separateBuffers && classes.read(names.type(NESTED_SECTION_BUFFERS)) != null;
        if (!records && !separateBuffers && !nestedBuffers && classes.read(names.type(VERTEX_BUFFER)) == null) return false;
        sectionBuild = resolveSectionBuild();
        if (sectionBuild == null || (!sectionBuild.mesh.equals(MESH) && (records || separateBuffers || nestedBuffers))) {
            return false;
        }
        layer = records || separateBuffers ? LAYER : RENDER_TYPE;
        boolean indirect = records && classes.read(names.type(DRAW)) != null;
        layout = meshLayout(indirect);
        if (layout == null) return false;
        if (sectionBuild.queuedBuffer()) {
            if (!patchQueuedBuild() || !patchVertexBuffers()) return false;
            publish(List.of(BUILDER, sectionBuild.state, sectionBuild.compiler, LEVEL, VERTEX_BUFFER));
            return true;
        }
        var build = findBuild();
        if (build == null || !addBounds(sectionBuild.mesh)) return false;
        patchBuild(build, buildMethod(nestedBuffers));

        if (separateBuffers || nestedBuffers) {
            if (!patchSeparateSectionBuffers(nestedBuffers)) return false;
        } else if (!records) {
            if (!patchVertexBuffers()) return false;
            publish(List.of(sectionBuild.mesh, sectionBuild.compiler, LEVEL, VERTEX_BUFFER));
        } else {
            var transfer = findTransfer();
            if (transfer == null || !addBounds(SECTION_DRAW)) return false;
            patchTransfer(transfer);
            MethodNode mask = maskMethod();
            input(LEVEL).node.methods.add(mask);
            if (indirect) {
                DrawSite draw = findDraw();
                if (draw == null) return false;
                patchIndexedDraw(draw, appendMethod(mask.desc));
            } else {
                BufferDrawSite draw = findBufferDraw();
                if (draw == null) return false;
                patchBufferDraw(draw, bufferRangeMethod(mask.desc), false);
            }
            publish(List.of(MESH, SECTION_DRAW, COMPILER, COMPILED, LEVEL));
        }
        return true;
    }

    private SectionBuild resolveSectionBuild() throws IOException {
        if (classes.read(names.type(COMPILER)) != null) {
            return new SectionBuild(COMPILER, RESULTS, SECTION, MESH, DRAW_STATE, "build");
        }
        if (classes.read(names.type(RENDERED_BUFFER)) != null) {
            for (String section : List.of(SECTION, RENDER_CHUNK)) {
                String task = section + "$RebuildTask";
                String results = task + "$CompileResults";
                if (classes.read(names.type(results)) != null && classes.read(names.type(task)) != null) {
                    return new SectionBuild(task, results, section, RENDERED_BUFFER, BUILDER_DRAW_STATE, "endOrDiscardIfEmpty");
                }
            }
        } else {
            String task = RENDER_CHUNK + "$RebuildTask";
            if (classes.read(names.type(task)) != null && classes.read(names.type(BUILDER_DRAW_STATE)) != null
                    && classes.read(names.type(BUILDER_PACK)) != null) {
                return new SectionBuild(task, COMPILED_CHUNK, RENDER_CHUNK, BUILDER, BUILDER_DRAW_STATE, "end");
            }
        }
        return null;
    }

    private boolean addBounds(String owner) throws IOException {
        ClassNode node = input(owner).node;
        if (node.fields.stream().anyMatch(field -> field.name.equals(BOUNDS))) return false;
        node.fields.add(new FieldNode(ACC_PUBLIC | ACC_SYNTHETIC, BOUNDS, "[I", null, null));
        return true;
    }

    private void patchBuild(BuildSite build, MethodNode group) throws IOException {
        input(sectionBuild.compiler).node.methods.add(group);
        var hook = new InsnList();
        hook.add(new VarInsnNode(ALOAD, build.mesh));
        hook.add(new VarInsnNode(ALOAD, build.layer));
        hook.add(new VarInsnNode(ALOAD, build.mesh));
        hook.add(new MethodInsnNode(INVOKESTATIC, names.type(sectionBuild.compiler), BUILD, group.desc, false));
        hook.add(new FieldInsnNode(PUTFIELD, names.type(sectionBuild.mesh), BOUNDS, "[I"));
        build.method.instructions.insertBefore(build.publish, hook);
    }

    private void patchTransfer(TransferSite transfer) {
        var copy = boundsTransfer(SECTION_DRAW);
        copy.insert(new InsnNode(DUP));
        transfer.method.instructions.insert(transfer.construct, copy);
    }

    private void publish(List<String> owners) throws IOException {
        Map<String, AtlasPatch.Replacement> amended = new HashMap<>();
        for (String owner : owners) {
            Input input = input(owner);
            var writer = new ClassWriter(input.reader, ClassWriter.COMPUTE_MAXS);
            input.node.accept(writer);
            amended.put(input.node.name, new AtlasPatch.Replacement(input.original, writer.toByteArray()));
        }
        patches.putAll(amended);
    }

    private Layout meshLayout(boolean renderPearl) throws IOException {
        ClassNode state = input(sectionBuild.state).node;
        Layout candidate;
        if (renderPearl) {
            candidate = new Layout(TOPOLOGY, INDEX_TYPE, FORMAT, ELEMENT, GPU_FORMAT);
        } else if (method(state, "mode", "()" + ref(DRAW_MODE), false) != null) {
            candidate = new Layout(DRAW_MODE, BLAZE_FORMAT + "$IndexType", BLAZE_FORMAT, BLAZE_ELEMENT, null);
        } else {
            candidate = new Layout(BLAZE_TOPOLOGY, BLAZE + "IndexType", BLAZE_FORMAT, BLAZE_ELEMENT, BLAZE + "GpuFormat");
        }
        if (method(state, candidate.topologyAccessor(), "()" + ref(candidate.topology), false) == null
                || method(state, "indexType", "()" + ref(candidate.indexType), false) == null
                || method(state, "format", "()" + ref(candidate.format), false) == null) return null;
        return candidate;
    }

    private void patchIndexedDraw(DrawSite draw, MethodNode append) throws IOException {
        input(LEVEL).node.methods.add(append);
        var context = new InsnList();
        context.add(new VarInsnNode(ALOAD, 0));
        context.add(new VarInsnNode(ALOAD, draw.origin));
        context.add(new VarInsnNode(ALOAD, draw.sectionDraw));
        var instructions = draw.method.instructions;
        instructions.insertBefore(draw.construct, context);
        instructions.remove(next(draw.allocation));
        instructions.remove(draw.allocation);
        instructions.remove(next(draw.add));
        instructions.remove(draw.add);
        instructions.set(draw.construct, new MethodInsnNode(INVOKESTATIC, names.type(LEVEL), APPEND, append.desc, false));
    }

    private void patchBufferDraw(BufferDrawSite draw, MethodNode helper, boolean cameraArguments) throws IOException {
        input(LEVEL).node.methods.add(helper);
        int camera = cameraArguments ? retainCameraCoordinates(draw.method) : -1;
        int range = draw.method.maxLocals;
        draw.method.maxLocals += 2;
        var hook = new InsnList();
        if (cameraArguments) {
            for (int axis = 0; axis < 3; axis++) hook.add(new VarInsnNode(DLOAD, camera + 2 * axis));
        } else {
            hook.add(new VarInsnNode(ALOAD, 0));
        }
        hook.add(new VarInsnNode(ALOAD, draw.origin));
        hook.add(new VarInsnNode(ALOAD, draw.sectionDraw.var));
        hook.add(draw.firstIndex.clone(Map.of()));
        hook.add(new VarInsnNode(ALOAD, draw.sectionDraw.var));
        hook.add(draw.indexCount.clone(Map.of()));
        hook.add(new MethodInsnNode(INVOKESTATIC, names.type(LEVEL), RANGE, helper.desc, false));
        hook.add(new VarInsnNode(LSTORE, range));
        hook.add(new VarInsnNode(LLOAD, range));
        hook.add(new IntInsnNode(BIPUSH, 32));
        hook.add(new InsnNode(LUSHR));
        hook.add(new InsnNode(L2I));
        hook.add(new VarInsnNode(LLOAD, range));
        hook.add(new InsnNode(L2I));
        draw.method.instructions.insertBefore(draw.firstIndex, hook);
        draw.method.instructions.remove(draw.firstIndex);
        draw.method.instructions.remove(draw.sectionDraw);
        draw.method.instructions.remove(draw.indexCount);
    }

    private static int retainCameraCoordinates(MethodNode method) {
        int camera = method.maxLocals;
        // Vanilla can drop the original camera arguments from frames before creating a draw.
        for (AbstractInsnNode insn : method.instructions) {
            if (!(insn instanceof FrameNode frame)) continue;
            int slots = 0;
            for (Object value : frame.local) slots += LONG.equals(value) || DOUBLE.equals(value) ? 2 : 1;
            for (; slots < camera; slots++) frame.local.add(TOP);
            frame.local.addAll(List.of(DOUBLE, DOUBLE, DOUBLE));
        }
        var snapshot = new InsnList();
        for (int axis = 0; axis < 3; axis++) {
            snapshot.add(new VarInsnNode(DLOAD, 2 + 2 * axis));
            snapshot.add(new VarInsnNode(DSTORE, camera + 2 * axis));
        }
        method.instructions.insert(snapshot);
        method.maxLocals += 6;
        return camera;
    }

    private boolean patchSeparateSectionBuffers(boolean nested) throws IOException {
        String buffers = nested ? NESTED_SECTION_BUFFERS : SECTION_BUFFERS;
        String uploadOwner = nested ? SECTION : COMPILED;
        ClassNode level = input(LEVEL).node;
        MethodNode render = nested
                ? method(level, "renderSectionLayer",
                        "(" + ref(layer) + "DDDLorg/joml/Matrix4f;Lorg/joml/Matrix4f;)V", false)
                : method(level, "prepareChunkRenders", "(Lorg/joml/Matrix4fc;DDD)" + ref(CHUNK_RENDER), false);
        if (render == null) return false;
        boolean sharedIndices = nested ? usesLayerIndices(render)
                : input(CHUNK_RENDER).node.methods.stream().anyMatch(this::usesSharedIndices);
        if (!sharedIndices) return false;
        int origin = resultSlot(render, SECTION, "getRenderOrigin", "()" + ref(BLOCK));
        int buffer = resultSlot(render, nested ? SECTION : SECTION_MESH, "getBuffers",
                "(" + ref(layer) + ")" + ref(buffers));
        if (origin < 0 || buffer < 0) return false;

        String uniform = nested ? "Ljava/util/function/Consumer;" : "Ljava/util/function/BiConsumer;";
        String drawCtor = "(I" + GPU_BUFFER + GPU_BUFFER + ref(layout.indexType) + "II" + uniform + ")V";
        BufferDrawSite draw = null;
        for (AbstractInsnNode insn : render.instructions) {
            if (!calls(insn, RENDER_PASS_DRAW, "<init>", drawCtor)) continue;
            AbstractInsnNode callback = previous(insn);
            if (!(callback instanceof InvokeDynamicInsnNode dynamic)
                    || !dynamic.desc.equals(nested ? "(" + ref(BLOCK) + "DDD)" + uniform : "(I)" + uniform)) return false;
            AbstractInsnNode count = previous(callback);
            Type[] captures = Type.getArgumentTypes(dynamic.desc);
            for (int i = captures.length - 1; i >= 0; i--) {
                if (!(count instanceof VarInsnNode capture) || capture.getOpcode() != captures[i].getOpcode(ILOAD)) {
                    return false;
                }
                count = previous(count);
            }
            AbstractInsnNode load = previous(count);
            AbstractInsnNode first = previous(load);
            AbstractInsnNode vertices = previous(previous(previous(first)));
            if (draw != null || !calls(count, buffers, "getIndexCount", "()I")
                    || !(load instanceof VarInsnNode source) || source.getOpcode() != ALOAD || source.var != buffer
                    || first == null || first.getOpcode() != ICONST_0
                    || !calls(vertices, buffers, "getVertexBuffer", "()" + GPU_BUFFER)
                    || !(previous(vertices) instanceof VarInsnNode vertexSource)
                    || vertexSource.getOpcode() != ALOAD || vertexSource.var != buffer) return false;
            draw = new BufferDrawSite(render, first, source, (MethodInsnNode) count, origin);
        }
        if (draw == null || !transferBufferBounds(uploadOwner, buffers, nested)) return false;
        patchBufferDraw(draw, separateRangeMethod(buffers), true);
        publish(List.of(MESH, buffers, COMPILER, uploadOwner, LEVEL));
        return true;
    }

    private boolean transferBufferBounds(String uploadOwner, String buffers, boolean nested) throws IOException {
        ClassNode owner = input(uploadOwner).node;
        String args = "(" + ref(layer) + ref(MESH);
        MethodNode upload = nested ? sectionUploadTask(owner, args)
                : method(owner, "uploadMeshLayer", args + "J)V", false);
        if (upload == null) return false;
        String constructor = "(" + GPU_BUFFER + GPU_BUFFER + "I" + ref(layout.indexType) + ")V";
        AbstractInsnNode allocate = null;
        VarInsnNode reuse = null;
        for (AbstractInsnNode insn : upload.instructions) {
            if (calls(insn, buffers, "<init>", constructor)) {
                AbstractInsnNode type = previous(insn);
                AbstractInsnNode mesh = previous(previous(type));
                AbstractInsnNode count = previous(mesh);
                if (allocate != null || !calls(type, DRAW_STATE, "indexType", "()" + ref(layout.indexType))
                        || !(mesh instanceof VarInsnNode arg) || arg.getOpcode() != ALOAD || arg.var != 2
                        || !calls(count, DRAW_STATE, "indexCount", "()I")) return false;
                allocate = insn;
            } else if (calls(insn, buffers, "setIndexCount", "(I)V")) {
                AbstractInsnNode count = previous(insn);
                AbstractInsnNode mesh = previous(previous(count));
                if (reuse != null || !calls(count, DRAW_STATE, "indexCount", "()I")
                        || !(mesh instanceof VarInsnNode arg) || arg.getOpcode() != ALOAD || arg.var != 2
                        || !(previous(mesh) instanceof VarInsnNode target) || target.getOpcode() != ALOAD) return false;
                reuse = target;
            }
        }
        if (allocate == null || reuse == null || !addBounds(buffers)) return false;
        var created = boundsTransfer(buffers);
        created.insert(new InsnNode(DUP));
        upload.instructions.insert(allocate, created);
        var updated = boundsTransfer(buffers);
        updated.insert(reuse.clone(Map.of()));
        upload.instructions.insertBefore(reuse, updated);
        return true;
    }

    private MethodNode sectionUploadTask(ClassNode owner, String args) {
        MethodNode enqueue = method(owner, "uploadSectionLayer", args + ")Ljava/util/concurrent/CompletableFuture;", false);
        if (enqueue == null) return null;
        MethodNode result = null;
        for (AbstractInsnNode insn : enqueue.instructions) {
            if (!(insn instanceof InvokeDynamicInsnNode task) || !task.desc.equals("(" + ref(SECTION)
                    + args.substring(1) + ")Ljava/lang/Runnable;")) continue;
            if (!LAMBDA.equals(task.bsm) || task.bsmArgs.length != 3 || !(task.bsmArgs[1] instanceof Handle handle)
                    || !handle.getOwner().equals(owner.name) || !handle.getDesc().equals(args + ")V") || result != null) {
                return null;
            }
            result = owner.methods.stream().filter(target -> target.name.equals(handle.getName())
                    && target.desc.equals(handle.getDesc()) && (target.access & ACC_STATIC) == 0).findFirst().orElse(null);
        }
        return result;
    }

    private InsnList boundsTransfer(String owner) {
        var copy = new InsnList();
        copy.add(new VarInsnNode(ALOAD, 2));
        copy.add(new FieldInsnNode(GETFIELD, names.type(MESH), BOUNDS, "[I"));
        copy.add(new FieldInsnNode(PUTFIELD, names.type(owner), BOUNDS, "[I"));
        return copy;
    }

    private MethodNode separateRangeMethod(String buffers) throws IOException {
        var out = generated(LEVEL, RANGE, "(DDD" + ref(BLOCK) + ref(buffers) + "II)J");
        Label full = new Label();
        out.visitVarInsn(ALOAD, 7);
        out.visitFieldInsn(GETFIELD, names.type(buffers), BOUNDS, "[I");
        out.visitVarInsn(ASTORE, 10);
        out.visitVarInsn(ALOAD, 10);
        out.visitJumpInsn(IFNULL, full);
        out.visitVarInsn(ALOAD, 7);
        call(out, buffers, "getIndexBuffer", "()" + GPU_BUFFER);
        out.visitJumpInsn(IFNONNULL, full);
        out.visitVarInsn(ALOAD, 10);
        out.visitVarInsn(ILOAD, 8);
        out.visitVarInsn(ILOAD, 9);
        for (int slot : new int[] {0, 2, 4}) out.visitVarInsn(DLOAD, slot);
        for (String axis : List.of("getX", "getY", "getZ")) {
            out.visitVarInsn(ALOAD, 6);
            out.instructions.add(coordinate(axis));
        }
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "hiddenFaces", "(DDDIII)I", false);
        out.visitInsn(ICONST_1);
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "visibleRange", "([IIIIZ)J", false);
        out.visitInsn(LRETURN);
        frame(out, full, DOUBLE, DOUBLE, DOUBLE, names.type(BLOCK), names.type(buffers), INTEGER, INTEGER, "[I");
        packOriginalRange(out, 8, 9);
        return out;
    }

    private BuildSite findBuild() throws IOException {
        BuildSite found = null;
        ClassNode compiler = input(sectionBuild.compiler).node;
        for (MethodNode method : compiler.methods) {
            if (!"compile".equals(names.member(compiler.name, method.name, method.desc))
                    || !Type.getReturnType(method.desc).getDescriptor().equals(ref(sectionBuild.results))) continue;
            for (AbstractInsnNode instruction : method.instructions) {
                if (!(instruction instanceof MethodInsnNode publish) || !mapPut(publish)
                        || !(previous(publish) instanceof VarInsnNode mesh) || mesh.getOpcode() != ALOAD
                        || !(previous(mesh) instanceof VarInsnNode layer) || layer.getOpcode() != ALOAD
                        || !(previous(layer) instanceof FieldInsnNode meshes) || meshes.getOpcode() != GETFIELD
                        || !meshes.owner.equals(names.type(sectionBuild.results)) || !meshes.desc.equals("Ljava/util/Map;")
                        || !"renderedLayers".equals(names.member(meshes.owner, meshes.name, meshes.desc))) continue;
                boolean baked = false;
                boolean layerFromLoop = false;
                for (AbstractInsnNode before = mesh.getPrevious(); before != null; before = before.getPrevious()) {
                    if (before instanceof VarInsnNode store && store.getOpcode() == ASTORE && store.var == mesh.var
                            && !baked) {
                        if (!calls(previous(store), BUILDER, sectionBuild.finish, "()" + ref(sectionBuild.mesh))) break;
                        baked = true;
                    }
                    if (before instanceof VarInsnNode store && store.getOpcode() == ASTORE && store.var == layer.var) {
                        layerFromLoop = previous(store) instanceof TypeInsnNode cast && cast.getOpcode() == CHECKCAST
                                && cast.desc.equals(names.type(this.layer));
                        break;
                    }
                }
                if (!baked || !layerFromLoop || found != null) return null;
                found = new BuildSite(method, publish, layer.var, mesh.var);
            }
        }
        return found;
    }

    private TransferSite findTransfer() throws IOException {
        TransferSite found = null;
        String expected = "(" + ref(LAYER) + ref(MESH) + ")V";
        for (MethodNode method : input(COMPILED).node.methods) {
            if (!expected.equals(method.desc) || (method.access & ACC_STATIC) != 0) continue;
            for (AbstractInsnNode instruction : method.instructions) {
                if (!calls(instruction, SECTION_DRAW, "<init>", "(I" + ref(layout.indexType) + "Z)V")
                        || !mapPut(next(instruction))) continue;
                boolean readCount = false;
                boolean readIndices = false;
                for (AbstractInsnNode before = instruction.getPrevious(); before != null; before = before.getPrevious()) {
                    if (calls(before, DRAW_STATE, "indexCount", "()I")) readCount = true;
                    if (calls(before, MESH, "indexBuffer", "()" + BYTE_BUFFER)) readIndices = true;
                }
                if (!readCount || !readIndices || found != null) return null;
                found = new TransferSite(method, (MethodInsnNode) instruction);
            }
        }
        return found;
    }

    private BufferDrawSite findBufferDraw() throws IOException {
        if (input(CHUNK_RENDER).node.methods.stream().noneMatch(this::usesSharedIndices)) return null;
        MethodNode build = method(input(LEVEL).node, "prepareChunkRenders",
                "(Lorg/joml/Matrix4fc;)" + ref(CHUNK_RENDER), false);
        if (build == null) return null;
        int origin = resultSlot(build, SECTION, "getRenderOrigin", "()" + ref(BLOCK));
        int section = resultSlot(build, SECTION_MESH, "getSectionDraw", "(" + ref(LAYER) + ")" + ref(SECTION_DRAW));
        if (origin < 0 || section < 0) return null;
        String buffer = ref(BLAZE + "buffers/GpuBuffer");
        String ctor = "(I" + buffer + buffer + ref(layout.indexType) + "IIILjava/util/function/BiConsumer;)V";
        BufferDrawSite found = null;
        for (AbstractInsnNode instruction : build.instructions) {
            if (!calls(instruction, RENDER_PASS_DRAW, "<init>", ctor)) continue;
            AbstractInsnNode uniform = previous(instruction);
            AbstractInsnNode sectionIndex = previous(uniform);
            AbstractInsnNode baseVertex = previous(sectionIndex);
            AbstractInsnNode count = previous(baseVertex);
            AbstractInsnNode draw = previous(count);
            AbstractInsnNode first = previous(draw);
            if (!(uniform instanceof InvokeDynamicInsnNode callback) || !callback.desc.equals("(I)Ljava/util/function/BiConsumer;")
                    || !(sectionIndex instanceof VarInsnNode instance) || instance.getOpcode() != ILOAD
                    || !(baseVertex instanceof VarInsnNode base) || base.getOpcode() != ILOAD
                    || !calls(count, SECTION_DRAW, "indexCount", "()I")
                    || !(draw instanceof VarInsnNode drawLocal) || drawLocal.getOpcode() != ALOAD || drawLocal.var != section
                    || !(first instanceof VarInsnNode index) || index.getOpcode() != ILOAD
                    || !(next(instruction) instanceof MethodInsnNode add) || !add.owner.equals("java/util/List")
                    || !add.name.equals("add") || !add.desc.equals("(Ljava/lang/Object;)Z") || found != null) return null;
            found = new BufferDrawSite(build, index, drawLocal, (MethodInsnNode) count, origin);
        }
        return found;
    }

    private DrawSite findDraw() throws IOException {
        ClassNode level = input(LEVEL).node;
        MethodNode collect = method(level, "extractSectionDrawGroups", COLLECT, false);
        if (collect == null || (collect.access & ACC_PRIVATE) == 0) return null;
        int origin = resultSlot(collect, SECTION, "getRenderOrigin", "()" + ref(BLOCK));
        int sectionDraw = resultSlot(collect, SECTION_MESH, "getSectionDraw", "(" + ref(LAYER) + ")" + ref(SECTION_DRAW));
        if (origin < 0 || sectionDraw < 0) return null;
        boolean direct = false;
        boolean indirect = false;
        for (MethodNode method : level.methods) {
            for (AbstractInsnNode instruction : method.instructions) {
                if (!calls(instruction, LEVEL, "extractSectionDrawGroups", COLLECT)) continue;
                String name = names.member(level.name, method.name, method.desc);
                if (!usesSharedIndices(method)) return null;
                if ("prepareChunkRenders".equals(name)) direct = true;
                else if ("prepareChunkRendersIndirect".equals(name)) indirect = true;
                else return null;
            }
        }
        if (!direct || !indirect) return null;

        DrawSite found = null;
        for (AbstractInsnNode instruction : collect.instructions) {
            if (!(instruction instanceof TypeInsnNode allocation) || allocation.getOpcode() != NEW
                    || !allocation.desc.equals(names.type(DRAW))) continue;
            if (next(allocation) == null || next(allocation).getOpcode() != DUP) return null;
            AbstractInsnNode source = next(next(allocation));
            if (!(source instanceof VarInsnNode load) || load.getOpcode() != ALOAD || load.var != sectionDraw
                    || !calls(next(source), SECTION_DRAW, "indexCount", "()I")) return null;
            AbstractInsnNode after = next(source);
            // The remaining constructor arguments are the original instance count and draw offsets.
            for (int i = 0; i < 4; i++) {
                after = next(after);
                if (after == null || (after.getOpcode() != ICONST_1 && after.getOpcode() != ILOAD)) return null;
            }
            AbstractInsnNode construct = next(after);
            AbstractInsnNode add = next(construct);
            if (!calls(construct, DRAW, "<init>", INDEXED_CTOR)
                    || !(add instanceof MethodInsnNode list) || list.getOpcode() != INVOKEINTERFACE
                    || !list.owner.equals("java/util/List") || !list.name.equals("add")
                    || !list.desc.equals("(Ljava/lang/Object;)Z") || next(add) == null
                    || next(add).getOpcode() != POP || found != null) return null;
            found = new DrawSite(collect, allocation, (MethodInsnNode) construct, list, sectionDraw, origin);
        }
        return found;
    }

    private boolean usesSharedIndices(MethodNode method) {
        for (AbstractInsnNode instruction : method.instructions) {
            if (usesSequentialBuffer(instruction) && previous(instruction) instanceof FieldInsnNode field
                    && field.getOpcode() == GETSTATIC && field.owner.equals(names.type(layout.topology))
                    && "QUADS".equals(names.member(field.owner, field.name, field.desc))) return true;
        }
        return false;
    }

    private boolean usesLayerIndices(MethodNode method) {
        for (AbstractInsnNode instruction : method.instructions) {
            AbstractInsnNode mode = previous(instruction);
            if (usesSequentialBuffer(instruction) && calls(mode, RENDER_TYPE, "mode", "()" + ref(layout.topology))
                    && previous(mode) instanceof VarInsnNode argument && argument.getOpcode() == ALOAD
                    && argument.var == 1) return true;
        }
        return false;
    }

    private boolean usesSequentialBuffer(AbstractInsnNode instruction) {
        return calls(instruction, RENDER_SYSTEM, "getSequentialBuffer", "(" + ref(layout.topology) + ")"
                + ref(RENDER_SYSTEM + "$AutoStorageIndexBuffer"));
    }

    private boolean patchQueuedBuild() throws IOException {
        ClassNode compiler = input(sectionBuild.compiler).node;
        MethodNode compile = method(compiler, "compile",
                "(FFF" + ref(sectionBuild.results) + ref(BUILDER_PACK) + ")Ljava/util/Set;", false);
        ClassNode builder = input(BUILDER).node;
        MethodNode end = method(builder, "end", "()V", false);
        MethodNode pop = method(builder, "popNextBuffer", "()L" + PAIR + ";", false);
        if (compile == null || end == null || pop == null || !queuesDrawState(end, pop)) return false;

        String builderAccessor = "(" + ref(RENDER_TYPE) + ")" + ref(BUILDER);
        InvokeDynamicInsnNode lookup = null;
        for (AbstractInsnNode node : compile.instructions) {
            if (!methodReference(node, "apply", "(" + ref(BUILDER_PACK) + ")" + FUNCTION,
                    BUILDER_PACK, "builder", builderAccessor)) continue;
            if (!callsLibrary(next(node), "java/util/stream/Stream", "map", "(" + FUNCTION + ")" + STREAM)
                    || !methodReference(next(next(node)), "accept", "()" + CONSUMER, BUILDER, "end", "()V")
                    || !callsLibrary(next(next(next(node))), "java/util/stream/Stream", "forEach", "(" + CONSUMER + ")V")
                    || lookup != null) return false;
            lookup = (InvokeDynamicInsnNode) node;
        }
        if (lookup == null || !addBounds(sectionBuild.state)
                || builder.methods.stream().anyMatch(m -> m.name.equals(BUILD))) return false;

        // Keep the layer identity until its FIFO entry has been written. Other callers keep the original end().
        var finish = generated(sectionBuild.compiler, FINISH_LAYER, "(" + ref(BUILDER_PACK) + ref(RENDER_TYPE) + ")V");
        var group = queuedBuildMethod(end);
        finish.visitVarInsn(ALOAD, 0);
        finish.visitVarInsn(ALOAD, 1);
        call(finish, BUILDER_PACK, "builder", builderAccessor);
        finish.visitVarInsn(ALOAD, 1);
        finish.visitMethodInsn(INVOKEVIRTUAL, builder.name, BUILD, group.desc, false);
        finish.visitInsn(RETURN);
        compiler.methods.add(finish);
        builder.methods.add(group);

        AbstractInsnNode map = next(lookup);
        compile.instructions.remove(next(map));
        compile.instructions.remove(map);
        compile.instructions.set(lookup, new InvokeDynamicInsnNode("accept", "(" + ref(BUILDER_PACK) + ")" + CONSUMER,
                LAMBDA, Type.getMethodType("(Ljava/lang/Object;)V"),
                new Handle(H_INVOKESTATIC, compiler.name, FINISH_LAYER, finish.desc, false),
                Type.getMethodType("(" + ref(RENDER_TYPE) + ")V")));
        return true;
    }

    private boolean methodReference(AbstractInsnNode node, String name, String desc, String owner, String method,
            String methodDesc) {
        return node instanceof InvokeDynamicInsnNode dynamic && dynamic.name.equals(name) && dynamic.desc.equals(desc)
                && LAMBDA.equals(dynamic.bsm) && dynamic.bsmArgs.length == 3 && dynamic.bsmArgs[1] instanceof Handle handle
                && handle.getTag() == H_INVOKEVIRTUAL && handle.getOwner().equals(names.type(owner))
                && handle.getDesc().equals(methodDesc) && method.equals(names.member(handle.getOwner(), handle.getName(), methodDesc));
    }

    private boolean queuesDrawState(MethodNode end, MethodNode pop) {
        String stateCtor = "(" + ref(layout.format) + "II" + ref(layout.topology) + ref(layout.indexType) + "ZZ)V";
        int appends = 0;
        for (AbstractInsnNode node : end.instructions) {
            if (callsLibrary(node, "java/util/List", "add", "(Ljava/lang/Object;)Z")) {
                if (!calls(previous(node), sectionBuild.state, "<init>", stateCtor)) return false;
                appends++;
            }
        }
        if (appends != 1) return false;
        for (AbstractInsnNode node : pop.instructions) {
            if (callsLibrary(node, "java/util/List", "get", "(I)Ljava/lang/Object;")
                    && next(node) instanceof TypeInsnNode cast && cast.getOpcode() == CHECKCAST
                    && cast.desc.equals(names.type(sectionBuild.state))) return true;
        }
        return false;
    }

    private MethodNode queuedBuildMethod(MethodNode end) throws IOException {
        var out = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, BUILD, "(" + ref(RENDER_TYPE) + ")V", null, null);
        String builder = names.type(BUILDER);
        String state = sectionBuild.state;
        var skip = new Label();
        out.visitVarInsn(ALOAD, 0);
        field(out, BUILDER, "totalRenderedBytes", "I", GETFIELD);
        out.visitVarInsn(ISTORE, 2);
        out.visitVarInsn(ALOAD, 0);
        out.visitMethodInsn(INVOKEVIRTUAL, builder, end.name, end.desc, false);
        requireSolid(out, 1, skip);
        out.visitVarInsn(ALOAD, 0);
        field(out, BUILDER, "drawStates", "Ljava/util/List;", GETFIELD);
        out.visitInsn(DUP);
        out.visitMethodInsn(INVOKEINTERFACE, "java/util/List", "size", "()I", true);
        out.visitInsn(ICONST_1);
        out.visitInsn(ISUB);
        out.visitMethodInsn(INVOKEINTERFACE, "java/util/List", "get", "(I)Ljava/lang/Object;", true);
        out.visitTypeInsn(CHECKCAST, names.type(state));
        out.visitVarInsn(ASTORE, 3);
        requireQuadState(out, 3, true, skip);
        out.visitVarInsn(ALOAD, 3);
        call(out, state, "format", "()" + ref(layout.format));
        out.visitVarInsn(ASTORE, 4);
        requireBlockFormat(out, 4, 5, skip);

        out.visitVarInsn(ALOAD, 3);
        out.visitVarInsn(ALOAD, 0);
        field(out, BUILDER, "buffer", BYTE_BUFFER, GETFIELD);
        out.visitVarInsn(ILOAD, 2);
        out.visitVarInsn(ALOAD, 0);
        field(out, BUILDER, "totalRenderedBytes", "I", GETFIELD);
        out.visitVarInsn(ALOAD, 4);
        call(out, layout.format, "getVertexSize", "()I");
        out.visitVarInsn(ALOAD, 3);
        call(out, state, "vertexCount", "()I");
        out.visitVarInsn(ALOAD, 3);
        call(out, state, "indexCount", "()I");
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "groupQueued", "(" + BYTE_BUFFER + "IIIII)[I", false);
        out.visitFieldInsn(PUTFIELD, names.type(state), BOUNDS, "[I");
        frame(out, skip, builder, names.type(RENDER_TYPE), INTEGER);
        out.visitInsn(RETURN);
        return out;
    }

    private void requireSolid(MethodNode out, int layerSlot, Label skip) throws IOException {
        out.visitVarInsn(ALOAD, layerSlot);
        if (layer.equals(RENDER_TYPE)) {
            ClassNode type = input(RENDER_TYPE).node;
            MethodNode solid = method(type, "solid", "()" + ref(layer), true);
            if (solid == null || (solid.access & ACC_PUBLIC) == 0) throw new IllegalStateException("missing opaque render type");
            out.visitMethodInsn(INVOKESTATIC, type.name, solid.name, solid.desc, false);
        } else {
            field(out, LAYER, "SOLID", ref(LAYER), GETSTATIC);
        }
        out.visitJumpInsn(IF_ACMPNE, skip);
    }

    private MethodNode buildMethod(boolean renderTypeBuffers) throws IOException {
        String mesh = sectionBuild.mesh;
        String state = sectionBuild.state;
        var out = generated(sectionBuild.compiler, BUILD, "(" + ref(layer) + ref(mesh) + ")[I");
        var skip = new Label();
        requireSolid(out, 0, skip);
        if (renderTypeBuffers) {
            out.visitVarInsn(ALOAD, 0);
            call(out, RENDER_TYPE, "mode", "()" + ref(layout.topology));
            field(out, layout.topology, "QUADS", ref(layout.topology), GETSTATIC);
            out.visitJumpInsn(IF_ACMPNE, skip);
            out.visitVarInsn(ALOAD, 0);
            call(out, RENDER_TYPE, "getRenderPipeline", "()" + ref(BLAZE_PIPELINE));
            call(out, BLAZE_PIPELINE, "isCull", "()Z");
            out.visitJumpInsn(IFEQ, skip);
        } else if (layer.equals(LAYER) && !layout.format.equals(FORMAT)) {
            out.visitVarInsn(ALOAD, 0);
            call(out, LAYER, "pipeline", "()" + ref(BLAZE_PIPELINE));
            call(out, BLAZE_PIPELINE, "isCull", "()Z");
            out.visitJumpInsn(IFEQ, skip);
        } else if (layer.equals(LAYER)) {
            for (int choice : new int[] {ICONST_0, ICONST_1}) {
                out.visitVarInsn(ALOAD, 0);
                out.visitInsn(choice);
                call(out, LAYER, "pipeline", "(Z)" + ref(PIPELINE));
                call(out, PIPELINE, "isCull", "()Z");
                out.visitJumpInsn(IFEQ, skip);
            }
        }
        if (!sectionBuild.renderedBuffer()) {
            out.visitVarInsn(ALOAD, 1);
            call(out, mesh, "indexBuffer", "()" + BYTE_BUFFER);
            out.visitJumpInsn(IFNONNULL, skip);
        }
        out.visitVarInsn(ALOAD, 1);
        call(out, mesh, "drawState", "()" + ref(state));
        out.visitVarInsn(ASTORE, 2);
        requireQuadState(out, 2, sectionBuild.renderedBuffer(), skip);
        out.visitVarInsn(ALOAD, 2);
        call(out, state, "format", "()" + ref(layout.format));
        out.visitVarInsn(ASTORE, 3);
        if (sectionBuild.renderedBuffer()) requireBlockFormat(out, 3, 4, skip);
        if (layout.gpuFormat != null) {
            out.visitVarInsn(ALOAD, 3);
            out.visitLdcInsn("Position");
            call(out, layout.format, "getElement", "(Ljava/lang/String;)" + ref(layout.element));
            out.visitVarInsn(ASTORE, 4);
            out.visitVarInsn(ALOAD, 4);
            out.visitJumpInsn(IFNULL, skip);
            out.visitVarInsn(ALOAD, 4);
            call(out, layout.element, "format", "()" + ref(layout.gpuFormat));
            field(out, layout.gpuFormat, "RGB32_FLOAT", ref(layout.gpuFormat), GETSTATIC);
            out.visitJumpInsn(IF_ACMPNE, skip);
        }
        out.visitVarInsn(ALOAD, 1);
        call(out, mesh, "vertexBuffer", "()" + BYTE_BUFFER);
        out.visitVarInsn(ALOAD, 3);
        call(out, layout.format, "getVertexSize", "()I");
        if (sectionBuild.renderedBuffer()) {
            out.visitInsn(ICONST_0);
        } else if (layout.gpuFormat == null) {
            out.visitVarInsn(ALOAD, 3);
            field(out, layout.element, "POSITION", ref(layout.element), GETSTATIC);
            call(out, layout.format, "getOffset", "(" + ref(layout.element) + ")I");
        } else {
            out.visitVarInsn(ALOAD, 4);
            call(out, layout.element, "offset", "()I");
        }
        out.visitVarInsn(ALOAD, 2);
        call(out, state, "vertexCount", "()I");
        out.visitVarInsn(ALOAD, 2);
        call(out, state, "indexCount", "()I");
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "group", "(" + BYTE_BUFFER + "IIII)[I", false);
        out.visitInsn(ARETURN);
        frame(out, skip, names.type(layer), names.type(mesh));
        out.visitInsn(ACONST_NULL);
        out.visitInsn(ARETURN);
        return out;
    }

    private void requireQuadState(MethodNode out, int slot, boolean checkSequential, Label skip) throws IOException {
        String state = sectionBuild.state;
        if (checkSequential) {
            out.visitVarInsn(ALOAD, slot);
            call(out, state, "indexOnly", "()Z");
            out.visitJumpInsn(IFNE, skip);
            out.visitVarInsn(ALOAD, slot);
            call(out, state, "sequentialIndex", "()Z");
            out.visitJumpInsn(IFEQ, skip);
        }
        out.visitVarInsn(ALOAD, slot);
        call(out, state, layout.topologyAccessor(), "()" + ref(layout.topology));
        field(out, layout.topology, "QUADS", ref(layout.topology), GETSTATIC);
        out.visitJumpInsn(IF_ACMPNE, skip);
    }

    private void requireBlockFormat(MethodNode out, int format, int element, Label skip) throws IOException {
        out.visitVarInsn(ALOAD, format);
        field(out, DEFAULT_FORMAT, "BLOCK", ref(layout.format), GETSTATIC);
        out.visitJumpInsn(IF_ACMPNE, skip);
        out.visitVarInsn(ALOAD, format);
        call(out, BLAZE_FORMAT, "getElements", "()Lcom/google/common/collect/ImmutableList;");
        out.visitInsn(ICONST_0);
        out.visitMethodInsn(INVOKEVIRTUAL, "com/google/common/collect/ImmutableList", "get", "(I)Ljava/lang/Object;", false);
        out.visitTypeInsn(CHECKCAST, names.type(BLAZE_ELEMENT));
        out.visitVarInsn(ASTORE, element);
        out.visitVarInsn(ALOAD, element);
        call(out, BLAZE_ELEMENT, "isPosition", "()Z");
        out.visitJumpInsn(IFEQ, skip);
        out.visitVarInsn(ALOAD, element);
        call(out, BLAZE_ELEMENT, "getType", "()" + ref(BLAZE_ELEMENT + "$Type"));
        field(out, BLAZE_ELEMENT + "$Type", "FLOAT", ref(BLAZE_ELEMENT + "$Type"), GETSTATIC);
        out.visitJumpInsn(IF_ACMPNE, skip);
        out.visitVarInsn(ALOAD, element);
        call(out, BLAZE_ELEMENT, "getCount", "()I");
        out.visitInsn(ICONST_3);
        out.visitJumpInsn(IF_ICMPNE, skip);
    }

    private boolean patchVertexBuffers() throws IOException {
        ClassNode buffer = input(VERTEX_BUFFER).node;
        ClassNode renderer = input(LEVEL).node;
        boolean queued = sectionBuild.queuedBuffer();
        String vertexType = ref(VERTEX_BUFFER);
        MethodNode terrain = method(renderer, "renderSectionLayer",
                "(" + ref(RENDER_TYPE) + "DDDLorg/joml/Matrix4f;Lorg/joml/Matrix4f;)V", false);
        int cameraSlot = 2;
        if (terrain == null && (sectionBuild.renderedBuffer() || queued)) {
            cameraSlot = 3;
            String layerMethod = sectionBuild.section.equals(SECTION) ? "renderSectionLayer" : "renderChunkLayer";
            for (String matrix : List.of("org/joml/Matrix4f", "com/mojang/math/Matrix4f")) {
                terrain = method(renderer, layerMethod, "(" + ref(RENDER_TYPE) + ref(POSE_STACK) + "DDD" + ref(matrix) + ")V", false);
                if (terrain != null) break;
            }
        }
        MethodNode upload = method(buffer, queued ? "upload_" : "upload", "(" + ref(sectionBuild.mesh) + ")V", false);
        String drawMethod = queued ? "drawChunkLayer" : "draw";
        MethodNode draw = method(buffer, drawMethod, "()V", false);
        if (terrain == null || upload == null || draw == null) return false;
        VarInsnNode origin = resultStore(terrain, sectionBuild.section, "getOrigin", "()" + ref(BLOCK));
        VarInsnNode slice = resultStore(terrain, sectionBuild.section, "getBuffer", "(" + ref(RENDER_TYPE) + ")" + vertexType);
        if (origin == null || slice == null || terrain.instructions.indexOf(slice) >= terrain.instructions.indexOf(origin)
                || buffer.fields.stream().anyMatch(f -> f.name.equals(VERTEX_MASK))) return false;
        MethodInsnNode sectionDraw = null;
        MethodInsnNode indexedDraw = null;
        FieldInsnNode uploadedMode = null;
        for (AbstractInsnNode node : terrain.instructions) {
            if (!calls(node, VERTEX_BUFFER, drawMethod, "()V")) continue;
            if (sectionDraw != null || !(previous(node) instanceof VarInsnNode load)
                    || load.getOpcode() != ALOAD || load.var != slice.var) return false;
            sectionDraw = (MethodInsnNode) node;
        }
        for (AbstractInsnNode node : draw.instructions) {
            if (!calls(node, RENDER_SYSTEM, "drawElements", "(III)V")) continue;
            if (indexedDraw != null || !(previous(node) instanceof FieldInsnNode type)
                    || type.getOpcode() != GETFIELD || !type.owner.equals(names.type(layout.indexType))) return false;
            indexedDraw = (MethodInsnNode) node;
        }
        for (AbstractInsnNode node : upload.instructions) {
            if (!(node instanceof FieldInsnNode field) || field.getOpcode() != PUTFIELD || !field.owner.equals(buffer.name)
                    || !field.desc.equals(ref(layout.topology))
                    || !"mode".equals(names.member(buffer.name, field.name, field.desc))) continue;
            if (uploadedMode != null || !calls(previous(field), sectionBuild.state, layout.topologyAccessor(), "()" + field.desc)) {
                return false;
            }
            uploadedMode = field;
        }
        if (sectionDraw == null || indexedDraw == null || uploadedMode == null) return false;
        AbstractInsnNode indexType = previous(previous(indexedDraw));
        String indexDesc = ref(layout.indexType);
        int boundsSlot = 1;
        String boundsOwner = sectionBuild.mesh;
        if (queued) {
            if (!(indexType instanceof FieldInsnNode field) || field.getOpcode() != GETFIELD
                    || !field.owner.equals(buffer.name) || !field.desc.equals(indexDesc)
                    || !"indexType".equals(names.member(field.owner, field.name, field.desc))) return false;
            boundsSlot = queuedStateSlot(upload, uploadedMode);
            boundsOwner = sectionBuild.state;
            if (boundsSlot < 0) return false;
        } else if (!(indexType instanceof MethodInsnNode getter)
                || !getter.owner.equals(buffer.name) || !getter.desc.equals("()" + indexDesc)) return false;
        List<AbstractInsnNode> drawCheck = originalGlDrawCheck();
        if (drawCheck.isEmpty() || !addBounds(VERTEX_BUFFER)) return false;

        buffer.fields.add(new FieldNode(ACC_PUBLIC | ACC_SYNTHETIC, VERTEX_MASK, "I", null, null));
        var remember = new InsnList();
        remember.add(new VarInsnNode(ALOAD, 0));
        remember.add(new VarInsnNode(ALOAD, boundsSlot));
        remember.add(new FieldInsnNode(GETFIELD, names.type(boundsOwner), BOUNDS, "[I"));
        remember.add(new FieldInsnNode(PUTFIELD, buffer.name, BOUNDS, "[I"));
        upload.instructions.insert(uploadedMode, remember);

        // The stock shader branch drops the origin local before the actual draw.
        var mask = new InsnList();
        mask.add(new VarInsnNode(ALOAD, slice.var));
        for (int axis = 0; axis < 3; axis++) mask.add(new VarInsnNode(DLOAD, cameraSlot + 2 * axis));
        for (String axis : List.of("getX", "getY", "getZ")) {
            mask.add(new VarInsnNode(ALOAD, origin.var));
            mask.add(coordinate(axis));
        }
        mask.add(new MethodInsnNode(INVOKESTATIC, RUNTIME, "hiddenFaces", "(DDDIII)I", false));
        mask.add(new FieldInsnNode(PUTFIELD, buffer.name, VERTEX_MASK, "I"));
        terrain.instructions.insert(origin, mask);

        MethodNode helper = vertexRangeMethod(indexType, indexedDraw, drawCheck);
        buffer.methods.add(helper);
        draw.instructions.insertBefore(indexedDraw, new VarInsnNode(ALOAD, 0));
        draw.instructions.set(indexedDraw, new MethodInsnNode(INVOKESTATIC, buffer.name, DRAW_RANGE, helper.desc, false));
        return true;
    }

    private int queuedStateSlot(MethodNode upload, FieldInsnNode mode) {
        int pair = resultSlot(upload, BUILDER, "popNextBuffer", "()L" + PAIR + ";");
        if (pair < 0 || !(previous(previous(mode)) instanceof VarInsnNode state) || state.getOpcode() != ALOAD) return -1;
        for (AbstractInsnNode node = upload.instructions.getFirst(); node != mode; node = node.getNext()) {
            if (callsLibrary(node, PAIR, "getFirst", "()Ljava/lang/Object;")
                    && previous(node) instanceof VarInsnNode load && load.getOpcode() == ALOAD && load.var == pair
                    && next(node) instanceof TypeInsnNode cast && cast.getOpcode() == CHECKCAST
                    && cast.desc.equals(names.type(sectionBuild.state))
                    && next(cast) instanceof VarInsnNode store && store.getOpcode() == ASTORE && store.var == state.var) {
                return state.var;
            }
        }
        return -1;
    }

    private MethodInsnNode coordinate(String name) throws IOException {
        ClassNode vector = input("net/minecraft/core/Vec3i").node;
        MethodNode getter = method(vector, name, "()I", false);
        if (getter == null || (getter.access & ACC_PUBLIC) == 0) throw new IllegalStateException("missing section origin component");
        return new MethodInsnNode(INVOKEVIRTUAL, vector.name, getter.name, getter.desc, false);
    }

    private List<AbstractInsnNode> originalGlDrawCheck() throws IOException {
        ClassNode renderSystem = input(RENDER_SYSTEM).node;
        MethodNode draw = method(renderSystem, "drawElements", "(III)V", true);
        if (draw == null) return List.of();
        List<AbstractInsnNode> code = java.util.Arrays.stream(draw.instructions.toArray())
                .filter(node -> node.getOpcode() >= 0).toList();
        int args = code.size() - 6;
        if (args != 1 && args != 2) return List.of();
        for (int slot = 0; slot < 3; slot++) {
            if (!(code.get(args + slot) instanceof VarInsnNode load) || load.getOpcode() != ILOAD || load.var != slot) {
                return List.of();
            }
        }
        if (code.get(args + 3).getOpcode() != LCONST_0 || !calls(code.get(args + 4), GL_STATE, "_drawElements", "(IIIJ)V")
                || code.get(args + 5).getOpcode() != RETURN) return List.of();
        if (args == 1 && calls(code.get(0), RENDER_SYSTEM, "assertOnRenderThread", "()V")) {
            return code.subList(0, args);
        }
        if (args == 2 && code.get(0) instanceof InvokeDynamicInsnNode supplier
                && supplier.name.equals("get") && supplier.desc.equals("()Ljava/util/function/Supplier;")
                && LAMBDA.equals(supplier.bsm) && supplier.bsmArgs.length == 3 && supplier.bsmArgs[1] instanceof Handle check
                && check.getTag() == H_INVOKESTATIC && check.getOwner().equals(renderSystem.name)
                && check.getDesc().equals("()Z")
                && calls(code.get(1), RENDER_SYSTEM, "assertThread", "(Ljava/util/function/Supplier;)V")
                && renderSystem.methods.stream().anyMatch(m -> m.name.equals(check.getName()) && m.desc.equals(check.getDesc())
                        && (m.access & (ACC_PUBLIC | ACC_STATIC)) == (ACC_PUBLIC | ACC_STATIC))) {
            return code.subList(0, args);
        }
        return List.of();
    }

    private MethodNode vertexRangeMethod(AbstractInsnNode indexType, MethodInsnNode originalDraw,
            List<AbstractInsnNode> drawCheck) throws IOException {
        String buffer = names.type(VERTEX_BUFFER);
        var out = generated(VERTEX_BUFFER, DRAW_RANGE, "(III" + ref(VERTEX_BUFFER) + ")V");
        var original = new Label();
        var done = new Label();
        out.visitVarInsn(ALOAD, 3);
        out.visitFieldInsn(GETFIELD, buffer, VERTEX_MASK, "I");
        out.visitVarInsn(ISTORE, 4);
        out.visitVarInsn(ALOAD, 3);
        out.visitInsn(ICONST_0);
        out.visitFieldInsn(PUTFIELD, buffer, VERTEX_MASK, "I");
        out.visitVarInsn(ILOAD, 4);
        out.visitJumpInsn(IFEQ, original);
        out.visitVarInsn(ALOAD, 3);
        boolean queued = sectionBuild.queuedBuffer();
        field(out, VERTEX_BUFFER, "sequentialIndices", queued ? "Z" : ref(RENDER_SYSTEM + "$AutoStorageIndexBuffer"), GETFIELD);
        out.visitJumpInsn(queued ? IFEQ : IFNULL, original);
        out.visitVarInsn(ALOAD, 3);
        out.visitFieldInsn(GETFIELD, buffer, BOUNDS, "[I");
        out.visitVarInsn(ASTORE, 5);
        out.visitVarInsn(ALOAD, 5);
        out.visitJumpInsn(IFNULL, original);
        out.visitVarInsn(ALOAD, 5);
        out.visitInsn(ICONST_0);
        out.visitVarInsn(ILOAD, 1);
        out.visitVarInsn(ILOAD, 4);
        out.visitInsn(ICONST_0);
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "visibleRange", "([IIIIZ)J", false);
        out.visitVarInsn(LSTORE, 6);
        for (AbstractInsnNode instruction : drawCheck) out.instructions.add(instruction.clone(Map.of()));
        out.visitVarInsn(LLOAD, 6);
        out.visitInsn(L2I);
        out.visitJumpInsn(IFEQ, done);
        out.visitVarInsn(ILOAD, 0);
        out.visitVarInsn(LLOAD, 6);
        out.visitInsn(L2I);
        out.visitVarInsn(ILOAD, 2);
        out.visitVarInsn(LLOAD, 6);
        out.visitIntInsn(BIPUSH, 32);
        out.visitInsn(LUSHR);
        out.visitVarInsn(ALOAD, 3);
        out.instructions.add(indexType.clone(Map.of()));
        field(out, layout.indexType, "bytes", "I", GETFIELD);
        out.visitInsn(I2L);
        out.visitInsn(LMUL);
        out.visitMethodInsn(INVOKESTATIC, names.type(GL_STATE), "_drawElements", "(IIIJ)V", false);
        frame(out, done, INTEGER, INTEGER, INTEGER, buffer, INTEGER, "[I", LONG);
        out.visitInsn(RETURN);

        frame(out, original, INTEGER, INTEGER, INTEGER, buffer, INTEGER);
        for (int slot = 0; slot < 3; slot++) out.visitVarInsn(ILOAD, slot);
        out.instructions.add(originalDraw.clone(Map.of()));
        out.visitInsn(RETURN);
        return out;
    }

    private MethodNode bufferRangeMethod(String mask) throws IOException {
        var out = generated(LEVEL, RANGE, "(" + ref(LEVEL) + ref(BLOCK) + ref(SECTION_DRAW) + "II)J");
        var original = new Label();
        out.visitVarInsn(ALOAD, 2);
        out.visitFieldInsn(GETFIELD, names.type(SECTION_DRAW), BOUNDS, "[I");
        out.visitVarInsn(ASTORE, 5);
        out.visitVarInsn(ALOAD, 5);
        out.visitJumpInsn(IFNULL, original);
        out.visitVarInsn(ALOAD, 2);
        call(out, SECTION_DRAW, "hasCustomIndexBuffer", "()Z");
        out.visitJumpInsn(IFNE, original);
        out.visitVarInsn(ALOAD, 5);
        out.visitVarInsn(ILOAD, 3);
        out.visitVarInsn(ILOAD, 4);
        out.visitVarInsn(ALOAD, 0);
        out.visitVarInsn(ALOAD, 1);
        out.visitMethodInsn(INVOKESTATIC, names.type(LEVEL), MASK, mask, false);
        out.visitInsn(ICONST_1);
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "visibleRange", "([IIIIZ)J", false);
        out.visitInsn(LRETURN);
        frame(out, original, names.type(LEVEL), names.type(BLOCK), names.type(SECTION_DRAW), INTEGER, INTEGER, "[I");
        packOriginalRange(out, 3, 4);
        return out;
    }

    private static void packOriginalRange(MethodNode out, int first, int count) {
        out.visitVarInsn(ILOAD, first);
        out.visitInsn(I2L);
        out.visitIntInsn(BIPUSH, 32);
        out.visitInsn(LSHL);
        out.visitVarInsn(ILOAD, count);
        out.visitMethodInsn(INVOKESTATIC, "java/lang/Integer", "toUnsignedLong", "(I)J", false);
        out.visitInsn(LOR);
        out.visitInsn(LRETURN);
    }

    private MethodNode maskMethod() throws IOException {
        var out = generated(LEVEL, MASK, "(" + ref(LEVEL) + ref(BLOCK) + ")I");
        var absent = new Label();
        out.visitVarInsn(ALOAD, 0);
        field(out, LEVEL, "levelRenderState", ref(LEVEL_STATE), GETFIELD);
        field(out, LEVEL_STATE, "cameraRenderState", ref(CAMERA), GETFIELD);
        out.visitVarInsn(ASTORE, 2);
        out.visitVarInsn(ALOAD, 2);
        out.visitJumpInsn(IFNULL, absent);
        out.visitVarInsn(ALOAD, 2);
        field(out, CAMERA, "pos", ref(VEC), GETFIELD);
        out.visitVarInsn(ASTORE, 3);
        out.visitVarInsn(ALOAD, 3);
        out.visitJumpInsn(IFNULL, absent);
        for (String axis : List.of("x", "y", "z")) {
            out.visitVarInsn(ALOAD, 3);
            field(out, VEC, axis, "D", GETFIELD);
        }
        // The section origin inherits the component getters from Vec3i.
        for (String coordinate : List.of("getX", "getY", "getZ")) {
            out.visitVarInsn(ALOAD, 1);
            out.instructions.add(coordinate(coordinate));
        }
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "hiddenFaces", "(DDDIII)I", false);
        out.visitInsn(IRETURN);
        frame(out, absent, names.type(LEVEL), names.type(BLOCK), names.type(CAMERA));
        out.visitInsn(ICONST_0);
        out.visitInsn(IRETURN);
        return out;
    }

    private MethodNode appendMethod(String mask) throws IOException {
        var out = generated(LEVEL, APPEND, "(Ljava/util/List;IIIII" + ref(LEVEL) + ref(BLOCK) + ref(SECTION_DRAW) + ")V");
        var original = new Label();
        out.visitVarInsn(ALOAD, 8);
        out.visitFieldInsn(GETFIELD, names.type(SECTION_DRAW), BOUNDS, "[I");
        out.visitVarInsn(ASTORE, 9);
        out.visitVarInsn(ALOAD, 9);
        out.visitJumpInsn(IFNULL, original);
        out.visitVarInsn(ALOAD, 8);
        call(out, SECTION_DRAW, "hasCustomIndexBuffer", "()Z");
        out.visitJumpInsn(IFNE, original);
        out.visitVarInsn(ALOAD, 0);
        for (int arg = 1; arg <= 5; arg++) out.visitVarInsn(ILOAD, arg);
        out.visitVarInsn(ALOAD, 9);
        out.visitVarInsn(ALOAD, 6);
        out.visitVarInsn(ALOAD, 7);
        out.visitMethodInsn(INVOKESTATIC, names.type(LEVEL), MASK, mask, false);
        out.visitVarInsn(ALOAD, 6);
        field(out, LEVEL, "usingMultiDrawIndirectForTerrain", "Z", GETFIELD);
        out.visitInvokeDynamicInsn("create", "()" + FACTORY, LAMBDA, Type.getMethodType("(IIIII)Ljava/lang/Object;"),
                new Handle(H_NEWINVOKESPECIAL, names.type(DRAW), "<init>", INDEXED_CTOR, false),
                Type.getMethodType("(IIIII)" + ref(DRAW)));
        out.visitMethodInsn(INVOKESTATIC, RUNTIME, "append", "(Ljava/util/List;IIIII[IIZ" + FACTORY + ")V", false);
        out.visitInsn(RETURN);

        frame(out, original, "java/util/List", INTEGER, INTEGER, INTEGER, INTEGER, INTEGER, names.type(LEVEL),
                names.type(BLOCK), names.type(SECTION_DRAW), "[I");
        out.visitVarInsn(ALOAD, 0);
        out.visitTypeInsn(NEW, names.type(DRAW));
        out.visitInsn(DUP);
        for (int arg = 1; arg <= 5; arg++) out.visitVarInsn(ILOAD, arg);
        out.visitMethodInsn(INVOKESPECIAL, names.type(DRAW), "<init>", INDEXED_CTOR, false);
        out.visitMethodInsn(INVOKEINTERFACE, "java/util/List", "add", "(Ljava/lang/Object;)Z", true);
        out.visitInsn(POP);
        out.visitInsn(RETURN);
        return out;
    }

    private MethodNode generated(String owner, String name, String descriptor) throws IOException {
        if (input(owner).node.methods.stream().anyMatch(method -> method.name.equals(name))) {
            throw new IllegalStateException("terrain method collision: " + name);
        }
        return new MethodNode(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC, name, descriptor, null, null);
    }

    private static void frame(MethodNode out, Label label, Object... locals) {
        out.visitLabel(label);
        out.visitFrame(F_NEW, locals.length, locals, 0, null);
    }

    private Input input(String name) throws IOException {
        String owner = names.type(name);
        Input result = inputs.get(owner);
        if (result != null) return result;
        AtlasPatch.Replacement earlier = patches.get(owner);
        byte[] original = earlier == null ? classes.read(owner) : earlier.original();
        if (original == null) throw new IllegalStateException("missing terrain class: " + name);
        var reader = new ClassReader(earlier == null ? original : earlier.patched());
        var node = new ClassNode();
        reader.accept(node, ClassReader.EXPAND_FRAMES);
        if (!node.name.equals(owner)) throw new IllegalStateException("unexpected terrain owner: " + name);
        result = new Input(original, reader, node);
        inputs.put(owner, result);
        return result;
    }

    private String ref(String name) {
        return "L" + names.type(name) + ";";
    }

    private MethodNode method(ClassNode owner, String name, String desc, boolean isStatic) {
        return owner.methods.stream().filter(m -> desc.equals(m.desc)
                && ((m.access & ACC_STATIC) != 0) == isStatic && name.equals(names.member(owner.name, m.name, desc)))
                .findFirst().orElse(null);
    }

    private void call(MethodNode out, String owner, String symbol, String desc) throws IOException {
        ClassNode type = input(owner).node;
        MethodNode member = method(type, symbol, desc, false);
        if (member == null || (member.access & ACC_PUBLIC) == 0) {
            throw new IllegalStateException("missing terrain method: " + owner + "." + symbol);
        }
        boolean itf = (type.access & ACC_INTERFACE) != 0;
        out.visitMethodInsn(itf ? INVOKEINTERFACE : INVOKEVIRTUAL, type.name, member.name, desc, itf);
    }

    private void field(MethodNode out, String owner, String symbol, String desc, int opcode) throws IOException {
        ClassNode type = input(owner).node;
        FieldNode member = type.fields.stream().filter(f -> desc.equals(f.desc)
                && ((f.access & ACC_STATIC) != 0) == (opcode == GETSTATIC)
                && symbol.equals(names.member(type.name, f.name, desc))).findFirst().orElse(null);
        if (member == null || ((member.access & ACC_PUBLIC) == 0
                && !owner.equals(LEVEL) && !owner.equals(VERTEX_BUFFER) && !owner.equals(BUILDER))) {
            throw new IllegalStateException("missing terrain field: " + owner + "." + symbol);
        }
        out.visitFieldInsn(opcode, type.name, member.name, desc);
    }

    private int resultSlot(MethodNode method, String owner, String name, String desc) {
        VarInsnNode store = resultStore(method, owner, name, desc);
        return store == null ? -1 : store.var;
    }

    private VarInsnNode resultStore(MethodNode method, String owner, String name, String desc) {
        VarInsnNode found = null;
        for (AbstractInsnNode instruction : method.instructions) {
            if (!calls(instruction, owner, name, desc)) continue;
            if (!(next(instruction) instanceof VarInsnNode store) || store.getOpcode() != ASTORE || found != null) return null;
            found = store;
        }
        return found;
    }

    private boolean calls(AbstractInsnNode node, String owner, String name, String desc) {
        return node instanceof MethodInsnNode call && call.owner.equals(names.type(owner)) && call.desc.equals(desc)
                && ("<init>".equals(name) ? name.equals(call.name) : name.equals(names.member(call.owner, call.name, desc)));
    }

    private static boolean mapPut(AbstractInsnNode node) {
        return node instanceof MethodInsnNode call && call.getOpcode() == INVOKEINTERFACE && call.owner.equals("java/util/Map")
                && call.name.equals("put") && call.desc.equals("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;");
    }

    private static boolean callsLibrary(AbstractInsnNode node, String owner, String name, String desc) {
        return node instanceof MethodInsnNode call && call.owner.equals(owner) && call.name.equals(name) && call.desc.equals(desc);
    }

    private static AbstractInsnNode next(AbstractInsnNode node) {
        if (node == null) return null;
        do node = node.getNext(); while (node != null && node.getOpcode() < 0);
        return node;
    }

    private static AbstractInsnNode previous(AbstractInsnNode node) {
        if (node == null) return null;
        do node = node.getPrevious(); while (node != null && node.getOpcode() < 0);
        return node;
    }
}

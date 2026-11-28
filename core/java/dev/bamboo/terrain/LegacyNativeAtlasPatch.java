package dev.bamboo.terrain;

import static dev.bamboo.terrain.CubeCornerHooks.code;
import static dev.bamboo.terrain.CubeCornerHooks.load;
import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/** Connects the original NativeImage animation clock and section meshes to the shared atlas policy. */
final class LegacyNativeAtlasPatch {
    private static final String RENDERER = "net/minecraft/client/renderer/";
    private static final String TEXTURE = RENDERER + "texture/";
    private static final String CHUNK = RENDERER + "chunk/";
    private static final String DISPATCHER = CHUNK + "ChunkRenderDispatcher$";
    private static final String ATLAS = TEXTURE + "TextureAtlas";
    private static final String SPRITE = TEXTURE + "TextureAtlasSprite";
    private static final String IMAGE = "com/mojang/blaze3d/platform/NativeImage";
    private static final String VBO = "com/mojang/blaze3d/vertex/VertexBuffer";
    private static final String BUILDER = ChunkLayerFinish.BUILDER;
    private static final String PAIR = "com/mojang/datafixers/util/Pair";
    private static final String GL = "com/mojang/blaze3d/platform/GlStateManager";
    private static final String SYSTEM = "com/mojang/blaze3d/systems/RenderSystem";
    private static final String LIST = "Ljava/util/List;";
    private static final String STATE = "bamboo$nativeAtlasSprite";
    private static final String USAGE = "bamboo$nativeAtlasUsage";
    private static final String RUNTIME = "dev/bamboo/legacy/LegacyAtlas";
    private static final String NATIVE_TEXTURE = "L" + RUNTIME + "$NativeTexture;";
    private static final String NATIVE_SPRITE = "L" + RUNTIME + "$NativeSprite;";
    private static final String INTERPOLATION = "L" + RUNTIME + "$NativeInterpolation;";
    private static final String SPRITE_TYPE = "L" + RUNTIME + "$Sprite;";
    private static final String SPRITE_STATE = "L" + RUNTIME + "$SpriteState;";
    private static final String MESH = "L" + RUNTIME + "$Mesh;";
    private static final String MESH_USAGE = "L" + RUNTIME + "$Usage;";
    private static final String PIXELS = "bambooInterpolateNative";
    private static final String PIXEL_ARGS = "(DII)V";

    private final AtlasMappings names;
    private final ArrayTerrainFacingPatch.Classes classes;
    private final Map<String, ClassReader> readers = new HashMap<>();
    private final Map<String, ClassNode> changed = new LinkedHashMap<>();

    private LegacyNativeAtlasPatch(AtlasMappings names, ArrayTerrainFacingPatch.Classes classes) {
        this.names = names;
        this.classes = classes;
    }

    static Map<String, byte[]> prepare(AtlasMappings names, ArrayTerrainFacingPatch.Classes classes) throws IOException {
        LegacyNativeAtlasPatch patch = new LegacyNativeAtlasPatch(names, classes);
        if (!patch.animation() || !patch.vertices() || !patch.meshes()) return Collections.emptyMap();
        Map<String, byte[]> output = new LinkedHashMap<>();
        patch.changed.forEach((name, node) -> {
            ClassWriter writer = new ClassWriter(patch.readers.get(name), ClassWriter.COMPUTE_MAXS);
            node.accept(writer);
            output.put(name, writer.toByteArray());
        });
        return output;
    }

    private boolean animation() throws IOException {
        ClassNode atlas = read(ATLAS);
        ClassNode sprite = read(SPRITE);
        ClassNode manager = read(TEXTURE + "TextureManager");
        ClassNode interpolator = read(SPRITE + "$InterpolationData");
        if (atlas == null || sprite == null || manager == null
                || atlas.interfaces.contains(Type.getType(NATIVE_TEXTURE).getInternalName())) return false;
        FieldNode blocks = field(atlas, "LOCATION_BLOCKS", true);
        FieldNode animated = field(atlas, "animatedTextures", false);
        MethodNode cycle = method(atlas, "cycleAnimationFrames", "()V");
        MethodNode clear = method(atlas, "clearTextureData", "()V");
        MethodNode reload = find(atlas, "reload", m -> clear != null && calls(m, atlas, clear));
        MethodNode advance = method(sprite, "cycleFrames", "()V");
        MethodNode upload = method(sprite, "upload", "(I)V");
        MethodNode uploadImage = method(sprite, "upload", "(II[" + ref(IMAGE) + ")V");
        FieldNode frame = field(sprite, "frame", false);
        FieldNode subframe = field(sprite, "subFrame", false);
        if (blocks == null || animated == null || !LIST.equals(animated.desc) || cycle == null || reload == null
                || advance == null || upload == null || uploadImage == null || !calls(cycle, sprite, advance)
                || !calls(upload, sprite, uploadImage) || !updatesClock(advance, sprite, frame)
                || !updatesClock(advance, sprite, subframe)) return false;
        MethodNode spriteLookup = method(atlas, "getSprite", "(" + blocks.desc + ")" + ref(SPRITE));
        MethodInsnNode uploadSite = uniqueCall(advance, sprite, upload);
        FieldNode outer = interpolator == null ? null : field(interpolator, "this$0", false);
        if (spriteLookup == null || uploadSite == null || (interpolator != null
                && (outer == null || !ref(SPRITE).equals(outer.desc)))
                || !retainReceiver(atlas, reload) || !retainReceiver(atlas, cycle)) return false;
        ClassNode texture = read(TEXTURE + "AbstractTexture");
        ClassNode binder = read(SYSTEM);
        MethodNode bind = method(binder, "bindTexture", "(I)V");
        if (bind == null) {
            binder = read(GL);
            bind = method(binder, "bindTexture", "(I)V");
        }
        MethodNode textureId = method(texture, "getId", "()I");
        if (textureId == null || bind == null || (bind.access & ACC_STATIC) == 0 || texture == null
                || !texture.name.equals(atlas.superName)) return false;
        if (!selectAtlas(manager, atlas, blocks) || !interpolate(sprite, interpolator, outer, uploadImage)) return false;

        addBridge(atlas, NATIVE_TEXTURE);
        addBridge(sprite, NATIVE_SPRITE);
        addProperty(sprite, STATE, SPRITE_STATE, "bambooSpriteState");
        getter(atlas, "bambooAnimatedSprites", LIST, animated.name);
        bridge(atlas, "bambooTexture", "()I").instructions.add(insns(loadThis(),
                invoke(atlas, textureId), new InsnNode(IRETURN)));
        bridge(atlas, "bambooBoundTexture", "()I").instructions.add(insns(new LdcInsnNode(0x8069),
                new MethodInsnNode(INVOKESTATIC, "org/lwjgl/opengl/GL11", "glGetInteger", "(I)I", false),
                new InsnNode(IRETURN)));
        bridge(atlas, "bambooBindTexture", "(I)V").instructions.add(insns(new VarInsnNode(ILOAD, 1),
                new MethodInsnNode(INVOKESTATIC, binder.name, bind.name, bind.desc, false), new InsnNode(RETURN)));

        MethodNode replay = bridge(sprite, "bambooUploadNativeFrame", "(I)V");
        replay.instructions.add(insns(loadThis(), new VarInsnNode(ILOAD, 1),
                uploadSite.clone(Collections.emptyMap()), new InsnNode(RETURN)));
        advance.instructions.set(uploadSite, runtime("uploadNativeFrame", "(" + NATIVE_SPRITE + "I)V"));
        entry(clear, loadThis(), runtime("invalidateNative", "(" + NATIVE_TEXTURE + ")V"));
        beforeReturn(reload, RETURN, () -> insns(loadThis(), runtime("prepareNative", "(" + NATIVE_TEXTURE + ")V")));
        entry(cycle, loadThis(), new InsnNode(ICONST_1), runtime("beginNativeTick", "(" + NATIVE_TEXTURE + "Z)V"));
        beforeReturn(cycle, RETURN, () -> insns(loadThis(), runtime("endNativeTick", "(" + NATIVE_TEXTURE + ")V")));
        beforeReturn(spriteLookup, ARETURN, () -> insns(new InsnNode(DUP), useSprite()));
        for (String uv : new String[] {"getU0", "getU1", "getV0", "getV1", "getU", "getV",
                "getUOffset", "getVOffset", "wrap"}) {
            for (MethodNode method : sprite.methods) {
                if ((method.access & ACC_STATIC) == 0 && uv.equals(names.member(sprite.name, method.name, method.desc))) {
                    entry(method, loadThis(), useSprite());
                }
            }
        }
        change(atlas, manager, sprite);
        return true;
    }

    private boolean selectAtlas(ClassNode manager, ClassNode atlas, FieldNode blocks) {
        List<MethodNode> options = new ArrayList<>();
        for (MethodNode candidate : manager.methods) {
            Type[] args = Type.getArgumentTypes(candidate.desc);
            if ((candidate.access & ACC_STATIC) == 0 && args.length == 2
                    && blocks.desc.equals(args[0].getDescriptor()) && args[1].getSort() == Type.OBJECT
                    && "register".equals(names.member(manager.name, candidate.name, candidate.desc))) {
                options.add(candidate);
            }
        }
        boolean selected = false;
        for (MethodNode option : options) {
            List<AbstractInsnNode> code = code(option);
            for (int i = 2; i < code.size(); i++) {
                AbstractInsnNode instruction = code.get(i);
                if (!ChunkLayerFinish.calls(instruction, "java/util/Map", "put", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;")
                        || !load(code.get(i - 2), 1, ALOAD) || !load(code.get(i - 1), 2, ALOAD)) continue;
                option.instructions.insertBefore(instruction, insns(new InsnNode(DUP2),
                        new FieldInsnNode(GETSTATIC, atlas.name, blocks.name, blocks.desc),
                        runtime("selectNative", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)V")));
                selected = true;
            }
        }
        return selected;
    }

    private boolean interpolate(ClassNode sprite, ClassNode interpolator, FieldNode outer, MethodNode upload) {
        // In 1.13–1.14.4 the sprite writes interpolation pixels directly.
        // In 1.15–1.16.5 the same phase inputs feed a nested interpolation writer.
        ClassNode owner = interpolator == null ? sprite : interpolator;
        MethodNode source = method(owner, "uploadInterpolatedFrame", "()V");
        if (source == null || (source.access & ACC_STATIC) != 0 || !source.tryCatchBlocks.isEmpty()) return false;
        // A nested interpolation writer accesses the same native upload through a synthetic bridge.
        if (interpolator == null ? !calls(source, sprite, upload) : sprite.methods.stream().noneMatch(method ->
                (method.access & (ACC_STATIC | ACC_SYNTHETIC)) == (ACC_STATIC | ACC_SYNTHETIC)
                        && calls(source, sprite, method) && calls(method, sprite, upload))) return false;
        List<AbstractInsnNode> code = code(source);
        if (code.isEmpty()) return false;
        AbstractInsnNode ret = code.get(code.size() - 1);
        if (ret.getOpcode() != RETURN) return false;
        // Both writers use the same validated blend weight and source frame indices.
        // The pixel block starts after the three checks that can skip this upload.
        int start = -1;
        int rejected = 0;
        for (int i = 0; i < code.size() - 1; i++) {
            AbstractInsnNode insn = code.get(i);
            if (!(insn instanceof JumpInsnNode) || ChunkLayerFinish.next(((JumpInsnNode) insn).label) != ret) continue;
            int opcode = insn.getOpcode();
            if (opcode != IF_ICMPEQ && opcode != IFLT && opcode != IF_ICMPGE) return false;
            rejected++;
            if (opcode == IF_ICMPGE && rejected == 3) start = i + 1;
        }
        if (start < 0 || rejected != 3 || start == code.size() - 1) return false;
        List<AbstractInsnNode> prefix = code.subList(0, start);
        if (prefix.stream().noneMatch(op -> load(op, 1, DSTORE))
                || prefix.stream().noneMatch(op -> load(op, 3, ISTORE))
                || prefix.stream().noneMatch(op -> load(op, 4, ISTORE))
                || prefix.stream().noneMatch(op -> load(op, 5, ISTORE))) return false;
        AbstractInsnNode first = code.get(start);
        LabelNode exit = ((JumpInsnNode) code.get(start - 1)).label;
        Map<LabelNode, LabelNode> labels = new HashMap<>();
        for (AbstractInsnNode op = first; op != null; op = op.getNext()) {
            if (op instanceof LabelNode) labels.put((LabelNode) op, new LabelNode());
        }
        if (prefix.stream().anyMatch(op -> op instanceof JumpInsnNode
                && ((JumpInsnNode) op).label != exit && labels.containsKey(((JumpInsnNode) op).label))) return false;
        // Move the original encoding and NativeImage calls to a bridge with explicit phase inputs.
        MethodNode pixels = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, PIXELS, PIXEL_ARGS, null, null);
        // Lay out the explicit arguments like the original locals to preserve its stack frames.
        pixels.instructions.add(insns(new VarInsnNode(ILOAD, 4), new VarInsnNode(ISTORE, 5),
                new InsnNode(ICONST_0), new VarInsnNode(ISTORE, 4)));
        for (AbstractInsnNode op = first; op != null; op = op.getNext()) {
            if (op instanceof LineNumberNode) continue;
            if (op instanceof JumpInsnNode && !labels.containsKey(((JumpInsnNode) op).label)
                    || op instanceof VarInsnNode && ((VarInsnNode) op).var == 4
                    || op instanceof IincInsnNode && ((IincInsnNode) op).var == 4) return false;
            if (op instanceof TableSwitchInsnNode || op instanceof LookupSwitchInsnNode) return false;
            pixels.instructions.add(op.clone(labels));
        }
        InsnList submit = insns(loadThis());
        if (outer != null) submit.add(new FieldInsnNode(GETFIELD, owner.name, outer.name, outer.desc));
        submit.add(insns(loadThis(), new VarInsnNode(DLOAD, 1), new VarInsnNode(ILOAD, 3), new VarInsnNode(ILOAD, 5),
                runtime("interpolateNative", "(" + SPRITE_TYPE + INTERPOLATION + "DII)V")));
        source.instructions.insertBefore(first, submit);
        for (AbstractInsnNode op = first; op != exit;) {
            AbstractInsnNode next = op.getNext();
            source.instructions.remove(op);
            op = next;
        }
        source.localVariables = null;
        addBridge(owner, INTERPOLATION);
        owner.methods.add(pixels);
        change(owner);
        return true;
    }

    private boolean vertices() throws IOException {
        ClassNode quad = read(RENDERER + "block/model/BakedQuad");
        MethodNode vertices = method(quad, "getVertices", "()[I");
        FieldNode sprite = field(quad, "sprite", false);
        if (vertices == null || sprite == null || !ref(SPRITE).equals(sprite.desc)) return false;
        entry(vertices, loadThis(), new FieldInsnNode(GETFIELD, quad.name, sprite.name, sprite.desc), useSprite());
        change(quad);
        return true;
    }

    private boolean meshes() throws IOException {
        // In 1.13–1.14.4 standalone chunks submit raw buffers through a VBO list.
        // In 1.15–1.16.5 dispatcher-owned chunks submit queued draw states.
        ClassNode chunk = read(DISPATCHER + "RenderChunk");
        boolean attached = chunk != null;
        String compiledName = attached ? DISPATCHER + "CompiledChunk" : CHUNK + "CompiledChunk";
        if (!attached) chunk = read(CHUNK + "RenderChunk");
        ClassNode compiled = read(compiledName);
        ClassNode compiler = attached ? read(DISPATCHER + "RenderChunk$RebuildTask") : chunk;
        ClassNode renderer = read(attached ? RENDERER + "LevelRenderer" : RENDERER + "VboRenderList");
        ClassNode vertexBuffer = read(VBO);
        if (chunk == null || compiled == null || compiler == null || renderer == null || vertexBuffer == null) return false;
        String vbo = ref(VBO);
        String layer = ref(attached ? RENDERER + "RenderType" : "net/minecraft/world/level/BlockLayer");
        MethodNode buffer = method(chunk, "getBuffer", "(" + (attached ? layer : "I") + ")" + vbo);
        String drawName = attached ? "renderChunkLayer" : "render";
        MethodNode draw = find(renderer, drawName, m -> buffer != null && hasCall(m, buffer, names.type(attached
                ? DISPATCHER + "RenderChunk" : CHUNK + "RenderChunk")));
        MethodNode compile;
        MethodInsnNode newMesh = null;
        int returnOpcode;
        if (attached) {
            compile = method(compiler, "compile", "(FFF" + ref(compiledName)
                    + ref(RENDERER + "ChunkBufferBuilderPack") + ")Ljava/util/Set;");
            returnOpcode = ARETURN;
        } else {
            String taskName = CHUNK + "ChunkCompileTask";
            ClassNode task = read(taskName);
            MethodNode set = method(task, "setCompiledChunk", "(" + ref(compiledName) + ")V");
            compile = method(compiler, "compile", "(FFF" + ref(taskName) + ")V");
            if (set == null || compile == null) return false;
            newMesh = uniqueCall(compile, task, set);
            if (newMesh == null) return false;
            returnOpcode = RETURN;
        }
        if (compile == null || draw == null || (compile.access & ACC_STATIC) != 0) return false;
        MethodInsnNode drawSite = uniqueCall(draw, chunk, buffer);
        AbstractInsnNode meshLocal = ChunkLayerFinish.next(drawSite);
        if (!(meshLocal instanceof VarInsnNode) || meshLocal.getOpcode() != ASTORE) return false;
        if (attached ? !queuedUpload(vertexBuffer, compiled) : !rawUpload(vertexBuffer, chunk, buffer, layer, compiledName)) {
            return false;
        }

        addBridge(compiled, MESH);
        addProperty(compiled, USAGE, MESH_USAGE, "bambooAtlasUsage");
        addBridge(vertexBuffer, MESH);
        addProperty(vertexBuffer, USAGE, MESH_USAGE, "bambooAtlasUsage");
        LabelNode start = new LabelNode(), end = new LabelNode();
        MethodInsnNode begin = runtime("beginMesh", "(" + MESH + ")V");
        if (newMesh == null) {
            entry(compile, new VarInsnNode(ALOAD, 4), begin, start);
        } else {
            // A cancelled standalone task can return before assigning a fresh compiled chunk.
            int saved = compile.maxLocals++;
            compile.instructions.insertBefore(newMesh, insns(new InsnNode(DUP), new VarInsnNode(ASTORE, saved)));
            compile.instructions.insert(newMesh, insns(new VarInsnNode(ALOAD, saved), begin, start));
        }
        beforeReturn(compile, returnOpcode, () -> insns(runtime("finishMesh", "()V")));
        compile.instructions.add(insns(end, new FrameNode(F_NEW, 0, null, 1, new Object[] {"java/lang/Throwable"}),
                runtime("abortMesh", "()V"), new InsnNode(ATHROW)));
        compile.tryCatchBlocks.add(new TryCatchBlockNode(start, end, end, null));
        draw.instructions.insert(meshLocal, insns(new VarInsnNode(ALOAD, ((VarInsnNode) meshLocal).var),
                runtime("drawMesh", "(" + MESH + ")V")));
        if (!attached && !unknownDisplayLists()) return false;
        change(compiled, compiler, renderer, vertexBuffer);
        return true;
    }

    private boolean rawUpload(ClassNode vbo, ClassNode chunk, MethodNode buffer, String layer, String compiledName)
            throws IOException {
        ClassNode dispatcher = read(CHUNK + "ChunkRenderDispatcher");
        String refVbo = ref(VBO);
        String refBuilder = ref(BUILDER);
        MethodNode transfer = method(dispatcher, "uploadChunkLayer", "(" + refBuilder + refVbo + ")V");
        MethodNode scheduled = method(dispatcher, "uploadChunkLayer", "(" + layer + refBuilder + "L" + chunk.name
                + ";" + ref(compiledName) + "D)Lcom/google/common/util/concurrent/ListenableFuture;");
        MethodNode upload = method(vbo, "upload", "(Ljava/nio/ByteBuffer;)V");
        if (dispatcher == null || transfer == null || scheduled == null || upload == null) return false;
        MethodInsnNode site = uniqueCall(scheduled, dispatcher, transfer);
        if (site == null) return false;
        List<AbstractInsnNode> instructions = code(scheduled);
        int at = instructions.indexOf(site);
        if (at < 2 || !ChunkLayerFinish.calls(instructions.get(at - 1), chunk.name, buffer.name, buffer.desc)) {
            return false;
        }
        int saved = scheduled.maxLocals++;
        scheduled.instructions.insertBefore(site, insns(new InsnNode(DUP), new VarInsnNode(ASTORE, saved)));
        scheduled.instructions.insert(site, insns(new VarInsnNode(ALOAD, saved), new VarInsnNode(ALOAD, 4),
                runtime("copyUsage", "(" + MESH + MESH + ")V")));
        entry(upload, loadThis(), new InsnNode(ACONST_NULL), new FieldInsnNode(PUTFIELD, vbo.name, USAGE, MESH_USAGE));
        change(dispatcher);
        return true;
    }

    private boolean queuedUpload(ClassNode vbo, ClassNode compiled) throws IOException {
        ClassNode builder = read(BUILDER);
        ClassNode state = read(BUILDER + "$DrawState");
        MethodNode end = method(builder, "end", "()V");
        MethodNode pop = method(builder, "popNextBuffer", "()L" + PAIR + ";");
        MethodNode upload = method(vbo, "upload_", "(" + ref(BUILDER) + ")V");
        if (builder == null || state == null || end == null || pop == null || upload == null) return false;
        List<AbstractInsnNode> writes = code(end);
        MethodNode create = null;
        for (int i = 1; i < writes.size(); i++) {
            if (!(writes.get(i - 1) instanceof MethodInsnNode)
                    || !ChunkLayerFinish.calls(writes.get(i), "java/util/List", "add", "(Ljava/lang/Object;)Z")) continue;
            MethodInsnNode ctor = (MethodInsnNode) writes.get(i - 1);
            if (create != null || !ctor.owner.equals(state.name) || !"<init>".equals(ctor.name)) return false;
            create = method(state, "<init>", ctor.desc);
        }
        if (create == null || !retainReceiver(state, create)) return false;
        MethodInsnNode next = uniqueCall(upload, builder, pop);
        AbstractInsnNode pair = ChunkLayerFinish.next(next);
        if (!(pair instanceof VarInsnNode) || pair.getOpcode() != ASTORE) return false;
        int pairSlot = ((VarInsnNode) pair).var;
        List<AbstractInsnNode> consume = code(upload);
        int reads = 0;
        for (int i = 1; i + 2 < consume.size(); i++) {
            if (!ChunkLayerFinish.calls(consume.get(i), PAIR, "getSecond", "()Ljava/lang/Object;")) continue;
            if (!load(consume.get(i - 1), pairSlot, ALOAD) || !(consume.get(i + 1) instanceof TypeInsnNode)
                    || consume.get(i + 1).getOpcode() != CHECKCAST
                    || !((TypeInsnNode) consume.get(i + 1)).desc.equals("java/nio/ByteBuffer")
                    || consume.get(i + 2).getOpcode() != ASTORE) return false;
            upload.instructions.insert(consume.get(i + 2), insns(loadThis(), new VarInsnNode(ALOAD, pairSlot),
                    new MethodInsnNode(INVOKEVIRTUAL, PAIR, "getFirst", "()Ljava/lang/Object;", false),
                    new TypeInsnNode(CHECKCAST, state.name), runtime("copyUsage", "(" + MESH + MESH + ")V")));
            reads++;
        }
        if (reads != 1) return false;
        // Publish after reading the matching draw-state/byte-buffer pair on the GL thread.
        addBridge(state, MESH);
        addProperty(state, USAGE, MESH_USAGE, "bambooAtlasUsage");
        beforeReturn(create, RETURN, () -> insns(loadThis(), runtime("captureMesh", "(" + MESH + ")V")));
        preserveResortedSprites(builder, compiled, end);
        change(state);
        return true;
    }

    private void preserveResortedSprites(ClassNode builder, ClassNode compiled, MethodNode end) throws IOException {
        ClassNode resort = read(DISPATCHER + "RenderChunk$ResortTransparencyTask");
        if (resort == null) return;
        FieldNode source = field(resort, "compiledChunk", false);
        MethodNode task = method(resort, "doTask", "(" + ref(RENDERER + "ChunkBufferBuilderPack")
                + ")Ljava/util/concurrent/CompletableFuture;");
        String state = ref(BUILDER + "$State");
        MethodNode restore = method(builder, "restoreState", "(" + state + ")V");
        if (source == null || !("L" + compiled.name + ";").equals(source.desc)
                || (source.access & ACC_FINAL) == 0 || task == null || restore == null) return;
        MethodInsnNode restoreSite = uniqueCall(task, builder, restore);
        MethodInsnNode endSite = uniqueCall(task, builder, end);
        if (restoreSite == null || endSite == null) return;
        List<AbstractInsnNode> code = code(task);
        int loadState = code.indexOf(restoreSite) - 1;
        int close = code.indexOf(endSite) - 1;
        if (loadState < 1 || close <= loadState || !isLocal(code.get(loadState), ALOAD)
                || !isLocal(code.get(loadState - 1), ALOAD) || !load(code.get(close),
                        ((VarInsnNode) code.get(loadState - 1)).var, ALOAD)) return;
        int savedState = ((VarInsnNode) code.get(loadState)).var;
        String stateLookup = "(" + source.desc + ")" + state;
        boolean found = false;
        for (int i = 3; i < loadState; i++) {
            if (!load(code.get(i), savedState, ASTORE)) continue;
            if (found || !load(code.get(i - 3), 0, ALOAD) || !readsField(code.get(i - 2), resort, source)
                    || !(code.get(i - 1) instanceof MethodInsnNode)) return;
            MethodInsnNode getState = (MethodInsnNode) code.get(i - 1);
            if (getState.getOpcode() != INVOKESTATIC || !compiled.name.equals(getState.owner)
                    || !stateLookup.equals(getState.desc)) return;
            found = true;
        }
        if (!found) return;
        // Only a reorder of this compiled mesh's existing bytes inherits its sprite usage.
        MethodNode finish = new MethodNode(ACC_PRIVATE | ACC_SYNTHETIC, "bamboo$finishAtlasResort",
                "(L" + builder.name + ";)V", null, null);
        LabelNode start = new LabelNode(), exit = new LabelNode(), failed = new LabelNode();
        finish.instructions.add(insns(loadThis(), new FieldInsnNode(GETFIELD, resort.name, source.name, source.desc),
                runtime("beginMeshResort", "(" + MESH + ")V"), start, new VarInsnNode(ALOAD, 1), invoke(builder, end),
                exit, runtime("abortMesh", "()V"), new InsnNode(RETURN), failed,
                new FrameNode(F_NEW, 0, null, 1, new Object[] {"java/lang/Throwable"}),
                runtime("abortMesh", "()V"), new InsnNode(ATHROW)));
        finish.tryCatchBlocks.add(new TryCatchBlockNode(start, exit, failed, null));
        resort.methods.add(finish);
        task.instructions.insertBefore(endSite, insns(loadThis(), new InsnNode(SWAP)));
        task.instructions.set(endSite, new MethodInsnNode(INVOKESPECIAL, resort.name, finish.name, finish.desc, false));
        change(resort);
    }

    private boolean unknownDisplayLists() throws IOException {
        ClassNode lists = read(RENDERER + "RenderList");
        if (lists == null) return true;
        MethodNode draw = method(lists, "render", "(" + ref("net/minecraft/world/level/BlockLayer") + ")V");
        if (draw == null) return false;
        entry(draw, runtime("useUnknownMesh", "()V"));
        change(lists);
        return true;
    }

    private static void addProperty(ClassNode owner, String field, String type, String bridge) {
        owner.fields.add(new FieldNode(ACC_PRIVATE | ACC_SYNTHETIC, field, type, null, null));
        getter(owner, bridge, type, field);
        bridge(owner, bridge, "(" + type + ")V").instructions.add(insns(loadThis(), new VarInsnNode(ALOAD, 1),
                new FieldInsnNode(PUTFIELD, owner.name, field, type), new InsnNode(RETURN)));
    }

    private static void getter(ClassNode owner, String name, String type, String field) {
        bridge(owner, name, "()" + type).instructions.add(insns(loadThis(),
                new FieldInsnNode(GETFIELD, owner.name, field, type), new InsnNode(ARETURN)));
    }

    private static void addBridge(ClassNode owner, String desc) {
        owner.interfaces.add(Type.getType(desc).getInternalName());
    }

    private static MethodNode bridge(ClassNode owner, String name, String desc) {
        MethodNode method = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, name, desc, null, null);
        owner.methods.add(method);
        return method;
    }

    private static void entry(MethodNode method, AbstractInsnNode... code) {
        method.instructions.insert(insns(code));
    }

    private static void beforeReturn(MethodNode method, int opcode, java.util.function.Supplier<InsnList> code) {
        for (AbstractInsnNode op : method.instructions.toArray()) {
            if (op.getOpcode() == opcode) method.instructions.insertBefore(op, code.get());
        }
    }

    private static boolean retainReceiver(ClassNode owner, MethodNode method) {
        for (AbstractInsnNode op : method.instructions) {
            if (op instanceof VarInsnNode && op.getOpcode() >= ISTORE && op.getOpcode() <= ASTORE
                    && ((VarInsnNode) op).var == 0 || op instanceof IincInsnNode && ((IincInsnNode) op).var == 0) return false;
            if (!(op instanceof FrameNode)) continue;
            FrameNode frame = (FrameNode) op;
            if (frame.type != F_NEW) return false;
            if (frame.local.isEmpty()) frame.local.add(owner.name);
            else if (TOP.equals(frame.local.get(0))) frame.local.set(0, owner.name);
            else if (!owner.name.equals(frame.local.get(0))) return false;
        }
        return true;
    }

    private static MethodInsnNode useSprite() {
        return runtime("useSprite", "(" + SPRITE_TYPE + ")V");
    }

    private static MethodInsnNode invoke(ClassNode owner, MethodNode method) {
        return new MethodInsnNode(INVOKEVIRTUAL, owner.name, method.name, method.desc, false);
    }

    private static MethodInsnNode runtime(String name, String desc) {
        return new MethodInsnNode(INVOKESTATIC, RUNTIME, name, desc, false);
    }

    private static InsnList insns(AbstractInsnNode... instructions) {
        InsnList list = new InsnList();
        for (AbstractInsnNode insn : instructions) list.add(insn);
        return list;
    }

    private static VarInsnNode loadThis() {
        return new VarInsnNode(ALOAD, 0);
    }

    private static boolean calls(MethodNode method, ClassNode owner, MethodNode callee) {
        return hasCall(method, callee, owner.name);
    }

    private static boolean updatesClock(MethodNode advance, ClassNode sprite, FieldNode field) {
        if (field == null || !"I".equals(field.desc)) return false;
        for (AbstractInsnNode op : advance.instructions) {
            if (!(op instanceof FieldInsnNode) || op.getOpcode() != PUTFIELD) continue;
            FieldInsnNode write = (FieldInsnNode) op;
            if (sprite.name.equals(write.owner) && field.name.equals(write.name) && field.desc.equals(write.desc)) return true;
        }
        return false;
    }

    private static boolean isLocal(AbstractInsnNode op, int opcode) {
        return op instanceof VarInsnNode && op.getOpcode() == opcode;
    }

    private static boolean readsField(AbstractInsnNode op, ClassNode owner, FieldNode field) {
        if (!(op instanceof FieldInsnNode) || op.getOpcode() != GETFIELD) return false;
        FieldInsnNode read = (FieldInsnNode) op;
        return owner.name.equals(read.owner) && field.name.equals(read.name) && field.desc.equals(read.desc);
    }

    private static boolean hasCall(MethodNode method, MethodNode callee, String owner) {
        for (AbstractInsnNode op : method.instructions) {
            if (ChunkLayerFinish.calls(op, owner, callee.name, callee.desc)) return true;
        }
        return false;
    }

    private static MethodInsnNode uniqueCall(MethodNode method, ClassNode owner, MethodNode callee) {
        MethodInsnNode site = null;
        for (AbstractInsnNode op : method.instructions) {
            if (!ChunkLayerFinish.calls(op, owner.name, callee.name, callee.desc)) continue;
            if (site != null) return null;
            site = (MethodInsnNode) op;
        }
        return site;
    }

    private ClassNode read(String symbol) throws IOException {
        String name = names.type(symbol);
        byte[] bytes = classes.read(name);
        if (bytes == null) return null;
        ClassReader reader = new ClassReader(bytes);
        ClassNode node = new ClassNode();
        reader.accept(node, ClassReader.EXPAND_FRAMES);
        if (!name.equals(node.name)) return null;
        readers.put(name, reader);
        return node;
    }

    private void change(ClassNode... types) {
        for (ClassNode type : types) changed.put(type.name, type);
    }

    private String ref(String symbol) {
        return ChunkLayerFinish.ref(names, symbol);
    }

    private MethodNode method(ClassNode owner, String word, String desc) {
        return find(owner, word, m -> desc.equals(m.desc));
    }

    private MethodNode find(ClassNode owner, String word, java.util.function.Predicate<MethodNode> matches) {
        if (owner == null) return null;
        MethodNode method = null;
        for (MethodNode candidate : owner.methods) {
            if (word.equals(names.member(owner.name, candidate.name, candidate.desc)) && matches.test(candidate)) {
                if (method != null) return null;
                method = candidate;
            }
        }
        return method;
    }

    private FieldNode field(ClassNode owner, String word, boolean statik) {
        if (owner == null) return null;
        for (FieldNode candidate : owner.fields) {
            if (word.equals(names.member(owner.name, candidate.name, candidate.desc))
                    && ((candidate.access & ACC_STATIC) != 0) == statik) return candidate;
        }
        return null;
    }
}

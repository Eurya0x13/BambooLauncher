package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Predicate;
import java.util.function.Supplier;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/**
 * Installs the atlas hooks as a set after resolving the actual renderer and its call sites.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/common/src/main/java/net/caffeinemc/mods/sodium/mixin/features/textures/animations/tracking/SpriteContentsTickerMixin.java">Sodium's visible sprite animation</a>
 */
final class AtlasPatch {
    private static final String RENDERER = "net/minecraft/client/renderer/";
    private static final String TEXTURE = RENDERER + "texture/";
    private static final String CHUNK = RENDERER + "chunk/";
    private static final String SECTION_DISPATCHER = CHUNK + "SectionRenderDispatcher";
    private static final String CHUNK_DISPATCHER = CHUNK + "ChunkRenderDispatcher";
    private static final String ANIMATED = "dev/bamboo/terrain/AnimatedSprites";
    private static final String SPRITE = "L" + ANIMATED + "$Sprite;";
    private static final String SPRITES = "[" + SPRITE;
    private static final String LIST = "Ljava/util/List;";
    private static final String USAGE = "bambooUsage";
    private static final Type[] RECEIVER_ONLY = new Type[0];

    @FunctionalInterface
    interface Classes {
        byte[] read(String name) throws IOException;
    }

    record Replacement(byte[] original, byte[] patched) {}

    private record Field(ClassNode owner, FieldNode node) {
        FieldInsnNode get() { return new FieldInsnNode(GETFIELD, owner.name, node.name, node.desc); }
        FieldInsnNode getStatic() { return new FieldInsnNode(GETSTATIC, owner.name, node.name, node.desc); }
        boolean matches(AbstractInsnNode instruction, int opcode) {
            return instruction instanceof FieldInsnNode field && field.getOpcode() == opcode
                    && field.owner.equals(owner.name) && field.name.equals(node.name) && field.desc.equals(node.desc);
        }
    }

    private final AtlasMappings names;
    private final Classes input;
    private final Map<String, ClassNode> classes = new HashMap<>();
    private final Map<String, ClassReader> readers = new HashMap<>();
    private final Map<String, byte[]> originals = new HashMap<>();
    private final Map<String, ClassNode> dirty = new LinkedHashMap<>();

    private AtlasPatch(AtlasMappings names, Classes input) {
        this.names = names;
        this.input = input;
    }

    static Map<String, Replacement> prepare(AtlasMappings mappings, Classes input) throws IOException {
        AtlasPatch patch = new AtlasPatch(mappings, input);
        patch.animation();
        patch.visibility();
        Map<String, Replacement> output = new LinkedHashMap<>();
        for (ClassNode type : patch.dirty.values()) {
            ClassWriter writer = new ClassWriter(patch.readers.get(type.name), ClassWriter.COMPUTE_MAXS);
            type.accept(writer);
            output.put(type.name, new Replacement(patch.originals.get(type.name), writer.toByteArray()));
        }
        return output;
    }

    private void animation() throws IOException {
        ClassNode atlas = requireClass(TEXTURE + "TextureAtlas");
        ClassNode sprite = requireClass(TEXTURE + "TextureAtlasSprite");
        Field blocks = field(atlas, "LOCATION_BLOCKS", true);
        Field location = field(atlas, "location", false);
        check(location.node.desc.equals(blocks.node.desc), "block atlas identifier");
        MethodNode cycle = method(atlas, "cycleAnimationFrames", "()V");
        MethodNode clear = method(atlas, "clearTextureData", "()V");
        MethodNode lookup = method(atlas, "getSprite", "(" + blocks.node.desc + ")" + ref(sprite));
        addField(sprite, SPRITE);
        atEntry(cycle, instructions(loadThis(), location.get(), blocks.getStatic(), runtime("begin", "(Ljava/lang/Object;Ljava/lang/Object;)V")));
        atReturn(cycle, RETURN, () -> instructions(runtime("end", "()V")));
        atEntry(clear, instructions(loadThis(), location.get(), blocks.getStatic(), runtime("reload", "(Ljava/lang/Object;Ljava/lang/Object;)V")));
        atReturn(lookup, ARETURN, () -> instructions(new InsnNode(DUP), spriteUsage(sprite), runtime("mark", "(" + SPRITE + ")V")));

        ClassNode ticker = load(names.type(TEXTURE + "SpriteContents$Ticker"));
        ClassNode animatedTexture = load(names.type(TEXTURE + "TextureAtlasSprite$AnimatedTexture"));
        if (animatedTexture != null && ticker == null) {
            spriteTickerUploads(atlas, sprite, cycle, clear, location, blocks, animatedTexture);
        } else {
            Field spriteAtlas = field(sprite, "atlasLocation", false);
            check(spriteAtlas.node.desc.equals(blocks.node.desc), "sprite atlas identifier");
            if (ticker != null) {
                tickerUploads(sprite, cycle, blocks, spriteAtlas, ticker);
            } else {
                batchedUploads(atlas, sprite, cycle, blocks, spriteAtlas);
            }
        }
        for (String name : List.of("getU0", "getU1", "getV0", "getV1", "getU", "getV")) {
            markSprite(method(sprite, name, m -> true), sprite);
        }
        MethodNode wrap = findMethod(sprite, "wrap", m -> true);
        if (wrap != null) {
            markSprite(wrap, sprite);
        } else {
            // A sprite can itself supply the UV mapping to immediate-mode consumers.
            ClassNode uv = requireClass(TEXTURE + "UvMapping");
            ClassNode expander = requireClass(RENDERER + "SpriteCoordinateExpander");
            check(sprite.interfaces.contains(uv.name) && (uv.access & ACC_INTERFACE) != 0
                    && expander.methods.stream().anyMatch(m -> invokes(m, uv, method(uv, "getU", "(F)F"))
                            && invokes(m, uv, method(uv, "getV", "(F)F"))), "direct sprite UV mapping");
        }

        ClassNode quad = load(names.type(RENDERER + "block/model/BakedQuad"));
        if (quad == null) quad = requireClass("net/minecraft/client/resources/model/geometry/BakedQuad");
        MethodNode vertices = findMethod(quad, "getVertices", m -> m.desc.equals("()[I"));
        if (vertices == null) vertices = findMethod(quad, "vertices", m -> m.desc.equals("()[I"));
        if (vertices == null) vertices = method(quad, "packedUV", "(I)J");
        InsnList mark = instructions(loadThis());
        Field texture = findField(quad, "sprite", false);
        if (texture == null) {
            Field material = field(quad, "materialInfo", false);
            ClassNode materialType = load(Type.getType(material.node.desc).getInternalName());
            check(materialType != null, "baked quad material");
            MethodNode materialSprite = method(materialType, "sprite", "()" + ref(sprite));
            mark.add(material.get());
            mark.add(new MethodInsnNode(INVOKEVIRTUAL, materialType.name, materialSprite.name, materialSprite.desc, false));
        } else {
            check(texture.node.desc.equals(ref(sprite)), "baked quad sprite");
            mark.add(texture.get());
        }
        mark.add(spriteUsage(sprite));
        mark.add(runtime("mark", "(" + SPRITE + ")V"));
        atEntry(vertices, mark);
        changed(atlas, sprite, quad);
    }

    private void spriteTickerUploads(ClassNode atlas, ClassNode sprite, MethodNode cycle, MethodNode clear,
            Field location, Field blocks, ClassNode ticker) throws IOException {
        ClassNode tickable = requireClass(TEXTURE + "Tickable");
        ClassNode frame = requireClass(TEXTURE + "TextureAtlasSprite$FrameInfo");
        ClassNode interpolator = requireClass(TEXTURE + "TextureAtlasSprite$InterpolationData");
        MethodNode tick = method(ticker, "tick", "()V");
        MethodNode lookup = method(sprite, "getAnimationTicker", "()" + ref(tickable));
        MethodNode reload = method(atlas, "reload", m -> invokes(m, atlas, clear) && invokes(m, sprite, lookup));
        check(ticker.interfaces.contains(tickable.name) && invokes(cycle, tickable, method(tickable, "tick", "()V")),
                "atlas sprite ticker loop");
        Field owner = field(ticker, "this$0", false);
        Field currentFrame = field(ticker, "frame", false);
        Field frames = field(ticker, "frames", false);
        Field index = field(frame, "index", false);
        check(owner.node.desc.equals(ref(sprite)) && currentFrame.node.desc.equals("I")
                && frames.node.desc.equals(LIST) && index.node.desc.equals("I")
                && has(tick, insn -> currentFrame.matches(insn, PUTFIELD)), "sprite ticker animation clock");
        MethodNode key = method(ticker, "uploadFrame", "(I)V");
        MethodNode interpolate = method(interpolator, "uploadInterpolatedFrame", "(" + ref(ticker) + ")V");
        MethodNode upload = method(sprite, "upload", m -> invokes(key, sprite, m) && invokes(interpolate, sprite, m));

        // The atlas clears its previous generation before collecting the new tickers.
        MethodInsnNode lookupSite = callSite(reload, sprite, lookup);
        String getterName = "bamboo$registerAnimationTicker";
        String getterDesc = "(Ljava/lang/Object;Ljava/lang/Object;)" + ref(tickable);
        reload.instructions.insertBefore(lookupSite, instructions(loadThis(), location.get(), blocks.getStatic()));
        reload.instructions.set(lookupSite, new MethodInsnNode(INVOKEVIRTUAL, sprite.name, getterName, getterDesc, false));
        MethodNode register = helper(sprite, ACC_PUBLIC, getterName, getterDesc);
        Label done = new Label();
        register.visitVarInsn(ALOAD, 0);
        lookupSite.accept(register);
        register.visitVarInsn(ASTORE, 3);
        register.visitVarInsn(ALOAD, 3);
        register.visitJumpInsn(IFNULL, done);
        register.instructions.add(instructions(loadThis(), new VarInsnNode(ALOAD, 1), new VarInsnNode(ALOAD, 2),
                runtime("register", "(Ljava/lang/Object;Ljava/lang/Object;)" + SPRITE),
                new FieldInsnNode(PUTFIELD, sprite.name, USAGE, SPRITE)));
        register.visitLabel(done);
        register.visitFrame(F_NEW, 4, new Object[] {sprite.name, "java/lang/Object", "java/lang/Object", tickable.name}, 0, null);
        register.visitVarInsn(ALOAD, 3);
        register.visitInsn(ARETURN);

        MethodInsnNode keySite = callSite(tick, ticker, key);
        guard(ticker, tick, keySite, "bamboo$keyframe");
        guard(ticker, tick, callSite(tick, interpolator, interpolate), "bamboo$interpolate");
        atEntry(upload, instructions(runtime("didUpload", "()V")));
        atEntry(tick, instructions(loadThis(), owner.get(), spriteUsage(sprite), runtime("enter", "(" + SPRITE + ")V")));
        String refresh = "bamboo$refreshVisibleSprite";
        addRefresh(ticker, tick, keySite, null, frames, currentFrame, index, refresh);
        retainArguments(ticker, tick, RECEIVER_ONLY);
        atReturn(tick, RETURN, () -> instructions(loadThis(),
                new MethodInsnNode(INVOKESPECIAL, ticker.name, refresh, "()V", false), runtime("leave", "()V")));
        changed(ticker);
    }

    private void tickerUploads(ClassNode sprite, MethodNode cycle, Field blocks, Field spriteAtlas, ClassNode ticker)
            throws IOException {
        ClassNode contents = requireClass(TEXTURE + "SpriteContents");
        ClassNode animation = requireClass(TEXTURE + "SpriteContents$AnimatedTexture");
        ClassNode interpolator = requireClass(TEXTURE + "SpriteContents$InterpolationData");
        ClassNode frame = requireClass(TEXTURE + "SpriteContents$FrameInfo");
        ClassNode tickerApi = requireClass(TEXTURE + "SpriteTicker");
        MethodNode create = method(sprite, "createTicker", m -> Type.getReturnType(m.desc).getSort() == Type.OBJECT);
        ClassNode wrapperApi = load(Type.getReturnType(create.desc).getInternalName());
        check(wrapperApi != null && (wrapperApi.access & ACC_INTERFACE) != 0, "atlas ticker interface");

        MethodNode tick = method(ticker, "tickAndUpload", m -> Type.getReturnType(m.desc).equals(Type.VOID_TYPE));
        Type[] arguments = Type.getArgumentTypes(tick.desc);
        check((arguments.length == 2 || arguments.length == 3)
                && arguments[0].equals(Type.INT_TYPE) && arguments[1].equals(Type.INT_TYPE)
                && (arguments.length == 2 || arguments[2].getSort() == Type.OBJECT), "sprite ticker parameters");
        String destination = arguments.length == 3 ? arguments[2].getDescriptor() : "";
        MethodNode key = method(animation, "uploadFrame", "(III" + destination + ")V");
        MethodNode interpolate = method(interpolator, "uploadInterpolatedFrame", "(II" + ref(ticker) + destination + ")V");
        MethodNode upload = method(contents, "upload", m -> invokes(key, contents, m) && invokes(interpolate, contents, m));
        Field info = field(ticker, "animationInfo", false);
        Field currentFrame = field(ticker, "frame", false);
        Field frames = field(animation, "frames", false);
        Field index = field(frame, "index", false);
        check(info.node.desc.equals(ref(animation)) && frames.node.desc.equals(LIST)
                && currentFrame.node.desc.equals("I") && index.node.desc.equals("I")
                && has(tick, insn -> currentFrame.matches(insn, PUTFIELD)), "sprite animation clock");
        MethodInsnNode keySite = callSite(tick, animation, key);
        MethodInsnNode interpolateSite = callSite(tick, interpolator, interpolate);

        String wrapperDesc = "(" + destination + ")V";
        MethodNode wrapperTick = method(wrapperApi, "tickAndUpload", wrapperDesc);
        check(invokes(cycle, wrapperApi, wrapperTick), "atlas animation loop");
        ClassNode wrapper = tickerWrapper(create, wrapperApi);
        MethodNode run = method(wrapper, "tickAndUpload", wrapperDesc);
        check(invokes(run, tickerApi, method(tickerApi, "tickAndUpload", tick.desc)), "atlas sprite ticker call");
        FieldNode owner = one(wrapper.fields.stream()
                .filter(f -> f.desc.equals(ref(sprite)) && (f.access & ACC_STATIC) == 0).toList(), "ticker's sprite");
        Field spriteOwner = new Field(wrapper, owner);
        MethodNode construct = method(wrapper, "<init>", m -> has(m, insn -> spriteOwner.matches(insn, PUTFIELD)));

        atEntry(upload, instructions(runtime("didUpload", "()V")));
        atEntry(run, instructions(loadThis(), spriteOwner.get(), spriteUsage(sprite), runtime("enter", "(" + SPRITE + ")V")));
        atReturn(run, RETURN, () -> instructions(runtime("leave", "()V")));
        atReturn(construct, RETURN, () -> instructions(loadThis(), spriteOwner.get(), new InsnNode(DUP),
                spriteAtlas.get(), blocks.getStatic(), runtime("register", "(Ljava/lang/Object;Ljava/lang/Object;)" + SPRITE),
                new FieldInsnNode(PUTFIELD, sprite.name, USAGE, SPRITE)));

        guard(ticker, tick, keySite, "bamboo$keyframe");
        guard(ticker, tick, interpolateSite, "bamboo$interpolate");
        String refresh = "bamboo$refreshVisibleSprite";
        addRefresh(ticker, tick, keySite, info, frames, currentFrame, index, refresh);
        retainArguments(ticker, tick, arguments);
        atReturn(tick, RETURN, () -> {
            InsnList args = instructions(loadThis());
            loadArguments(args, tick.desc);
            args.add(new MethodInsnNode(INVOKESPECIAL, ticker.name, refresh, tick.desc, false));
            return args;
        });
        changed(contents, ticker, wrapper);
    }

    private static void retainArguments(ClassNode owner, MethodNode method, Type[] parameters) {
        Object[] arguments = new Object[parameters.length + 1];
        arguments[0] = owner.name;
        for (int i = 0; i < parameters.length; i++) {
            arguments[i + 1] = parameters[i].equals(Type.INT_TYPE) ? INTEGER : parameters[i].getInternalName();
        }
        // Preserve the input types that the inserted hooks still read at returns.
        for (AbstractInsnNode instruction : method.instructions) {
            if (instruction instanceof VarInsnNode variable
                    && variable.getOpcode() >= ISTORE && variable.getOpcode() <= ASTORE) {
                check(variable.var >= arguments.length, "atlas hook reuses an overwritten argument");
            } else if (instruction instanceof IincInsnNode increment) {
                check(increment.var >= arguments.length, "atlas hook reuses an incremented argument");
            }
        }
        for (AbstractInsnNode instruction : method.instructions) {
            if (!(instruction instanceof FrameNode frame)) continue;
            check(frame.type == F_NEW, "expanded atlas stack frame");
            for (int i = 0; i < arguments.length; i++) {
                if (i == frame.local.size()) frame.local.add(arguments[i]);
                else if (TOP.equals(frame.local.get(i))) frame.local.set(i, arguments[i]);
                else check(arguments[i].equals(frame.local.get(i)), "atlas hook argument type");
            }
        }
    }

    private void batchedUploads(ClassNode atlas, ClassNode sprite, MethodNode cycle, Field blocks, Field spriteAtlas)
            throws IOException {
        ClassNode state = requireClass(TEXTURE + "SpriteContents$AnimationState");
        MethodNode create = method(sprite, "createAnimationState", m -> Type.getReturnType(m.desc).equals(Type.getObjectType(state.name)));
        MethodNode tick = method(state, "tick", "()V");
        Field frame = field(state, "frame", false);
        check(frame.node.desc.equals("I") && has(tick, insn -> frame.matches(insn, PUTFIELD))
                && invokes(cycle, state, tick), "batched sprite animation clock");
        MethodNode needsDraw = method(state, "needsToDraw", "()Z");
        MethodNode draw = method(state, "drawToAtlas", m -> Type.getReturnType(m.desc).equals(Type.VOID_TYPE)
                && has(m, insn -> frame.matches(insn, GETFIELD)));
        Field dirty = field(state, "isDirty", false);
        check(dirty.node.desc.equals("Z") && has(tick, insn -> dirty.matches(insn, PUTFIELD))
                && has(needsDraw, insn -> dirty.matches(insn, GETFIELD))
                && has(draw, insn -> dirty.matches(insn, GETFIELD)), "batched sprite dirty state");
        MethodNode upload = method(atlas, "uploadAnimationFrames", "()V");
        check(invokes(cycle, atlas, upload) && invokes(upload, state, needsDraw) && invokes(upload, state, draw),
                "batched sprite drawing");
        MethodNode build = method(atlas, "upload", m -> invokes(m, sprite, create));
        check(invokes(build, atlas, method(atlas, "clearTextureData", "()V")), "batched atlas lifecycle");

        addField(state, SPRITE);
        retainArguments(sprite, create, RECEIVER_ONLY);
        String link = "bamboo$linkAnimation";
        String desc = "(" + ref(state) + ref(sprite) + ")V";
        atReturn(create, ARETURN, () -> instructions(new InsnNode(DUP), loadThis(),
                new MethodInsnNode(INVOKESTATIC, sprite.name, link, desc, false)));
        MethodNode attach = helper(sprite, ACC_PRIVATE | ACC_STATIC, link, desc);
        Label done = new Label();
        attach.visitVarInsn(ALOAD, 0);
        attach.visitJumpInsn(IFNULL, done);
        attach.instructions.add(instructions(new VarInsnNode(ALOAD, 1), new InsnNode(DUP), spriteAtlas.get(),
                blocks.getStatic(), runtime("register", "(Ljava/lang/Object;Ljava/lang/Object;)" + SPRITE),
                new FieldInsnNode(PUTFIELD, sprite.name, USAGE, SPRITE)));
        attach.instructions.add(instructions(new VarInsnNode(ALOAD, 0), new VarInsnNode(ALOAD, 1), spriteUsage(sprite),
                new FieldInsnNode(PUTFIELD, state.name, USAGE, SPRITE)));
        same(attach, done, Type.getArgumentTypes(desc));
        attach.visitInsn(RETURN);
        Field animation = field(state, "animationInfo", false);
        ClassNode animationType = load(Type.getType(animation.node.desc).getInternalName());
        check(animationType != null, "animation frames owner");
        Field frames = field(animationType, "frames", false);
        check(frames.node.desc.equals(LIST), "animation frame list");
        retainArguments(state, tick, RECEIVER_ONLY);
        atReturn(tick, RETURN, () -> instructions(loadThis(), spriteUsage(state), loadThis(), frame.get(),
                loadThis(), animation.get(), frames.get(), new MethodInsnNode(INVOKEINTERFACE,
                        "java/util/List", "size", "()I", true), runtime("animationTick", "(" + SPRITE + "II)V")));
        String select = "bamboo$selectAnimationDraw";
        retainArguments(state, needsDraw, RECEIVER_ONLY);
        atReturn(needsDraw, IRETURN, () -> instructions(loadThis(), new InsnNode(SWAP),
                new MethodInsnNode(INVOKESPECIAL, state.name, select, "(Z)Z", false)));
        MethodNode selectDraw = helper(state, ACC_PRIVATE, select, "(Z)Z");
        Label selected = new Label();
        selectDraw.instructions.add(instructions(new VarInsnNode(ILOAD, 1), loadThis(), spriteUsage(state),
                runtime("shouldDraw", "(Z" + SPRITE + ")Z"), new VarInsnNode(ISTORE, 2)));
        selectDraw.visitVarInsn(ILOAD, 2);
        selectDraw.visitJumpInsn(IFEQ, selected);
        selectDraw.visitVarInsn(ILOAD, 1);
        selectDraw.visitJumpInsn(IFNE, selected);
        // The vanilla draw chooses its pipeline from this flag for non-interpolated frames.
        selectDraw.visitVarInsn(ALOAD, 0);
        selectDraw.visitInsn(ICONST_1);
        selectDraw.visitFieldInsn(PUTFIELD, state.name, dirty.node.name, dirty.node.desc);
        same(selectDraw, selected, new Type[] { Type.getObjectType(state.name), Type.INT_TYPE, Type.INT_TYPE });
        selectDraw.visitVarInsn(ILOAD, 2);
        selectDraw.visitInsn(IRETURN);
        if (Boolean.getBoolean("bamboo.terrain.stats")) {
            MethodNode mip = method(state, "getDrawUbo", m -> Type.getArgumentTypes(m.desc).length == 1
                    && Type.getArgumentTypes(m.desc)[0].equals(Type.INT_TYPE));
            Type[] drawArgs = Type.getArgumentTypes(draw.desc);
            check(drawArgs.length == 2 && drawArgs[1].equals(Type.getReturnType(mip.desc))
                    && invokes(upload, state, mip), "atlas mip draw identity");
            atEntry(draw, instructions(loadThis(), spriteUsage(state), new VarInsnNode(ALOAD, 2),
                    runtime("drew", "(" + SPRITE + "Ljava/lang/Object;)V")));
        }
        changed(state);
    }

    private ClassNode tickerWrapper(MethodNode create, ClassNode wrapperApi) throws IOException {
        List<ClassNode> options = new ArrayList<>();
        for (AbstractInsnNode insn : create.instructions) {
            if (insn.getOpcode() != NEW || !(insn instanceof TypeInsnNode candidate)) continue;
            ClassNode type = load(candidate.desc);
            if (type != null && type.interfaces.contains(wrapperApi.name)) options.add(type);
        }
        return one(options, "constructed atlas ticker");
    }

    private void visibility() throws IOException {
        ClassNode visibility = requireClass(CHUNK + "VisibilitySet");
        String sectionName = SECTION_DISPATCHER + "$RenderSection";
        ClassNode section = load(names.type(sectionName));
        boolean wrappedChunks = section == null;
        if (wrappedChunks) {
            sectionName = CHUNK_DISPATCHER + "$RenderChunk";
            section = requireClass(sectionName);
        }
        ClassNode rebuild = load(names.type(sectionName + "$RebuildTask"));
        ClassNode compiler = load(names.type(CHUNK + "SectionCompiler"));
        if (compiler == null) compiler = rebuild;
        check(compiler != null, "section compiler");
        MethodNode getMesh = findMethod(section, "getSectionMesh", m -> Type.getReturnType(m.desc).getSort() == Type.OBJECT);
        ClassNode compiled;
        ClassNode mesh;
        if (getMesh != null) {
            mesh = requireClass(CHUNK + "SectionMesh");
            compiled = requireClass(CHUNK + "CompiledSectionMesh");
            check(compiled.interfaces.contains(mesh.name), "compiled section mesh interface");
        } else {
            mesh = compiled = requireClass(wrappedChunks
                    ? CHUNK_DISPATCHER + "$CompiledChunk" : SECTION_DISPATCHER + "$CompiledSection");
            getMesh = method(section, wrappedChunks ? "getCompiledChunk" : "getCompiled", "()" + ref(compiled));
        }
        check(getMesh.desc.equals("()" + ref(mesh)), "section mesh accessor");
        Field renderedVisibility = field(compiled, "visibilitySet", false);
        check(renderedVisibility.node.desc.equals(ref(visibility)), "drawable section visibility");
        addField(visibility, SPRITES);
        trackCompiledSprites(compiler, compiled, rebuild, visibility, renderedVisibility, wrappedChunks);
        MethodNode hasLayers = findMethod(mesh, "hasRenderableLayers", m -> m.desc.equals("()Z"));
        int drawable = IFNE;
        if (hasLayers == null) {
            hasLayers = method(mesh, "hasNoRenderableLayers", "()Z");
            drawable = IFEQ;
        }

        ClassNode level = requireClass(RENDERER + "LevelRenderer");
        Field visible = findField(level, wrappedChunks ? "renderChunksInFrustum" : "visibleSections", false);
        if (visible == null && wrappedChunks) visible = field(level, "renderChunks", false);
        check(visible != null, "visible section list");
        check(visible.node.desc.equals("Lit/unimi/dsi/fastutil/objects/ObjectArrayList;")
                || visible.node.desc.equals(LIST), "visible section list");
        publishVisibleSections(level, visible, wrappedChunks);
        MethodNode compiledSprites = helper(compiled, ACC_PUBLIC, "bambooCompiledSprites", "()" + SPRITES);
        compiledSprites.instructions.add(instructions(loadThis(), renderedVisibility.get(),
                new FieldInsnNode(GETFIELD, visibility.name, USAGE, SPRITES), new InsnNode(ARETURN)));
        exposeSprites(section, getMesh, mesh, compiled, hasLayers, drawable, compiledSprites);
        if (wrappedChunks) exposeChunkInfo(section);
        changed(visibility, section, compiler, compiled, level);
    }

    private void exposeChunkInfo(ClassNode section) throws IOException {
        ClassNode info = requireClass(RENDERER + "LevelRenderer$RenderChunkInfo");
        Field chunk = field(info, "chunk", false);
        check(chunk.node.desc.equals(ref(section)) && (chunk.node.access & ACC_FINAL) != 0,
                "render chunk info refers to compiled section");
        info.interfaces.add(ANIMATED + "$Section");
        MethodNode sprites = helper(info, ACC_PUBLIC, "bambooVisibleSprites", "()" + SPRITES);
        sprites.instructions.add(instructions(loadThis(), chunk.get(),
                new MethodInsnNode(INVOKEVIRTUAL, section.name, sprites.name, sprites.desc, false),
                new InsnNode(ARETURN)));
        changed(info);
    }

    private void trackCompiledSprites(ClassNode compiler, ClassNode compiled, ClassNode rebuild,
            ClassNode visibility, Field renderedVisibility, boolean wrappedChunks) throws IOException {
        MethodNode compile = findMethod(compiler, "compile", m -> {
            Type result = Type.getReturnType(m.desc);
            return result.getSort() == Type.OBJECT && has(m, insn -> insn instanceof FieldInsnNode write
                    && write.getOpcode() == PUTFIELD && write.owner.equals(result.getInternalName())
                    && write.desc.equals(ref(visibility)));
        });
        if (compile == null && wrappedChunks) {
            compile = method(compiler, "compile", m -> List.of(Type.getArgumentTypes(m.desc)).contains(Type.getObjectType(compiled.name))
                    && has(m, insn -> renderedVisibility.matches(insn, PUTFIELD)));
            List<AbstractInsnNode> writes = new ArrayList<>();
            for (AbstractInsnNode insn : compile.instructions) {
                if (renderedVisibility.matches(insn, PUTFIELD)) writes.add(insn);
            }
            compile.instructions.insertBefore(one(writes, "compiled chunk visibility assignment"),
                    instructions(new InsnNode(DUP), runtime("buildEnd", "()" + SPRITES),
                            new FieldInsnNode(PUTFIELD, visibility.name, USAGE, SPRITES)));
        } else {
            check(compile != null, "section compile result");
            ClassNode results = load(Type.getReturnType(compile.desc).getInternalName());
            check(results != null, "section compile result");
            Field resultVisibility = field(results, "visibilitySet", false);
            check(resultVisibility.node.desc.equals(ref(visibility))
                    && has(compile, insn -> resultVisibility.matches(insn, PUTFIELD))
                    && (copiesVisibility(compiled, resultVisibility, renderedVisibility)
                            || (rebuild != null && copiesVisibility(rebuild, resultVisibility, renderedVisibility))),
                    "visibility transferred to drawable mesh");
            atReturn(compile, ARETURN, () -> instructions(new InsnNode(DUP), resultVisibility.get(),
                    runtime("buildEnd", "()" + SPRITES), new FieldInsnNode(PUTFIELD, visibility.name, USAGE, SPRITES)));
        }
        trackBuildScope(compile);
    }

    private void publishVisibleSections(ClassNode level, Field visible, boolean wrappedChunks) throws IOException {
        MethodNode frustum = findMethod(level, "applyFrustum", m -> has(m, insn -> visible.matches(insn, GETFIELD)));
        if (frustum == null && wrappedChunks) {
            frustum = method(level, "setupRender", m -> has(m, insn -> visible.matches(insn, GETFIELD)));
        }
        if (frustum != null) {
            retainArguments(level, frustum, RECEIVER_ONLY);
            atReturn(frustum, RETURN, () -> instructions(loadThis(), visible.get(),
                    runtime("seenSections", "(" + LIST + ")V")));
            atEntry(method(level, "setLevel", m -> Type.getReturnType(m.desc).equals(Type.VOID_TYPE)), forgetSections());
            atEntry(method(level, "allChanged", "()V"), forgetSections());
            return;
        }

        ClassNode extractor = requireClass(RENDERER + "extract/LevelExtractor");
        MethodNode list = method(level, "visibleSections", m -> m.desc.equals("()" + visible.node.desc)
                && has(m, insn -> visible.matches(insn, GETFIELD)));
        MethodNode clear = method(level, "clearVisibleSections", m -> m.desc.equals("()V")
                && has(m, insn -> visible.matches(insn, GETFIELD)));
        method(extractor, "applyFrustum", m -> invokes(m, level, clear) && invokes(m, level, list));
        atReturn(list, ARETURN, () -> instructions(new InsnNode(DUP), runtime("seenSections", "(" + LIST + ")V")));
        atEntry(clear, forgetSections());
    }

    private static boolean copiesVisibility(ClassNode owner, Field from, Field to) {
        return owner.methods.stream().anyMatch(method -> has(method, insn -> from.matches(insn, GETFIELD))
                && has(method, insn -> to.matches(insn, PUTFIELD)));
    }

    private static void trackBuildScope(MethodNode compile) {
        LabelNode start = new LabelNode(), end = new LabelNode(), handler = new LabelNode();
        atEntry(compile, instructions(runtime("buildStart", "()V"), start));
        compile.instructions.add(instructions(end, handler, new FrameNode(F_NEW, 0, null, 1,
                new Object[] {"java/lang/Throwable"}), runtime("buildAborted", "()V"), new InsnNode(ATHROW)));
        compile.tryCatchBlocks.add(new TryCatchBlockNode(start, end, handler, null));
    }

    private static void exposeSprites(ClassNode section, MethodNode getMesh, ClassNode mesh, ClassNode compiled,
            MethodNode layers, int drawable, MethodNode compiledSprites) {
        section.interfaces.add(ANIMATED + "$Section");
        MethodNode out = helper(section, ACC_PUBLIC, "bambooVisibleSprites", "()" + SPRITES);
        boolean anyMesh = mesh != compiled;
        Label hasGeometry = new Label();
        out.visitVarInsn(ALOAD, 0);
        out.visitMethodInsn(INVOKEVIRTUAL, section.name, getMesh.name, getMesh.desc, false);
        out.visitInsn(DUP);
        out.visitMethodInsn(anyMesh ? INVOKEINTERFACE : INVOKEVIRTUAL, mesh.name, layers.name, layers.desc, anyMesh);
        out.visitJumpInsn(drawable, hasGeometry);
        out.visitInsn(POP);
        out.visitFieldInsn(GETSTATIC, ANIMATED, "EMPTY", SPRITES);
        out.visitInsn(ARETURN);
        out.visitLabel(hasGeometry);
        out.visitFrame(F_NEW, 1, new Object[] {section.name}, 1, new Object[] {mesh.name});
        if (anyMesh) {
            Label known = new Label();
            out.visitInsn(DUP);
            out.visitTypeInsn(INSTANCEOF, compiled.name);
            out.visitJumpInsn(IFNE, known);
            out.visitInsn(POP);
            out.visitInsn(ACONST_NULL);
            out.visitInsn(ARETURN);
            out.visitLabel(known);
            out.visitFrame(F_NEW, 1, new Object[] {section.name}, 1, new Object[] {mesh.name});
            out.visitTypeInsn(CHECKCAST, compiled.name);
        }
        out.visitMethodInsn(INVOKEVIRTUAL, compiled.name, compiledSprites.name, compiledSprites.desc, false);
        out.visitInsn(ARETURN);
    }

    private static void guard(ClassNode ticker, MethodNode tick, MethodInsnNode site, String helper) {
        check(site.getOpcode() == INVOKEVIRTUAL, "sprite upload invocation");
        String desc = "(L" + site.owner + ";" + site.desc.substring(1);
        MethodNode out = helper(ticker, ACC_PRIVATE | ACC_STATIC, helper, desc);
        Label done = new Label();
        runtime("canUpload", "()Z").accept(out);
        out.visitJumpInsn(IFEQ, done);
        loadArguments(out.instructions, desc, 0);
        site.accept(out);
        same(out, done, Type.getArgumentTypes(desc));
        out.visitInsn(RETURN);
        tick.instructions.set(site, new MethodInsnNode(INVOKESTATIC, ticker.name, helper, desc, false));
    }

    private static void addRefresh(ClassNode ticker, MethodNode tick, MethodInsnNode key, Field info, Field frames,
            Field currentFrame, Field index, String refresh) {
        MethodNode out = helper(ticker, ACC_PRIVATE, refresh, tick.desc);
        Label done = new Label();
        runtime("needsRefresh", "()Z").accept(out);
        out.visitJumpInsn(IFEQ, done);
        out.instructions.add(loadThis());
        if (info != null) out.instructions.add(instructions(info.get(), new VarInsnNode(ILOAD, 1), new VarInsnNode(ILOAD, 2)));
        out.instructions.add(loadThis());
        if (info != null) out.instructions.add(info.get());
        out.instructions.add(instructions(frames.get(), loadThis(), currentFrame.get(),
                new MethodInsnNode(INVOKEINTERFACE, "java/util/List", "get", "(I)Ljava/lang/Object;", true),
                new TypeInsnNode(CHECKCAST, index.owner.name), index.get()));
        if (Type.getArgumentTypes(tick.desc).length == 3) out.visitVarInsn(ALOAD, 3);
        key.accept(out);
        Type[] parameters = Type.getArgumentTypes("(L" + ticker.name + ";" + tick.desc.substring(1));
        same(out, done, parameters);
        out.visitInsn(RETURN);
    }

    private static void same(MethodVisitor out, Label label, Type[] arguments) {
        out.visitLabel(label);
        Object[] locals = new Object[arguments.length];
        for (int i = 0; i < arguments.length; i++) {
            locals[i] = arguments[i].equals(Type.INT_TYPE) ? INTEGER : arguments[i].getInternalName();
        }
        out.visitFrame(F_NEW, locals.length, locals, 0, null);
    }

    private static void loadArguments(InsnList output, String descriptor) {
        loadArguments(output, descriptor, 1);
    }

    private static void loadArguments(InsnList output, String descriptor, int local) {
        for (Type argument : Type.getArgumentTypes(descriptor)) {
            output.add(new VarInsnNode(argument.getOpcode(ILOAD), local));
            local += argument.getSize();
        }
    }

    private static void markSprite(MethodNode method, ClassNode sprite) {
        atEntry(method, instructions(loadThis(), spriteUsage(sprite), runtime("mark", "(" + SPRITE + ")V")));
    }

    private static InsnList forgetSections() {
        return instructions(new InsnNode(ACONST_NULL), runtime("seenSections", "(" + LIST + ")V"));
    }

    private static InsnList instructions(AbstractInsnNode... instructions) {
        InsnList list = new InsnList();
        for (AbstractInsnNode instruction : instructions) list.add(instruction);
        return list;
    }

    private static VarInsnNode loadThis() {
        return new VarInsnNode(ALOAD, 0);
    }

    private static FieldInsnNode spriteUsage(ClassNode sprite) {
        return new FieldInsnNode(GETFIELD, sprite.name, USAGE, SPRITE);
    }

    private static MethodInsnNode runtime(String name, String desc) {
        return new MethodInsnNode(INVOKESTATIC, ANIMATED, name, desc, false);
    }

    private static void addField(ClassNode owner, String desc) {
        check(owner.fields.stream().noneMatch(f -> f.name.equals(USAGE)), "atlas field collision in " + owner.name);
        owner.fields.add(new FieldNode(ACC_PUBLIC | ACC_SYNTHETIC | ACC_VOLATILE, USAGE, desc, null, null));
    }

    private static MethodNode helper(ClassNode owner, int access, String name, String desc) {
        check(owner.methods.stream().noneMatch(m -> m.name.equals(name)), "atlas method collision in " + owner.name);
        MethodNode method = new MethodNode(access | ACC_SYNTHETIC, name, desc, null, null);
        owner.methods.add(method);
        return method;
    }

    private static void atEntry(MethodNode target, InsnList hook) {
        target.instructions.insert(hook);
    }

    private static void atReturn(MethodNode target, int opcode, Supplier<InsnList> hook) {
        boolean found = false;
        for (AbstractInsnNode instruction : target.instructions.toArray()) {
            if (instruction.getOpcode() == opcode) {
                target.instructions.insertBefore(instruction, hook.get());
                found = true;
            }
        }
        check(found, "return in " + target.name + target.desc);
    }

    private static boolean has(MethodNode method, Predicate<AbstractInsnNode> predicate) {
        for (AbstractInsnNode instruction : method.instructions) {
            if (predicate.test(instruction)) return true;
        }
        return false;
    }

    private static boolean invokes(MethodNode caller, ClassNode owner, MethodNode method) {
        return has(caller, insn -> insn instanceof MethodInsnNode call && matches(call, owner, method));
    }

    private static boolean matches(MethodInsnNode call, ClassNode owner, MethodNode method) {
        return call.owner.equals(owner.name) && call.name.equals(method.name) && call.desc.equals(method.desc);
    }

    private static MethodInsnNode callSite(MethodNode caller, ClassNode owner, MethodNode method) {
        List<MethodInsnNode> calls = new ArrayList<>();
        for (AbstractInsnNode instruction : caller.instructions) {
            if (instruction instanceof MethodInsnNode call && matches(call, owner, method)) calls.add(call);
        }
        return one(calls, "unique sprite upload call");
    }

    private static <T> T one(List<T> candidates, String description) {
        check(candidates.size() == 1, description);
        return candidates.get(0);
    }

    private Field field(ClassNode owner, String name, boolean statik) {
        Field result = findField(owner, name, statik);
        check(result != null, owner.name + "." + name);
        return result;
    }

    private Field findField(ClassNode owner, String name, boolean statik) {
        List<FieldNode> matches = owner.fields.stream()
                .filter(f -> name.equals(names.member(owner.name, f.name, f.desc))
                        && ((f.access & ACC_STATIC) != 0) == statik).toList();
        return matches.isEmpty() ? null : new Field(owner, one(matches, owner.name + "." + name));
    }

    private MethodNode method(ClassNode owner, String name, String descriptor) {
        return method(owner, name, m -> m.desc.equals(descriptor));
    }

    private MethodNode method(ClassNode owner, String name, Predicate<MethodNode> match) {
        MethodNode method = findMethod(owner, name, match);
        check(method != null, owner.name + "." + name);
        return method;
    }

    private MethodNode findMethod(ClassNode owner, String name, Predicate<MethodNode> match) {
        List<MethodNode> hits = owner.methods.stream()
                .filter(m -> (m.access & ACC_STATIC) == 0 && (name.equals(m.name) && m.name.startsWith("<")
                        || name.equals(names.member(owner.name, m.name, m.desc))) && match.test(m)).toList();
        return hits.isEmpty() ? null : one(hits, owner.name + "." + name);
    }

    private ClassNode requireClass(String semantic) throws IOException {
        ClassNode type = load(names.type(semantic));
        check(type != null, semantic);
        return type;
    }

    private ClassNode load(String name) throws IOException {
        ClassNode known = classes.get(name);
        if (known != null) return known;
        byte[] bytes = input.read(name);
        if (bytes == null) return null;
        ClassReader reader = new ClassReader(bytes);
        check(reader.getClassName().equals(name), "class name " + name);
        ClassNode type = new ClassNode();
        reader.accept(type, ClassReader.EXPAND_FRAMES);
        classes.put(name, type);
        originals.put(name, bytes);
        readers.put(name, reader);
        return type;
    }

    private void changed(ClassNode... types) {
        for (ClassNode type : types) dirty.put(type.name, type);
    }

    private static String ref(ClassNode type) {
        return "L" + type.name + ";";
    }

    private static void check(boolean condition, String feature) {
        if (!condition) throw new IllegalStateException("unsupported atlas layout: " + feature);
    }
}

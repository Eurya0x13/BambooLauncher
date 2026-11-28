package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import dev.bamboo.legacy.LegacyAtlas;
import java.io.IOException;
import java.lang.reflect.Array;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.lang.reflect.ParameterizedType;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/** Compares the original and patched texture code with a recording backend instead of GL. */
public final class NativeAtlasVisibilityTest {
    private static final String TEXTURE = "net/minecraft/client/renderer/texture/";
    private static final String ATLAS = TEXTURE + "TextureAtlas";
    private static final String SPRITE = TEXTURE + "TextureAtlasSprite";
    private static final String MANAGER = TEXTURE + "TextureManager";
    private static final String VBO = "com/mojang/blaze3d/vertex/VertexBuffer";
    private static final String GL = "com/mojang/blaze3d/platform/GlStateManager";
    private static final String RENDER_SYSTEM = "com/mojang/blaze3d/systems/RenderSystem";
    private static final String SINK = Type.getInternalName(NativeAtlasVisibilityTest.class);
    private static final int BLOCK_ID = 21;
    private static final int OTHER_ID = 22;
    private static final int PREVIOUS_ID = 73;
    private static final int MIPS = 3;
    private static final int FRAME_SIZE = 4;
    private static final Map<Object, Image> IMAGES = new IdentityHashMap<>();
    private static final List<Upload> UPLOADS = new ArrayList<>();
    private static int boundTexture;
    private static int blendReads;
    private static int blendWrites;
    private static int closedImages;

    private record Upload(int texture, int level, int x, int y, int width, int height, List<Integer> pixels) {}
    private record Image(int width, int height, int[] pixels) {}
    private record Sample(List<Upload> uploads, int reads, int writes) {
        boolean skipped() { return uploads.isEmpty() && reads == 0 && writes == 0; }
    }

    public static void main(String[] args) throws Exception {
        if (args.length == 0 || args.length % 2 != 0) {
            throw new IllegalArgumentException("Pass pairs of client JAR and mapping path, or bundled");
        }
        for (int i = 0; i < args.length; i += 2) {
            Path path = Path.of(args[i]);
            try (ZipFile client = new ZipFile(path.toFile())) {
                AtlasMappings names = TerrainFacingLayoutTest.mappings(path, args[i + 1]);
                AtlasPatch.Classes input = name -> read(client, name);
                var atlas = LegacyNativeAtlasPatch.prepare(names, input::read);
                check(!atlas.isEmpty(), "missing native atlas patch");
                var layout = new Layout(names, input);
                try (Game vanilla = new Game(path, input, layout, Map.of());
                        Game optimized = new Game(path, input, layout, atlas)) {
                    verifyAnimations(vanilla, optimized);
                    verifyComposition(path, names, input, layout, atlas, vanilla);
                }
            }
            check(IMAGES.isEmpty(), "fixture left native images open");
            System.out.println(path.getFileName() + " native atlas phase, mip uploads, reload and terrain composition verified");
        }
    }

    private static void verifyAnimations(Game vanilla, Game optimized) throws Exception {
        for (int firstVisible : new int[] {2, 4, 6}) {
            try (Fixture expected = new Fixture(vanilla, true, 0x39);
                    Fixture actual = new Fixture(optimized, true, 0x39);
                    Fixture expectedOther = new Fixture(vanilla, false, 0x94);
                    Fixture other = new Fixture(optimized, false, 0x94)) {
                checkEqual(expected.advance(), actual.advance(), "first block-atlas tick");
                Mesh empty = actual.mesh(new Mesh(), false);
                Mesh visible = actual.mesh(new Mesh(), true);
                List<Upload> latest = List.of();
                for (int tick = 2; tick <= firstVisible; tick++) {
                    LegacyAtlas.drawMesh(empty);
                    Sample stock = expected.advance();
                    if (!stock.uploads.isEmpty()) latest = stock.uploads;
                    Sample hidden = actual.advance();
                    check(hidden.skipped(), "hidden tick performed texture work");
                    check(expected.phase().equals(actual.phase()), "hidden animation clock differed at tick " + tick);
                    checkEqual(expectedOther.advance(), other.advance(), "an unrelated atlas changed behavior");
                }
                check(latest.size() == MIPS, "test did not produce all mips");
                clearMeasurements();
                boundTexture = PREVIOUS_ID;
                if (firstVisible == 4) {
                    actual.lookup();
                    actual.lookup();
                } else {
                    LegacyAtlas.drawMesh(visible);
                    LegacyAtlas.drawMesh(visible);
                }
                check(UPLOADS.equals(latest), "first visible draw must upload each current mip exactly once");
                check(boundTexture == PREVIOUS_ID, "texture binding changed during visible refresh");
                checkEqual(expected.advance(), actual.advance(), "animation after becoming visible");

                // Leave deferred uploads in flight while replacing the sprites.
                for (int tick = 0; tick < 7; tick++) {
                    expected.advance();
                    LegacyAtlas.drawMesh(empty);
                    actual.advance();
                }
                int beforeClose = closedImages;
                expected.reload(0x6d);
                actual.reload(0x6d);
                check(closedImages - beforeClose == 4 * MIPS, "old source or interpolation mips were left open");
                clearMeasurements();
                LegacyAtlas.drawMesh(visible);
                check(UPLOADS.isEmpty(), "a stale mesh replayed uploads across a reload");
                checkEqual(expected.advance(), actual.advance(), "first tick after reloading resources");
                check(expected.phase().equals(actual.phase()), "resource reload carried old animation phase");
                LegacyAtlas.drawMesh(actual.mesh(new Mesh(), false));
                expected.advance();
                Sample hidden = actual.advance();
                check(hidden.skipped(), "visibility was not re-established after reload");
            }
        }
    }

    private static void verifyComposition(Path path, AtlasMappings names, AtlasPatch.Classes input, Layout layout,
            Map<String, byte[]> atlas, Game vanilla) throws Exception {
        var merged = MinecraftAgent.prepareVisuals(names, input, true);
        for (String owner : atlas.keySet()) check(merged.containsKey(owner), "combined hooks lost " + owner);
        var vbo = merged.get(names.type(VBO));
        check(vbo != null, "combined hooks lost the VBO");
        ClassNode type = node(vbo.patched());
        check(type.interfaces.contains(Type.getInternalName(LegacyAtlas.Mesh.class)), "VBO lost its atlas mesh usage");
        check(type.fields.stream().anyMatch(f -> f.name.equals("bamboo$faceBoundaries")), "VBO lost its face ranges");
        var mergedTypes = merged.values().stream().map(replacement -> node(replacement.patched())).toList();
        String atlasRuntime = Type.getInternalName(LegacyAtlas.class);
        String drawMesh = Type.getMethodDescriptor(Type.VOID_TYPE, Type.getType(LegacyAtlas.Mesh.class));
        check(mergedTypes.stream().flatMap(c -> c.methods.stream()).flatMap(m -> calls(m).stream())
                .anyMatch(c -> c.owner.equals(atlasRuntime) && c.name.equals("drawMesh") && c.desc.equals(drawMesh)),
                "combined renderer no longer reads mesh texture use");
        String stateName = names.type(ChunkLayerFinish.BUILDER + "$DrawState");
        var state = merged.get(stateName);
        if (state != null) {
            ClassNode drawState = node(state.patched());
            check(calls(drawState, atlasRuntime, "captureMesh") && calls(type, atlasRuntime, "copyUsage"),
                    "queued draw state did not transfer texture usage to the uploaded VBO");
        } else {
            String dispatcher = names.type("net/minecraft/client/renderer/chunk/ChunkRenderDispatcher");
            var raw = merged.get(dispatcher);
            check(raw != null && calls(node(raw.patched()), atlasRuntime, "copyUsage"),
                    "raw dispatcher did not transfer texture usage to the uploaded VBO");
        }
        var composed = new HashMap<String, byte[]>();
        for (var entry : merged.entrySet()) {
            check(Arrays.equals(input.read(entry.getKey()), entry.getValue().original()), "invalid stock bytecode origin");
            composed.put(entry.getKey(), entry.getValue().patched());
        }
        try (Game combined = new Game(path, input, layout, composed);
                Fixture expected = new Fixture(vanilla, true, 0x54);
                Fixture actual = new Fixture(combined, true, 0x54)) {
            for (String owner : atlas.keySet()) combined.load(owner).getDeclaredMethods();
            Class<?> meshType = combined.load(names.type(VBO));
            checkEqual(expected.advance(), actual.advance(), "animation with terrain enabled");
            LegacyAtlas.drawMesh(actual.mesh((LegacyAtlas.Mesh) allocate(meshType), false));
            Sample stock = expected.advance();
            check(actual.advance().uploads.isEmpty(), "combined terrain kept hidden atlas uploads");
            LegacyAtlas.drawMesh(actual.mesh((LegacyAtlas.Mesh) allocate(meshType), true));
            check(UPLOADS.equals(stock.uploads), "merged terrain mesh did not replay the current pixels");
        }

        // The raw vertex path remains installable without a complete texture path.
        var terrainOnly = MinecraftAgent.prepareVisuals(names,
                owner -> owner.equals(layout.atlas) ? null : input.read(owner), true);
        var plain = terrainOnly.get(names.type(VBO));
        check(plain != null && node(plain.patched()).fields.stream().anyMatch(f -> f.name.equals("bamboo$faceBoundaries")),
                "incomplete atlas disabled terrain");
        check(!terrainOnly.containsKey(layout.sprite), "part of an incomplete atlas was published");
    }

    private static final class Fixture implements AutoCloseable {
        final Game game;
        final Class<?> atlasType;
        final Object atlas;
        final Object spriteId;
        final Method cycle;
        final Method clear;
        final Method lookup;
        final Method reload;
        final List<Object> animated;
        final Map<Object, Object> sprites;
        Object sprite;

        @SuppressWarnings("unchecked")
        Fixture(Game game, boolean blocks, int color) throws Exception {
            this.game = game;
            Layout layout = game.layout;
            atlasType = game.load(layout.atlas);
            Field blocksId = field(atlasType, layout.blocks);
            Object blockLocation = blocksId.get(null);
            Object location = blocks ? blockLocation : construct(blocksId.getType(), "bamboo:other_atlas");
            spriteId = construct(blocksId.getType(), "bamboo:deterministic");
            atlas = allocate(atlasType);
            Class<?> base = atlasType.getSuperclass();
            onlyField(base, f -> f.getType() == int.class && !Modifier.isStatic(f.getModifiers())).setInt(atlas,
                    blocks ? BLOCK_ID : OTHER_ID);
            animated = new ArrayList<>();
            sprites = new HashMap<>();
            field(atlasType, layout.animated).set(atlas, animated);
            field(atlasType, layout.textures).set(atlas, sprites);
            onlyField(atlasType, f -> f.getType() == Set.class).set(atlas, new HashSet<>());
            if (layout.atlasMipLevel != null) field(atlasType, layout.atlasMipLevel).setInt(atlas, MIPS - 1);
            Field id = optionalField(atlasType, f -> f.getType() == blocksId.getType()
                    && !Modifier.isStatic(f.getModifiers()));
            if (id != null) id.set(atlas, location);
            Field folder = optionalField(atlasType, f -> f.getType() == String.class
                    && !Modifier.isStatic(f.getModifiers()));
            if (folder != null) folder.set(atlas, "textures");
            cycle = method(atlasType, layout.cycle);
            clear = method(atlasType, layout.clear);
            lookup = method(atlasType, layout.getSprite, blocksId.getType());
            reload = layout.reload == null ? null : method(atlasType, layout.reload, game.load(layout.preparations));
            reload(color);
            Class<?> managerType = game.load(layout.manager);
            Object manager = construct(managerType, (Object) null);
            method(managerType, layout.register, blocksId.getType(), game.load(layout.registerTexture))
                    .invoke(manager, location, atlas);
        }

        void reload(int color) throws Exception {
            Object next = makeSprite(game, atlas, spriteId, color);
            if (reload == null) {
                // The earlier layout stitches from a resource manager. Publish the fixture after its real reset.
                if (sprite != null) clear.invoke(atlas);
                animated.add(next);
                sprites.put(spriteId, next);
            } else {
                clearMeasurements();
                Class<?> preparations = reload.getParameterTypes()[0];
                Object[] arguments = game.layout.preparationHasMipLevel
                        ? new Object[] {Set.of(spriteId), 64, 64, MIPS - 1, List.of(next)}
                        : new Object[] {Set.of(spriteId), 64, 64, List.of(next)};
                reload.invoke(atlas, construct(preparations, arguments));
                check(UPLOADS.size() == MIPS && animated.equals(List.of(next)) && sprites.get(spriteId) == next,
                        "reloading did not publish all initial mips and the new sprite");
            }
            sprite = next;
        }

        Sample advance() throws Exception {
            clearMeasurements();
            cycle.invoke(atlas);
            return new Sample(List.copyOf(UPLOADS), blendReads, blendWrites);
        }

        void lookup() throws Exception {
            check(lookup.invoke(atlas, spriteId) == sprite, "lookup lost the loaded sprite");
        }

        List<Integer> phase() throws Exception {
            List<Integer> phase = new ArrayList<>();
            for (Field f : sprite.getClass().getDeclaredFields()) {
                if (f.getType() != int.class || Modifier.isStatic(f.getModifiers())) continue;
                f.setAccessible(true);
                phase.add(f.getInt(sprite));
            }
            return phase;
        }

        <T extends LegacyAtlas.Mesh> T mesh(T mesh, boolean visible) throws Exception {
            LegacyAtlas.beginMesh();
            if (visible) {
                Class<?> quad = game.load(game.layout.quad);
                Object baked = allocate(quad);
                onlyField(quad, f -> f.getType() == sprite.getClass()).set(baked, sprite);
                Method vertices = Arrays.stream(quad.getDeclaredMethods())
                        .filter(m -> m.getParameterCount() == 0 && m.getReturnType() == int[].class)
                        .findFirst().orElseThrow();
                vertices.setAccessible(true);
                vertices.invoke(baked);
            }
            LegacyAtlas.finishMesh(mesh);
            check(mesh.bambooAtlasUsage() != null, "geometry compilation did not publish texture use");
            return mesh;
        }

        @Override
        public void close() throws Exception {
            clear.invoke(atlas);
        }
    }

    private static Object makeSprite(Game game, Object atlas, Object name, int color) throws Exception {
        Layout layout = game.layout;
        Class<?> spriteType = game.load(layout.sprite);
        Field metadata = field(spriteType, layout.metadata);
        Field frames = onlyField(metadata.getType(), f -> f.getType() == List.class);
        Class<?> frameType = (Class<?>) ((ParameterizedType) frames.getGenericType()).getActualTypeArguments()[0];
        Object animation = construct(metadata.getType(), List.of(construct(frameType, 0, 4),
                construct(frameType, 1, 3), construct(frameType, 1, 3), construct(frameType, 2, 2)),
                FRAME_SIZE, FRAME_SIZE, 1, true);
        Object sprite;
        if (layout.interpolation == null) {
            sprite = construct(spriteType, name, FRAME_SIZE, FRAME_SIZE);
            field(spriteType, layout.activeImage).set(sprite, images(game, false, color));
        } else {
            sprite = allocate(spriteType);
            onlyField(spriteType, f -> f.getType() == atlas.getClass()).set(sprite, atlas);
            Field info = onlyField(spriteType, f -> hasConstructorWith(f.getType(), metadata.getType()));
            Object spriteInfo = construct(info.getType(), name, FRAME_SIZE, FRAME_SIZE, animation);
            info.set(sprite, spriteInfo);
            Field interpolation = onlyField(spriteType, f -> Type.getInternalName(f.getType()).equals(layout.interpolation));
            interpolation.set(sprite, construct(interpolation.getType(), sprite, spriteInfo, MIPS - 1));
        }
        metadata.set(sprite, animation);
        field(spriteType, layout.mainImage).set(sprite, images(game, true, color));
        field(spriteType, layout.framesX).set(sprite, new int[] {0, 1, 2});
        field(spriteType, layout.framesY).set(sprite, new int[] {0, 0, 0});
        field(spriteType, layout.originX).setInt(sprite, 8);
        field(spriteType, layout.originY).setInt(sprite, 12);
        return sprite;
    }

    private static Object images(Game game, boolean source, int seed) throws Exception {
        Class<?> image = game.load(game.layout.image);
        Object array = Array.newInstance(image, MIPS);
        for (int level = 0; level < MIPS; level++) {
            int size = FRAME_SIZE >> level;
            Object value = construct(image, source ? size * 3 : size, size, false);
            Array.set(array, level, value);
            if (!source) continue;
            Image pixels = IMAGES.get(value);
            for (int y = 0; y < pixels.height; y++) {
                for (int x = 0; x < pixels.width; x++) {
                    pixels.pixels[y * pixels.width + x] = (0x40 + seed + x * 9 + y * 19) % 256 << 24
                            | (seed + x / size * 31 + level * 13) % 256 << 16
                            | (seed + x * 7 + y * 11) % 256 << 8
                            | (seed + y * 17 + x / size * 29) % 256;
                }
            }
        }
        return array;
    }

    private static final class Mesh implements LegacyAtlas.Mesh {
        LegacyAtlas.Usage usage;
        public LegacyAtlas.Usage bambooAtlasUsage() { return usage; }
        public void bambooAtlasUsage(LegacyAtlas.Usage value) { usage = value; }
    }

    private static void checkEqual(Sample expected, Sample actual, String phase) {
        check(expected.equals(actual), phase + " did not match the original image work");
    }

    public static void createImage(Object owner, int width, int height) {
        IMAGES.put(owner, new Image(width, height, new int[width * height]));
    }

    public static int readPixel(Object owner, int x, int y) {
        blendReads++;
        return pixel(owner, x, y);
    }

    private static int pixel(Object owner, int x, int y) {
        Image image = IMAGES.get(owner);
        check(image != null && x >= 0 && y >= 0 && x < image.width && y < image.height, "invalid image read");
        return image.pixels[y * image.width + x];
    }

    public static void writePixel(Object owner, int x, int y, int pixel) {
        Image image = IMAGES.get(owner);
        check(image != null && x >= 0 && y >= 0 && x < image.width && y < image.height, "invalid image write");
        image.pixels[y * image.width + x] = pixel;
        blendWrites++;
    }

    public static void upload(Object owner, int level, int x, int y, int skipX, int skipY, int width, int height) {
        List<Integer> pixels = new ArrayList<>(width * height);
        for (int row = 0; row < height; row++) {
            for (int column = 0; column < width; column++) pixels.add(pixel(owner, skipX + column, skipY + row));
        }
        UPLOADS.add(new Upload(boundTexture, level, x, y, width, height, pixels));
    }

    public static void closeImage(Object owner) {
        check(IMAGES.remove(owner) != null, "image closed twice");
        closedImages++;
    }

    public static void bind(int texture) {
        boundTexture = texture;
    }

    public static void allocateTexture(int texture, int levels, int width, int height) {
        check(levels == MIPS - 1 && width == 64 && height == 64, "invalid atlas allocation");
        bind(texture);
    }

    public static int bound(int parameter) {
        check(parameter == 0x8069, "unexpected GL query");
        return boundTexture;
    }

    private static void clearMeasurements() {
        UPLOADS.clear();
        blendReads = 0;
        blendWrites = 0;
    }

    private static final class Layout {
        final String atlas, sprite, manager, image, quad, interpolation, gl, preparations;
        final String clear, cycle, register, registerTexture, animated, textures, blocks, bind, getSprite, reload, atlasMipLevel;
        final String mainImage, activeImage, framesX, framesY, originX, originY, metadata;
        final MethodInsnNode imageUpload, imageRead, imageWrite;
        final MethodInsnNode allocateTexture;
        final boolean preparationHasMipLevel;

        Layout(AtlasMappings names, AtlasPatch.Classes input) throws IOException {
            atlas = names.type(ATLAS);
            sprite = names.type(SPRITE);
            manager = names.type(MANAGER);
            gl = names.type(GL);
            String bindTexture = names.runtimeMember(gl, "_bindTexture", "(I)V");
            bind = bindTexture != null ? bindTexture : names.runtimeMember(gl, "bindTexture", "(I)V");
            quad = names.type("net/minecraft/client/renderer/block/model/BakedQuad");
            var atlasClass = node(input.read(atlas));
            var spriteClass = node(input.read(sprite));
            var blockId = atlasClass.fields.stream().filter(f -> (f.access & ACC_STATIC) != 0
                    && "LOCATION_BLOCKS".equals(names.member(atlas, f.name, f.desc)))
                    .findFirst().orElseThrow(() -> new AssertionError("missing block atlas identifier"));
            blocks = blockId.name;
            getSprite = names.runtimeMember(atlas, "getSprite", "(" + blockId.desc + ")L" + sprite + ";");
            var animation = atlasClass.methods.stream().filter(m -> m.desc.equals("()V")
                    && call(m, sprite, "()V") != null).findFirst().orElseThrow();
            cycle = animation.name;
            animated = access(animation, atlas, "Ljava/util/List;", 0);
            var removal = atlasClass.methods.stream().filter(m -> m.desc.equals("()V")
                    && call(m, "java/util/Map", "()V") != null
                    && call(m, "java/util/List", "()V") != null).findFirst().orElseThrow();
            clear = removal.name;
            textures = access(removal, atlas, "Ljava/util/Map;", 0);
            preparations = names.type(ATLAS + "$Preparations");
            String reloadDesc = "(L" + preparations + ";)V";
            reload = names.runtimeMember(atlas, "reload", reloadDesc);
            String textureUtil = names.type("com/mojang/blaze3d/platform/TextureUtil");
            allocateTexture = reload == null ? null : call(lookup(atlasClass, reload, reloadDesc), textureUtil, "(IIII)V");
            preparationHasMipLevel = reload != null && node(input.read(preparations)).methods.stream()
                    .anyMatch(m -> m.name.equals("<init>") && m.desc.equals("(Ljava/util/Set;IIILjava/util/List;)V"));
            atlasMipLevel = reload != null && !preparationHasMipLevel
                    ? access(lookup(atlasClass, reload, reloadDesc), atlas, "I", 0) : null;
            var registration = node(input.read(manager)).methods.stream()
                    .filter(m -> "register".equals(names.member(manager, m.name, m.desc))
                            && call(m, "java/util/Map", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") != null)
                    .findFirst().orElseThrow();
            register = registration.name;
            registerTexture = Type.getArgumentTypes(registration.desc)[1].getInternalName();
            MethodInsnNode advance = call(animation, sprite, "()V");
            var advanceMethod = lookup(spriteClass, advance.name, advance.desc);
            MethodInsnNode keyframe = call(advanceMethod, sprite, "(I)V");
            var keyframeMethod = lookup(spriteClass, keyframe.name, keyframe.desc);
            framesX = access(keyframeMethod, sprite, "[I", 0);
            framesY = access(keyframeMethod, sprite, "[I", 1);
            String interpolationName = names.type(SPRITE + "$InterpolationData");
            var child = input.read(interpolationName);
            interpolation = child == null ? null : interpolationName;
            metadata = fieldWithConstructor(input, spriteClass, "(Ljava/util/List;IIIZ)V");
            var transfer = spriteClass.methods.stream().filter(m -> m.desc.startsWith("(II[L")
                    && m.desc.endsWith(";)V")).findFirst().orElseThrow();
            image = transfer.desc.substring(5, transfer.desc.length() - 3);
            originX = access(transfer, sprite, "I", 0);
            originY = access(transfer, sprite, "I", 1);
            mainImage = access(keyframeMethod, sprite, "[L" + image + ";", 0);
            activeImage = interpolation == null ? spriteClass.fields.stream()
                    .filter(f -> f.desc.equals("[L" + image + ";") && !f.name.equals(mainImage))
                    .map(f -> f.name).findFirst().orElseThrow() : null;
            imageUpload = calls(transfer).stream().filter(m -> m.owner.equals(image)).findFirst().orElseThrow();
            ClassNode blend = child == null ? spriteClass : node(child);
            imageRead = blend.methods.stream().map(m -> call(m, image, "(II)I"))
                    .filter(m -> m != null).findFirst().orElseThrow();
            imageWrite = blend.methods.stream().map(m -> call(m, image, "(III)V"))
                    .filter(m -> m != null).findFirst().orElseThrow();
        }
    }

    private static final class Game extends URLClassLoader {
        final AtlasPatch.Classes input;
        final Layout layout;
        final Map<String, byte[]> patches;

        Game(Path path, AtlasPatch.Classes input, Layout layout, Map<String, byte[]> patches) throws IOException {
            super(new URL[] {path.toUri().toURL()});
            this.input = input;
            this.layout = layout;
            this.patches = patches;
        }

        Class<?> load(String name) throws ClassNotFoundException {
            return loadClass(name.replace('/', '.'));
        }

        @Override
        protected Class<?> findClass(String name) throws ClassNotFoundException {
            String owner = name.replace('.', '/');
            try {
                byte[] bytes = patches.containsKey(owner) ? patches.get(owner) : input.read(owner);
                if (bytes == null) throw new ClassNotFoundException(name);
                if (owner.equals(layout.image)) bytes = substituteImages(bytes, layout);
                if (owner.equals(layout.gl) || owner.equals(layout.atlas) || owner.equals(RENDER_SYSTEM)) {
                    bytes = substituteGl(bytes, layout);
                }
                return defineClass(name, bytes, 0, bytes.length);
            } catch (IOException error) {
                throw new ClassNotFoundException(name, error);
            }
        }
    }

    private static byte[] substituteImages(byte[] bytes, Layout layout) {
        var image = node(bytes);
        var widthHeight = image.methods.stream().filter(m -> m.name.equals("<init>")
                && m.desc.startsWith("(L") && m.desc.endsWith(";IIZ)V")).findFirst().orElseThrow();
        var writes = new ArrayList<FieldInsnNode>();
        for (var op : widthHeight.instructions) {
            if (op instanceof FieldInsnNode f && f.getOpcode() == PUTFIELD && f.desc.equals("I")) writes.add(f);
        }
        check(writes.size() >= 2, "image dimensions changed");
        var constructor = lookup(image, "<init>", "(IIZ)V");
        reset(constructor);
        constructor.visitVarInsn(ALOAD, 0);
        constructor.visitMethodInsn(INVOKESPECIAL, "java/lang/Object", "<init>", "()V", false);
        for (int axis = 0; axis < 2; axis++) {
            constructor.visitVarInsn(ALOAD, 0);
            constructor.visitVarInsn(ILOAD, axis + 1);
            constructor.instructions.add(writes.get(axis).clone(Map.of()));
        }
        delegate(constructor, "createImage", "(Ljava/lang/Object;II)V", 2, RETURN);
        delegate(reset(lookup(image, layout.imageRead.name, layout.imageRead.desc)), "readPixel",
                "(Ljava/lang/Object;II)I", 2, IRETURN);
        delegate(reset(lookup(image, layout.imageWrite.name, layout.imageWrite.desc)), "writePixel",
                "(Ljava/lang/Object;III)V", 3, RETURN);
        delegate(reset(lookup(image, layout.imageUpload.name, layout.imageUpload.desc)), "upload",
                "(Ljava/lang/Object;IIIIIII)V", 7, RETURN);
        delegate(reset(lookup(image, "close", "()V")), "closeImage", "(Ljava/lang/Object;)V", 0, RETURN);
        return write(image);
    }

    private static byte[] substituteGl(byte[] bytes, Layout layout) {
        ClassNode type = node(bytes);
        if (type.name.equals(layout.gl)) {
            reset(lookup(type, "<clinit>", "()V")).visitInsn(RETURN);
            var bind = reset(lookup(type, layout.bind, "(I)V"));
            bind.visitVarInsn(ILOAD, 0);
            bind.visitMethodInsn(INVOKESTATIC, SINK, "bind", "(I)V", false);
            bind.visitInsn(RETURN);
        } else if (type.name.equals(RENDER_SYSTEM)) {
            for (var method : type.methods) {
                if ((method.name.equals("isOnRenderThread") || method.name.equals("isOnRenderThreadOrInit"))
                        && method.desc.equals("()Z")) {
                    reset(method).visitInsn(ICONST_1);
                    method.visitInsn(IRETURN);
                }
            }
        } else {
            for (var method : type.methods) {
                for (var instruction : calls(method)) {
                    if (method.name.equals("bambooBoundTexture") && instruction.owner.equals("org/lwjgl/opengl/GL11")
                            && instruction.name.equals("glGetInteger") && instruction.desc.equals("(I)I")) {
                        instruction.owner = SINK;
                        instruction.name = "bound";
                    } else if (method.name.equals(layout.reload) && layout.allocateTexture != null
                            && ChunkLayerFinish.calls(instruction, layout.allocateTexture.owner,
                                    layout.allocateTexture.name, layout.allocateTexture.desc)) {
                        instruction.owner = SINK;
                        instruction.name = "allocateTexture";
                    }
                }
            }
        }
        return write(type);
    }

    private static void delegate(MethodNode method, String target, String desc, int arguments, int result) {
        method.visitVarInsn(ALOAD, 0);
        for (int i = 1; i <= arguments; i++) method.visitVarInsn(ILOAD, i);
        method.visitMethodInsn(INVOKESTATIC, SINK, target, desc, false);
        method.visitInsn(result);
    }

    private static MethodNode reset(MethodNode method) {
        method.instructions.clear();
        method.tryCatchBlocks.clear();
        method.localVariables = null;
        method.visibleLocalVariableAnnotations = null;
        method.invisibleLocalVariableAnnotations = null;
        return method;
    }

    private static String access(MethodNode m, String owner, String desc, int index) {
        var fields = new ArrayList<String>();
        for (var op : m.instructions) {
            if (op instanceof FieldInsnNode f && f.getOpcode() == GETFIELD && f.owner.equals(owner)
                    && f.desc.equals(desc) && !fields.contains(f.name)) fields.add(f.name);
        }
        return fields.get(index);
    }

    private static String fieldWithConstructor(AtlasPatch.Classes input, ClassNode type, String signature) throws IOException {
        for (var f : type.fields) {
            if (!f.desc.startsWith("L") || f.desc.startsWith("Ljava/")) continue;
            byte[] bytes = input.read(Type.getType(f.desc).getInternalName());
            if (bytes != null && node(bytes).methods.stream().anyMatch(m -> m.name.equals("<init>")
                    && m.desc.equals(signature))) {
                return f.name;
            }
        }
        throw new AssertionError("animation metadata field not found");
    }

    private static MethodInsnNode call(MethodNode m, String owner, String desc) {
        return calls(m).stream().filter(c -> c.owner.equals(owner) && c.desc.equals(desc)).findFirst().orElse(null);
    }

    private static boolean calls(ClassNode type, String owner, String name) {
        return type.methods.stream().flatMap(method -> calls(method).stream())
                .anyMatch(call -> call.owner.equals(owner) && call.name.equals(name));
    }

    private static List<MethodInsnNode> calls(MethodNode m) {
        var calls = new ArrayList<MethodInsnNode>();
        for (var op : m.instructions) if (op instanceof MethodInsnNode call) calls.add(call);
        return calls;
    }

    private static MethodNode lookup(ClassNode type, String name, String desc) {
        return type.methods.stream().filter(m -> m.name.equals(name) && m.desc.equals(desc))
                .findFirst().orElseThrow(() -> new AssertionError("missing method " + type.name + "." + name + desc));
    }

    private static Method method(Class<?> type, String name, Class<?>... parameters) throws Exception {
        Method method = type.getDeclaredMethod(name, parameters);
        method.setAccessible(true);
        return method;
    }

    private static Field field(Class<?> type, String name) throws Exception {
        Field field = type.getDeclaredField(name);
        field.setAccessible(true);
        return field;
    }

    private static Field onlyField(Class<?> type, java.util.function.Predicate<Field> filter) {
        Field field = optionalField(type, filter);
        check(field != null, "missing field on " + type);
        return field;
    }

    private static Field optionalField(Class<?> type, java.util.function.Predicate<Field> filter) {
        var fields = Arrays.stream(type.getDeclaredFields()).filter(filter).toList();
        check(fields.size() <= 1, "ambiguous fixture field on " + type);
        if (fields.isEmpty()) return null;
        Field field = fields.get(0);
        field.setAccessible(true);
        return field;
    }

    private static boolean hasConstructorWith(Class<?> type, Class<?> parameter) {
        return Arrays.stream(type.getDeclaredConstructors()).anyMatch(c -> c.getParameterCount() == 4
                && c.getParameterTypes()[3] == parameter);
    }

    private static Object construct(Class<?> type, Object... args) throws Exception {
        for (Constructor<?> constructor : type.getDeclaredConstructors()) {
            if (constructor.getParameterCount() != args.length) continue;
            Class<?>[] parameters = constructor.getParameterTypes();
            boolean matches = true;
            for (int i = 0; i < args.length; i++) {
                Class<?> param = parameters[i];
                Object arg = args[i];
                matches &= arg == null ? !param.isPrimitive() : param.isInstance(arg)
                        || (param == int.class && arg instanceof Integer) || (param == boolean.class && arg instanceof Boolean);
            }
            if (matches) {
                constructor.setAccessible(true);
                return constructor.newInstance(args);
            }
        }
        throw new AssertionError("no fixture constructor for " + type);
    }

    private static Object allocate(Class<?> type) throws Exception {
        Class<?> unsafe = Class.forName("sun.misc.Unsafe");
        return unsafe.getMethod("allocateInstance", Class.class).invoke(field(unsafe, "theUnsafe").get(null), type);
    }

    private static byte[] read(ZipFile zip, String owner) throws IOException {
        var entry = zip.getEntry(owner + ".class");
        if (entry == null) return null;
        try (var in = zip.getInputStream(entry)) {
            return in.readAllBytes();
        }
    }

    private static ClassNode node(byte[] bytes) {
        check(bytes != null, "missing fixture class");
        var node = new ClassNode();
        new ClassReader(bytes).accept(node, ClassReader.EXPAND_FRAMES);
        return node;
    }

    private static byte[] write(ClassNode node) {
        var writer = new ClassWriter(ClassWriter.COMPUTE_MAXS);
        node.accept(writer);
        return writer.toByteArray();
    }

    private static void check(boolean result, String message) {
        if (!result) throw new AssertionError(message);
    }
}

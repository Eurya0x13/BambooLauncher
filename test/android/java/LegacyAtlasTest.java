package dev.bamboo.legacy;

import static dev.bamboo.legacy.asm.Opcodes.ASM9;
import static dev.bamboo.legacy.asm.Opcodes.INVOKESTATIC;

import dev.bamboo.legacy.asm.ClassReader;
import dev.bamboo.legacy.asm.ClassVisitor;
import dev.bamboo.legacy.asm.ClassWriter;
import dev.bamboo.legacy.asm.MethodVisitor;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.IntBuffer;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;

public final class LegacyAtlasTest {
    private static final int[][] FIRST = {{0xAA000001}, {0xAA000002}};
    private static final int[][] LATEST = {{0xBB000003}, {0xBB000004}};
    private static final List<int[][]> ANIMATION_UPLOADS = new ArrayList<>();

    public static void main(String[] args) throws Exception {
        if (args.length == 0 || args.length % 2 != 0) {
            throw new IllegalArgumentException("Pass one or more pairs of vanilla client JAR and official SHA-1");
        }
        for (int i = 0; i < args.length; i += 2) {
            Path client = Path.of(args[i]);
            verifyClient(client, args[i + 1]);
            System.out.println(client.getFileName() + " atlas hooks verified");
        }
        testVisibility();
        testDisplayListVisibility();
        System.out.println("Legacy atlas bytecode, visibility, interpolation, mip replay and reload passed");
    }

    private static void verifyClient(Path client, String sha1) throws Exception {
        URL[] urls = {client.toUri().toURL()};
        try (URLClassLoader original = new URLClassLoader(urls)) {
            Map<String, byte[]> patched = LegacyAtlasPatch.prepare(client, sha1, original);
            boolean displayLists = client.getFileName().toString().equals("1.7.10.jar");
            assert (displayLists ? patched.size() == 5 : patched.size() == 10 || patched.size() == 11)
                    : patched.keySet();
            String animationSample = switch (client.getFileName().toString()) {
                case "1.8.9.jar" -> "bmi";
                case "1.12.2.jar" -> "cdq";
                default -> "";
            };
            try (URLClassLoader loader = testLoader(urls, patched, animationSample)) {
                int atlases = 0, sprites = 0, meshes = 0;
                for (String name : patched.keySet()) {
                    Class<?> type = Class.forName(name, false, loader);
                    type.getDeclaredMethods();
                    if (LegacyAtlas.Atlas.class.isAssignableFrom(type)) atlases++;
                    if (LegacyAtlas.Sprite.class.isAssignableFrom(type)) sprites++;
                    if (LegacyAtlas.Mesh.class.isAssignableFrom(type)) meshes++;
                }
                assert atlases == 1 && sprites == 1 && meshes == (displayLists ? 0 : 2);
                if (displayLists) loader.loadClass("blo").getDeclaredMethod("bamboo$rebuildLists", loader.loadClass("sv"));
                if (client.getFileName().toString().equals("1.8.9.jar")) verifyBakedQuad(loader);
                if (!animationSample.isEmpty()) {
                    try (URLClassLoader vanilla = testLoader(urls, Map.of(), animationSample)) {
                        verifyInterpolation(vanilla.loadClass(animationSample), loader.loadClass(animationSample),
                                animationSample.equals("bmi") ? "bnz" : "cfh");
                    }
                }
            }
            Path edited = Files.createTempFile("bamboo-atlas-test", ".jar");
            try {
                byte[] bytes = Files.readAllBytes(client);
                bytes[0] ^= 1;
                Files.write(edited, bytes);
                assert LegacyAtlasPatch.prepare(edited, sha1, original).isEmpty();
            } finally {
                Files.delete(edited);
            }
            String shadowedClass = patched.keySet().iterator().next();
            ClassLoader shadowed = new ClassLoader(original) {
                @Override
                public InputStream getResourceAsStream(String name) {
                    return name.equals(shadowedClass + ".class") ? new ByteArrayInputStream(new byte[0])
                            : super.getResourceAsStream(name);
                }
            };
            try {
                LegacyAtlasPatch.prepare(client, sha1, shadowed);
                throw new AssertionError("accepted an override from the classpath");
            } catch (IOException expected) {
                assert expected.getMessage().contains(shadowedClass);
            }
        }
    }

    private static URLClassLoader testLoader(URL[] urls, Map<String, byte[]> patches, String animationSample) {
        return new URLClassLoader(urls) {
            @Override
            protected Class<?> findClass(String name) throws ClassNotFoundException {
                byte[] definition = patches.get(name);
                if (definition == null) {
                    URL resource = findResource(name.replace('.', '/') + ".class");
                    if (resource == null) throw new ClassNotFoundException(name);
                    try (InputStream stream = resource.openStream()) {
                        definition = stream.readAllBytes();
                    } catch (IOException error) {
                        throw new ClassNotFoundException(name, error);
                    }
                }
                if (name.equals(animationSample)) definition = recordUploads(definition);
                return defineClass(name, definition, 0, definition.length);
            }
        };
    }

    private static byte[] recordUploads(byte[] sprite) {
        ClassReader reader = new ClassReader(sprite);
        ClassWriter writer = new ClassWriter(reader, 0);
        reader.accept(new ClassVisitor(ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String desc, String signature,
                    String[] exceptions) {
                return new MethodVisitor(ASM9, super.visitMethod(access, name, desc, signature, exceptions)) {
                    @Override
                    public void visitMethodInsn(int opcode, String owner, String call, String arguments, boolean itf) {
                        if (opcode == INVOKESTATIC && arguments.equals(LegacyAtlasLayout.UPLOAD)) {
                            super.visitMethodInsn(opcode, "dev/bamboo/legacy/LegacyAtlasTest", "recordAnimationUpload",
                                    arguments, false);
                        } else {
                            super.visitMethodInsn(opcode, owner, call, arguments, itf);
                        }
                    }
                };
            }
        }, 0);
        return writer.toByteArray();
    }

    public static void recordAnimationUpload(int[][] pixels, int width, int height, int x, int y,
            boolean linear, boolean clamp) {
        assert width == 2 && height == 2 && x == 48 && y == 64;
        assert !linear && !clamp;
        ANIMATION_UPLOADS.add(Arrays.stream(pixels).map(int[]::clone).toArray(int[][]::new));
    }

    private static void verifyInterpolation(Class<?> vanilla, Class<?> patched, String frameType) throws Exception {
        int[][] first = {{0x532B014C, 0xAA003310, 0xEE556677, 0x1120AA9F}, {0x4444CC55}};
        int[][] second = {{0xB0D31001, 0x6600D0FF, 0x11FF00BB, 0xEE207236}, {0x99556699}};
        var expected = new Animation(vanilla, frameType, first, second);
        var actual = new Animation(patched, frameType, first, second);
        var atlas = new RecordingAtlas() {
            @Override
            public void bambooUpload(int[][] pixels, int width, int height, int x, int y,
                    boolean linear, boolean clamp) {
                assert bound == 17;
                recordAnimationUpload(pixels, width, height, x, y, linear, clamp);
            }
        };
        LegacyAtlas.Sprite sprite = (LegacyAtlas.Sprite) actual.sprite;
        LegacyAtlas.rebuild(atlas, List.of(sprite), "interpolation-test");
        Mesh empty = meshUsing();
        Mesh visible = meshUsing(sprite);

        int[][] latest = null;
        for (int tick = 1; tick <= 8; tick++) {
            LegacyAtlas.drawMesh(empty);
            LegacyAtlas.beginTick(atlas, true);
            ANIMATION_UPLOADS.clear();
            expected.advance();
            assert ANIMATION_UPLOADS.size() == (tick >= 5 && tick <= 7 ? 0 : 1) : tick;
            if (!ANIMATION_UPLOADS.isEmpty()) latest = ANIMATION_UPLOADS.get(0);
            ANIMATION_UPLOADS.clear();
            actual.advance();
            LegacyAtlas.endTick(atlas);
            assert actual.frame.getInt(actual.sprite) == expected.frame.getInt(expected.sprite);
            assert actual.tick.getInt(actual.sprite) == expected.tick.getInt(expected.sprite);
            if (tick == 3) {
                assertOnlyAnimationUpload(latest);
            } else {
                assert ANIMATION_UPLOADS.isEmpty() : tick;
            }
            if (tick <= 2) assert actual.scratch.get(actual.sprite) == null : "hidden sprite blended pixels";
            if (tick == 2 || tick == 5) {
                // Tick 2 is a blend. Tick 5 repeats the texture index from the keyframe at tick 4.
                if (tick == 2) assert !Arrays.deepEquals(first, latest) && !Arrays.deepEquals(second, latest);
                else assert Arrays.deepEquals(second, latest);
                LegacyAtlas.drawMesh(visible);
                LegacyAtlas.drawMesh(visible);
                assertOnlyAnimationUpload(latest);
                assert atlas.bound == 23;
            }
        }

        // Tick 8 queued another blend. A reload gives that same sprite name new frame data.
        LegacyAtlas.invalidate(atlas);
        expected = new Animation(vanilla, frameType, second, first);
        actual = new Animation(patched, frameType, second, first);
        LegacyAtlas.rebuild(atlas, List.of((LegacyAtlas.Sprite) actual.sprite), "interpolation-reload");
        LegacyAtlas.drawMesh(visible);
        LegacyAtlas.useSprite(sprite);
        assert ANIMATION_UPLOADS.isEmpty();
        expected.advance();
        latest = ANIMATION_UPLOADS.get(0);
        ANIMATION_UPLOADS.clear();
        LegacyAtlas.beginTick(atlas, true);
        actual.advance();
        LegacyAtlas.endTick(atlas);
        assertOnlyAnimationUpload(latest);
        LegacyAtlas.invalidate(atlas);
    }

    private static void assertOnlyAnimationUpload(int[][] expected) {
        assert ANIMATION_UPLOADS.size() == 1;
        assert Arrays.deepEquals(expected, ANIMATION_UPLOADS.get(0));
    }

    private static final class Animation {
        final Object sprite;
        final Method update;
        final Field frame, tick, scratch;

        Animation(Class<?> type, String frameType, int[][] first, int[][] second) throws Exception {
            var constructor = type.getDeclaredConstructor(String.class);
            constructor.setAccessible(true);
            sprite = constructor.newInstance("test:animated");
            var frameEntry = type.getClassLoader().loadClass(frameType).getConstructor(int.class, int.class);
            Field metadata = spriteField(type, "k");
            var animation = metadata.getType().getConstructor(List.class, int.class, int.class, int.class,
                    boolean.class);
            metadata.set(sprite, animation.newInstance(List.of(frameEntry.newInstance(0, 4),
                    frameEntry.newInstance(1, 3), frameEntry.newInstance(1, 3)), 2, 2, 1, true));
            spriteField(type, "a").set(sprite, List.of(first, second));
            spriteField(type, "d").setInt(sprite, 48);
            spriteField(type, "e").setInt(sprite, 64);
            spriteField(type, "f").setInt(sprite, 2);
            spriteField(type, "g").setInt(sprite, 2);
            frame = spriteField(type, "h");
            tick = spriteField(type, "i");
            scratch = spriteField(type, "b");
            update = type.getMethod("j");
        }

        void advance() throws Exception {
            update.invoke(sprite);
        }

        private static Field spriteField(Class<?> type, String name) throws Exception {
            Field field = type.getDeclaredField(name);
            field.setAccessible(true);
            return field;
        }
    }

    private static void testDisplayListVisibility() {
        RecordingAtlas atlas = new RecordingAtlas();
        Sprite first = new Sprite();
        Sprite second = new Sprite();
        Sprite hidden = new Sprite();
        LegacyAtlas.rebuild(atlas, List.of(first, second, hidden), "list-test");
        compileList(1023, first);
        compileList(1024, second);
        IntBuffer range = IntBuffer.wrap(new int[] {42, 1023, 1024});
        range.position(1);
        range.limit(2);
        LegacyAtlas.drawDisplayLists(range);
        assert range.position() == 1 && range.limit() == 2;
        LegacyAtlas.beginTick(atlas, true);
        assert !defer(first, FIRST);
        assert defer(second, FIRST);
        assert defer(hidden, FIRST);
        LegacyAtlas.endTick(atlas);
        LegacyAtlas.drawDisplayLists(range);

        LegacyAtlas.beginTick(atlas, true);
        LegacyAtlas.endTick(atlas);
        // A rebuilt list must follow the replacement sprite. A sort can keep the same list name.
        compileList(1023, second);
        LegacyAtlas.drawDisplayLists(range);
        LegacyAtlas.drawDisplayLists(range);
        assert atlas.uploads.equals(List.<int[][]>of(FIRST));
        assert atlas.bound == 23;

        LegacyAtlas.beginDisplayList(1023);
        LegacyAtlas.useSprite(hidden);
        LegacyAtlas.abortMesh();
        LegacyAtlas.drawDisplayLists(range);
        assert atlas.uploads.equals(List.of(FIRST, FIRST));
        assert !defer(hidden, LATEST);

        compileList(1023, first);
        compileList(1024, second);
        LegacyAtlas.beginTick(atlas, true);
        LegacyAtlas.drawDisplayLists(range);
        LegacyAtlas.endTick(atlas);
        LegacyAtlas.beginTick(atlas, true);
        assert defer(hidden, LATEST);
        LegacyAtlas.deleteDisplayLists(1023, 2);
        range.limit(3);
        range.position(2);
        LegacyAtlas.drawDisplayLists(range);
        assert atlas.uploads.equals(List.of(FIRST, FIRST, LATEST));
        LegacyAtlas.invalidate(atlas);
        LegacyAtlas.rebuild(atlas, List.of(first, second, hidden), "list-reload");
        LegacyAtlas.drawDisplayLists(range);
        LegacyAtlas.beginTick(atlas, true);
        assert !defer(hidden, LATEST);
        LegacyAtlas.invalidate(atlas);
    }

    private static void compileList(int list, Sprite sprite) {
        LegacyAtlas.beginDisplayList(list);
        LegacyAtlas.useSprite(sprite);
        LegacyAtlas.finishDisplayList();
    }

    private static void verifyBakedQuad(ClassLoader loader) throws Exception {
        var spriteType = loader.loadClass("bmi");
        var newSprite = spriteType.getDeclaredConstructor(String.class);
        newSprite.setAccessible(true);
        var sprite = (LegacyAtlas.Sprite) newSprite.newInstance("test:original");
        var overlaySprite = (LegacyAtlas.Sprite) newSprite.newInstance("test:replacement");
        spriteType.getMethod("b", int.class).invoke(sprite, 16);
        spriteType.getMethod("c", int.class).invoke(sprite, 16);
        spriteType.getMethod("b", int.class).invoke(overlaySprite, 16);
        spriteType.getMethod("c", int.class).invoke(overlaySprite, 16);
        var setupUv = spriteType.getMethod("a", int.class, int.class, int.class, int.class, boolean.class);
        setupUv.invoke(sprite, 256, 256, 0, 0, false);
        setupUv.invoke(overlaySprite, 256, 256, 16, 0, false);

        var direction = loader.loadClass("cq");
        var part = loader.loadClass("bgi");
        var uv = loader.loadClass("bgk");
        Object down = direction.getEnumConstants()[0];
        Object partUv = uv.getConstructor(float[].class, int.class).newInstance(new float[] {0, 0, 16, 16}, 0);
        Object face = part.getConstructor(direction, int.class, String.class, uv)
                .newInstance(down, -1, "#texture", partUv);
        var vector = loader.loadClass("org.lwjgl.util.vector.Vector3f");
        var newVector = vector.getConstructor(float.class, float.class, float.class);
        var rotation = loader.loadClass("bor");
        var bakery = loader.loadClass("bgo");
        Object baked = bakery.getMethod("a", vector, vector, part, spriteType, direction, rotation,
                loader.loadClass("bgj"), boolean.class, boolean.class).invoke(bakery.getConstructor().newInstance(),
                newVector.newInstance(0f, 0f, 0f), newVector.newInstance(16f, 16f, 16f),
                face, sprite, down, rotation.getEnumConstants()[0], null, false, false);
        var quad = loader.loadClass("bgg");
        Object overlay = loader.loadClass("bgn").getConstructor(quad, spriteType).newInstance(baked, overlaySprite);
        assert quad.getMethod("bamboo$atlasSprite").invoke(baked) == sprite;
        assert quad.getMethod("bamboo$atlasSprite").invoke(overlay) == overlaySprite;

        var atlas = new RecordingAtlas();
        LegacyAtlas.rebuild(atlas, List.of(sprite, overlaySprite), "1.8.9");
        LegacyAtlas.drawMesh(meshUsing());
        LegacyAtlas.beginTick(atlas, true);
        assert LegacyAtlas.defer(sprite.bambooSpriteState(), FIRST, 16, 32, 48, 64, false, true);
        assert LegacyAtlas.defer(overlaySprite.bambooSpriteState(), LATEST, 16, 32, 48, 64, false, true);
        var vertexData = quad.getMethod("a");
        vertexData.invoke(overlay);
        assert atlas.uploads.size() == 1 && atlas.uploads.get(0) == LATEST;
        vertexData.invoke(baked);
        assert atlas.uploads.equals(List.of(LATEST, FIRST));
        LegacyAtlas.invalidate(atlas);
    }

    private static void testVisibility() throws Exception {
        RecordingAtlas atlas = new RecordingAtlas();
        Sprite visible = new Sprite();
        Sprite hidden = new Sprite();
        Sprite item = new Sprite();
        Sprite unseen = new Sprite();
        LegacyAtlas.rebuild(atlas, List.of(visible, hidden, item, unseen), "test");

        Mesh empty = meshUsing();
        Mesh terrain = new Mesh();
        Thread worker = new Thread(() -> LegacyAtlas.copyUsage(terrain, meshUsing(visible)));
        worker.start();
        worker.join();
        LegacyAtlas.beginTick(atlas, true);
        assert !defer(hidden, FIRST);
        LegacyAtlas.endTick(atlas);
        LegacyAtlas.drawMesh(terrain);
        assert atlas.uploads.isEmpty();

        LegacyAtlas.beginTick(atlas, true);
        assert !defer(visible, FIRST);
        assert defer(hidden, FIRST);
        assert defer(item, FIRST);
        LegacyAtlas.endTick(atlas);
        LegacyAtlas.drawMesh(terrain);
        assert atlas.uploads.isEmpty();

        LegacyAtlas.beginTick(atlas, true);
        assert defer(hidden, LATEST);
        assert defer(item, LATEST);
        LegacyAtlas.endTick(atlas);
        Mesh replacement = meshUsing(hidden, hidden);
        // The compiled replacement can exist before the VBO is uploaded.
        LegacyAtlas.drawMesh(terrain);
        assert atlas.uploads.isEmpty();
        LegacyAtlas.copyUsage(terrain, replacement);
        LegacyAtlas.drawMesh(terrain);
        LegacyAtlas.drawMesh(terrain);
        assert atlas.uploads.size() == 1 && atlas.uploads.get(0) == LATEST;
        assert atlas.bound == 23;
        LegacyAtlas.useSprite(item);
        assert atlas.uploads.equals(List.of(LATEST, LATEST));
        assert atlas.bound == 23;

        LegacyAtlas.beginTick(atlas, true);
        assert defer(unseen, FIRST);
        assert !defer(hidden, FIRST);
        assert !defer(item, FIRST);
        LegacyAtlas.endTick(atlas);
        Mesh unknown = new Mesh();
        LegacyAtlas.beginMesh();
        LegacyAtlas.useSprite(null);
        LegacyAtlas.finishMesh(unknown);
        LegacyAtlas.drawMesh(unknown);
        assert atlas.uploads.size() == 3;
        assert atlas.uploads.get(2) == FIRST;
        assert atlas.bound == 23;
        LegacyAtlas.drawMesh(empty);
        LegacyAtlas.beginTick(atlas, true);
        assert !defer(visible, FIRST);
        LegacyAtlas.endTick(atlas);

        LegacyAtlas.drawMesh(empty);
        LegacyAtlas.beginTick(atlas, true);
        assert defer(hidden, FIRST);
        LegacyAtlas.endTick(atlas);
        LegacyAtlas.drawMesh(empty);
        LegacyAtlas.beginTick(atlas, false);
        // A vanilla update supersedes a deferred mip and is allowed straight through.
        assert !defer(hidden, LATEST);
        LegacyAtlas.endTick(atlas);
        assert atlas.uploads.size() == 3;

        LegacyAtlas.drawMesh(empty);
        LegacyAtlas.beginTick(atlas, true);
        assert defer(hidden, LATEST);
        LegacyAtlas.endTick(atlas);
        LegacyAtlas.invalidate(atlas);
        LegacyAtlas.rebuild(atlas, List.of(new Sprite()), "test");
        LegacyAtlas.drawMesh(terrain);
        LegacyAtlas.useSprite(hidden);
        assert atlas.uploads.size() == 3;
        LegacyAtlas.invalidate(atlas);
    }

    private static boolean defer(Sprite sprite, int[][] mips) {
        return LegacyAtlas.defer(sprite.state, mips, 16, 32, 48, 64, false, true);
    }

    private static Mesh meshUsing(LegacyAtlas.Sprite... sprites) {
        LegacyAtlas.beginMesh();
        for (LegacyAtlas.Sprite sprite : sprites) LegacyAtlas.useSprite(sprite);
        Mesh mesh = new Mesh();
        LegacyAtlas.finishMesh(mesh);
        return mesh;
    }

    private static class RecordingAtlas implements LegacyAtlas.Atlas {
        final List<int[][]> uploads = new ArrayList<>();
        int bound = 23;

        public int bambooTexture() { return 17; }
        public int bambooBoundTexture() { return bound; }
        public void bambooBindTexture(int texture) { bound = texture; }

        public void bambooUpload(int[][] mipmaps, int width, int height, int x, int y,
                boolean linear, boolean clamp) {
            assert bound == 17;
            assert width == 16 && height == 32 && x == 48 && y == 64;
            assert !linear && clamp;
            uploads.add(mipmaps);
        }
    }

    private static final class Sprite implements LegacyAtlas.Sprite {
        LegacyAtlas.SpriteState state;
        public LegacyAtlas.SpriteState bambooSpriteState() { return state; }
        public void bambooSpriteState(LegacyAtlas.SpriteState state) { this.state = state; }
    }

    private static final class Mesh implements LegacyAtlas.Mesh {
        LegacyAtlas.Usage usage;
        public LegacyAtlas.Usage bambooAtlasUsage() { return usage; }
        public void bambooAtlasUsage(LegacyAtlas.Usage usage) { this.usage = usage; }
    }
}

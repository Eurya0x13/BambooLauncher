package dev.bamboo.legacy;

import java.nio.IntBuffer;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Visibility and deferred mip uploads for block atlases with a sprite-owned animation clock.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc1.21.4-0.6.13/common/src/main/java/net/caffeinemc/mods/sodium/mixin/features/textures/animations/tracking/SpriteContentsTickerMixin.java">Sodium's visibility check before interpolation</a>
 */
public final class LegacyAtlas {
    public interface Texture {
        int bambooTexture();
        int bambooBoundTexture();
        void bambooBindTexture(int texture);
    }

    public interface Atlas extends Texture {
        void bambooUpload(int[][] mipmaps, int width, int height, int x, int y,
                boolean linear, boolean clamp);
    }

    public interface NativeTexture extends Texture {
        List<? extends Sprite> bambooAnimatedSprites();
    }

    public interface Sprite {
        SpriteState bambooSpriteState();
        void bambooSpriteState(SpriteState state);
    }

    public interface InterpolatedSprite extends Sprite {
        void bambooInterpolate(double weight, int[][] first, int[][] second);
    }

    public interface NativeSprite extends Sprite {
        void bambooUploadNativeFrame(int frame);
    }

    public interface NativeInterpolation {
        void bambooInterpolateNative(double weight, int first, int second);
    }

    public interface Mesh {
        Usage bambooAtlasUsage();
        void bambooAtlasUsage(Usage usage);
    }

    public static final class SpriteState {
        private final Generation generation;
        private long lastUse = Long.MIN_VALUE;
        private int[][] pending;
        private InterpolatedSprite interpolator;
        private int[][] nextMipmaps;
        private NativeSprite nativeSprite;
        private NativeInterpolation nativeInterpolator;
        private int firstFrame, nextFrame;
        private double weight;
        private int width, height, x, y;
        private boolean linear, clamp;

        private SpriteState(Generation generation) {
            this.generation = generation;
        }

        private void clearUpload() {
            if (hasUpload()) {
                pending = null;
                interpolator = null;
                nextMipmaps = null;
                nativeSprite = null;
                nativeInterpolator = null;
                generation.pendingCount--;
            }
        }

        private boolean hasUpload() {
            return pending != null || nativeSprite != null || nativeInterpolator != null;
        }

        private void queue() {
            if (!hasUpload()) generation.pendingCount++;
            if (generation.deferred++ == 0) {
                System.err.println("Bamboo atlas " + generation.version + ": deferred animated uploads active");
            }
        }

        private void upload() {
            if (nativeSprite != null) {
                nativeSprite.bambooUploadNativeFrame(firstFrame);
            } else if (nativeInterpolator != null) {
                nativeInterpolator.bambooInterpolateNative(weight, firstFrame, nextFrame);
            } else if (interpolator == null) {
                ((Atlas) generation.atlas).bambooUpload(pending, width, height, x, y, linear, clamp);
            } else {
                interpolator.bambooInterpolate(weight, pending, nextMipmaps);
            }
            clearUpload();
            generation.replayed++;
        }
    }

    public static final class Usage {
        private final Generation generation;
        private SpriteState[] sprites;
        private long lastDraw = -1;

        private Usage(Generation generation, SpriteState[] sprites) {
            this.generation = generation;
            this.sprites = sprites;
        }
    }

    private static final class Generation {
        final Texture atlas;
        final String version;
        Thread renderThread = Thread.currentThread();
        final SpriteState[] sprites;
        final Usage empty;
        ListUsage lists;
        long tick;
        int pendingCount;
        boolean sawTrackedDraw, sawUnknown, defer;
        long deferred, replayed;

        Generation(Texture atlas, List<? extends Sprite> animated, String version) {
            this.atlas = atlas;
            this.version = version;
            sprites = new SpriteState[animated.size()];
            empty = new Usage(this, new SpriteState[0]);
            for (int i = 0; i < sprites.length; i++) {
                sprites[i] = new SpriteState(this);
                animated.get(i).bambooSpriteState(sprites[i]);
            }
        }
    }

    private static final class Build {
        final Generation generation;
        final int list;
        Mesh mesh;
        Usage pendingUsage;
        Set<SpriteState> sprites;
        boolean unknown;

        Build(Generation generation, int list) {
            this.generation = generation;
            this.list = list;
        }

        void use(SpriteState sprite) {
            if (sprite.generation != generation) {
                unknown = true;
            } else {
                if (sprites == null) sprites = Collections.newSetFromMap(new IdentityHashMap<>());
                sprites.add(sprite);
            }
        }
    }

    // Chunk list names are allocated in contiguous ranges. Cache the last page
    // so a batch of nearby chunks does not hash or box each list name.
    private static final class ListUsage {
        private static final int PAGE_BITS = 10;
        private static final int PAGE_SIZE = 1 << PAGE_BITS;
        private final Map<Integer, Usage[]> pages = new HashMap<>();
        private int pageNumber = -1;
        private Usage[] page;

        private Usage[] page(int name) {
            int number = name >>> PAGE_BITS;
            if (pageNumber != number) {
                page = pages.get(number);
                pageNumber = number;
            }
            return page;
        }

        Usage get(int name) {
            Usage[] values = page(name);
            return values == null ? null : values[name & (PAGE_SIZE - 1)];
        }

        void put(int name, Usage usage) {
            Usage[] values = page(name);
            if (values == null) {
                if (usage == null) return;
                values = new Usage[PAGE_SIZE];
                pages.put(pageNumber, values);
                page = values;
            }
            values[name & (PAGE_SIZE - 1)] = usage;
        }

        void remove(int first, int count) {
            if (count <= 0) return;
            long start = Integer.toUnsignedLong(first);
            long end = start + count;
            Iterator<Map.Entry<Integer, Usage[]>> entries = pages.entrySet().iterator();
            while (entries.hasNext()) {
                Map.Entry<Integer, Usage[]> entry = entries.next();
                long pageStart = (long) entry.getKey() << PAGE_BITS;
                long from = Math.max(start, pageStart);
                long to = Math.min(end, pageStart + PAGE_SIZE);
                if (from >= to) continue;
                if (to - from == PAGE_SIZE) {
                    entries.remove();
                } else {
                    Arrays.fill(entry.getValue(), (int) (from - pageStart), (int) (to - pageStart), null);
                }
            }
            pageNumber = -1;
            page = null;
        }
    }

    private static final boolean STATS = Boolean.getBoolean("bamboo.terrain.stats");
    private static final ThreadLocal<Build> BUILD = new ThreadLocal<>();
    private static volatile Generation current;
    private static NativeTexture nativeAtlas;

    private LegacyAtlas() {}

    public static void invalidate(Atlas atlas) {
        invalidateTexture(atlas);
    }

    public static void invalidateNative(NativeTexture atlas) {
        invalidateTexture(atlas);
    }

    private static void invalidateTexture(Texture atlas) {
        Generation generation = current;
        if (generation != null && generation.atlas == atlas) {
            current = null;
            for (SpriteState sprite : generation.sprites) sprite.clearUpload();
        }
    }

    public static void rebuild(Atlas atlas, List<? extends Sprite> animated, String version) {
        current = new Generation(atlas, animated, version);
    }

    public static void beginTick(Atlas atlas, boolean trackingEnabled) {
        beginTextureTick(atlas, trackingEnabled);
    }

    private static void beginTextureTick(Texture atlas, boolean trackingEnabled) {
        Generation generation = current;
        if (generation == null || generation.atlas != atlas) return;
        generation.tick++;
        generation.defer = trackingEnabled && generation.sawTrackedDraw && !generation.sawUnknown;
        generation.sawTrackedDraw = false;
        generation.sawUnknown = false;
    }

    public static void endTick(Atlas atlas) {
        endTextureTick(atlas);
    }

    private static void endTextureTick(Texture atlas) {
        Generation generation = current;
        if (generation == null || generation.atlas != atlas) return;
        if (!generation.defer) flush(generation, generation.sprites);
        if (STATS && generation.tick % 200 == 0) {
            System.err.println("Bamboo atlas " + generation.version + ": sprites=" + generation.sprites.length
                    + " deferred=" + generation.deferred + " replayed=" + generation.replayed
                    + " pending=" + generation.pendingCount);
        }
    }

    public static boolean defer(SpriteState sprite, int[][] mipmaps, int width, int height,
            int x, int y, boolean linear, boolean clamp) {
        if (!canDefer(sprite) || mipmaps == null) return false;
        sprite.queue();
        sprite.pending = mipmaps;
        sprite.interpolator = null;
        sprite.nextMipmaps = null;
        sprite.width = width;
        sprite.height = height;
        sprite.x = x;
        sprite.y = y;
        sprite.linear = linear;
        sprite.clamp = clamp;
        return true;
    }

    public static void interpolate(InterpolatedSprite source, double weight, int[][] first, int[][] second) {
        SpriteState sprite = source.bambooSpriteState();
        if (canDefer(sprite) && first != null && second != null) {
            // Capture the validated phase. A later tick may advance without changing the texture.
            sprite.queue();
            sprite.pending = first;
            sprite.interpolator = source;
            sprite.nextMipmaps = second;
            sprite.weight = weight;
        } else {
            source.bambooInterpolate(weight, first, second);
        }
    }

    public static void selectNative(Object location, Object texture, Object blockLocation) {
        if (!blockLocation.equals(location)) return;
        NativeTexture next = texture instanceof NativeTexture ? (NativeTexture) texture : null;
        if (nativeAtlas != next) {
            invalidateNative(nativeAtlas);
            nativeAtlas = next;
            prepareNative(next);
        }
    }

    public static void prepareNative(NativeTexture atlas) {
        if (atlas != null && atlas == nativeAtlas && current == null) {
            current = new Generation(atlas, atlas.bambooAnimatedSprites(), "native image");
        }
    }

    public static void beginNativeTick(NativeTexture atlas, boolean trackingEnabled) {
        prepareNative(atlas);
        Generation generation = current;
        if (generation != null && generation.atlas == atlas && generation.tick == 0) {
            generation.renderThread = Thread.currentThread();
        }
        beginTextureTick(atlas, trackingEnabled);
    }

    public static void endNativeTick(NativeTexture atlas) {
        endTextureTick(atlas);
    }

    public static void uploadNativeFrame(NativeSprite source, int frame) {
        SpriteState sprite = source.bambooSpriteState();
        if (!canDefer(sprite)) {
            source.bambooUploadNativeFrame(frame);
            return;
        }
        sprite.queue();
        sprite.nativeSprite = source;
        sprite.nativeInterpolator = null;
        sprite.firstFrame = frame;
    }

    public static void interpolateNative(Sprite source, NativeInterpolation interpolation,
            double weight, int first, int second) {
        SpriteState sprite = source.bambooSpriteState();
        if (!canDefer(sprite)) {
            interpolation.bambooInterpolateNative(weight, first, second);
            return;
        }
        sprite.queue();
        sprite.nativeSprite = null;
        sprite.nativeInterpolator = interpolation;
        sprite.weight = weight;
        sprite.firstFrame = first;
        sprite.nextFrame = second;
    }

    private static boolean canDefer(SpriteState sprite) {
        Generation generation = current;
        if (sprite == null || sprite.generation != generation
                || Thread.currentThread() != generation.renderThread) return false;
        if (!generation.defer || sprite.lastUse >= generation.tick - 1) {
            sprite.clearUpload();
            return false;
        }
        return true;
    }

    public static void beginMesh() {
        beginMesh(null);
    }

    public static void beginMesh(Mesh mesh) {
        Generation generation = current;
        if (generation != null) {
            Build build = new Build(generation, 0);
            build.mesh = mesh;
            BUILD.set(build);
        }
    }

    public static void captureMesh(Mesh drawState) {
        Build build = BUILD.get();
        if (build == null || build.list != 0) return;
        if (build.pendingUsage == null) build.pendingUsage = new Usage(build.generation, null);
        drawState.bambooAtlasUsage(build.pendingUsage);
    }

    public static void beginMeshResort(Mesh source) {
        Generation generation = current;
        Usage usage = source.bambooAtlasUsage();
        if (generation == null || usage == null || usage.generation != generation) return;
        Build build = new Build(generation, 0);
        build.pendingUsage = usage;
        BUILD.set(build);
    }

    public static void finishMesh() {
        Build build = BUILD.get();
        finishMesh(build == null ? null : build.mesh);
    }

    public static void finishMesh(Mesh mesh) {
        Build build = BUILD.get();
        abortMesh();
        Usage usage = finishUsage(build);
        if (mesh != null && usage != null) mesh.bambooAtlasUsage(usage);
    }

    public static void abortMesh() {
        BUILD.remove();
    }

    public static void copyUsage(Mesh destination, Mesh source) {
        destination.bambooAtlasUsage(source.bambooAtlasUsage());
    }

    public static void drawMesh(Mesh mesh) {
        Generation generation = current;
        if (generation == null) return;
        drawUsage(generation, mesh == null ? null : mesh.bambooAtlasUsage());
    }

    public static void beginDisplayList(int name) {
        Generation generation = current;
        if (name == 0 || generation == null || Thread.currentThread() != generation.renderThread) return;
        if (generation.lists == null) generation.lists = new ListUsage();
        generation.lists.put(name, null);
        BUILD.set(new Build(generation, name));
    }

    public static void finishDisplayList() {
        Build build = BUILD.get();
        abortMesh();
        if (build != null && build.list != 0 && build.generation == current) {
            build.generation.lists.put(build.list, finishUsage(build));
        }
    }

    public static void deleteDisplayLists(int first, int count) {
        Generation generation = current;
        if (generation != null && generation.lists != null && Thread.currentThread() == generation.renderThread) {
            generation.lists.remove(first, count);
        }
    }

    public static void drawDisplayLists(IntBuffer names) {
        Generation generation = current;
        if (generation == null || Thread.currentThread() != generation.renderThread) return;
        for (int i = names.position(), end = names.limit(); i < end; i++) {
            Usage usage = generation.lists == null ? null : generation.lists.get(names.get(i));
            if (!drawUsage(generation, usage)) return;
        }
    }

    private static Usage finishUsage(Build build) {
        if (build == null || build.unknown) return null;
        if (build.pendingUsage != null) {
            build.pendingUsage.sprites = build.sprites == null ? build.generation.empty.sprites
                    : build.sprites.toArray(new SpriteState[0]);
            return build.pendingUsage;
        }
        return build.sprites == null ? build.generation.empty
                : new Usage(build.generation, build.sprites.toArray(new SpriteState[0]));
    }

    private static boolean drawUsage(Generation generation, Usage usage) {
        if (usage == null || usage.sprites == null || usage.generation != generation) {
            useUnknownMesh();
            return false;
        }
        generation.sawTrackedDraw = true;
        if (usage.lastDraw == generation.tick) return true;
        for (SpriteState sprite : usage.sprites) sprite.lastUse = generation.tick;
        flush(generation, usage.sprites);
        usage.lastDraw = generation.tick;
        return true;
    }

    public static void useUnknownMesh() {
        Generation generation = current;
        if (generation == null) return;
        generation.sawUnknown = true;
        generation.defer = false;
        flush(generation, generation.sprites);
    }

    public static void useSprite(Sprite sprite) {
        if (sprite != null) {
            use(sprite.bambooSpriteState());
            return;
        }
        // A quad without a known sprite may sample any part of the atlas.
        Build build = BUILD.get();
        if (build != null) {
            build.unknown = true;
        } else {
            Generation generation = current;
            if (generation != null && Thread.currentThread() == generation.renderThread) useUnknownMesh();
        }
    }

    public static void use(SpriteState sprite) {
        if (sprite == null) return;
        Build build = BUILD.get();
        if (build != null) {
            build.use(sprite);
            return;
        }
        Generation generation = current;
        if (sprite.generation != generation || Thread.currentThread() != generation.renderThread) return;
        sprite.lastUse = generation.tick;
        if (sprite.hasUpload()) {
            int previous = bind(generation);
            try {
                sprite.upload();
            } finally {
                generation.atlas.bambooBindTexture(previous);
            }
        }
    }

    private static void flush(Generation generation, SpriteState[] sprites) {
        if (generation.pendingCount == 0) return;
        for (int i = 0; i < sprites.length; i++) {
            if (!sprites[i].hasUpload()) continue;
            int previous = bind(generation);
            try {
                for (; i < sprites.length; i++) {
                    if (sprites[i].hasUpload()) sprites[i].upload();
                }
            } finally {
                generation.atlas.bambooBindTexture(previous);
            }
            return;
        }
    }

    private static int bind(Generation generation) {
        int previous = generation.atlas.bambooBoundTexture();
        generation.atlas.bambooBindTexture(generation.atlas.bambooTexture());
        return previous;
    }
}

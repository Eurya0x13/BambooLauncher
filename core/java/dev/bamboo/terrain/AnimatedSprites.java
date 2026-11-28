package dev.bamboo.terrain;

import java.util.Collections;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Set;

/** Tracks the block-atlas textures actually referenced by known section meshes and direct draws. */
public final class AnimatedSprites {
    public interface Section {
        Sprite[] bambooVisibleSprites();
    }

    public static final class Sprite {
        final long generation = atlasGeneration;
        long lastUse = Long.MIN_VALUE;
        long refreshedAt = Long.MIN_VALUE;
        boolean ready;
        boolean needsUpload;
        long drawnAt = Long.MIN_VALUE;
        Set<Object> drawnMips;
    }

    public static final Sprite[] EMPTY = new Sprite[0];
    private static final ThreadLocal<Set<Sprite>> COMPILING = new ThreadLocal<>();
    private static final boolean STATS = Boolean.getBoolean("bamboo.terrain.stats");
    private static List<?> sections;
    private static Thread renderThread;
    private static long tick;
    private static volatile long atlasGeneration;
    private static boolean blockAtlas;
    private static boolean canCull;
    private static Sprite current;
    private static boolean hidden;
    private static boolean uploaded;
    private static long draws, deferred, refreshed, duplicates;

    private AnimatedSprites() {}

    public static Sprite register(Object atlas, Object blocks) {
        return blocks.equals(atlas) ? new Sprite() : null;
    }

    public static void buildStart() {
        COMPILING.set(Collections.newSetFromMap(new IdentityHashMap<>()));
    }

    public static Sprite[] buildEnd() {
        Set<Sprite> sprites = COMPILING.get();
        COMPILING.remove();
        return sprites == null || sprites.isEmpty() ? EMPTY : sprites.toArray(EMPTY);
    }

    public static void buildAborted() {
        COMPILING.remove();
    }

    public static void mark(Sprite sprite) {
        if (sprite == null) {
            return;
        }
        Set<Sprite> sprites = COMPILING.get();
        if (sprites != null) {
            sprites.add(sprite);
        } else if (Thread.currentThread() == renderThread) {
            sprite.lastUse = tick;
        }
    }

    public static void seenSections(List<?> visible) {
        sections = visible;
    }

    public static void reload(Object atlas, Object blocks) {
        if (blocks.equals(atlas)) {
            atlasGeneration++;
            sections = null;
            canCull = false;
            end();
            draws = deferred = refreshed = duplicates = 0;
            if (STATS) System.err.println("Bamboo atlas: resource reload generation=" + atlasGeneration);
        }
    }

    public static void begin(Object atlas, Object blocks) {
        blockAtlas = blocks.equals(atlas);
        if (!blockAtlas) {
            return;
        }
        renderThread = Thread.currentThread();
        tick++;
        canCull = sections != null && !sections.isEmpty();
        if (!canCull) {
            return;
        }
        for (int i = 0; i < sections.size(); i++) {
            Sprite[] sprites = sections.get(i) instanceof Section section ? section.bambooVisibleSprites() : null;
            if (sprites == null) {
                // An unknown drawable section can refer to any sprite.
                canCull = false;
                break;
            }
            for (Sprite sprite : sprites) {
                if (sprite.generation != atlasGeneration) {
                    canCull = false;
                    return;
                }
                sprite.lastUse = tick;
            }
        }
    }

    public static void enter(Sprite sprite) {
        current = blockAtlas ? sprite : null;
        // The prior frame can have used a sprite outside the section meshes.
        hidden = current != null && canCull && current.lastUse < tick - 1;
        uploaded = false;
    }

    public static boolean canUpload() {
        return !hidden;
    }

    public static void didUpload() {
        if (current != null && Thread.currentThread() == renderThread) {
            uploaded = true;
        }
    }

    public static boolean needsRefresh() {
        return current != null && current.needsUpload && !hidden && !uploaded;
    }

    public static boolean shouldDraw(boolean dirty, Sprite sprite) {
        if (sprite == null || !blockAtlas || sprite.generation != atlasGeneration) return dirty;
        if (sprite.ready && canCull && sprite.lastUse < tick - 1) {
            sprite.needsUpload |= dirty;
            if (STATS && dirty) deferred++;
            return false;
        }
        if (sprite.needsUpload) {
            sprite.needsUpload = false;
            sprite.refreshedAt = tick;
            if (STATS) refreshed++;
        }
        // Each mip level queries the same animation state in this tick.
        return dirty || sprite.refreshedAt == tick;
    }

    public static void animationTick(Sprite sprite, int frame, int frameCount) {
        // Keep the initial animation cycle, including after a resource reload.
        if (sprite != null && frame == frameCount - 1) sprite.ready = true;
    }

    public static void drew(Sprite sprite, Object mip) {
        if (!blockAtlas || sprite == null || sprite.generation != atlasGeneration) return;
        draws++;
        if (sprite.drawnMips == null) sprite.drawnMips = Collections.newSetFromMap(new IdentityHashMap<>());
        if (sprite.drawnAt != tick) {
            sprite.drawnMips.clear();
            sprite.drawnAt = tick;
        }
        if (!sprite.drawnMips.add(mip)) duplicates++;
    }

    public static void leave() {
        if (current != null) {
            current.needsUpload = hidden;
        }
        current = null;
        hidden = false;
    }

    public static void end() {
        leave();
        if (blockAtlas && STATS && tick % 40 == 0) {
            System.err.println("Bamboo atlas: generation=" + atlasGeneration + " tick=" + tick
                    + " mipDraws=" + draws + " deferred=" + deferred + " refreshed=" + refreshed + " duplicate=" + duplicates);
        }
        blockAtlas = false;
    }
}

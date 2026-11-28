package dev.bamboo.terrain;

import java.util.function.BiConsumer;
import java.util.function.BiFunction;

/** Bootstrap-visible bridge for ModLauncher's isolated Java module layers. */
public final class NeoForgeBridge {
    private record Game(ClassLoader loader, BiFunction<String, byte[], byte[]> patch) {}
    private static volatile BiConsumer<ModuleLayer, Class<?>> start;
    private static volatile Game game;

    private NeoForgeBridge() {}

    public static void install(BiConsumer<ModuleLayer, Class<?>> beforeStart) {
        start = beforeStart;
    }

    public static void publish(ClassLoader loader, BiFunction<String, byte[], byte[]> patch) {
        game = new Game(loader, patch);
    }

    public static void beforeStart(ModuleLayer layer, Class<?> fml) {
        start.accept(layer, fml);
    }

    public static byte[] beforeTransform(ClassLoader loader, byte[] bytes, String name) {
        Game active = game;
        return active != null && active.loader == loader ? active.patch.apply(name, bytes) : bytes;
    }
}

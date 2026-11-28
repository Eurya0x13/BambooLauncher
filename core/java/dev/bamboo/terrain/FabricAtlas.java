package dev.bamboo.terrain;

import java.nio.file.Path;
import java.util.List;
import java.util.function.BiConsumer;
import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.loader.impl.game.minecraft.MinecraftGameProvider;
import net.fabricmc.loader.impl.launch.FabricLauncher;
import net.fabricmc.loader.impl.lib.tinyremapper.TinyRemapper;
import net.fabricmc.loader.impl.lib.tinyremapper.TinyUtils;
import net.fabricmc.loader.impl.util.log.LogCategory;
import net.fabricmc.loader.impl.util.log.TinyRemapperLoggerAdapter;

final class FabricAtlas {
    private FabricAtlas() {}

    static boolean modLoaded(String id) {
        return FabricLoader.getInstance().isModLoaded(id);
    }

    static KnotAtlas.Pipeline pipeline(Object launcher, Object provider) {
        Object input = FabricLoader.getInstance().getObjectShare().get("fabric-loader:inputGameJar");
        if (!(input instanceof Path original) || !(provider instanceof MinecraftGameProvider game)
                || !(launcher instanceof FabricLauncher boot)) return null;
        return new KnotAtlas.Pipeline(original, List.of(game.getGameJar()), boot.getTargetClassLoader(),
                game.getEntrypointTransformer(), helpers -> boot.addToClassPath(helpers,
                        "dev.bamboo.terrain.AnimatedSprites", "dev.bamboo.terrain.CubeCornerScratch",
                        "dev.bamboo.terrain.TerrainFaceCulling"),
                (patch, output) -> remap(boot, original, patch, output));
    }

    private static void remap(FabricLauncher boot, Path original, Path patch, BiConsumer<String, byte[]> output) {
        TinyRemapper remapper = TinyRemapper.newRemapper(new TinyRemapperLoggerAdapter(LogCategory.GAME_REMAP))
                .withMappings(TinyUtils.createMappingProvider(boot.getMappingConfiguration().getMappings(),
                        "official", boot.getTargetNamespace()))
                .rebuildSourceFilenames(true).build();
        try {
            remapper.readInputsAsync(null, patch).join();
            remapper.readClassPathAsync(original).join();
            remapper.apply(output);
        } finally {
            remapper.finish();
        }
    }
}

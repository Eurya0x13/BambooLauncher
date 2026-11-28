package dev.bamboo.terrain;

import java.io.IOException;
import java.nio.file.Path;
import java.util.List;
import java.util.function.BiConsumer;
import org.quiltmc.loader.api.QuiltLoader;
import org.quiltmc.loader.impl.game.minecraft.MinecraftGameProvider;
import org.quiltmc.loader.impl.launch.common.QuiltLauncher;
import org.quiltmc.loader.impl.lib.tinyremapper.TinyRemapper;
import org.quiltmc.loader.impl.lib.tinyremapper.TinyUtils;

final class QuiltAtlas {
    private QuiltAtlas() {}

    static boolean modLoaded(String id) {
        return QuiltLoader.isModLoaded(id);
    }

    static byte[] preMixinInput(Object launcher, String owner) throws IOException {
        return ((QuiltLauncher) launcher).getClassByteArray(owner.replace('/', '.'), true);
    }

    static KnotAtlas.Pipeline pipeline(Object launcher, Object provider) {
        if (!(provider instanceof MinecraftGameProvider game) || !(launcher instanceof QuiltLauncher boot)) return null;
        List<Path> originals = game.getGameJars("official");
        List<Path> mapped = game.getGameJars(boot.getTargetNamespace());
        if (originals == null || originals.isEmpty() || mapped == null || mapped.isEmpty()) return null;
        return new KnotAtlas.Pipeline(originals.get(0), mapped, boot.getTargetClassLoader(),
                game.getEntrypointTransformer(), helpers -> boot.addToClassPath(helpers,
                        "dev.bamboo.terrain.AnimatedSprites", "dev.bamboo.terrain.CubeCornerScratch",
                        "dev.bamboo.terrain.TerrainFaceCulling"),
                (patch, output) -> remap(boot, originals, patch, output));
    }

    private static void remap(QuiltLauncher boot, List<Path> originals, Path patch, BiConsumer<String, byte[]> output) {
        TinyRemapper remapper = TinyRemapper.newRemapper()
                .withMappings(TinyUtils.createMappingProvider(boot.getMappingConfiguration().getMappings(),
                        "official", boot.getTargetNamespace()))
                .rebuildSourceFilenames(true).build();
        try {
            remapper.readInputs(patch);
            remapper.readClassPath(originals.toArray(Path[]::new));
            remapper.apply(output);
        } finally {
            remapper.finish();
        }
    }
}

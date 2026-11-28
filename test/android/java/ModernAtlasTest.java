package dev.bamboo.terrain;

import dev.bamboo.atlas.AtlasMods;
import java.io.InputStream;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.analysis.Analyzer;
import org.objectweb.asm.tree.analysis.AnalyzerException;
import org.objectweb.asm.tree.analysis.BasicVerifier;

public final class ModernAtlasTest {
    public static void main(String[] args) throws Exception {
        if (args.length == 0 || args.length % 2 != 0) {
            throw new IllegalArgumentException("Pass pairs of client JAR and Mojang mapping (use - for named classes)");
        }
        for (int i = 0; i < args.length; i += 2) {
            Path client = Path.of(args[i]);
            Path mapping = args[i + 1].equals("-") ? null : Path.of(args[i + 1]);
            Map<String, byte[]> patches = MinecraftAgent.prepare(client, mapping, null, true, false);
            check(!patches.isEmpty(), "empty atlas patch");
            for (byte[] bytes : patches.values()) verify(bytes);
            verifySectionAccess(patches);
            verifyRendererMixinsKeepIterator(new AtlasMappings(mapping), patches);
            verifyTickerStackMap(client, mapping, patches);
            verifyIncompleteAtlas(client, mapping);
            System.out.println(client.getFileName() + ": " + patches.size() + " atlas classes verified");
        }
        verifyAnimations();
        verifyInitialCycle();
        verifyModPresence();
        String loader = System.getProperty("test.neoforge.loader");
        String launcher = System.getProperty("test.modlauncher");
        if (loader != null && launcher != null) {
            verifyLoader(Path.of(loader), NeoForgeAtlas.FML);
            verifyLoader(Path.of(launcher), NeoForgeAtlas.TRANSFORMER);
            System.out.println("NeoForge discovery and ModLauncher hooks verified");
        }
        String modular = System.getProperty("test.fancymodloader");
        if (modular != null) {
            verifyLoader(Path.of(modular), NeoForgeAtlas.FML);
            verifyLoader(Path.of(modular), NeoForgeAtlas.MODULE_LOADER);
            System.out.println("NeoForge module loader hooks verified");
        }
        String forge = System.getProperty("test.forge.loader");
        if (forge != null) {
            verifyLoader(Path.of(forge), NeoForgeAtlas.FORGE_FML);
            verifyLoader(Path.of(System.getProperty("test.forge.modlauncher")), NeoForgeAtlas.TRANSFORMER);
            System.out.println("Forge module loader hooks verified");
        }
        String display = System.getProperty("test.neoforge.earlydisplay");
        if (display != null) {
            try (ZipFile jar = new ZipFile(Path.of(display).toFile())) {
                byte[] patched = NeoForgePerformance.patch(read(jar, NeoForgePerformance.DISPLAY));
                check(patched != null, "NeoForge startup CPU hook");
                verify(patched);
            }
            check(NeoForgeCpu.loadBetween(-1, 60, 100, 2) < 0, "sample started without a baseline");
            check(NeoForgeCpu.loadBetween(10, 60, 100, 2) == 0.25, "wrong CPU load");
            check(NeoForgeCpu.loadBetween(10, 230, 100, 2) == 1, "CPU load exceeded capacity");
            check(NeoForgeCpu.formatSystemLoad("*CPU: %.1f%%", new Object[] {-100.0}).equals("CPU: N/A"),
                    "unavailable CPU usage was formatted as a percentage");
            System.out.println("NeoForge startup CPU sampling verified");
        }
        System.out.println("Atlas fallback, visibility, mip refresh and resource reload verified");
    }

    private static void verifyRendererMixinsKeepIterator(AtlasMappings names, Map<String, byte[]> patches) {
        String owner = names.type("net/minecraft/client/renderer/chunk/SectionCompiler");
        byte[] compiler = patches.get(owner);
        if (compiler == null) return;
        String position = names.type("net/minecraft/core/BlockPos");
        var type = new ClassNode();
        new ClassReader(compiler).accept(type, ClassReader.SKIP_FRAMES);
        for (MethodNode method : type.methods) {
            if (!"compile".equals(names.member(owner, method.name, method.desc))) continue;
            for (var instruction : method.instructions) {
                if (instruction instanceof MethodInsnNode call && call.owner.equals(position)
                        && "betweenClosed".equals(names.member(position, call.name, call.desc))) return;
            }
        }
        throw new AssertionError("renderer mixin iterator anchor was removed");
    }

    private static void verifySectionAccess(Map<String, byte[]> patches) {
        boolean foundSection = false;
        for (byte[] bytes : patches.values()) {
            ClassNode section = new ClassNode();
            new ClassReader(bytes).accept(section, 0);
            for (MethodNode method : section.methods) {
                if (!method.name.equals("bambooVisibleSprites")) continue;
                boolean forwards = false;
                boolean found = false;
                for (var instruction : method.instructions) {
                    if (instruction instanceof FieldInsnNode access && access.getOpcode() == Opcodes.GETFIELD) {
                        check(access.owner.equals(section.name), "section reads a private visibility field on a different class");
                    }
                    if (instruction instanceof MethodInsnNode call && call.name.equals(method.name)) {
                        check(patches.containsKey(call.owner), "render chunk info has no patched section");
                        forwards = true;
                    }
                    if (!(instruction instanceof MethodInsnNode call) || !call.name.equals("bambooCompiledSprites")) continue;
                    ClassNode compiled = new ClassNode();
                    new ClassReader(patches.get(call.owner)).accept(compiled, 0);
                    check(compiled.methods.stream().anyMatch(m -> m.name.equals(call.name) && m.desc.equals(call.desc)
                            && (m.access & Opcodes.ACC_PUBLIC) != 0), "missing accessible compiled mesh sprite accessor");
                    found = true;
                }
                check(found || forwards, "missing visibility lookup on compiled mesh or wrapped section");
                foundSection |= found;
            }
        }
        check(foundSection, "missing section sprite accessor");
    }

    private static void verifyTickerStackMap(Path client, Path mapping, Map<String, byte[]> patches) throws Exception {
        var names = new AtlasMappings(mapping);
        String ticker = names.type("net/minecraft/client/renderer/texture/SpriteContents$Ticker").replace('/', '.');
        if (!patches.containsKey(ticker.replace('.', '/'))) {
            ticker = names.type("net/minecraft/client/renderer/texture/TextureAtlasSprite$AnimatedTexture").replace('/', '.');
        }
        if (!patches.containsKey(ticker.replace('.', '/'))) {
            ticker = names.type("net/minecraft/client/renderer/texture/SpriteContents$AnimationState").replace('/', '.');
        }
        try (ZipFile source = new ZipFile(client.toFile())) {
            ClassLoader loader = new ClassLoader() {
                @Override
                protected Class<?> findClass(String name) throws ClassNotFoundException {
                    String owner = name.replace('.', '/');
                    byte[] definition = patches.get(owner);
                    try {
                        if (definition == null) definition = read(source, owner);
                    } catch (java.io.IOException error) {
                        throw new ClassNotFoundException(name, error);
                    }
                    if (definition == null) throw new ClassNotFoundException(name);
                    return defineClass(name, definition, 0, definition.length);
                }
            };
            if (!patches.containsKey(ticker.replace('.', '/'))) return;
            Class<?> type = Class.forName(ticker, false, loader);
            check(type.getClassLoader() == loader, "incorrect ticker class loader");
            type.getDeclaredMethods();
        }
    }

    private static void verifyIncompleteAtlas(Path client, Path mapping) throws Exception {
        AtlasMappings names = new AtlasMappings(mapping);
        String atlas = names.type("net/minecraft/client/renderer/texture/TextureAtlas");
        try (ZipFile source = new ZipFile(client.toFile())) {
            try {
                AtlasPatch.prepare(names, name -> name.equals(atlas) ? null : read(source, name));
                throw new AssertionError("atlas replacements were published with missing classes");
            } catch (IllegalStateException expected) {
                check(expected.getMessage().contains("TextureAtlas"), expected.toString());
            }
        }
    }

    private static void verifyLoader(Path jar, String type) throws Exception {
        try (ZipFile source = new ZipFile(jar.toFile())) {
            byte[] bytes = NeoForgeAtlas.hook(type, read(source, type));
            check(bytes != null, type);
            verify(bytes);
        }
    }

    private static byte[] read(ZipFile zip, String name) throws java.io.IOException {
        var entry = zip.getEntry(name + ".class");
        if (entry == null) return null;
        try (InputStream input = zip.getInputStream(entry)) {
            return input.readAllBytes();
        }
    }

    private static void verify(byte[] bytes) throws AnalyzerException {
        ClassNode owner = new ClassNode();
        new ClassReader(bytes).accept(owner, 0);
        for (MethodNode method : owner.methods) {
            if ((method.access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) != 0) continue;
            try {
                new Analyzer<>(new BasicVerifier()).analyze(owner.name, method);
            } catch (AnalyzerException error) {
                throw new AssertionError(owner.name + "." + method.name + method.desc, error);
            }
        }
    }

    private static void verifyAnimations() {
        Object block = new Object();
        Object particles = new Object();
        AnimatedSprites.reload(block, block);
        AnimatedSprites.Sprite hidden = AnimatedSprites.register(block, block);
        AnimatedSprites.Sprite batched = AnimatedSprites.register(block, block);
        AnimatedSprites.Sprite visible = AnimatedSprites.register(block, block);
        AnimatedSprites.animationTick(batched, 1, 2);
        AnimatedSprites.Sprite[] sections = {visible, visible};
        AnimatedSprites.Section section = () -> sections;
        AnimatedSprites.seenSections(List.of(section));

        AnimatedSprites.begin(block, block);
        AnimatedSprites.enter(hidden);
        check(!AnimatedSprites.canUpload(), "hidden ticker uploaded");
        AnimatedSprites.leave();
        check(!AnimatedSprites.shouldDraw(true, batched), "hidden batched animation drew");
        AnimatedSprites.end();

        sections[0] = hidden;
        sections[1] = batched;
        AnimatedSprites.begin(block, block);
        AnimatedSprites.enter(hidden);
        check(AnimatedSprites.needsRefresh(), "visible ticker needs the current keyframe");
        AnimatedSprites.didUpload();
        check(!AnimatedSprites.needsRefresh(), "ticker repeated the upload");
        AnimatedSprites.leave();
        check(AnimatedSprites.shouldDraw(false, batched), "batched animation lost hidden work");
        check(AnimatedSprites.shouldDraw(false, batched), "batched refresh missed a mip");
        AnimatedSprites.end();

        AnimatedSprites.reload(particles, block);
        AnimatedSprites.begin(block, block);
        check(!AnimatedSprites.shouldDraw(false, batched), "batched animation kept stale dirty state");
        AnimatedSprites.end();

        AnimatedSprites.reload(block, block);
        AnimatedSprites.Sprite current = AnimatedSprites.register(block, block);
        AnimatedSprites.animationTick(current, 1, 2);
        AnimatedSprites.seenSections(List.of(section));
        AnimatedSprites.begin(block, block);
        check(AnimatedSprites.shouldDraw(true, current), "old mesh suppressed uploads after resource reload");
        AnimatedSprites.end();
        visible = AnimatedSprites.register(block, block);
        sections[0] = visible;
        sections[1] = visible;
        AnimatedSprites.begin(block, block);
        check(!AnimatedSprites.shouldDraw(true, current), "culling failed after new meshes were published");
        check(AnimatedSprites.shouldDraw(true, visible), "visible sprite suppressed after reload");
        AnimatedSprites.end();

        AnimatedSprites.buildStart();
        AnimatedSprites.mark(current);
        AnimatedSprites.buildAborted();
        check(AnimatedSprites.buildEnd().length == 0, "failed compilation retained sprite references");
    }

    private static void verifyInitialCycle() {
        Object block = new Object();
        AnimatedSprites.reload(block, block);
        AnimatedSprites.Sprite hidden = AnimatedSprites.register(block, block);
        AnimatedSprites.seenSections(List.of((AnimatedSprites.Section) () -> AnimatedSprites.EMPTY));

        AnimatedSprites.begin(block, block);
        AnimatedSprites.animationTick(hidden, 0, 2);
        check(AnimatedSprites.shouldDraw(true, hidden), "first animation cycle lost a mip draw");
        AnimatedSprites.end();

        AnimatedSprites.begin(block, block);
        AnimatedSprites.animationTick(hidden, 1, 2);
        check(!AnimatedSprites.shouldDraw(true, hidden), "hidden animation drew after its first cycle");
        AnimatedSprites.end();
    }

    private static void verifyModPresence() {
        check(!AtlasMods.shouldSkip("test", List.of()::contains), "an empty mod list disabled the atlas");
        check(!AtlasMods.shouldSkip("test", List.of("fabric-api")::contains), "an unrelated mod disabled the atlas");
        check(AtlasMods.shouldSkip("test", List.of("sodium")::contains), "Sodium must disable the atlas");
        check(AtlasMods.shouldSkip("test", List.of("optifine")::contains), "OptiFine must disable the atlas");
    }

    private static void check(boolean value, String condition) {
        if (!value) throw new AssertionError(condition);
    }
}

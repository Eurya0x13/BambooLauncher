package dev.bamboo.terrain;

import dev.bamboo.atlas.AtlasMods;
import java.io.IOException;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.ProtectionDomain;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.BiConsumer;
import java.util.function.Consumer;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.FieldVisitor;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** Installs atlas bytecode into Knot's game patch stage, before access wideners and mixins. */
public final class KnotAtlas implements Opcodes {
    private static Path client;
    private static Path mappings;
    private static Instrumentation instrumentation;
    private static boolean quilt;
    private static boolean atlas;
    private static boolean namedBatchLayout;
    private static volatile boolean quiltBytecodeStage;
    private static volatile Map<String, AtlasPatch.Replacement> quiltPatches = Map.of();

    private KnotAtlas() {}

    static void install(Path jar, Path clientMappings, ClassLoader system, Instrumentation agent,
            boolean quiltLoader, boolean animate) {
        client = jar;
        mappings = clientMappings;
        instrumentation = agent;
        quilt = quiltLoader;
        atlas = animate;
        try (ZipFile game = new ZipFile(jar.toFile())) {
            namedBatchLayout = game.getEntry("net/minecraft/client/renderer/texture/SpriteContents$AnimationState.class") != null;
        } catch (IOException error) {
            System.err.println("Bamboo atlas: could not inspect Knot game jar (" + error + ")");
            return;
        }
        String root = quilt ? "org/quiltmc/loader/impl/" : "net/fabricmc/loader/impl/";
        String impl = root + (quilt ? "QuiltLoaderImpl" : "FabricLoaderImpl");
        String knot = root + "launch/knot/Knot";
        String delegate = root + "launch/knot/KnotClassDelegate";
        String provider = "L" + root + "game/GameProvider;";
        agent.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefining,
                    ProtectionDomain domain, byte[] bytes) {
                if (loader != system || redefining != null) return null;
                if (quilt && delegate.equals(name)) {
                    byte[] patched = hookQuiltBytecode(bytes);
                    quiltBytecodeStage = patched != null;
                    return patched;
                }
                if (!knot.equals(name)) return null;
                byte[] patched = hookResolution(bytes, knot, provider, impl, quilt && namedBatchLayout);
                if (patched == null) System.err.println("Bamboo atlas: unsupported Knot initialization layout");
                return patched;
            }
        });
    }

    private static byte[] hookQuiltBytecode(byte[] bytes) {
        ClassReader reader = new ClassReader(bytes);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        int[] sites = {0};
        reader.accept(new ClassVisitor(ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String type, String signature, String[] exceptions) {
                MethodVisitor method = super.visitMethod(access, name, type, signature, exceptions);
                if (!name.equals("getPreMixinClassByteArray") || !type.equals("(Ljava/net/URL;Ljava/lang/String;)[B")
                        || (access & ACC_STATIC) != 0) return method;
                return new MethodVisitor(ASM9, method) {
                    @Override
                    public void visitMethodInsn(int opcode, String owner, String call, String desc, boolean itf) {
                        super.visitMethodInsn(opcode, owner, call, desc, itf);
                        if (owner.equals(reader.getClassName()) && call.equals("getRawClassByteArray") && desc.equals(type)) {
                            sites[0]++;
                            super.visitVarInsn(ALOAD, 2);
                            super.visitMethodInsn(INVOKESTATIC, "dev/bamboo/terrain/KnotAtlas", "beforeQuiltMixin",
                                    "([BLjava/lang/String;)[B", false);
                        }
                    }
                };
            }
        }, 0);
        return sites[0] == 1 ? writer.toByteArray() : null;
    }

    public static byte[] beforeQuiltMixin(byte[] bytes, String name) {
        AtlasPatch.Replacement replacement = quiltPatches.get(name.replace('.', '/'));
        if (replacement == null) return bytes;
        if (!Arrays.equals(bytes, replacement.original())) {
            throw new IllegalStateException("Quilt class input changed after atlas preflight: " + name);
        }
        return replacement.patched();
    }

    private static byte[] hookResolution(byte[] bytes, String knot, String provider, String impl, boolean afterUnlock) {
        ClassReader reader = new ClassReader(bytes);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        int[] matches = new int[2];
        reader.accept(new ClassVisitor(ASM9, writer) {
            @Override
            public FieldVisitor visitField(int access, String name, String type, String signature, Object value) {
                if (name.equals("provider") && type.equals(provider) && (access & ACC_STATIC) == 0) matches[0]++;
                return super.visitField(access, name, type, signature, value);
            }

            @Override
            public MethodVisitor visitMethod(int access, String name, String type, String signature, String[] exceptions) {
                MethodVisitor method = super.visitMethod(access, name, type, signature, exceptions);
                if (!name.equals("init") || !type.equals("([Ljava/lang/String;)Ljava/lang/ClassLoader;")
                        || (access & ACC_STATIC) != 0) return method;
                return new MethodVisitor(ASM9, method) {
                    private void publishPatches() {
                        matches[1]++;
                        super.visitVarInsn(ALOAD, 0);
                        super.visitVarInsn(ALOAD, 0);
                        super.visitFieldInsn(GETFIELD, knot, "provider", provider);
                        super.visitMethodInsn(INVOKESTATIC, "dev/bamboo/terrain/KnotAtlas", "afterResolution",
                                "(Ljava/lang/Object;Ljava/lang/Object;)V", false);
                    }

                    @Override
                    public void visitMethodInsn(int opcode, String owner, String called, String desc, boolean itf) {
                        super.visitMethodInsn(opcode, owner, called, desc, itf);
                        if (!afterUnlock && owner.equals(impl) && called.equals("freeze") && desc.equals("()V")) {
                            publishPatches();
                        }
                    }

                    @Override
                    public void visitFieldInsn(int opcode, String owner, String field, String desc) {
                        super.visitFieldInsn(opcode, owner, field, desc);
                        // Quilt exposes pre-Mixin game bytes only after the classpath is unlocked.
                        if (afterUnlock && opcode == PUTFIELD && owner.equals(knot)
                                && field.equals("unlocked") && desc.equals("Z")) {
                            publishPatches();
                        }
                    }
                };
            }
        }, 0);
        return matches[0] == 1 && matches[1] == 1 ? writer.toByteArray() : null;
    }

    public static void afterResolution(Object launcher, Object provider) {
        String name = quilt ? "Quilt" : "Fabric";
        try {
            if (AtlasMods.shouldSkip(name, quilt ? QuiltAtlas::modLoaded : FabricAtlas::modLoaded)) return;
            Pipeline pipeline = quilt ? QuiltAtlas.pipeline(launcher, provider) : FabricAtlas.pipeline(launcher, provider);
            if (pipeline == null || !Files.isSameFile(client, pipeline.original())) {
                throw new IllegalStateException("loader game files do not match the launch profile");
            }
            Path helpers = Path.of(KnotAtlas.class.getProtectionDomain().getCodeSource().getLocation().toURI());
            if (quilt && namedBatchLayout) {
                if (!quiltBytecodeStage) throw new IllegalStateException("unsupported Quilt game bytecode stage");
                Map<String, AtlasPatch.Replacement> patches = MinecraftAgent.prepareVisuals(new AtlasMappings(null),
                        owner -> QuiltAtlas.preMixinInput(launcher, owner), atlas);
                if (patches.isEmpty()) return;
                Map<String, byte[]> names = new HashMap<>();
                patches.forEach((owner, replacement) -> names.put(owner.replace('/', '.'), replacement.patched()));
                verifyTargets(pipeline, names);
                pipeline.installHelpers().accept(helpers);
                quiltPatches = patches;
                System.err.println("Bamboo terrain: renderer hooks active (Quilt)");
                return;
            }
            Map<String, byte[]> patches = MinecraftAgent.prepare(client, mappings, null, atlas, false);
            if (patches.isEmpty()) return;

            Map<String, byte[]> remapped = runtimeNames(pipeline, patches);
            verifyTargets(pipeline, remapped);
            Field field = pipeline.patchStage().getClass().getDeclaredField("patchedClasses");
            field.setAccessible(true);
            @SuppressWarnings("unchecked")
            Map<String, byte[]> gamePatches = (Map<String, byte[]>) field.get(pipeline.patchStage());
            if (remapped.keySet().stream().anyMatch(gamePatches::containsKey)) {
                throw new IllegalStateException("a loader game patch already owns an atlas class");
            }
            pipeline.installHelpers().accept(helpers);
            Map<String, byte[]> combined = new HashMap<>(gamePatches);
            combined.putAll(remapped);
            field.set(pipeline.patchStage(), combined);
            System.err.println("Bamboo terrain: renderer hooks active (" + name + ")");
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo atlas: using original " + name + " uploads (" + error + ")");
        }
    }

    private static Map<String, byte[]> runtimeNames(Pipeline pipeline, Map<String, byte[]> patches) throws Exception {
        for (Path runtime : pipeline.runtimeJars()) {
            if (Files.isSameFile(runtime, pipeline.original())) {
                Map<String, byte[]> named = new HashMap<>();
                patches.forEach((name, bytes) -> named.put(name.replace('/', '.'), bytes));
                return named;
            }
        }
        return remap(pipeline, patches);
    }

    private static Map<String, byte[]> remap(Pipeline pipeline, Map<String, byte[]> patches) throws Exception {
        Path input = Files.createTempFile("bamboo-atlas-", ".jar");
        try {
            try (ZipOutputStream output = new ZipOutputStream(Files.newOutputStream(input))) {
                for (Map.Entry<String, byte[]> patch : patches.entrySet()) {
                    output.putNextEntry(new ZipEntry(patch.getKey() + ".class"));
                    output.write(patch.getValue());
                    output.closeEntry();
                }
            }
            Map<String, byte[]> remapped = new ConcurrentHashMap<>();
            pipeline.remap().accept(input, (name, bytes) -> remapped.put(name.replace('/', '.'), bytes));
            if (remapped.size() != patches.size()) throw new IllegalStateException("incomplete atlas remap");
            return remapped;
        } finally {
            Files.deleteIfExists(input);
        }
    }

    private static void verifyTargets(Pipeline pipeline, Map<String, byte[]> patches) throws Exception {
        for (Class<?> defined : instrumentation.getAllLoadedClasses()) {
            if (defined.getClassLoader() == pipeline.gameLoader() && patches.containsKey(defined.getName())) {
                throw new IllegalStateException("atlas class already defined: " + defined.getName());
            }
        }
        var remaining = new HashSet<>(patches.keySet());
        for (Path runtime : pipeline.runtimeJars()) {
            try (ZipFile jar = new ZipFile(runtime.toFile())) {
                remaining.removeIf(name -> jar.getEntry(name.replace('.', '/') + ".class") != null);
            }
        }
        if (!remaining.isEmpty()) throw new IllegalStateException("loader game jar is missing atlas classes " + remaining);
    }

    record Pipeline(Path original, List<Path> runtimeJars, ClassLoader gameLoader, Object patchStage,
            Consumer<Path> installHelpers, BiConsumer<Path, BiConsumer<String, byte[]>> remap) {}
}

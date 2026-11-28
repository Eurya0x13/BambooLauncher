package dev.bamboo.legacy;

import dev.bamboo.atlas.AtlasAgent;
import dev.bamboo.atlas.AtlasMods;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.security.ProtectionDomain;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.minecraft.launchwrapper.IClassNameTransformer;
import net.minecraft.launchwrapper.IClassTransformer;
import net.minecraft.launchwrapper.LaunchClassLoader;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** Runs after Forge applies its binary patches and before it remaps the client names. */
public final class ForgeAtlas implements Opcodes {
    private static final String LAUNCH = "net/minecraft/launchwrapper/Launch";
    private static final String CLASS_LOADER = "net/minecraft/launchwrapper/LaunchClassLoader";
    private static final String PATCHER = "net/minecraftforge/fml/common/asm/transformers/PatchingTransformer";
    private static final String HELPER = "dev/bamboo/legacy/ForgeAtlas";
    private static Path client;
    private static String clientSha1;
    private static Instrumentation instrumentation;
    private static boolean patcherHooked;
    private static volatile Map<String, byte[]> replacements = Collections.emptyMap();

    private ForgeAtlas() {}

    static void install(Path game, String sha1, ClassLoader system, Instrumentation agent) {
        client = game;
        clientSha1 = sha1;
        instrumentation = agent;
        agent.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefining,
                    ProtectionDomain domain, byte[] bytes) {
                if (redefining != null) return null;
                if (LAUNCH.equals(name) && loader == system) {
                    byte[] patched = hook(bytes, true);
                    if (patched == null) System.err.println("Bamboo atlas: LaunchWrapper entry point is unsupported");
                    return patched;
                } else if (PATCHER.equals(name)) {
                    byte[] patched = hook(bytes, false);
                    patcherHooked = patched != null;
                    return patched;
                }
                return null;
            }
        });
    }

    private static byte[] hook(byte[] bytes, boolean launch) {
        ClassReader reader = new ClassReader(bytes);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        int[] matches = new int[2];
        reader.accept(new ClassVisitor(ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String descriptor, String signature,
                    String[] exceptions) {
                MethodVisitor method = super.visitMethod(access, name, descriptor, signature, exceptions);
                if (!launch && name.equals("transform") && descriptor.equals("(Ljava/lang/String;Ljava/lang/String;[B)[B")) {
                    return new MethodVisitor(ASM9, method) {
                        @Override
                        public void visitMethodInsn(int opcode, String owner, String called, String desc, boolean itf) {
                            super.visitMethodInsn(opcode, owner, called, desc, itf);
                            if (called.equals("applyPatch") && desc.equals("(Ljava/lang/String;Ljava/lang/String;[B)[B")
                                    && owner.endsWith("/common/patcher/ClassPatchManager")) matches[0]++;
                        }

                        @Override
                        public void visitInsn(int opcode) {
                            if (opcode == ARETURN) {
                                matches[1]++;
                                visitVarInsn(ALOAD, 1);
                                visitMethodInsn(INVOKESTATIC, HELPER, "afterForgePatch", "([BLjava/lang/String;)[B", false);
                            }
                            super.visitInsn(opcode);
                        }
                    };
                }
                if (!launch || !(name.equals("<init>") || name.equals("launch"))) return method;
                return new MethodVisitor(ASM9, method) {
                    @Override
                    public void visitFieldInsn(int opcode, String owner, String field, String type) {
                        super.visitFieldInsn(opcode, owner, field, type);
                        if (opcode == PUTSTATIC && owner.equals(LAUNCH) && field.equals("classLoader")
                                && type.equals("L" + CLASS_LOADER + ";")) {
                            matches[0]++;
                            super.visitFieldInsn(GETSTATIC, LAUNCH, "classLoader", "L" + CLASS_LOADER + ";");
                            super.visitLdcInsn("dev.bamboo.");
                            super.visitMethodInsn(INVOKEVIRTUAL, CLASS_LOADER, "addClassLoaderExclusion",
                                    "(Ljava/lang/String;)V", false);
                        }
                    }

                    @Override
                    public void visitMethodInsn(int opcode, String owner, String called, String desc, boolean itf) {
                        super.visitMethodInsn(opcode, owner, called, desc, itf);
                        if (owner.equals("net/minecraft/launchwrapper/ITweaker") && called.equals("getLaunchTarget")
                                && desc.equals("()Ljava/lang/String;")) {
                            matches[1]++;
                            super.visitFieldInsn(GETSTATIC, LAUNCH, "classLoader", "L" + CLASS_LOADER + ";");
                            super.visitMethodInsn(INVOKESTATIC, HELPER, "beforeGame", "(L" + CLASS_LOADER + ";)V", false);
                        }
                    }
                };
            }
        }, 0);
        return matches[0] == 1 && matches[1] == 1 ? writer.toByteArray() : null;
    }

    public static void beforeGame(LaunchClassLoader loader) {
        try {
            List<IClassTransformer> transformers = loader.getTransformers();
            if (AtlasMods.shouldSkip("Forge", id -> AtlasMods.OPTIFINE.equals(id)
                    && transformers.stream().anyMatch(t -> t.getClass().getName()
                            .equals("optifine.OptiFineClassTransformer")))) return;
            if (!patcherHooked || !AtlasAgent.matchesClientSha1(client, clientSha1)) {
                return;
            }
            IClassTransformer patcher = transformers.stream()
                    .filter(value -> value.getClass().getName().equals(PATCHER.replace('/', '.')))
                    .findFirst().orElseThrow(() -> new IllegalStateException("Forge binary patcher is missing"));
            IClassNameTransformer names = transformers.stream()
                    .filter(IClassNameTransformer.class::isInstance).map(IClassNameTransformer.class::cast)
                    .findFirst().orElseThrow(() -> new IllegalStateException("Forge name remapper is missing"));

            LegacyClientClasses original = new LegacyClientClasses(client);
            LegacyClientClasses patched = new LegacyClientClasses(client,
                    (name, bytes) -> patcher.transform(name, names.remapClassName(name), bytes));
            Map<String, byte[]> prepared = LegacyAtlasLayout.resolve(client, patched).patchClasses(patched);
            Set<String> targets = new HashSet<>();
            for (String name : prepared.keySet()) {
                if (!Arrays.equals(original.code(name), loader.getClassBytes(name))) {
                    throw new IllegalStateException("unexpected Forge classpath entry for " + name);
                }
                targets.add(names.remapClassName(name));
            }
            for (Class<?> defined : instrumentation.getAllLoadedClasses()) {
                if (defined.getClassLoader() == loader && targets.contains(defined.getName())) {
                    throw new IllegalStateException("atlas class already defined: " + defined.getName());
                }
            }
            replacements = prepared;
            System.err.println("Bamboo atlas: animated sprites active (Forge)");
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo atlas: using original Forge uploads (" + error + ")");
        }
    }

    public static byte[] afterForgePatch(byte[] bytes, String name) {
        return replacements.getOrDefault(name, bytes);
    }
}

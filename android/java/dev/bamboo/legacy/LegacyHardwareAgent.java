package dev.bamboo.legacy;

import dev.bamboo.agent.ClientPatches;
import dev.bamboo.agent.FrameLimitHook;
import dev.bamboo.input.TextWidgetPatch;
import dev.bamboo.startup.StartupSignals;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.math.BigInteger;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.security.ProtectionDomain;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** Installs the verified Android adapters for vanilla legacy clients. */
public final class LegacyHardwareAgent {
    private static final String HARDWARE = "org/lwjgl/opengl/BambooHardware";
    private static final String CPU_CLASS_189 = "bqs";
    private static final String CPU_CLASS = "cii";
    private static final String DEBUG_OVERLAY = "bjd";
    private static final String GAME_CLIENT = "bib";
    private static final String CPU_HASH_189 =
            "88a51a8c7cb80d5c24a1788597dd06837ea00c2987d30beb5fce1e32aee40da5";
    private static final String CPU_HASH =
            "f41a8adcf4be5ff2b60b6b39358577b4a634021943559269308739a9d9e87fff";
    private static final String OVERLAY_HASH =
            "b856c2b5e28141d613b4407acf2d1d23814f9c75260766295eef7cc96b865ab2";
    private static final String CLIENT_HASH =
            "d68fe8e77645e11f28d356b56f718d180a0bc10dc72096dc1a755f7dbd5358da";

    private LegacyHardwareAgent() {}

    public static void premain(String arguments, Instrumentation instrumentation) {
        TextWidgetPatch.install(instrumentation, arguments);

        if (!Boolean.getBoolean("bamboo.probe.pacingHandoff")) {
            instrumentation.addTransformer(new ClassFileTransformer() {
                public byte[] transform(ClassLoader loader, String name, Class<?> type,
                        ProtectionDomain domain, byte[] bytes) {
                    if (loader == null || type != null || !FrameLimitHook.matches(name))
                        return null;

                    String kind = loader.getClass().getName();
                    if (loader != ClassLoader.getSystemClassLoader() &&
                            !kind.endsWith(".KnotClassLoader") &&
                            !kind.endsWith(".KnotCompatibilityClassLoader") &&
                            !kind.startsWith("cpw.mods.modlauncher."))
                        return null;

                    return FrameLimitHook.transform(bytes, false);
                }
            });
        }

        if (Boolean.getBoolean("bamboo.android.textInputOnly")) return;

        final ClassLoader game = ClassLoader.getSystemClassLoader();
        String sha1 = System.getProperty("bamboo.android.clientSha1");
        String loader = System.getProperty("bamboo.android.gameLoader", "vanilla");

        if ("forge".equals(loader)) {
            installStartup(arguments, game, instrumentation, true);
            return;
        }

        if (arguments != null && Boolean.getBoolean("bamboo.android.legacyMobileGL")) {
            try {
                Path client = Paths.get(arguments);
                if (ClientPatches.matchesClientSha1(client, sha1)) {
                    installDebugText(client, new LegacyClientClasses(client), game,
                            instrumentation);
                }
            } catch (Exception | LinkageError error) {
                System.err.println("Bamboo LWJGL 2: unable to verify the vanilla renderer (" +
                        error + ")");
            }
        }

        instrumentation.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefining,
                    ProtectionDomain domain, byte[] bytes) {
                if (loader != game || redefining != null) return null;
                try {
                    return patch(name, bytes);
                } catch (RuntimeException | NoSuchAlgorithmException error) {
                    System.err.println("Bamboo LWJGL 2 hardware information: " + error);
                    return null;
                }
            }
        });
        installStartup(arguments, game, instrumentation, false);
    }

    private static void installStartup(String arguments, ClassLoader game,
            Instrumentation instrumentation, boolean forge) {
        try {
            if (StartupSignals.available()) {
                if (forge) StartupModProgress.install(instrumentation);
                if (arguments != null)
                    LegacyStartupPatch.install(Paths.get(arguments), game, instrumentation, forge);
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo startup: original legacy loading screen available (" +
                    error + ")");
        }
    }

    private static void installDebugText(Path client, LegacyClientClasses classes, ClassLoader game,
            Instrumentation instrumentation) {
        try {
            if (ClientPatches.install(game, instrumentation, DebugTextPatch.prepare(client, classes,
                    game))) {
                System.err.println("Bamboo F3: installed legacy text batching");
            }
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo F3: using original legacy text rendering (" + error + ")");
        }
    }

    static byte[] patch(String name, byte[] bytes) throws NoSuchAlgorithmException {
        final boolean cpu189 = CPU_CLASS_189.equals(name);
        final boolean cpu = cpu189 || CPU_CLASS.equals(name);
        final boolean client = GAME_CLIENT.equals(name);
        final boolean overlay = DEBUG_OVERLAY.equals(name);

        if (!cpu && !client && !overlay) return null;

        String hash = cpu189 ? CPU_HASH_189 : cpu ? CPU_HASH : client ? CLIENT_HASH : OVERLAY_HASH;
        BigInteger expected = new BigInteger(hash, 16);

        if (!expected.equals(new BigInteger(1, MessageDigest.getInstance("SHA-256").digest(bytes))))
            return null;

        final String signature = cpu ? "()Ljava/lang/String;" : "()Ljava/util/List;";
        final String decoration = cpu ? "(Ljava/lang/String;)Ljava/lang/String;"
                : "(Ljava/util/List;)Ljava/util/List;";
        final String method = cpu189 ? "j" : cpu ? "k" : "c";
        ClassReader reader = new ClassReader(bytes);
        ClassWriter writer = new ClassWriter(reader, client ? ClassWriter.COMPUTE_MAXS : 0);
        int[] patched = {0, 0};

        reader.accept(new ClassVisitor(Opcodes.ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String desc, String generic,
                    String[] exceptions) {
                MethodVisitor target = super.visitMethod(access, name, desc, generic, exceptions);
                if (client) {
                    return name.equals("az") && desc.equals("()V") ? timeFrame(target, patched)
                            : target;
                }

                if (!name.equals(method) || !desc.equals(signature)) return target;

                return new MethodVisitor(Opcodes.ASM9, target) {
                    @Override
                    public void visitInsn(int op) {
                        if (op == Opcodes.ARETURN) {
                            super.visitMethodInsn(Opcodes.INVOKESTATIC, HARDWARE,
                                    cpu ? "cpuName" : "addUsageLines", decoration, false);
                            patched[0]++;
                        }

                        super.visitInsn(op);
                    }
                };
            }
        }, 0);

        if (patched[0] != (cpu || client ? 1 : 2) || patched[1] != (client ? 1 : 0)) {
            throw new IllegalStateException("unexpected legacy hardware display methods in " +
                    name);
        }

        return writer.toByteArray();
    }

    private static MethodVisitor timeFrame(MethodVisitor target, int[] patched) {
        return new MethodVisitor(Opcodes.ASM9, target) {
            @Override
            public void visitMethodInsn(int op, String owner, String name, String desc,
                    boolean itf) {
                if (op == Opcodes.INVOKESTATIC && owner.equals("bus") && name.equals("m") &&
                        desc.equals("(I)V")) {
                    // Read showDebugInfo just before the game's first clear.
                    super.visitVarInsn(Opcodes.ALOAD, 0);
                    super.visitFieldInsn(Opcodes.GETFIELD, GAME_CLIENT, "t", "Lbid;");
                    super.visitFieldInsn(Opcodes.GETFIELD, "bid", "ax", "Z");
                    super.visitMethodInsn(Opcodes.INVOKESTATIC, HARDWARE, "beginGpuFrame", "(Z)V",
                            false);
                    patched[0]++;
                } else if (op == Opcodes.INVOKEVIRTUAL && owner.equals(GAME_CLIENT)
                        && name.equals("i") && desc.equals("()V")) {
                    // End the sample before Display.update submits the frame.
                    super.visitMethodInsn(Opcodes.INVOKESTATIC, HARDWARE, "endGpuFrame", "()V",
                            false);
                    patched[1]++;
                }

                super.visitMethodInsn(op, owner, name, desc, itf);
            }
        };
    }
}

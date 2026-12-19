package dev.bamboo.legacy;

import dev.bamboo.startup.StartupSignals;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.security.ProtectionDomain;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;

/** Finds the LWJGL 2 main loop's display update after Minecraft initialization. */
final class LegacyStartupPatch implements Opcodes {
    private static final String MAIN = "net/minecraft/client/main/Main";
    private static final String FORGE_CLIENT = "net/minecraft/client/Minecraft";
    private static final String DISPLAY = "org/lwjgl/opengl/Display";
    private static final String SIGNALS = "dev/bamboo/startup/StartupSignals";

    private LegacyStartupPatch() {}

    private static final class Patch {
        final String owner, run;
        final byte[] original, replacement;

        Patch(String owner, String run, byte[] original, byte[] replacement) {
            this.owner = owner;
            this.run = run;
            this.original = original;
            this.replacement = replacement;
        }
    }

    static void install(Path client, ClassLoader game, Instrumentation agent,
            boolean forge) throws IOException {
        Patch patch = forge ? null : prepare(client);
        if (!forge && patch == null) return;

        agent.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefining,
                    ProtectionDomain domain, byte[] bytes) {
                if (redefining != null) return null;
                if (!forge && loader == game && patch.owner.equals(name)) {
                    if (Arrays.equals(bytes, patch.original)) return patch.replacement;

                    // The earlier hardware adapter may already have annotated this frame loop.
                    try (InputStream input = game.getResourceAsStream(name + ".class")) {
                        byte[] original = new byte[patch.original.length];
                        if (input != null) {
                            new DataInputStream(input).readFully(original);

                            if (input.read() == -1 && Arrays.equals(original, patch.original)) {
                                byte[] replacement = patchLoop(bytes, patch.run);
                                if (replacement != null) return replacement;
                            }
                        }
                    } catch (IOException | RuntimeException | LinkageError unavailable) {
                        // Leave the published frame unclassified and show the game's loading
                        // screen.
                    }
                    StartupSignals.useGameSplash();
                }

                if (forge && FORGE_CLIENT.equals(name)) {
                    try {
                        byte[] replacement = patchForge(bytes);
                        if (replacement != null) StartupSignals.expectGameLifecycle();
                        return replacement;
                    } catch (RuntimeException | LinkageError unavailable) {
                        StartupSignals.useGameSplash();
                    }
                }

                return null;
            }
        });
        if (patch != null) StartupSignals.expectGameLifecycle();
    }

    private static Patch prepare(Path client) throws IOException {
        try (ZipFile jar = new ZipFile(client.toFile())) {
            byte[] mainBytes = read(jar, MAIN);
            if (mainBytes == null) return null;

            MethodNode main = method(parse(mainBytes), "main", "([Ljava/lang/String;)V");
            if (main == null) return null;

            Set<String> constructed = new HashSet<>();
            Patch patch = null;

            for (AbstractInsnNode insn : main.instructions) {
                if (!(insn instanceof MethodInsnNode)) continue;

                MethodInsnNode call = (MethodInsnNode) insn;
                if ("<init>".equals(call.name)) constructed.add(call.owner);
                if (call.getOpcode() != INVOKEVIRTUAL || !"()V".equals(call.desc) ||
                        !constructed.contains(call.owner) || call.owner.indexOf('/') != -1)
                    continue;

                final byte[] bytes = read(jar, call.owner);
                if (bytes == null) continue;

                byte[] replacement = patchLoop(bytes, call.name);
                if (replacement == null) continue;
                if (patch != null) return null;

                patch = new Patch(call.owner, call.name, bytes, replacement);
            }

            return patch;
        }
    }

    private static byte[] patchForge(byte[] bytes) {
        // LaunchWrapper defines the patched class using Forge's deobfuscated class names.
        byte[] patch = patchLoop(bytes, "func_99999_d");
        return patch != null ? patch : patchLoop(bytes, "run");
    }

    static byte[] patchLoop(byte[] bytes, String runName) {
        ClassNode type = parse(bytes);
        MethodNode run = method(type, runName, "()V");
        if (run == null || (run.access & ACC_STATIC) != 0) return null;

        MethodNode loop = null;
        MethodInsnNode drawSubmit = null;

        for (AbstractInsnNode insn : run.instructions) {
            if (!(insn instanceof MethodInsnNode)) continue;

            MethodInsnNode call = (MethodInsnNode) insn;
            if (!type.name.equals(call.owner) || !"()V".equals(call.desc)) continue;

            MethodNode candidate = method(type, call.name, call.desc);
            if (candidate == null || !callsDisplay(candidate, "sync", "(I)V")) continue;

            MethodInsnNode submit = displaySubmit(type, candidate);
            if (submit == null) continue;
            if (loop != null) return null;

            loop = candidate;
            drawSubmit = submit;
        }

        if (loop == null) return null;

        loop.instructions.insert(new MethodInsnNode(INVOKESTATIC, SIGNALS, "beginFrame", "()V",
                false));
        loop.instructions.insertBefore(drawSubmit,
                new MethodInsnNode(INVOKESTATIC, SIGNALS, "frameDrawn", "()V", false));
        ClassWriter output = new ClassWriter(ClassWriter.COMPUTE_MAXS);
        type.accept(output);

        return output.toByteArray();
    }

    private static MethodInsnNode displaySubmit(ClassNode type, MethodNode loop) {
        MethodInsnNode submit = null;
        for (AbstractInsnNode insn : loop.instructions) {
            if (!(insn instanceof MethodInsnNode)) continue;

            MethodInsnNode call = (MethodInsnNode) insn;
            if (!"()V".equals(call.desc)) continue;

            MethodNode wrapper = type.name.equals(call.owner) ? method(type, call.name, call.desc)
                    : null;

            if (!(DISPLAY.equals(call.owner) && "update".equals(call.name)) &&
                    (wrapper == null || !callsDisplay(wrapper, "update", "()V"))) continue;

            if (submit != null) return null;

            submit = call;
        }

        return submit;
    }

    private static boolean callsDisplay(MethodNode method, String name, String descriptor) {
        for (AbstractInsnNode insn : method.instructions) {
            if (!(insn instanceof MethodInsnNode)) continue;

            MethodInsnNode call = (MethodInsnNode) insn;
            if (call.getOpcode() == INVOKESTATIC && DISPLAY.equals(call.owner) &&
                    name.equals(call.name) && descriptor.equals(call.desc)) return true;
        }

        return false;
    }

    private static MethodNode method(ClassNode type, String name, String descriptor) {
        for (MethodNode method : type.methods) {
            if (method.name.equals(name) && method.desc.equals(descriptor)) return method;
        }

        return null;
    }

    private static ClassNode parse(byte[] bytes) {
        ClassNode type = new ClassNode();
        new ClassReader(bytes).accept(type, 0);
        return type;
    }

    private static byte[] read(ZipFile jar, String owner) throws IOException {
        ZipEntry entry = jar.getEntry(owner + ".class");
        if (entry == null) return null;

        byte[] bytes = new byte[(int)entry.getSize()];
        try (InputStream input = jar.getInputStream(entry)) {
            new DataInputStream(input).readFully(bytes);
        }

        return bytes;
    }
}

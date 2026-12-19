package dev.bamboo.terrain;

import dev.bamboo.agent.ClientPatches;
import java.io.IOException;
import java.io.InputStream;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Path;
import java.util.Set;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.MethodInsnNode;

public final class GpuHudTest {
    public static void main(String[] args) throws Exception {
        if (args.length != 2)
            throw new IllegalArgumentException("Pass vanilla client JAR and manifest SHA-1");

        verifyCadence();
        Path client = Path.of(args[0]);
        assert ClientPatches.matchesClientSha1(client, args[1]);
        byte[] transformed;
        String owner;
        try (var loader = new URLClassLoader(new URL[] {client.toUri().toURL()})) {
            owner = GpuHudPatch.findClient(client, loader);
            assert owner != null : "missing client entry";
            byte[] original = ClientPatches.patchClasses(client, loader, Set.of(owner),
                    (name, bytes) -> bytes).get(owner);
            if (owner.equals("flk")) original = FrameLimitPatch.transformClient(original, null);

            transformed = GpuHudPatch.transform(original);
            assert transformed != null : "missing GPU HUD cadence hook";
        }
        verifyRecordingGate(transformed);
        verifyClass(client, owner, transformed);
        System.out.println(client.getFileName() +
                " GPU HUD cadence and client verification passed");
    }

    private static void verifyCadence() {
        assert !GpuHudSampler.request(false, 0);
        assert GpuHudSampler.request(true, 1);
        assert !GpuHudSampler.request(true, 1_000_000_000L);
        assert GpuHudSampler.request(true, 1_000_000_001L);
        GpuHudSampler.endFrame(true, 10_000_000L);
        GpuHudSampler.endFrame(false, 60_000_000L);
        assert GpuHudSampler.duration(60_000_000L) == 10_000_000L;
        assert GpuHudSampler.idleValue(75.0) == 75.0;
        assert !GpuHudSampler.request(false, 1_000_000_002L);
        assert GpuHudSampler.idleValue(75.0) == 0.0;
        assert !GpuHudSampler.request(true, 1_000_000_003L);
        assert !GpuHudSampler.request(true, 2_000_000_000L);
        assert GpuHudSampler.request(true, 2_000_000_001L);
    }

    private static void verifyRecordingGate(byte[] transformed) {
        var client = new ClassNode();
        new ClassReader(transformed).accept(client, 0);
        int hooks = 0;
        for (var method : client.methods) {
            for (var insn : method.instructions) {
                if (!(insn instanceof MethodInsnNode call)
                        || !call.owner.equals("dev/bamboo/terrain/GpuHudSampler")
                        || !call.name.equals("request")) continue;

                hooks++;

                // When the HUD skips a query, the original recorder predicate still runs.
                var branch = nextOpcode(call);
                assert branch.getOpcode() == Opcodes.IFNE;
                var load = nextOpcode(branch);
                assert load.getOpcode() == Opcodes.ALOAD;
                var recorder = nextOpcode(load);
                assert recorder.getOpcode() == Opcodes.GETFIELD;
                var isRecording = nextOpcode(recorder);
                assert isRecording.getOpcode() == Opcodes.INVOKEINTERFACE;
                assert ((MethodInsnNode) isRecording).desc.equals("()Z");
                assert nextOpcode(isRecording).getOpcode() == Opcodes.IFEQ;
            }
        }

        assert hooks == 1;
    }

    private static AbstractInsnNode nextOpcode(AbstractInsnNode insn) {
        do {
            insn = insn.getNext();
        } while (insn.getOpcode() < 0);

        return insn;
    }

    private static void verifyClass(Path client, String owner, byte[] bytes) throws Exception {
        String className = owner.replace('/', '.');
        try (var loader = new URLClassLoader(new URL[] {client.toUri().toURL()}) {
            @Override
            protected Class<?> findClass(String name) throws ClassNotFoundException {
                if (name.equals(className)) return defineClass(name, bytes, 0, bytes.length);

                URL resource = findResource(name.replace('.', '/') + ".class");
                if (resource == null) throw new ClassNotFoundException(name);

                // Define all client classes in the same test protection domain.
                try (InputStream stream = resource.openStream()) {
                    byte[] original = stream.readAllBytes();
                    return defineClass(name, original, 0, original.length);
                } catch (IOException error) {
                    throw new ClassNotFoundException(name, error);
                }
            }
        }) {
            Class<?> game = Class.forName(className, false, loader);
            assert game.getClassLoader() == loader;
            game.getDeclaredMethods();
        }
    }
}

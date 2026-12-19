package dev.bamboo.legacy;

import dev.bamboo.agent.ClientPatches;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Path;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.MethodInsnNode;

public final class LegacyDebugTextTest {
    public static void main(String[] args) throws Exception {
        if (args.length == 0 || args.length % 2 != 0) {
            throw new IllegalArgumentException("Pass vanilla client JAR and official SHA-1 pairs");
        }

        for (int i = 0; i < args.length; i += 2) {
            verifyClient(Path.of(args[i]), args[i + 1]);
            System.out.println(Path.of(args[i]).getFileName() + " F3 layout verified");
        }
    }

    private static void verifyClient(Path client, String sha1) throws Exception {
        assert ClientPatches.matchesClientSha1(client, sha1);
        var classes = new LegacyClientClasses(client);
        URL[] urls = {client.toUri().toURL()};
        try (var original = new URLClassLoader(urls)) {
            Map<String, byte[]> patched = DebugTextPatch.prepare(client, classes, original);
            if (client.getFileName().toString().equals("1.7.10.jar")) {
                assert patched.isEmpty();
                return;
            }

            assert patched.size() == 2 : patched.keySet();
            checkHooks(patched, client.getFileName().toString().equals("1.12.2.jar"));
            try (var loader = new URLClassLoader(urls) {
                @Override
                protected Class<?> findClass(String name) throws ClassNotFoundException {
                    byte[] bytes = patched.get(name);
                    if (bytes == null) {
                        URL resource = findResource(name.replace('.', '/') + ".class");
                        if (resource == null) throw new ClassNotFoundException(name);

                        try (InputStream stream = resource.openStream()) {
                            bytes = stream.readAllBytes();
                        } catch (IOException error) {
                            throw new ClassNotFoundException(name, error);
                        }
                    }

                    return defineClass(name, bytes, 0, bytes.length);
                }
            }) {
                for (String name : patched.keySet())
                    Class.forName(name, false, loader).getDeclaredMethods();
            }

            for (String name : patched.keySet()) {
                ClassLoader shadowed = new ClassLoader(original) {
                    @Override
                    public InputStream getResourceAsStream(String resource) {
                        if (resource.equals(name + ".class"))
                            return new ByteArrayInputStream(new byte[0]);
                        return super.getResourceAsStream(resource);
                    }
                };

                try {
                    DebugTextPatch.prepare(client, classes, shadowed);
                    throw new AssertionError("accepted a classpath override of " + name);
                } catch (IOException expected) {
                    assert expected.getMessage().contains(name);
                }
            }
        }
    }

    private static void checkHooks(Map<String, byte[]> patched, boolean hardwareLines) {
        int glyphHooks = 0, lineHooks = 0, lines = 0, usageCalls = 0;
        for (byte[] bytes : patched.values()) {
            var owner = new ClassNode();
            new ClassReader(bytes).accept(owner, 0);

            for (var method : owner.methods) {
                for (var instruction : method.instructions) {
                    if (!(instruction instanceof MethodInsnNode call)) continue;
                    if (call.owner.equals("org/lwjgl/opengl/BambooDebugText")) {
                        assert call.getOpcode() == Opcodes.INVOKESTATIC;

                        if (method.name.equals("bamboo$drawDebugLine")) {
                            lineHooks++;
                        } else {
                            glyphHooks++;
                        }
                    } else if (call.owner.equals(owner.name) &&
                            call.name.equals("bamboo$drawDebugLine")) {
                        assert call.getOpcode() == Opcodes.INVOKESTATIC;
                        lines++;
                    } else if (call.owner.equals("org/lwjgl/opengl/BambooHardware") &&
                            call.name.equals("addUsageLines")) {
                        usageCalls++;
                    }
                }
            }
        }

        assert glyphHooks == 20 && lineHooks == 3 && lines == 2;
        assert usageCalls == (hardwareLines ? 2 : 0);
    }
}

package dev.bamboo.agent;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.math.BigInteger;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.security.ProtectionDomain;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.BiFunction;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/** Common class-path verification and installation, including on Java 8. */
public final class ClientPatches {
    private ClientPatches() {}

    public static boolean install(ClassLoader loader, Instrumentation instrumentation,
            Map<String, byte[]> prepared) {
        if (prepared.isEmpty()) return false;

        final Map<String, byte[]> replacements = new ConcurrentHashMap<>(prepared);
        instrumentation.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader definingLoader, String name, Class<?> type,
                    ProtectionDomain domain, byte[] bytes) {
                return definingLoader == loader && name != null && type == null
                        ? replacements.remove(name) : null;
            }
        });
        return true;
    }

    public static boolean matchesClientSha1(Path client, String sha1) throws Exception {
        return sha1 != null && sha1.matches("[0-9a-fA-F]{40}")
                && new BigInteger(sha1, 16).equals(digest(client, "SHA-1"));
    }

    private static BigInteger digest(Path client, String algorithm) throws Exception {
        MessageDigest digest = MessageDigest.getInstance(algorithm);
        try (InputStream stream = Files.newInputStream(client)) {
            byte[] block = new byte[64 * 1024];
            for (int count; (count = stream.read(block)) != -1;) digest.update(block, 0, count);
        }
        return new BigInteger(1, digest.digest());
    }

    public static Map<String, byte[]> patchClasses(Path client, ClassLoader loader,
            Iterable<String> classes, BiFunction<String, byte[], byte[]> patch) throws IOException {
        Map<String, byte[]> replacements = new HashMap<>();
        try (ZipFile archive = new ZipFile(client.toFile())) {
            // Preflight every hook before registering any replacements with the JVM.
            for (String name : classes) {
                String entry = name + ".class";
                ZipEntry zipEntry = archive.getEntry(entry);
                if (zipEntry == null) throw new IOException("missing Minecraft class: " + name);

                byte[] bytes = read(archive.getInputStream(zipEntry));

                if (loader != null &&
                        !MessageDigest.isEqual(bytes, read(loader.getResourceAsStream(entry)))) {
                    throw new IOException("unexpected classpath entry for " + name);
                }

                replacements.put(name, patch.apply(name, bytes));
            }
        }
        return replacements;
    }

    public static byte[] read(InputStream source) throws IOException {
        if (source == null) throw new IOException("missing Minecraft class");

        try (InputStream stream = source; ByteArrayOutputStream bytes = new ByteArrayOutputStream(
                )) {
            byte[] block = new byte[4096];
            for (int count; (count = stream.read(block)) != -1;) bytes.write(block, 0, count);
            return bytes.toByteArray();
        }
    }
}

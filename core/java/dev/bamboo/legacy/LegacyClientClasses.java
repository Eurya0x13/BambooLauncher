package dev.bamboo.legacy;

import java.io.DataInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.BiFunction;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;

/** Shares the vanilla client scan between legacy renderer hooks. */
final class LegacyClientClasses {
    private final Map<String, byte[]> bytes = new HashMap<>();
    private final Map<String, ClassNode> parsed = new HashMap<>();

    LegacyClientClasses(Path client) throws IOException {
        this(client, (name, code) -> code);
    }

    LegacyClientClasses(Path client, BiFunction<String, byte[], byte[]> transform) throws IOException {
        try (ZipFile zip = new ZipFile(client.toFile())) {
            Enumeration<? extends ZipEntry> entries = zip.entries();
            while (entries.hasMoreElements()) {
                ZipEntry entry = entries.nextElement();
                String name = entry.getName();
                if (!name.endsWith(".class") || name.indexOf('/') != -1) continue;
                try (DataInputStream stream = new DataInputStream(zip.getInputStream(entry))) {
                    byte[] code = new byte[(int) entry.getSize()];
                    stream.readFully(code);
                    String owner = name.substring(0, name.length() - 6);
                    bytes.put(owner, transform.apply(owner, code));
                }
            }
        }
    }

    boolean has(String name) {
        return bytes.containsKey(name);
    }

    byte[] code(String name) {
        byte[] code = bytes.get(name);
        if (code == null) throw new IllegalStateException("missing client class " + name);
        return code;
    }

    ClassNode get(String name) {
        if (!has(name)) throw new IllegalStateException("missing vanilla class " + name);
        return parsed.computeIfAbsent(name, key -> {
            ClassNode node = new ClassNode(Opcodes.ASM9);
            new ClassReader(bytes.get(key)).accept(node, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
            return node;
        });
    }

    List<ClassNode> referencing(String token) {
        byte[] needle = token.getBytes(StandardCharsets.US_ASCII);
        List<ClassNode> candidates = new ArrayList<>();
        bytes.forEach((name, code) -> {
            if (contains(code, needle)) candidates.add(get(name));
        });
        return candidates;
    }

    private static boolean contains(byte[] code, byte[] needle) {
        int limit = code.length - needle.length;
        for (int i = 0; i <= limit; i++) {
            int j = 0;
            while (j < needle.length && code[i + j] == needle[j]) j++;
            if (j == needle.length) return true;
        }
        return false;
    }
}

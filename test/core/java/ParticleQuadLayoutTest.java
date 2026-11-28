package dev.bamboo.terrain;

import java.nio.file.Path;
import java.util.HashMap;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.analysis.Analyzer;
import org.objectweb.asm.tree.analysis.BasicVerifier;

public final class ParticleQuadLayoutTest {
    public static void main(String[] args) throws Exception {
        if (args.length == 0 || args.length % 2 != 0) throw new IllegalArgumentException("Pass client JAR and mapping pairs");
        for (int i = 0; i < args.length; i += 2) {
            boolean expected = !args[i].startsWith("!");
            Path client = Path.of(expected ? args[i] : args[i].substring(1));
            var mappings = new AtlasMappings(args[i + 1].equals("-") ? null : Path.of(args[i + 1]));
            try (var jar = new ZipFile(client.toFile())) {
                AtlasPatch.Classes classes = owner -> {
                    var entry = jar.getEntry(owner + ".class");
                    if (entry == null) return null;
                    try (var bytes = jar.getInputStream(entry)) {
                        return bytes.readAllBytes();
                    }
                };
                var replacements = new HashMap<String, AtlasPatch.Replacement>();
                boolean packed = classes.read(mappings.type("com/mojang/blaze3d/vertex/ByteBufferBuilder")) != null;
                int targets = expected ? (packed ? 2 : 1) : 0;
                if (ParticleQuadPatch.apply(mappings, classes, replacements) != expected || replacements.size() != targets) {
                    throw new AssertionError("Unexpected particle shape in " + client);
                }
                for (var item : replacements.values()) {
                    var node = new ClassNode();
                    new ClassReader(item.patched()).accept(node, ClassReader.EXPAND_FRAMES);
                    for (var method : node.methods) {
                        if (method.instructions.size() != 0) new Analyzer<>(new BasicVerifier()).analyze(node.name, method);
                    }
                }
                if (expected && ParticleQuadPatch.apply(mappings, classes, replacements)) {
                    throw new AssertionError("Reinstalled the particle patch");
                }
                System.out.println(client.getFileName() + (expected ? ": verified particle hook" : ": original particle renderer"));
            }
        }
    }
}

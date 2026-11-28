package dev.bamboo.terrain;

import java.nio.file.Path;
import java.util.HashMap;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.analysis.Analyzer;
import org.objectweb.asm.tree.analysis.BasicVerifier;

/** Exercises the matcher and merged renderer hooks on actual client classes. */
public final class TerrainFacingLayoutTest {
    public static void main(String[] args) throws Exception {
        if (args.length % 2 != 0) throw new IllegalArgumentException("Pass client JAR and mapping pairs");
        for (int i = 0; i < args.length; i += 2) {
            String argument = args[i];
            boolean expected = !argument.startsWith("!");
            Path client = Path.of(expected ? argument : argument.substring(1));
            try (var archive = new ZipFile(client.toFile())) {
                AtlasPatch.Classes classes = name -> {
                    var entry = archive.getEntry(name + ".class");
                    if (entry == null) return null;
                    try (var input = archive.getInputStream(entry)) {
                        return input.readAllBytes();
                    }
                };
                var names = new AtlasMappings(args[i + 1].equals("-") ? null : Path.of(args[i + 1]));
                var patches = new HashMap<String, AtlasPatch.Replacement>();
                if (expected) patches.putAll(AtlasPatch.prepare(names, classes));
                var previous = new HashMap<>(patches);
                if (TerrainFacingPatch.apply(names, classes, patches) != expected) {
                    throw new AssertionError("Unexpected terrain layout for " + client);
                }
                if (expected) {
                    String compiler = patches.keySet().stream().filter(owner -> {
                        var type = new ClassNode();
                        new ClassReader(patches.get(owner).patched()).accept(type, ClassReader.SKIP_FRAMES);
                        return type.methods.stream().anyMatch(method -> method.name.equals("bamboo$groupOpaqueFaces"));
                    }).findFirst().orElseThrow();
                    verifyIncomplete(names, name -> name.equals(compiler) ? null : classes.read(name));
                    int modified = 0;
                    for (var entry : patches.entrySet()) {
                        if (entry.getValue() == previous.get(entry.getKey())) continue;
                        var type = new ClassNode();
                        new ClassReader(entry.getValue().patched()).accept(type, ClassReader.EXPAND_FRAMES);
                        for (var method : type.methods) {
                            if ((method.access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) == 0) {
                                new Analyzer<>(new BasicVerifier()).analyze(type.name, method);
                            }
                        }
                        modified++;
                    }
                    boolean vertexBuffers = classes.read(names.type("com/mojang/blaze3d/vertex/VertexBuffer")) != null;
                    if (modified != (vertexBuffers ? 4 : 5)) throw new AssertionError("Unexpected terrain class set");
                } else if (!patches.isEmpty()) {
                    throw new AssertionError("Changed an unsupported renderer");
                }
                System.out.println(client.getFileName() + " terrain layout " + (expected ? "verified" : "passed through"));
            }
        }
    }

    private static void verifyIncomplete(AtlasMappings names, AtlasPatch.Classes classes) throws Exception {
        var incomplete = new HashMap<String, AtlasPatch.Replacement>();
        try {
            if (TerrainFacingPatch.apply(names, classes, incomplete)) {
                throw new AssertionError("Installed an incomplete terrain patch");
            }
        } catch (IllegalStateException expected) {
            if (!expected.getMessage().contains("SectionCompiler")) throw expected;
        }
        if (!incomplete.isEmpty()) throw new AssertionError("Published part of a terrain patch");
    }
}

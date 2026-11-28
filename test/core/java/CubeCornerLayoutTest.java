package dev.bamboo.terrain;

import java.io.IOException;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.analysis.Analyzer;
import org.objectweb.asm.tree.analysis.BasicVerifier;

/** Checks the production matcher against real client classes and mappings. */
public final class CubeCornerLayoutTest {
    private static final String MODEL = "net/minecraft/client/model/geom/ModelPart";

    public static void main(String[] args) throws Exception {
        if (args.length == 0 || args.length % 2 != 0) {
            throw new IllegalArgumentException("Pass client JAR and mapping pairs, with - for named classes");
        }
        for (int i = 0; i < args.length; i += 2) {
            Path path = Path.of(args[i]);
            AtlasMappings names = new AtlasMappings(args[i + 1].equals("-") ? null : Path.of(args[i + 1]));
            try (ZipFile client = new ZipFile(path.toFile())) {
                verify(path, names, owner -> read(client, owner));
            }
        }
    }

    private static void verify(Path path, AtlasMappings names, AtlasPatch.Classes classes) throws Exception {
        String cube = names.type(MODEL + "$Cube");
        String vertex = names.type(MODEL + "$Vertex");
        Map<String, AtlasPatch.Replacement> patches = new HashMap<>();
        check(CubeCornerPatch.apply(names, classes, patches), path + " did not match");
        byte[] cubeBytes = classes.read(cube);
        if (cubeBytes == null) {
            cube = names.type(DisplayListCubePatch.CUBE);
            vertex = names.type(DisplayListCubePatch.VERTEX);
            check(patches.size() == 3 && patches.containsKey(cube) && patches.containsKey(vertex)
                    && patches.containsKey(names.type(DisplayListCubePatch.FACE)), "unexpected display-list targets");
        } else {
            ClassNode original = new ClassNode();
            new ClassReader(cubeBytes).accept(original, 0);
            boolean legacy = original.nestHostClass == null;
            check(patches.size() == (legacy ? 3 : 2) && patches.containsKey(cube) && patches.containsKey(vertex)
                    && patches.containsKey(names.type(MODEL)) == legacy, "unexpected targets");
        }
        check(!CubeCornerPatch.apply(names, classes, patches), "matching classes were patched twice");
        for (var patch : patches.values()) {
            var node = new ClassNode();
            new ClassReader(patch.patched()).accept(node, ClassReader.EXPAND_FRAMES);
            for (var method : node.methods) {
                new Analyzer<>(new BasicVerifier()).analyze(node.name, method);
            }
        }
        Map<String, AtlasPatch.Replacement> incomplete = new HashMap<>();
        String missingVertex = vertex;
        check(!CubeCornerPatch.apply(names, owner -> owner.equals(missingVertex) ? null : classes.read(owner), incomplete)
                && incomplete.isEmpty(), "published half of the patch");
        System.out.println(path.getFileName() + ": verified " + cube + " and " + vertex);
    }

    private static byte[] read(ZipFile client, String owner) throws IOException {
        var entry = client.getEntry(owner + ".class");
        if (entry == null) return null;
        try (var bytes = client.getInputStream(entry)) {
            return bytes.readAllBytes();
        }
    }

    private static void check(boolean passed, String message) {
        if (!passed) throw new AssertionError(message);
    }
}

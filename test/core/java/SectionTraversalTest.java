package dev.bamboo.terrain;

import java.io.IOException;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.IntInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.analysis.Analyzer;
import org.objectweb.asm.tree.analysis.BasicVerifier;

/** Exercises the same matcher against official obfuscated and named clients. */
public final class SectionTraversalTest {
    public static void main(String[] args) throws Exception {
        if (args.length == 0 || args.length % 2 != 0) {
            throw new IllegalArgumentException("Pass client JAR and mapping pairs, with - for named classes");
        }
        for (int i = 0; i < args.length; i += 2) {
            Path client = Path.of(args[i]);
            AtlasMappings names = new AtlasMappings(args[i + 1].equals("-") ? null : Path.of(args[i + 1]));
            try (ZipFile zip = new ZipFile(client.toFile())) {
                verify(client, names, owner -> read(zip, owner));
            }
        }
    }

    private static void verify(Path path, AtlasMappings names, AtlasPatch.Classes classes) throws Exception {
        Map<String, AtlasPatch.Replacement> changes = new HashMap<>();
        check(SectionTraversalPatch.apply(names, classes, changes), path + " did not match");
        check(changes.size() == 1, path + " changed more than the compiler");
        check(!SectionTraversalPatch.apply(names, classes, changes), path + " was patched twice");
        var entry = changes.entrySet().iterator().next();
        var compiler = new ClassNode();
        new ClassReader(entry.getValue().patched()).accept(compiler, ClassReader.EXPAND_FRAMES);
        for (var method : compiler.methods) {
            if ((method.access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) == 0) {
                new Analyzer<>(new BasicVerifier()).analyze(compiler.name, method);
            }
        }
        String position = names.type("net/minecraft/core/BlockPos");
        int loops = 0;
        for (var method : compiler.methods) {
            if (!"compile".equals(names.member(compiler.name, method.name, method.desc))) continue;
            for (var node : method.instructions) {
                if (node instanceof IntInsnNode limit && limit.getOpcode() == Opcodes.SIPUSH && limit.operand == 4096) loops++;
                if (node instanceof MethodInsnNode call && call.owner.equals(position)) {
                    check(!"betweenClosed".equals(names.member(position, call.name, call.desc)), "original loop survived");
                }
            }
        }
        check(loops == 1, "expected one integer traversal");

        Map<String, AtlasPatch.Replacement> incomplete = new HashMap<>();
        String cursor = names.type("net/minecraft/core/BlockPos$MutableBlockPos");
        check(!SectionTraversalPatch.apply(names, owner -> cursor.equals(owner) ? null : classes.read(owner), incomplete)
                && incomplete.isEmpty(), "published a patch without a compatible mutable position");
        System.out.println(path.getFileName() + ": verified " + compiler.name);
    }

    private static byte[] read(ZipFile file, String owner) throws IOException {
        var entry = file.getEntry(owner + ".class");
        if (entry == null) return null;
        try (var bytes = file.getInputStream(entry)) {
            return bytes.readAllBytes();
        }
    }

    private static void check(boolean passed, String message) {
        if (!passed) throw new AssertionError(message);
    }
}

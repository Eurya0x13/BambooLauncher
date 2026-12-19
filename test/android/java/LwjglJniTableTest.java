package dev.bamboo.terrain;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.jar.JarFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.IntInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;

public final class LwjglJniTableTest {
    public static void main(String[] args) throws Exception {
        String key = LwjglJniTable.OWNER + ".class";
        try (JarFile jar = new JarFile(args[0])) {
            byte[] bytes = jar.getInputStream(jar.getJarEntry(key)).readAllBytes();
            for (int java : new int[] {8, 17, 26}) {
                if (LwjglJniTable.patch(bytes, java) != null) throw new AssertionError();
            }

            for (int java : new int[] {21, 25}) {
                byte[] result = LwjglJniTable.patch(bytes, java);
                if (result == null || LwjglJniTable.patch(result, java) != null)
                    throw new AssertionError();

                ClassNode owner = new ClassNode();
                new ClassReader(result).accept(owner, 0);
                int matches = 0;
                for (var method : owner.methods) {
                    for (var insn : method.instructions) {
                        if (insn instanceof MethodInsnNode call && call.name.equals("nsetupEnvData")
                                && call.getPrevious() instanceof IntInsnNode count
                                && count.operand == (java == 21 ? 235 : 236)) matches++;
                    }
                }

                if (matches != 1) throw new AssertionError("Wrong JNI table size for Java " + java);
                if (args.length == 2) {
                    Path copy = Path.of(args[1], String.valueOf(java), key);
                    Files.createDirectories(copy.getParent());
                    Files.write(copy, result);
                }
            }
        }
    }
}

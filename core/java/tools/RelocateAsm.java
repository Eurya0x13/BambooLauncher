import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.commons.ClassRemapper;
import org.objectweb.asm.commons.Remapper;

import java.nio.file.Files;
import java.nio.file.Path;

final class RelocateAsm {
    private static final String ASM = "org/objectweb/asm/";

    public static void main(String[] args) throws Exception {
        Path input = Path.of(args[0]);
        Path output = Path.of(args[1]);
        String privateAsm = args.length == 3 ? args[2] : "dev/bamboo/terrain/asm/";
        Remapper names =
                new Remapper() {
                    @Override
                    public String map(String name) {
                        return name.startsWith(ASM)
                                ? privateAsm + name.substring(ASM.length())
                                : name;
                    }
                };

        try (var files = Files.walk(input)) {
            for (Path file : files.filter(path -> path.toString().endsWith(".class")).toList()) {
                ClassReader reader = new ClassReader(Files.readAllBytes(file));
                ClassWriter writer = new ClassWriter(0);
                reader.accept(new ClassRemapper(writer, names), 0);
                Path entry = output.resolve(names.map(reader.getClassName()) + ".class");
                Files.createDirectories(entry.getParent());
                Files.write(entry, writer.toByteArray());
            }
        }
    }
}

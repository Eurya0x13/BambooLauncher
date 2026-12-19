import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.jar.JarFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

public final class PatchOshi {
    private static final String PLATFORM = "oshi/hardware/platform/linux/";
    private static final String ANDROID = "dev/bamboo/game/AndroidHardware";

    public static void main(String[] arguments) throws IOException {
        try (JarFile original = new JarFile(arguments[0])) {
            Path output = Path.of(arguments[1]);
            patch(original, output, "LinuxCentralProcessor", "queryProcessorId", "processor",
                    "Loshi/hardware/CentralProcessor$ProcessorIdentifier;");
            patch(original, output, "LinuxGraphicsCard", "getGraphicsCards", "graphics",
                    "Ljava/util/List;");
        }
    }

    private static void patch(JarFile original, Path output, String type, String method,
            String fallback, String returnType) throws IOException {
        String classFile = PLATFORM + type + ".class";
        try (InputStream input = original.getInputStream(original.getJarEntry(classFile))) {
            ClassReader reader = new ClassReader(input);
            ClassWriter writer = new ClassWriter(reader, 0);
            int[] returns = {0};

            reader.accept(new ClassVisitor(Opcodes.ASM9, writer) {
                @Override
                public MethodVisitor visitMethod(int access, String name, String descriptor,
                        String signature, String[] exceptions) {
                    MethodVisitor target = super.visitMethod(access, name, descriptor, signature,
                            exceptions);

                    if (!name.equals(method) || !descriptor.equals("()" + returnType)) {
                        return target;
                    }

                    return new MethodVisitor(Opcodes.ASM9, target) {
                        @Override
                        public void visitInsn(int instruction) {
                            if (instruction == Opcodes.ARETURN) {
                                super.visitMethodInsn(Opcodes.INVOKESTATIC, ANDROID, fallback,
                                        "(" + returnType + ")" + returnType, false);
                                returns[0]++;
                            }

                            super.visitInsn(instruction);
                        }
                    };
                }
            }, 0);

            if (returns[0] == 0) {
                throw new IOException("Missing OSHI return in " + type + "." + method);
            }

            Path path = output.resolve(classFile);
            Files.createDirectories(path.getParent());
            Files.write(path, writer.toByteArray());
        }
    }
}

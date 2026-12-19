import java.nio.file.Files;
import java.nio.file.Path;
import java.util.jar.JarFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** Selects the audited GL entry table for the Zig validation build. */
public final class PatchLegacyGlCapabilities {
    private static final String CLASS = "org/lwjgl/opengl/ContextCapabilities";
    private static final String RESULT = "Ljava/util/Set;";
    private static final String METHOD = "initAllStubs";
    private static final String DESCRIPTOR = "(Z)" + RESULT;

    public static void main(String[] args) throws Exception {
        ClassReader reader;
        try (JarFile jar = new JarFile(args[0]);
                var input = jar.getInputStream(jar.getJarEntry(CLASS + ".class"))) {
            reader = new ClassReader(input);
        }
        ClassWriter writer = new ClassWriter(reader, 0);
        var patch = new ClassVisitor(Opcodes.ASM9, writer) {
            int replaced;

            @Override
            public MethodVisitor visitMethod(int access, String name, String descriptor,
                    String signature, String[] exceptions) {
                MethodVisitor method = super.visitMethod(access, name, descriptor, signature,
                        exceptions);
                if (!name.equals(METHOD) || !descriptor.equals(DESCRIPTOR)) return method;

                method.visitCode();
                method.visitVarInsn(Opcodes.ALOAD, 0);
                method.visitMethodInsn(
                        Opcodes.INVOKESTATIC, "org/lwjgl/opengl/BambooLegacyCapabilities",
                        "initialize", "(L" + CLASS + ";)" + RESULT, false);
                method.visitInsn(Opcodes.ARETURN);
                method.visitMaxs(1, 2);
                method.visitEnd();
                replaced++;

                return null;
            }
        };
        reader.accept(patch, 0);

        if (patch.replaced != 1)
            throw new IllegalStateException("Unexpected LWJGL 2 capability initializer");

        Files.write(Path.of(args[1]), writer.toByteArray());
    }
}

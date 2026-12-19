import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.jar.JarFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** Replaces the desktop monitor query in the pinned LWJGL 2 client. */
public final class PatchDesktopDisplayMode {
    private static final String MODE = "Lorg/lwjgl/opengl/DisplayMode;";

    public static void main(String[] args) throws Exception {
        ClassReader reader;
        try (JarFile jar = new JarFile(args[0]);
                InputStream display =
                        jar.getInputStream(jar.getJarEntry("org/lwjgl/opengl/Display.class"))) {
            reader = new ClassReader(display);
        }

        ClassWriter writer = new ClassWriter(reader, 0);
        DesktopModeVisitor patch = new DesktopModeVisitor(writer);
        reader.accept(patch, 0);

        if (patch.returnsPatched != 1) {
            throw new IllegalStateException("Unexpected LWJGL 2 desktop mode accessor");
        }

        Files.write(Path.of(args[1]), writer.toByteArray());
    }

    private static final class DesktopModeVisitor extends ClassVisitor {
        int returnsPatched;

        DesktopModeVisitor(ClassVisitor target) {
            super(Opcodes.ASM9, target);
        }

        @Override
        public MethodVisitor visitMethod(int access, String name, String descriptor,
                String signature, String[] exceptions) {
            MethodVisitor original = super.visitMethod(access, name, descriptor, signature,
                    exceptions);

            if (!name.equals("getDesktopDisplayMode") || !descriptor.equals("()" + MODE)) {
                return original;
            }

            return new MethodVisitor(Opcodes.ASM9, original) {
                @Override
                public void visitInsn(int opcode) {
                    if (opcode == Opcodes.ARETURN) {
                        // The stock startup mode on the stack supplies fallback dimensions.
                        super.visitMethodInsn(Opcodes.INVOKESTATIC, "org/lwjgl/opengl/LinuxDisplay",
                                "desktopMode", "(" + MODE + ")" + MODE, false);
                        returnsPatched++;
                    }

                    super.visitInsn(opcode);
                }
            };
        }
    }
}

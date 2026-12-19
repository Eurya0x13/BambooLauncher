import org.lwjgl.PointerBuffer;
import org.lwjgl.Version;
import org.lwjgl.system.MemoryStack;
import org.lwjgl.util.freetype.FT_Face;
import org.lwjgl.util.freetype.FreeType;
import org.lwjgl.util.tinyfd.TinyFileDialogs;

public final class LwjglSharedNativeTest {
    public static void main(String[] args) {
        String console = TinyFileDialogs.tinyfd_forceConsole;
        int original = TinyFileDialogs.tinyfd_getGlobalInt(console);
        int next = original == 0 ? 1 : 0;

        try {
            TinyFileDialogs.tinyfd_setGlobalInt(console, next);

            if (TinyFileDialogs.tinyfd_getGlobalInt(console) != next) {
                throw new AssertionError("TinyFD state did not round trip");
            }
        } finally {
            TinyFileDialogs.tinyfd_setGlobalInt(console, original);
        }

        try (MemoryStack stack = MemoryStack.stackPush()) {
            PointerBuffer pointer = stack.mallocPointer(1);
            check(FreeType.FT_Init_FreeType(pointer));
            long library = pointer.get(0);
            try {
                check(FreeType.FT_New_Face(library, args[0], 0, pointer));
                FT_Face face = FT_Face.create(pointer.get(0));
                try {
                    check(FreeType.FT_Set_Pixel_Sizes(face, 0, 20));
                    check(FreeType.FT_Load_Char(face, 'A', FreeType.FT_LOAD_RENDER));

                    if (face.glyph().bitmap().width() == 0 || face.glyph().bitmap().rows() == 0) {
                        throw new AssertionError("FreeType rendered an empty glyph");
                    }

                    System.out.println("LWJGL " + Version.getVersion() +
                            " shared TinyFD and FreeType PASS");
                } finally {
                    check(FreeType.FT_Done_Face(face));
                }
            } finally {
                check(FreeType.FT_Done_FreeType(library));
            }
        }
    }

    private static void check(int error) {
        if (error != 0) throw new AssertionError("FreeType error " + error);
    }
}

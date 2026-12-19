import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.IntBuffer;
import org.lwjgl.PointerBuffer;
import org.lwjgl.Version;
import org.lwjgl.stb.STBImageResize;
import org.lwjgl.system.MemoryStack;
import org.lwjgl.system.jemalloc.JEmalloc;
import org.lwjgl.util.shaderc.Shaderc;
import org.lwjgl.util.spvc.Spvc;

public final class Lwjgl343NativeTest {
    public static void main(String[] args) {
        ByteBuffer allocation = JEmalloc.je_malloc(64);
        if (allocation == null) throw new AssertionError("jemalloc returned no allocation");

        JEmalloc.je_free(allocation);
        try (MemoryStack stack = MemoryStack.stackPush()) {
            ByteBuffer color = stack.malloc(16);
            for (int i = 0; i < color.capacity(); i++) color.put(i, (byte) 127);

            ByteBuffer scaled = stack.malloc(4);
            if (STBImageResize.stbir_resize_uint8_linear(color, 2, 2, 0, scaled, 1, 1, 0,
                    STBImageResize.STBIR_RGBA) == null || scaled.get(0) != 127) {
                throw new AssertionError("Shared STB resize failed");
            }

            long compiler = Shaderc.shaderc_compiler_initialize();
            if (compiler == 0) throw new AssertionError("Shaderc initialization failed");
            try {
                long result = Shaderc.shaderc_compile_into_spv(compiler,
                    "#version 450\nvoid main() { gl_Position = vec4(0.0, 0.0, 0.0, 1.0); }\n",
                    Shaderc.shaderc_glsl_vertex_shader, "probe.vert", "main", 0);
                if (result == 0) throw new AssertionError("Shaderc returned no compilation result");
                try {
                    if (Shaderc.shaderc_result_get_compilation_status(
                            result) != Shaderc.shaderc_compilation_status_success) {
                        throw new AssertionError(Shaderc.shaderc_result_get_error_message(result));
                    }

                    ByteBuffer bytes = Shaderc.shaderc_result_get_bytes(result);
                    IntBuffer spirv = bytes.order(ByteOrder.nativeOrder()).asIntBuffer();
                    PointerBuffer handle = stack.mallocPointer(1);

                    check(Spvc.spvc_context_create(handle));
                    long context = handle.get(0);
                    try {
                        check(Spvc.spvc_context_parse_spirv(context, spirv, spirv.remaining(),
                                handle));
                    } finally {
                        Spvc.spvc_context_destroy(context);
                    }
                } finally {
                    Shaderc.shaderc_result_release(result);
                }
            } finally {
                Shaderc.shaderc_compiler_release(compiler);
            }
        }
        System.out.println("LWJGL " + Version.getVersion() +
                " jemalloc, shared STB, Shaderc and SPIRV-Cross PASS");
    }

    private static void check(int result) {
        if (result != Spvc.SPVC_SUCCESS) throw new AssertionError("SPIRV-Cross error " + result);
    }
}

package org.lwjgl.opengl;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;
import org.lwjgl.LWJGLException;

/** Initializes the pinned vanilla client's native GL entries. */
final class BambooLegacyCapabilities {
    private BambooLegacyCapabilities() {}

    static Set<String> initialize(ContextCapabilities capabilities) throws LWJGLException {
        InputStream list = BambooLegacyCapabilities.class.getResourceAsStream("zig-gl-entries.txt");
        if (list == null) throw new LWJGLException("Missing Bamboo legacy GL entry list");

        try (BufferedReader entries = new BufferedReader(new InputStreamReader(list,
                StandardCharsets.US_ASCII))) {
            String name;
            while ((name = entries.readLine()) != null) {
                long address = GLContext.getFunctionAddress(name);
                if (address == 0) throw new LWJGLException("Bamboo legacy GL is missing " + name);
                ContextCapabilities.class.getDeclaredField(name).setLong(capabilities, address);
            }
        } catch (IOException | ReflectiveOperationException error) {
            throw new LWJGLException("Could not initialize Bamboo legacy GL", error);
        }
        GLContext.setCapabilities(capabilities);

        // These flags select the stock client's VBO, multitexture, blend and FBO branches.
        // The OpenGL21 and ARB shader profile flags remain off until legacy GLSL is supported.
        return new HashSet<>(Arrays.asList("OpenGL11", "OpenGL13", "OpenGL14", "OpenGL15",
                "OpenGL20", "OpenGL30"));
    }
}

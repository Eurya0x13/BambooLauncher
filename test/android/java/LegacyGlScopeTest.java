import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import java.util.jar.JarFile;
import java.util.regex.Pattern;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/** Checks the native GL entry points reached by the pinned vanilla client. */
public final class LegacyGlScopeTest {
    private static final String PACKAGE = "org/lwjgl/opengl/";
    private static final Set<String> WRAPPER = Set.of("glActiveTexture", "glAlphaFunc", "glBegin",
            "glBindBuffer", "glCallList", "glCallLists", "glClientActiveTexture",
            "glClientActiveTextureARB", "glColor3f", "glColor4f", "glColorMaterial",
            "glColorPointer", "glDeleteLists", "glDisable", "glDisableClientState", "glDrawArrays",
            "glEnable", "glEnableClientState", "glEnd", "glEndList", "glFogf", "glFogfv", "glFogi",
            "glGenLists", "glGetError", "glGetFloatv", "glGetIntegerv", "glLightfv",
            "glLightModelfv", "glListBase", "glLoadIdentity", "glMatrixMode", "glMultMatrixf",
            "glMultiTexCoord2f", "glMultiTexCoord2fARB", "glNewList", "glNormal3f",
            "glNormalPointer", "glOrtho", "glPopAttrib", "glPopMatrix", "glPushAttrib",
            "glPushMatrix", "glRotatef", "glScaled", "glScalef", "glShadeModel", "glTexCoord2f",
            "glTexCoordPointer", "glTexEnvf", "glTexEnvfv", "glTexEnvi", "glTranslated",
            "glTranslatef", "glUseProgram", "glUseProgramObjectARB",
            "glVertex3f", "glVertexPointer", "glUniform1i", "glUniform1iARB", "glUniform1fv",
            "glUniform1fvARB", "glUniform2fv", "glUniform2fvARB", "glUniform3fv", "glUniform3fvARB",
            "glUniform4fv", "glUniform4fvARB", "glUniform1iv", "glUniform1ivARB", "glUniform2iv",
            "glUniform2ivARB", "glUniform3iv", "glUniform3ivARB", "glUniform4iv", "glUniform4ivARB",
            "glUniformMatrix2fv", "glUniformMatrix2fvARB", "glUniformMatrix3fv",
            "glUniformMatrix3fvARB", "glUniformMatrix4fv", "glUniformMatrix4fvARB",
            "glDeleteBuffers", "glDeleteBuffersARB", "glBindTexture", "glDeleteTextures",
            "glGenTextures", "glFramebufferTexture2D", "glFramebufferTexture2DEXT",
            "glTexParameteri", "glTexParameterf");
    private static final Map<String, String> ALIASES = Map.of("glActiveTextureARB",
            "glActiveTexture", "glBlendFuncSeparateEXT", "glBlendFuncSeparate", "glBindBufferARB",
            "glBindBuffer", "glBufferDataARB", "glBufferData", "glGenBuffersARB", "glGenBuffers");
    // Texture coordinate generation is used by the End portal renderer.
    private static final Set<String> OUTSIDE_FIRST_SCENES = Set.of("glTexGenfv", "glTexGeni");
    // The 1.7.10 renderer tests the unavailable occlusion-query capability before using these.
    private static final Set<String> OCCLUSION_QUERIES = Set.of(
            "glBeginQueryARB", "glEndQueryARB", "glGenQueriesARB", "glGetQueryObjectuivARB");
    private static final Set<String> DISPLAY_LIST_ENTRIES = Set.of("glCallLists", "glColor3f",
            "glFlush", "glGetTexParameterfv", "glGetTexParameteriv", "glListBase");

    private record Method(String owner, String name, String descriptor) {}
    private record References(Set<Method> calls, Set<String> addresses) {
        References() {
            this(new HashSet<>(), new HashSet<>());
        }
    }
    private record Bytecode(Map<Method, References> methods, Map<String, String> parents) {
        References lookup(Method method) {
            for (String owner = method.owner; owner != null; owner = parents.get(owner)) {
                References references = methods.get(new Method(owner, method.name,
                        method.descriptor));
                if (references != null) return references;
            }

            throw new AssertionError("Missing LWJGL method " + method);
        }
    }

    private static boolean glCall(String owner, String name) {
        return owner.startsWith(PACKAGE) && name.startsWith("gl");
    }

    private static Bytecode readMethods(Path jarPath, String prefix) throws Exception {
        Map<Method, References> methods = new HashMap<>();
        Map<String, String> parents = new HashMap<>();
        try (JarFile jar = new JarFile(jarPath.toFile())) {
            var entries = jar.entries();
            while (entries.hasMoreElements()) {
                var entry = entries.nextElement();
                if (!entry.getName().startsWith(prefix) || !entry.getName().endsWith(".class"))
                    continue;

                try (var input = jar.getInputStream(entry)) {
                    ClassReader code = new ClassReader(input);
                    parents.put(code.getClassName(), code.getSuperName());
                    code.accept(new ClassVisitor(Opcodes.ASM9) {
                        @Override
                        public MethodVisitor visitMethod(int access, String name,
                                String desc, String signature, String[] exceptions) {
                            References references = new References();
                            methods.put(new Method(code.getClassName(), name, desc), references);

                            return new MethodVisitor(Opcodes.ASM9) {
                                @Override
                                public void visitMethodInsn(int opcode, String owner,
                                        String name, String desc, boolean isInterface) {
                                    if (glCall(owner, name))
                                        references.calls.add(new Method(owner, name, desc));
                                }

                                @Override
                                public void visitFieldInsn(int opcode, String owner,
                                        String name, String desc) {
                                    if (opcode == Opcodes.GETFIELD &&
                                            owner.equals(PACKAGE + "ContextCapabilities") &&
                                            desc.equals("J"))
                                        references.addresses.add(name);
                                }
                            };
                        }
                    }, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
                }
            }
        }
        return new Bytecode(methods, parents);
    }

    private static Set<String> nativeAddresses(Method start, Bytecode lwjgl) {
        Set<String> addresses = new HashSet<>();
        Set<Method> visited = new HashSet<>();
        var pending = new ArrayDeque<Method>();

        pending.add(start);

        while (!pending.isEmpty()) {
            Method method = pending.removeFirst();
            if (!visited.add(method)) continue;

            References references = lwjgl.lookup(method);
            addresses.addAll(references.addresses);
            pending.addAll(references.calls);
        }

        if (addresses.isEmpty()) throw new AssertionError("No native GL address for " + start);

        return addresses;
    }

    private static void verifyHash(Path path, String algorithm, String expected) throws Exception {
        String actual = HexFormat.of().formatHex(MessageDigest.getInstance(algorithm)
                .digest(Files.readAllBytes(path)));
        if (!actual.equals(expected)) throw new AssertionError("Unexpected artifact " + path);
    }

    public static void main(String[] args) throws Exception {
        if (args.length < 4 || args.length > 5) {
            throw new IllegalArgumentException(
                    "Pass client.jar, lwjgl2.jar, MobileGL GetProcAddress.cpp, " +
                    "zig-gl-entries.txt [official client SHA-1]");
        }

        boolean exactScope = args.length == 4;
        Path client = Path.of(args[0]);
        Path lwjglJar = Path.of(args[1]);

        verifyHash(client, "SHA-1",
                exactScope ? "0f275bc1547d01fa5f56ba34bdc87d981ee12daf" : args[4]);
        verifyHash(lwjglJar, "SHA-256",
                "833e721817f70d1445eec13d8ce5a86e12af70efac5014356302e2bbc68b3fe2");

        var lookup = Pattern.compile("(?m)^\\h*GETPROC\\((gl\\w+),\\h*name\\)")
                .matcher(Files.readString(Path.of(args[2])));
        Set<String> backend = new HashSet<>();
        while (lookup.find()) backend.add(lookup.group(1));

        var lwjgl = readMethods(lwjglJar, PACKAGE);
        Set<String> used = new TreeSet<>();
        Set<Method> calls = new HashSet<>();

        for (References references : readMethods(client, "").methods.values())
            calls.addAll(references.calls);

        for (Method call : calls) used.addAll(nativeAddresses(call, lwjgl));

        Set<String> unassigned = new TreeSet<>(used);
        unassigned.removeAll(backend);
        unassigned.removeAll(WRAPPER);
        unassigned.removeAll(OUTSIDE_FIRST_SCENES);
        unassigned.removeAll(OCCLUSION_QUERIES);

        for (var alias : ALIASES.entrySet()) {
            if ((exactScope && !used.contains(alias.getKey())) ||
                    !backend.contains(alias.getValue())) {
                throw new AssertionError("Invalid backend alias " + alias);
            }

            unassigned.remove(alias.getKey());
        }

        if (!unassigned.isEmpty())
            throw new AssertionError("Unassigned native GL entries " + unassigned);

        if (exactScope) {
            for (String name : WRAPPER) {
                if (!used.contains(name) && !DISPLAY_LIST_ENTRIES.contains(name)) {
                    throw new AssertionError("Unused wrapper entry " + name);
                }
            }

            for (String name : OUTSIDE_FIRST_SCENES)
                if (!used.contains(name)) throw new AssertionError("Unused deferred entry " + name);
        }

        var active = new TreeSet<>(used);
        active.removeAll(OUTSIDE_FIRST_SCENES);
        active.removeAll(OCCLUSION_QUERIES);
        if (exactScope) active.addAll(DISPLAY_LIST_ENTRIES);

        var packaged = Files.readAllLines(Path.of(args[3]));
        if (!exactScope) {
            active.removeAll(packaged);
            if (!active.isEmpty())
                throw new AssertionError("Entries missing from the validation JAR: " + active);
        } else if (!packaged.equals(new ArrayList<>(active))) {
            throw new AssertionError(
                    "The validation JAR's entry table differs from the pinned vanilla scope");
        }

        long zig = used.stream().filter(WRAPPER::contains).count();
        long deferred = used.stream().filter(name -> OUTSIDE_FIRST_SCENES.contains(name)
                || OCCLUSION_QUERIES.contains(name)).count();
        System.out.printf(
                "%d LWJGL calls, %d native GL entries, %d in Zig, %d in MobileGL, %d deferred%n",
                calls.size(), used.size(), zig, used.size() - zig - deferred, deferred);
    }
}

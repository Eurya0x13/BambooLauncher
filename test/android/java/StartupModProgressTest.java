package dev.bamboo.terrain;

import java.io.InputStream;
import java.lang.reflect.Method;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.commons.ClassRemapper;
import org.objectweb.asm.commons.Remapper;
import org.objectweb.asm.tree.*;

/** A loader waiting on its own dialog must receive input even before the first game swap. */
public final class StartupModProgressTest {
    private static final String HANDLER = "net/minecraftforge/fml/client/FMLClientHandler";
    private static final String WINDOW = "net/neoforged/fml/earlydisplay/DisplayWindow";
    private static final String TINYFD = "org/lwjgl/util/tinyfd/TinyFileDialogs";
    private static final String SIGNALS = "dev/bamboo/startup/StartupSignals";
    private static boolean released, waited;

    public static class Signals {
        public static void showGamePrompt() {
            released = true;
        }
    }

    public static class Query {
        public boolean isSynchronous() {
            return true;
        }
    }

    public static class Confirmation {
        public Confirmation(Query query) {
            if (!released)
                throw new AssertionError("Forge opened a confirmation under the startup cover");
        }
    }

    public static class ForgeHandler {
        public void queryUser(Query query) {
            new Confirmation(query);
            if (query.isSynchronous()) markWaiting();
        }
    }

    public static class NativeDialogs {
        public static boolean tinyfd_messageBox(CharSequence title, CharSequence content,
                CharSequence type, CharSequence icon, boolean answer) {
            if (!released)
                throw new AssertionError(
                        "NeoForge waited for a native dialog under the startup cover");

            markWaiting();
            return answer;
        }
    }

    public static class EarlyWindow {
        public boolean crashElegantly(boolean answer) {
            return NativeDialogs.tinyfd_messageBox("Game", "Window unavailable", "yesno", "error",
                    answer);
        }

        public void resize() {}
    }

    public static void markWaiting() {
        waited = true;
    }

    private static String name(Class<?> type) {
        return type.getName().replace('.', '/');
    }

    private static byte[] fixture(Class<?> type) throws Exception {
        try (InputStream input = type.getResourceAsStream("/" + name(type) + ".class")) {
            return input.readAllBytes();
        }
    }

    private static byte[] rename(byte[] input, Map<String, String> names) {
        ClassWriter writer = new ClassWriter(0);
        new ClassReader(input).accept(new ClassRemapper(writer, new Remapper(Opcodes.ASM9) {
            @Override
            public String map(String original) { return names.getOrDefault(original,
                    original); }
        }), 0);
        return writer.toByteArray();
    }

    private static byte[] legacy(byte[] input) throws Exception {
        // The Java 8 agent and Java 17 agent deliberately live in different packages.
        Class<?> adapter = Class.forName("dev.bamboo.legacy.StartupModProgress");
        Method patch = adapter.getDeclaredMethod("patch", String.class, byte[].class,
                ClassNode.class);
        patch.setAccessible(true);

        return (byte[]) patch.invoke(null, HANDLER, input, null);
    }

    private static Class<?> instrument(Class<?> type,
            Map<String, String> names, boolean forge) throws Exception {
        byte[] input = rename(fixture(type), names);
        byte[] patched = forge ? legacy(input) : StartupModProgress.patchPrompt(input);
        if (patched == null) throw new AssertionError("missed " + type.getSimpleName());

        Map<String, String> testNames = new HashMap<>();
        names.forEach((fixture, original) -> testNames.put(original, fixture));
        testNames.put(SIGNALS, name(Signals.class));
        byte[] runtime = rename(patched, testNames);

        return new ClassLoader(type.getClassLoader()) {
            Class<?> loadFixture() {
                return defineClass(null, runtime, 0, runtime.length);
            }
        }.loadFixture();
    }

    private static byte[] read(Path jar, String owner) throws Exception {
        try (ZipFile zip = new ZipFile(jar.toFile())) {
            var entry = zip.getEntry(owner + ".class");
            if (entry == null) throw new AssertionError(owner + " missing from " + jar);
            try (InputStream input = zip.getInputStream(entry)) { return input.readAllBytes(); }
        }
    }

    private static boolean handoff(AbstractInsnNode instruction) {
        return instruction instanceof MethodInsnNode call &&
                call.getOpcode() == Opcodes.INVOKESTATIC && call.owner.equals(SIGNALS) &&
                call.name.equals("showGamePrompt") && call.desc.equals("()V");
    }

    private static void verifyRealPrompts(Path forge, Path earlyDisplay) throws Exception {
        byte[] legacy = legacy(read(forge, HANDLER));
        byte[] modern = StartupModProgress.patchPrompt(read(earlyDisplay, WINDOW));

        if (legacy == null || modern == null)
            throw new AssertionError("unrecognized loader prompt");

        ClassNode handler = new ClassNode(), window = new ClassNode();
        new ClassReader(legacy).accept(handler, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
        new ClassReader(modern).accept(window, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);

        if (handler.methods.stream().noneMatch(m -> m.name.equals("queryUser") &&
                handoff(m.instructions.getFirst())))
            throw new AssertionError("Forge handoff must precede the confirmation");

        int dialogs = 0;
        for (MethodNode method : window.methods) {
            if (!method.name.equals("crashElegantly") &&
                    !method.name.startsWith("lambda$crashElegantly$"))
                continue;

            for (AbstractInsnNode instruction : method.instructions) {
                if (instruction instanceof MethodInsnNode call && call.owner.equals(TINYFD) &&
                        call.name.equals("tinyfd_messageBox")) {
                    if (!handoff(instruction.getPrevious()))
                        throw new AssertionError("unguarded native error dialog");
                    dialogs++;
                }
            }
        }

        if (dialogs == 0) throw new AssertionError("no native dialogs examined");
    }

    public static void main(String[] args) throws Exception {
        Class<?> handler = instrument(ForgeHandler.class, Map.of(name(ForgeHandler.class), HANDLER,
                name(Query.class), "net/minecraftforge/fml/common/StartupQuery",
                name(Confirmation.class), "net/minecraftforge/fml/client/GuiConfirmation"), true);
        handler.getMethod("queryUser", Query.class).invoke(handler.getConstructor()
                .newInstance(), new Query());
        if (!waited) throw new AssertionError("Forge synchronous path was skipped");

        Class<?> window = instrument(EarlyWindow.class, Map.of(name(EarlyWindow.class), WINDOW,
                name(NativeDialogs.class), TINYFD), false);
        Object early = window.getConstructor().newInstance();
        released = waited = false;
        window.getMethod("resize").invoke(early);

        if (released)
            throw new AssertionError("ordinary early-window operations changed the startup state");

        for (boolean answer : new boolean[]{false, true}) {
            released = waited = false;
            boolean result = (boolean) window.getMethod("crashElegantly", boolean.class)
                    .invoke(early, answer);

            if (!waited || result != answer)
                throw new AssertionError("native dialog response changed");
        }

        if (args.length == 2) {
            verifyRealPrompts(Path.of(args[0]), Path.of(args[1]));
        } else if (args.length != 0) {
            throw new IllegalArgumentException("optional arguments: forge.jar earlydisplay.jar");
        }
    }
}

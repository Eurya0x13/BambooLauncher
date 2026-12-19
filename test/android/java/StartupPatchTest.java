package dev.bamboo.terrain;

import java.io.InputStream;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Proxy;
import java.nio.file.Path;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionException;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.*;

/** Exercises the injected control flow with real JVM verification and an observable host. */
public final class StartupPatchTest {
    public static class Level {}
    public static class Client {
        public Level level;
        private Level lastLevel;

        public void setLevel(Level value) {
            lastLevel = level;
            level = value;
        }

        public void setOverlay(Overlay value) {
            overlay = value;
        }

        public boolean ready;
        public Overlay overlay;
        public Gui gui = new Gui();

        public boolean isGameLoadFinished() {
            return ready;
        }

        private void onGameLoadFinished() {
            ready = true;
        }

        public Overlay getOverlay() {
            return overlay;
        }
    }

    public static class Overlay {}
    public static class LoadingOverlay extends Overlay {}
    public static class InteractionPrompt extends LoadingOverlay {}
    public interface Reload {
        float getActualProgress();

        CompletableFuture<?> done();

        default void checkExceptions() {
            CompletableFuture<?> future = done();
            if (future.isCompletedExceptionally()) future.join();
        }
    }

    public static class Simple implements Reload {
        public float getActualProgress() {
            return .625f;
        }

        public CompletableFuture<?> done() {
            return CompletableFuture.completedFuture(null);
        }
    }

    public static class Renderer {
        public Client client = new Client();
        public String image;

        public void render(boolean draw) {
            if (!draw) return;
            if (client.getOverlay() != null) {
                image = "custom overlay";
            } else {
                image = "game";
            }
        }
    }

    public static class Gui {
        public Overlay overlay;

        public Overlay overlay() {
            return overlay;
        }

        public void setOverlay(Overlay value) {
            overlay = value;
        }

        public void extractRenderState(boolean draw, boolean ready) {}
    }

    public static class SplitRenderer {
        public Client client = new Client();
        public boolean draw;
        public String image;

        public void extract(boolean draw) {
            this.draw = draw;
            client.gui.extractRenderState(draw, client.ready);
        }

        public void render() {
            if (!draw) return;
            image = "game";
        }

        public void render(boolean display) {
            if (!draw || !display) return;
            image = "game";
        }
    }

    public static class ClientSplitRenderer {
        public Client client = new Client();
        public boolean draw;
        public String image;

        public void extract(boolean draw) {
            this.draw = draw;
            extractOverlay(draw, client.ready);
        }

        private void extractOverlay(boolean draw, boolean ready) {
            if (client.getOverlay() != null) {
                image = "loading";
            } else if (draw && ready) {
                image = "game geometry";
            }
        }

        public void render(boolean display) {
            if (!draw || !display) return;
            image = "game";
        }
    }

    public static class Signals {
        public static boolean active = true;
        public static String scenes = "";

        public static void levelTrackingReady() {
            scenes += "M";
        }

        public static void levelChanged(Object value) {
            scenes += value == null ? "M" : "W";
        }

        public static void overlayChanged(Object overlay, Class<?> vanilla, boolean forge) {
            scenes += overlay != null && isLoadingOverlay(overlay.getClass(), vanilla, forge) ? "+"
                    : "-";
        }

        public static int began, drawn, fallbacks;
        public static float progress;
        private static boolean candidate;
        private static boolean completedLoad;

        public static boolean observingFrames() {
            return active;
        }

        public static void clearFrame() {
            candidate = false;
        }

        public static void beginFrame() {
            ++began;
            candidate = true;
        }

        public static void frameDrawn() {
            if (candidate) ++drawn;
            clearFrame();
        }

        public static void resources(float value) {
            progress = value;
        }

        public static void useGameSplash() {
            ++fallbacks;
            active = false;
        }

        public static void gameLoadCompleted() {
            completedLoad = true;
        }

        public static boolean gameLoadComplete() {
            return completedLoad;
        }

        public static boolean isLoadingOverlay(Class<?> actual, Class<?> vanilla, boolean forge) {
            return dev.bamboo.startup.StartupSignals.isLoadingOverlay(actual, vanilla, forge);
        }
    }

    private static String name(Class<?> type) {
        return type.getName().replace('.', '/');
    }

    private static Class<?> transformed(Class<?> source, StartupNames names,
            boolean neoForge) throws Exception {
        return transformed(source, names, neoForge, null);
    }

    private static Class<?> transformed(Class<?> source, StartupNames names, boolean neoForge,
                                        StartupPatch.SplitFrames frames) throws Exception {
        String owner = name(source);
        byte[] input;
        try (InputStream in = source.getResourceAsStream("/" + owner + ".class")) {
            input = in.readAllBytes();
        }
        if (source == Renderer.class) input = discardLocalsAtReturn(input, "render");
        if (source == Client.class) input = discardLocalsAtReturn(input, "<init>");

        byte[] patched = StartupPatch.patch(names, owner, input, neoForge, frames);
        if (patched == null) throw new AssertionError(owner + " was not patched");

        ClassNode type = new ClassNode();
        new ClassReader(patched).accept(type, 0);

        for (MethodNode method : type.methods) {
            for (AbstractInsnNode insn : method.instructions) {
                if (insn instanceof MethodInsnNode call &&
                        call.owner.equals("dev/bamboo/startup/StartupSignals")) {
                    call.owner = name(Signals.class);
                }
            }
        }

        ClassWriter writer = new ClassWriter(0);
        type.accept(writer);

        return define(writer.toByteArray());
    }

    private static byte[] discardLocalsAtReturn(byte[] bytes, String target) {
        ClassNode type = new ClassNode();
        new ClassReader(bytes).accept(type, ClassReader.EXPAND_FRAMES);
        MethodNode render = type.methods.stream().filter(method ->
                method.name.equals(target)).findFirst().orElseThrow();
        AbstractInsnNode last = render.instructions.getLast();
        while (last.getOpcode() < 0) last = last.getPrevious();
        for (AbstractInsnNode before = last.getPrevious(); before != null &&
                before.getOpcode() < 0;) {
            AbstractInsnNode previous = before.getPrevious();
            if (before instanceof FrameNode) render.instructions.remove(before);
            before = previous;
        }

        // The original renderer can discard this and every argument at a void return.
        render.instructions.insertBefore(last, new LabelNode());
        render.instructions.insertBefore(last, new FrameNode(Opcodes.F_NEW, 0, null, 0, null));
        ClassWriter writer = new ClassWriter(0);
        type.accept(writer);

        return writer.toByteArray();
    }

    private static Class<?> define(byte[] bytes) {
        return new ClassLoader(StartupPatchTest.class.getClassLoader()) {
            Class<?> define() {
                return defineClass(null, bytes, 0, bytes.length);
            }
        }.define();
    }

    private static Overlay loaderOverlay(String owner) throws Exception {
        ClassWriter writer = new ClassWriter(ClassWriter.COMPUTE_MAXS);
        writer.visit(Opcodes.V17, Opcodes.ACC_PUBLIC, owner, null, name(LoadingOverlay.class),
                null);
        var init = writer.visitMethod(Opcodes.ACC_PUBLIC, "<init>", "()V", null, null);
        init.visitCode();
        init.visitVarInsn(Opcodes.ALOAD, 0);
        init.visitMethodInsn(Opcodes.INVOKESPECIAL, name(LoadingOverlay.class), "<init>", "()V",
                false);
        init.visitInsn(Opcodes.RETURN);
        init.visitMaxs(0, 0);
        init.visitEnd();
        writer.visitEnd();

        return (Overlay)define(writer.toByteArray()).getConstructor().newInstance();
    }

    public static void main(String[] args) throws Exception {
        StartupNames n = new StartupNames(name(Client.class), name(Renderer.class),
                name(Overlay.class), name(LoadingOverlay.class),
                name(Reload.class), name(Simple.class), "isGameLoadFinished", "getOverlay",
                "getActualProgress", "render", "(Z)V", false, name(Level.class));
        verifyScenes(n);
        verifyDraws(n, false);
        verifyDraws(n, true);
        verifyCompletionCallback();
        verifyResources(n);
        var gui = new StartupPatch.GuiFrames(name(Gui.class), "gui", "overlay");
        verifySplitDraws(SplitRenderer.class, new StartupPatch.SplitFrames("()V", gui));
        verifySplitDraws(SplitRenderer.class, new StartupPatch.SplitFrames("(Z)V", gui));
        verifySplitDraws(ClientSplitRenderer.class, new StartupPatch.SplitFrames("(Z)V", null));

        if (args.length != 0 && !StartupPatch.verifyJar(Path.of(args[0]),
                StartupNames.mojang(args.length == 2 ? Path.of(args[1]) : null))) {
            throw new AssertionError("known client failed lifecycle preflight");
        }
    }

    private static void verifyScenes(StartupNames n) throws Exception {
        Signals.active = false; // the startup overlay has already handed off
        Class<?> client = transformed(Client.class, n, false);
        Object game = client.getConstructor().newInstance();
        Level level = new Level();

        client.getMethod("setLevel", Level.class).invoke(game, level);

        if (client.getField("level").get(game) != level)
            throw new AssertionError("lost level assignment");

        var set = client.getMethod("setOverlay", Overlay.class);
        set.invoke(game, new LoadingOverlay());
        set.invoke(game, new InteractionPrompt());
        client.getMethod("setLevel", Level.class).invoke(game, (Object)null);
        var frames = new StartupPatch.SplitFrames("()V", new StartupPatch.GuiFrames(name(Gui.class),
                "gui", "overlay"));
        Class<?> gui = transformed(Gui.class, n, false, frames);
        Object instance = gui.getConstructor().newInstance();

        gui.getMethod("setOverlay", Overlay.class).invoke(instance, new LoadingOverlay());
        gui.getMethod("setOverlay", Overlay.class).invoke(instance, (Object)null);
        if (!Signals.scenes.equals("MW+-M+-")) throw new AssertionError(Signals.scenes);

        Signals.active = true;
    }

    private static void verifySplitDraws(Class<?> source,
            StartupPatch.SplitFrames frames) throws Exception {
        Signals.active = true;
        Signals.began = Signals.drawn = Signals.fallbacks = 0;
        StartupNames n = new StartupNames(name(Client.class), name(source), name(Overlay.class),
                name(LoadingOverlay.class), name(Reload.class), name(Simple.class),
                "isGameLoadFinished", "getOverlay", "getActualProgress", "render", "(Z)V", false,
                        name(Level.class));
        Class<?> renderer = transformed(source, n, false, frames);
        Object instance = renderer.getConstructor().newInstance();
        Client client = (Client)renderer.getField("client").get(instance);
        var extract = renderer.getMethod("extract", boolean.class);
        boolean takesDisplay = frames.renderDescriptor().equals("(Z)V");
        var render = takesDisplay ? renderer.getMethod("render", boolean.class)
                : renderer.getMethod("render");
        Object[] drawArgs = takesDisplay ? new Object[]{true} : new Object[]{};

        client.ready = true;

        if (frames.gui() == null) {
            client.overlay = new LoadingOverlay();
        } else {
            client.gui.overlay = new LoadingOverlay();
        }

        extract.invoke(instance, true);
        client.overlay = null;
        client.gui.overlay = null;
        render.invoke(instance, drawArgs);

        if (Signals.began != 0 || Signals.drawn != 0)
            throw new AssertionError("extracted loading frame was accepted");

        extract.invoke(instance, false);
        render.invoke(instance, drawArgs);
        if (Signals.drawn != 0) throw new AssertionError("skipped draw was accepted");

        extract.invoke(instance, true);

        if (Signals.began != 2 || Signals.drawn != 0)
            throw new AssertionError("wrong extraction signal");

        render.invoke(instance, drawArgs);
        if (Signals.drawn != 1) throw new AssertionError("missing split frame draw");
    }

    private static void verifyDraws(StartupNames n, boolean neoForge) throws Exception {
        Signals.active = true;
        Signals.began = Signals.drawn = Signals.fallbacks = 0;
        Class<?> renderer = transformed(Renderer.class, n, neoForge);
        Object instance = renderer.getConstructor().newInstance();
        Client client = (Client)renderer.getField("client").get(instance);
        var render = renderer.getMethod("render", boolean.class);

        render.invoke(instance, true);
        if (Signals.drawn != 0) throw new AssertionError("unready frame was counted");

        client.overlay = new LoadingOverlay();
        render.invoke(instance, true);
        client.ready = true;
        render.invoke(instance, true);

        if (neoForge) {
            client.overlay =
                    loaderOverlay("net/neoforged/neoforge/client/loading/NeoForgeLoadingOverlay");
            render.invoke(instance, true);
            client.overlay = loaderOverlay("net/minecraftforge/client/loading/ForgeLoadingOverlay");
            render.invoke(instance, true);
        }

        if (Signals.began != 0 || Signals.drawn != 0 || Signals.fallbacks != 0) {
            throw new AssertionError("loading overlay caused an early handoff");
        }

        client.overlay = null;
        render.invoke(instance, false);
        if (Signals.drawn != 0) throw new AssertionError("early return marked drawn");

        int before = Signals.began;
        render.invoke(instance, true);

        if (Signals.began != before + 1 || Signals.drawn != 1)
            throw new AssertionError("normal frame missing");

        Signals.active = false;
        render.invoke(instance, true);

        if (Signals.began != before + 1 || Signals.drawn != 1)
            throw new AssertionError("continued after handoff");

        Signals.active = true;
        client.ready = false;
        client.overlay = new InteractionPrompt();
        render.invoke(instance, true);

        if (Signals.fallbacks != 1 || Signals.drawn != 1)
            throw new AssertionError("interactive prompt was hidden");
    }

    private static void verifyCompletionCallback() throws Exception {
        Signals.active = true;
        Signals.completedLoad = false;
        Signals.began = Signals.drawn = Signals.fallbacks = 0;
        StartupNames n = new StartupNames(name(Client.class), name(Renderer.class),
                name(Overlay.class), name(LoadingOverlay.class),
                name(Reload.class), name(Simple.class), "onGameLoadFinished", "getOverlay",
                "getActualProgress", "render", "(Z)V", true, name(Level.class));
        Class<?> renderer = transformed(Renderer.class, n, false);
        Object instance = renderer.getConstructor().newInstance();
        var render = renderer.getMethod("render", boolean.class);

        render.invoke(instance, true);

        if (Signals.drawn != 0)
            throw new AssertionError("handed off before the completion callback");

        Class<?> clientType = transformed(Client.class, n, false);
        Object clientInstance = clientType.getConstructor().newInstance();
        var completion = clientType.getDeclaredMethod("onGameLoadFinished");

        completion.setAccessible(true);
        completion.invoke(clientInstance);
        Client client = (Client)renderer.getField("client").get(instance);
        client.overlay = new LoadingOverlay();
        render.invoke(instance, true);

        if (Signals.drawn != 0)
            throw new AssertionError("handed off before the loading overlay cleared");

        client.overlay = null;
        render.invoke(instance, true);

        if (Signals.drawn != 1)
            throw new AssertionError("completion callback did not admit a normal frame");
    }

    private static void verifyResources(StartupNames n) throws Exception {
        Signals.fallbacks = 0;
        Class<?> simple = transformed(Simple.class, n, false);
        float value = (float)simple.getMethod("getActualProgress").invoke(simple.getConstructor()
                .newInstance());

        if (Signals.progress != .625f || value != .625f)
            throw new AssertionError("wrong progress value");

        Class<?> reload = transformed(Reload.class, n, false);
        var error = new IllegalStateException("broken resources");
        var ready = CompletableFuture.completedFuture(null);
        var broken = CompletableFuture.failedFuture(error);

        for (var future : java.util.List.of(ready, broken)) {
            Object proxy = Proxy.newProxyInstance(reload.getClassLoader(), new Class<?>[]{reload},
                    (self, method, values) -> method.isDefault()
                    ? InvocationHandler.invokeDefault(self, method) : future);

            try {
                reload.getMethod("checkExceptions").invoke(proxy);
                if (future == broken || Signals.fallbacks != 0)
                    throw new AssertionError("unexpected reload outcome");
            } catch (InvocationTargetException failure) {
                if (future != broken ||
                        !(failure.getCause() instanceof CompletionException completion) ||
                        completion.getCause() != error || Signals.fallbacks != 1)
                    throw failure;
            }
        }
    }
}

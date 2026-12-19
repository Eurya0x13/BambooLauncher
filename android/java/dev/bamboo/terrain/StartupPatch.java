package dev.bamboo.terrain;

import dev.bamboo.startup.StartupSignals;
import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.security.ProtectionDomain;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.List;
import java.util.Set;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/** Trace game-owned loading and normal frames, and publish the game's own reload progress. */
final class StartupPatch implements Opcodes {
    private static final String SIGNAL = "dev/bamboo/startup/StartupSignals";
    private static final String BEGIN = "bamboo$beginStartupDraw";
    private static final String FUTURE = "java/util/concurrent/CompletableFuture";
    private static final String GUI = "net/minecraft/client/gui/Gui";
    private static final String GPU_SURFACE = "com/mojang/renderpearl/api/device/GpuSurface";
    private static final String BLAZE3D = "com/mojang/blaze3d/";

    record GuiFrames(String owner, String field, String overlayGetter) {}
    record SplitFrames(String renderDescriptor, GuiFrames gui) {}

    private StartupPatch() {}

    static void install(Path client, Instrumentation instrumentation) {
        try {
            String property = System.getProperty("bamboo.android.clientMappings");
            StartupNames source = StartupNames.mojang(property == null ? null : Path.of(property));
            if (source == null) return;

            SplitFrames frames;
            try (ZipFile jar = new ZipFile(client.toFile())) {
                frames = splitFrames(jar, source);
                if (!verifyJar(jar, source, frames)) return;
            }
            String mode = System.getProperty("bamboo.android.gameLoader", "vanilla");
            List<StartupNames> possible = new ArrayList<>();

            if (mode.equals("fabric") || mode.equals("quilt")) {
                Enumeration<URL> urls = ClassLoader.getSystemResources("mappings/mappings.tiny");
                while (urls.hasMoreElements()) {
                    try (var reader = new BufferedReader(new InputStreamReader(
                            urls.nextElement().openStream(), StandardCharsets.UTF_8))) {
                        StartupNames table = source.tiny(reader);
                        if (table != null && !possible.contains(table)) possible.add(table);
                    }
                }

                if (possible.isEmpty()) return;
            } else if (mode.equals("neoforge")) {
                String loaderMappings = System.getProperty("bamboo.android.loaderMappings");
                if (loaderMappings != null) {
                    StartupNames srg = source.srg(Path.of(loaderMappings));
                    if (srg != null) possible.add(srg);
                }

                possible.add(source.named());
            } else if (mode.equals("vanilla")) {
                possible.add(source);
            } else {
                return;
            }

            // Confirm one shared helper is actually visible across Knot and named module layers.
            Module helper = Class.forName(SIGNAL.replace('/', '.'), false, null).getModule();
            ClassLoader system = ClassLoader.getSystemClassLoader();
            instrumentation.addTransformer(new ClassFileTransformer() {
                @Override
                public byte[] transform(Module module, ClassLoader loader, String name,
                        Class<?> redefining, ProtectionDomain domain, byte[] bytes) {
                    if (redefining != null || name == null) return null;

                    boolean matched = false;
                    for (StartupNames table : possible) {
                        boolean gui = frames != null && frames.gui() != null &&
                                name.equals(frames.gui().owner());
                        if (!gui && !target(table, name)) continue;

                        matched = true;

                        try {
                            if (!LauncherAgent.isGameLoader(mode, loader, module, system)) {
                                unsupported(name + " in an unrecognized game loader");
                                return null;
                            }

                            byte[] patched = patch(table, name, bytes, mode.equals("neoforge"),
                                    frames);

                            // Optional scene observation must not invalidate a verified startup
                            // path.
                            if (patched == null && (gui || name.equals(table.client()) &&
                                    !table.completionCallback() &&
                                    clientGetters(read(bytes), table, frames)))
                                return null;

                            if (patched == null) continue;
                            if (module != null && module.isNamed() && !module.canRead(helper)) {
                                instrumentation.redefineModule(module, Set.of(helper),
                                        java.util.Map.of(), java.util.Map.of(), Set.of(),
                                        java.util.Map.of());
                            }

                            return patched;
                        } catch (RuntimeException | LinkageError error) {
                            unsupported(name + " (" + error + ")");
                            return null;
                        }
                    }

                    if (matched) unsupported(name);

                    return null;
                }
            });
            StartupSignals.expectGameLifecycle();

            if (frames != null)
                System.err.println("Bamboo startup: observing extracted GUI frames");
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo startup: game lifecycle probe unavailable (" + error + ")");
        }
    }

    private static void unsupported(String name) {
        StartupSignals.useGameSplash();
        System.err.println("Bamboo startup: using game splash for unsupported layout " + name);
    }

    private static boolean target(StartupNames n, String name) {
        return name.equals(n.client()) || name.equals(n.renderer()) || name.equals(n.reload()) ||
                name.equals(n.simple());
    }

    static boolean verifyJar(Path path, StartupNames n) throws IOException {
        try (ZipFile jar = new ZipFile(path.toFile())) {
            return verifyJar(jar, n, splitFrames(jar, n));
        }
    }

    private static boolean verifyJar(ZipFile jar, StartupNames n,
            SplitFrames frames) throws IOException {
        byte[] loading = classBytes(jar, n.loadingOverlay());
        if (loading == null || !n.overlay().equals(new ClassReader(loading).getSuperName()))
            return false;

        for (String owner : List.of(n.client(), n.renderer(), n.reload(), n.simple())) {
            byte[] bytes = classBytes(jar, owner);
            if (bytes == null) return false;
            if (owner.equals(n.client()) && !n.completionCallback()) {
                if (!clientGetters(read(bytes), n, frames)) return false;
            } else if (patch(n, owner, bytes, false, frames) == null) {
                return false;
            }
        }

        return true;
    }

    private static byte[] classBytes(ZipFile jar, String owner) throws IOException {
        ZipEntry entry = jar.getEntry(owner + ".class");
        if (entry == null) return null;

        try (var input = jar.getInputStream(entry)) {
            return input.readAllBytes();
        }
    }

    private static SplitFrames splitFrames(ZipFile jar, StartupNames n) throws IOException {
        if (!n.equals(StartupNames.NAMED)) return null;

        byte[] clientBytes = classBytes(jar, n.client());
        if (clientBytes == null) return null;

        ClassNode client = read(clientBytes);
        String renderDescriptor = splitRenderDescriptor(client, n);
        if (renderDescriptor == null) return null;

        byte[] guiBytes = classBytes(jar, GUI);
        GuiFrames gui = guiBytes == null ? null : guiFrames(client, read(guiBytes), n);

        return new SplitFrames(renderDescriptor, gui);
    }

    private static GuiFrames guiFrames(ClassNode client, ClassNode gui, StartupNames n) {
        String guiDesc = "L" + GUI + ";";
        List<FieldNode> fields = client.fields.stream().filter(f ->
                (f.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC &&
                f.desc.equals(guiDesc)).toList();
        MethodNode getter = method(gui, "overlay", "()L" + n.overlay() + ";");
        MethodNode extract = method(gui, "extractRenderState", guiExtractDescriptor(n));

        if (fields.size() != 1 || getter == null || extract == null) return null;

        // The getter must read the same overlay that controls extraction.
        FieldInsnNode overlay = null;
        for (AbstractInsnNode insn : getter.instructions) {
            if (insn instanceof FieldInsnNode read && read.getOpcode() == GETFIELD &&
                    read.owner.equals(GUI) && read.desc.equals("L" + n.overlay() + ";") &&
                    nextCode(read) instanceof InsnNode ret && ret.getOpcode() == ARETURN) {
                overlay = read;
                break;
            }
        }

        if (overlay == null) return null;
        for (AbstractInsnNode insn : extract.instructions) {
            if (insn instanceof FieldInsnNode read && read.getOpcode() == GETFIELD &&
                    read.owner.equals(GUI) && read.name.equals(overlay.name) &&
                    read.desc.equals(overlay.desc) &&
                    nextCode(read) instanceof JumpInsnNode branch && branch.getOpcode() == IFNULL) {
                return new GuiFrames(GUI, fields.get(0).name, getter.name);
            }
        }

        return null;
    }

    private static String guiExtractDescriptor(StartupNames n) {
        return n.renderDesc().replace("Z)V", "ZZ)V");
    }

    private static ClassNode read(byte[] bytes) {
        ClassNode type = new ClassNode();
        new ClassReader(bytes).accept(type, 0);
        return type;
    }

    private static MethodNode method(ClassNode type, String name, String desc) {
        for (MethodNode m : type.methods) {
            if (m.name.equals(name) && m.desc.equals(desc) &&
                    (m.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC)
                return m;
        }

        return null;
    }

    private static boolean clientGetters(ClassNode type, StartupNames n, SplitFrames frames) {
        if (!type.name.equals(n.client())) return false;
        if (n.completionCallback() ? completionCallback(type, n) == null
                : method(type, n.gameLoaded(), n.completionDescriptor()) == null) return false;

        GuiFrames gui = frames == null ? null : frames.gui();
        if (gui == null) {
            if (method(type, n.getOverlay(), "()L" + n.overlay() + ";") == null) return false;
        } else if (type.fields.stream().noneMatch(f -> f.name.equals(gui.field()) &&
                f.desc.equals("L" + gui.owner() + ";") &&
                (f.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC)) {
            return false;
        }

        return frames == null || frames.renderDescriptor().equals(splitRenderDescriptor(type, n));
    }

    private static MethodNode completionCallback(ClassNode type, StartupNames n) {
        for (MethodNode method : type.methods) {
            if (method.name.equals(n.gameLoaded()) &&
                    method.desc.equals(n.completionDescriptor()) &&
                    (method.access & (ACC_STATIC | ACC_ABSTRACT | ACC_NATIVE)) == 0)
                return method;
        }

        return null;
    }

    private static String splitRenderDescriptor(ClassNode type, StartupNames n) {
        for (MethodNode method : type.methods) {
            // The render thread extracts the GUI, draws it, then presents that frame.
            boolean extracted = false;
            String descriptor = null;

            for (AbstractInsnNode insn : method.instructions) {
                if (!(insn instanceof MethodInsnNode call)) continue;
                if (call.owner.equals(n.renderer()) && call.getOpcode() == INVOKEVIRTUAL) {
                    if (call.name.equals("extract") && call.desc.equals(n.renderDesc())) {
                        extracted = true;
                        descriptor = null;
                    } else if (extracted && call.name.equals(n.render())
                            && (call.desc.equals("()V") || call.desc.equals(n.renderDesc()))) {
                        descriptor = call.desc;
                    }
                } else if (presentsFrame(call)) {
                    if (descriptor != null) return descriptor;
                    extracted = false;
                }
            }
        }

        return null;
    }

    private static boolean presentsFrame(MethodInsnNode call) {
        if (call.getOpcode() == INVOKESTATIC &&
                call.owner.equals(BLAZE3D + "systems/RenderSystem")) {
            return call.name.equals("flipFrame") &&
                    call.desc.equals("(L" + BLAZE3D + "TracyFrameCapture;)V");
        }

        return (call.getOpcode() == INVOKEVIRTUAL || call.getOpcode() == INVOKEINTERFACE) &&
                call.name.equals("present") && call.desc.equals("()V") &&
                (call.owner.equals(GPU_SURFACE) ||
                    call.owner.equals(BLAZE3D + "systems/GpuSurface"));
    }

    static byte[] patch(StartupNames n, String owner, byte[] bytes) {
        return patch(n, owner, bytes, false);
    }

    static byte[] patch(StartupNames n, String owner, byte[] bytes, boolean neoForge) {
        return patch(n, owner, bytes, neoForge, null);
    }

    static byte[] patch(StartupNames n, String owner, byte[] bytes, boolean neoForge,
            SplitFrames frames) {
        ClassReader reader = new ClassReader(bytes);
        ClassNode type = new ClassNode();
        reader.accept(type, 0);
        if (!type.name.equals(owner)) return null;

        boolean ok;
        GuiFrames gui = frames == null ? null : frames.gui();

        if (owner.equals(n.client())) {
            if (!clientGetters(type, n, frames)) return null;
            if (n.completionCallback() && !patchClient(type, n, frames)) return null;

            ok = observeLevel(type, n) | n.completionCallback();
            if (gui == null) ok |= observeOverlay(type, n, n.getOverlay(), neoForge);
        } else if (gui != null && owner.equals(gui.owner())) {
            ok = observeOverlay(type, n, gui.overlayGetter(), neoForge);
        } else if (owner.equals(n.renderer())) {
            ok = patchRenderer(type, n, neoForge, frames);
        } else if (owner.equals(n.simple())) {
            ok = patchProgress(type, n);
        } else if (owner.equals(n.reload())) {
            ok = patchFailure(type, n);
        } else {
            return null;
        }

        if (!ok) return null;

        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        type.accept(writer);

        return writer.toByteArray();
    }

    // Modern clients own a single ClientLevel field. Menu screens and mouse
    // capture do not tell us whether a level is attached. Missing mappings or
    // ambiguous modded layouts leave this signal unknown.
    private static boolean observeLevel(ClassNode type, StartupNames n) {
        if (n.level() == null) return false;

        String desc = "L" + n.level() + ";";
        List<FieldNode> fields = type.fields.stream()
                .filter(f -> (f.access & ACC_STATIC) == 0 && f.desc.equals(desc)).toList();

        // A mixin may cache the previous level in a private field. Only resolve
        // ambiguity when the public, mutable client field remains unique.
        if (fields.size() > 1) {
            fields = fields.stream()
                    .filter(f -> (f.access & (ACC_PUBLIC | ACC_FINAL)) == ACC_PUBLIC).toList();
        }

        if (fields.size() != 1) return false;

        String field = fields.get(0).name;
        if (!observeWrites(type, field, desc, null, false)) return false;
        for (MethodNode m : type.methods) {
            if (!m.name.equals("<init>")) continue;
            for (AbstractInsnNode insn : m.instructions.toArray()) {
                if (insn.getOpcode() != RETURN) continue;

                // A constructor's final stack map can have no live locals.
                // Never reload "this" here, even on a normal return.
                m.instructions.insertBefore(insn, call("levelTrackingReady", "()V"));
            }
        }

        return true;
    }

    // The overlay moved from the client to Gui in split extraction/rendering.
    // Follow the actual getter instead of assuming every overlay means a reload.
    private static boolean observeOverlay(ClassNode type, StartupNames n, String getter,
            boolean forge) {
        String desc = "L" + n.overlay() + ";";
        MethodNode read = method(type, getter, "()" + desc);
        if (read == null) return false;

        String field = null;
        for (AbstractInsnNode insn : read.instructions) {
            if (insn instanceof FieldInsnNode f && f.getOpcode() == GETFIELD
                    && f.owner.equals(type.name) && f.desc.equals(desc)) {
                if (field != null && !field.equals(f.name)) return false;
                field = f.name;
            }
        }

        return field != null && observeWrites(type, field, desc, n.loadingOverlay(), forge);
    }

    private static boolean observeWrites(ClassNode type, String field, String desc, String overlay,
            boolean forge) {
        boolean changed = false;
        for (MethodNode m : type.methods) {
            for (AbstractInsnNode insn : m.instructions.toArray()) {
                if (!(insn instanceof FieldInsnNode f) || f.getOpcode() != PUTFIELD ||
                        !f.owner.equals(type.name) || !f.name.equals(field) || !f.desc.equals(desc))
                    continue;

                // Keep the assigned reference below the receiver/value pair. Only
                // publish once the store succeeds, without touching the render loop.
                m.instructions.insertBefore(f, new InsnNode(DUP_X1));
                InsnList signal = new InsnList();
                if (overlay == null) {
                    signal.add(call("levelChanged", "(Ljava/lang/Object;)V"));
                } else {
                    signal.add(new LdcInsnNode(Type.getObjectType(overlay)));
                    signal.add(new InsnNode(forge ? ICONST_1 : ICONST_0));
                    signal.add(call("overlayChanged", "(Ljava/lang/Object;Ljava/lang/Class;Z)V"));
                }

                m.instructions.insert(f, signal);
                changed = true;
            }
        }

        return changed;
    }

    private static boolean patchClient(ClassNode type, StartupNames n, SplitFrames frames) {
        if (!n.completionCallback() || !clientGetters(type, n, frames)) return false;

        MethodNode completion = completionCallback(type, n);
        boolean signalled = false;

        for (AbstractInsnNode insn : completion.instructions.toArray()) {
            if (insn.getOpcode() == RETURN) {
                completion.instructions.insertBefore(insn, call("gameLoadCompleted", "()V"));
                signalled = true;
            }
        }

        return signalled;
    }

    private static boolean patchProgress(ClassNode type, StartupNames n) {
        MethodNode progress = method(type, n.progress(), "()F");
        if (progress == null || !type.interfaces.contains(n.reload())) return false;

        int returns = 0;
        for (AbstractInsnNode insn : progress.instructions.toArray()) {
            if (insn.getOpcode() == FRETURN) {
                InsnList signal = new InsnList();
                signal.add(new InsnNode(DUP));
                signal.add(call("resources", "(F)V"));
                progress.instructions.insertBefore(insn, signal);
                returns++;
            }
        }

        return returns > 0;
    }

    private static boolean patchFailure(ClassNode type, StartupNames n) {
        if ((type.access & ACC_INTERFACE) == 0 || method(type, n.progress(), "()F") == null)
            return false;

        // In older clients the interface has an abstract error checker. Leave error reporting to
        // the game.
        for (MethodNode m : type.methods) {
            if (!m.desc.equals("()V")) continue;
            for (AbstractInsnNode insn : m.instructions.toArray()) {
                if (!(insn instanceof MethodInsnNode test) || !test.owner.equals(FUTURE) ||
                        !test.name.equals("isCompletedExceptionally") || !test.desc.equals("()Z"))
                    continue;

                if (!(nextCode(test) instanceof JumpInsnNode branch) || branch.getOpcode() != IFEQ)
                    continue;

                AbstractInsnNode load = nextCode(branch);
                if (load == null || load.getOpcode() != ALOAD ||
                        !(nextCode(load) instanceof MethodInsnNode join) ||
                        !join.owner.equals(FUTURE) || !join.name.equals("join") ||
                        !join.desc.equals("()Ljava/lang/Object;") ||
                        m.instructions.indexOf(branch.label) <= m.instructions.indexOf(join))
                    continue;

                m.instructions.insertBefore(join, call("useGameSplash", "()V"));

                return true;
            }
        }

        return false;
    }

    private static AbstractInsnNode nextCode(AbstractInsnNode insn) {
        do { insn = insn.getNext(); } while (insn != null && insn.getOpcode() < 0);
        return insn;
    }

    private static MethodInsnNode call(String name, String desc) {
        return new MethodInsnNode(INVOKESTATIC, SIGNAL, name, desc, false);
    }

    private static boolean gatesOverlay(ClassNode type, MethodNode sample, StartupNames n,
            SplitFrames frames) {
        if (frames != null && frames.gui() != null) {
            for (AbstractInsnNode insn : sample.instructions) {
                if (insn instanceof MethodInsnNode call && call.getOpcode() == INVOKEVIRTUAL &&
                        call.owner.equals(frames.gui().owner()) &&
                        call.name.equals("extractRenderState") &&
                        call.desc.equals(guiExtractDescriptor(n)))
                    return true;
            }

            return false;
        }

        if (gatesClientOverlay(sample, n)) return true;
        if (frames == null) return false;

        // The renderer can extract the client-owned overlay in its private GUI pass.
        for (AbstractInsnNode insn : sample.instructions) {
            if (!(insn instanceof MethodInsnNode call) || !call.owner.equals(type.name) ||
                    !call.desc.equals(guiExtractDescriptor(n)) ||
                    (call.getOpcode() != INVOKEVIRTUAL && call.getOpcode() != INVOKESPECIAL))
                continue;

            for (MethodNode pass : type.methods) {
                if ((pass.access & (ACC_PRIVATE | ACC_STATIC)) == ACC_PRIVATE &&
                        pass.name.equals(call.name) && pass.desc.equals(call.desc) &&
                        gatesClientOverlay(pass, n))
                    return true;
            }
        }

        return false;
    }

    private static boolean gatesClientOverlay(MethodNode method, StartupNames n) {
        for (AbstractInsnNode insn : method.instructions) {
            if (insn instanceof MethodInsnNode getter && getter.getOpcode() == INVOKEVIRTUAL &&
                    getter.owner.equals(n.client()) && getter.name.equals(n.getOverlay()) &&
                    getter.desc.equals("()L" + n.overlay() + ";") &&
                    nextCode(getter) instanceof JumpInsnNode branch && branch.getOpcode() == IFNULL)
                return true;
        }

        return false;
    }

    private static boolean patchRenderer(ClassNode type, StartupNames n, boolean neoForge,
            SplitFrames frames) {
        String clientDesc = "L" + n.client() + ";";
        List<FieldNode> fields = type.fields.stream()
                .filter(f -> (f.access & ACC_STATIC) == 0 && f.desc.equals(clientDesc)).toList();

        if (fields.size() != 1 || type.methods.stream().anyMatch(m -> m.name.equals(BEGIN)))
            return false;

        MethodNode render = method(type, n.render(),
                frames == null ? n.renderDesc() : frames.renderDescriptor());
        MethodNode sample = frames == null ? render : method(type, "extract", n.renderDesc());

        if (render == null || sample == null || !gatesOverlay(type, sample, n, frames))
            return false;

        AbstractInsnNode last = render.instructions.getLast();
        while (last != null && last.getOpcode() < 0) last = last.getPrevious();
        if (last == null || last.getOpcode() != RETURN) return false;

        InsnList enter = new InsnList();
        enter.add(new VarInsnNode(ALOAD, 0));
        enter.add(new MethodInsnNode(INVOKESPECIAL, type.name, BEGIN, "()V", false));
        sample.instructions.insert(enter);

        // Some obfuscated renderers discard local 0 in the stack map at this return.
        render.instructions.insertBefore(last, call("frameDrawn", "()V"));
        String clientField = fields.get(0).name;
        MethodNode start = new MethodNode(ACC_PRIVATE | ACC_SYNTHETIC, BEGIN, "()V", null, null);
        LabelNode done = new LabelNode();
        InsnList code = start.instructions;

        code.add(call("observingFrames", "()Z"));
        code.add(new JumpInsnNode(IFEQ, done));
        code.add(call("clearFrame", "()V"));
        getClient(code, type.name, clientField, clientDesc);
        String overlayDesc = "()L" + n.overlay() + ";";
        GuiFrames gui = frames == null ? null : frames.gui();

        if (gui == null) {
            code.add(new MethodInsnNode(INVOKEVIRTUAL, n.client(), n.getOverlay(), overlayDesc,
                    false));
        } else {
            code.add(new FieldInsnNode(GETFIELD, n.client(), gui.field(), "L" + gui.owner() + ";"));
            code.add(new MethodInsnNode(INVOKEVIRTUAL, gui.owner(), gui.overlayGetter(),
                    overlayDesc, false));
        }

        LabelNode withOverlay = new LabelNode();
        code.add(new InsnNode(DUP));
        code.add(new JumpInsnNode(IFNONNULL, withOverlay));
        code.add(new InsnNode(POP));

        if (n.completionCallback()) {
            code.add(call("gameLoadComplete", "()Z"));
        } else {
            getClient(code, type.name, clientField, clientDesc);
            code.add(new MethodInsnNode(INVOKEVIRTUAL, n.client(), n.gameLoaded(), "()Z", false));
        }

        code.add(new JumpInsnNode(IFEQ, done));
        code.add(call("beginFrame", "()V"));
        code.add(new InsnNode(RETURN));

        code.add(withOverlay);
        code.add(new FrameNode(F_SAME1, 0, null, 1, new Object[]{n.overlay()}));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/Object", "getClass",
                "()Ljava/lang/Class;", false));
        code.add(new LdcInsnNode(Type.getObjectType(n.loadingOverlay())));
        code.add(new InsnNode(neoForge ? ICONST_1 : ICONST_0));
        code.add(call("isLoadingOverlay", "(Ljava/lang/Class;Ljava/lang/Class;Z)Z"));
        code.add(new JumpInsnNode(IFNE, done));
        code.add(call("useGameSplash", "()V"));
        endAt(code, done);
        type.methods.add(start);

        return true;
    }

    private static void getClient(InsnList code, String renderer, String field, String desc) {
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new FieldInsnNode(GETFIELD, renderer, field, desc));
    }

    private static void endAt(InsnList code, LabelNode label) {
        code.add(label);
        code.add(new FrameNode(F_SAME, 0, null, 0, null));
        code.add(new InsnNode(RETURN));
    }
}

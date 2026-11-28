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
    private static final String FIELD = "bamboo$startupDraw";
    private static final String BEGIN = "bamboo$beginStartupDraw";
    private static final String END = "bamboo$endStartupDraw";
    private static final String FUTURE = "java/util/concurrent/CompletableFuture";
    private static final String GUI = "net/minecraft/client/gui/Gui";
    private static final String GPU_SURFACE = "com/mojang/renderpearl/api/device/GpuSurface";

    record GuiFrames(String owner, String field, String overlayGetter) {}

    private StartupPatch() {}

    static void install(Path client, Instrumentation instrumentation) {
        try {
            String property = System.getProperty("bamboo.android.clientMappings");
            StartupNames source = StartupNames.mojang(property == null ? null : Path.of(property));
            if (source == null) return;
            GuiFrames frames;
            try (ZipFile jar = new ZipFile(client.toFile())) {
                frames = guiFrames(jar, source);
                if (!verifyJar(jar, source, frames)) return;
            }
            String mode = System.getProperty("bamboo.android.atlasLoader", "vanilla");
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
                possible.add(StartupNames.NAMED);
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
                public byte[] transform(Module module, ClassLoader loader, String name, Class<?> redefining,
                                        ProtectionDomain domain, byte[] bytes) {
                    if (redefining != null || name == null) return null;
                    for (StartupNames table : possible) {
                        if (!target(table, name)) continue;
                        try {
                            if (!LauncherAgent.isGameLoader(mode, loader, module, system)) {
                                unsupported(name + " in an unrecognized game loader");
                                return null;
                            }
                            if (name.equals(table.client())) {
                                if (!clientGetters(read(bytes), table, frames)) unsupported(name);
                                return null;
                            }
                            byte[] patched = patch(table, name, bytes, mode.equals("neoforge"), frames);
                            if (patched == null) unsupported(name);
                            else if (module != null && module.isNamed() && !module.canRead(helper)) {
                                instrumentation.redefineModule(module, Set.of(helper), java.util.Map.of(),
                                        java.util.Map.of(), Set.of(), java.util.Map.of());
                            }
                            return patched;
                        } catch (RuntimeException | LinkageError error) {
                            unsupported(name + " (" + error + ")");
                            return null;
                        }
                    }
                    return null;
                }
            });
            StartupSignals.expectGameLifecycle();
            if (frames != null) System.err.println("Bamboo startup: observing extracted GUI frames");
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo startup: game lifecycle probe unavailable (" + error + ")");
        }
    }

    private static void unsupported(String name) {
        StartupSignals.useGameSplash();
        System.err.println("Bamboo startup: using game splash for unsupported layout " + name);
    }

    private static boolean target(StartupNames n, String name) {
        return name.equals(n.client()) || name.equals(n.renderer()) || name.equals(n.reload()) || name.equals(n.simple());
    }

    static boolean verifyJar(Path path, StartupNames n) throws IOException {
        try (ZipFile jar = new ZipFile(path.toFile())) {
            return verifyJar(jar, n, guiFrames(jar, n));
        }
    }

    private static boolean verifyJar(ZipFile jar, StartupNames n, GuiFrames frames) throws IOException {
        byte[] loading = classBytes(jar, n.loadingOverlay());
        if (loading == null || !n.overlay().equals(new ClassReader(loading).getSuperName())) return false;
        for (String owner : List.of(n.client(), n.renderer(), n.reload(), n.simple())) {
            byte[] bytes = classBytes(jar, owner);
            if (bytes == null) return false;
            if (owner.equals(n.client())) {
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

    private static GuiFrames guiFrames(ZipFile jar, StartupNames n) throws IOException {
        if (!n.equals(StartupNames.NAMED)) return null;
        byte[] clientBytes = classBytes(jar, n.client());
        byte[] guiBytes = classBytes(jar, GUI);
        if (clientBytes == null || guiBytes == null) return null;
        ClassNode client = read(clientBytes);
        ClassNode gui = read(guiBytes);
        String guiDesc = "L" + GUI + ";";
        List<FieldNode> fields = client.fields.stream()
                .filter(f -> (f.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC && f.desc.equals(guiDesc)).toList();
        MethodNode getter = method(gui, "overlay", "()L" + n.overlay() + ";");
        MethodNode extract = method(gui, "extractRenderState", guiExtractDescriptor(n));
        if (fields.size() != 1 || getter == null || extract == null) return null;

        // The getter must read the same overlay that controls extraction.
        FieldInsnNode overlay = null;
        for (AbstractInsnNode insn : getter.instructions) {
            if (insn instanceof FieldInsnNode read && read.getOpcode() == GETFIELD && read.owner.equals(GUI)
                    && read.desc.equals("L" + n.overlay() + ";")
                    && nextCode(read) instanceof InsnNode ret && ret.getOpcode() == ARETURN) {
                overlay = read;
                break;
            }
        }
        if (overlay == null) return null;
        for (AbstractInsnNode insn : extract.instructions) {
            if (insn instanceof FieldInsnNode read && read.getOpcode() == GETFIELD && read.owner.equals(GUI)
                    && read.name.equals(overlay.name) && read.desc.equals(overlay.desc)
                    && nextCode(read) instanceof JumpInsnNode branch && branch.getOpcode() == IFNULL) {
                GuiFrames frames = new GuiFrames(GUI, fields.get(0).name, getter.name);
                return clientGetters(client, n, frames) ? frames : null;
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
            if (m.name.equals(name) && m.desc.equals(desc) && (m.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC) return m;
        }
        return null;
    }

    private static boolean clientGetters(ClassNode type, StartupNames n, GuiFrames frames) {
        if (!type.name.equals(n.client()) || method(type, n.gameLoaded(), "()Z") == null) return false;
        if (frames == null) return method(type, n.getOverlay(), "()L" + n.overlay() + ";") != null;
        if (type.fields.stream().noneMatch(f -> f.name.equals(frames.field()) && f.desc.equals("L" + frames.owner() + ";")
                && (f.access & (ACC_PUBLIC | ACC_STATIC)) == ACC_PUBLIC)) return false;
        for (MethodNode method : type.methods) {
            // The render thread extracts the GUI, draws it, then presents that frame.
            int phase = 0;
            for (AbstractInsnNode insn : method.instructions) {
                if (!(insn instanceof MethodInsnNode call)) continue;
                if (call.owner.equals(n.renderer()) && call.name.equals("extract") && call.desc.equals(n.renderDesc())
                        && phase == 0) phase = 1;
                else if (call.owner.equals(n.renderer()) && call.name.equals(n.render()) && call.desc.equals("()V")
                        && phase == 1) phase = 2;
                else if (call.owner.equals(GPU_SURFACE) && call.name.equals("present") && call.desc.equals("()V")
                        && phase == 2) return true;
            }
        }
        return false;
    }

    static byte[] patch(StartupNames n, String owner, byte[] bytes) {
        return patch(n, owner, bytes, false);
    }

    static byte[] patch(StartupNames n, String owner, byte[] bytes, boolean neoForge) {
        return patch(n, owner, bytes, neoForge, null);
    }

    static byte[] patch(StartupNames n, String owner, byte[] bytes, boolean neoForge, GuiFrames frames) {
        ClassReader reader = new ClassReader(bytes);
        ClassNode type = new ClassNode();
        reader.accept(type, 0);
        if (!type.name.equals(owner)) return null;
        boolean ok;
        if (owner.equals(n.renderer())) ok = patchRenderer(type, n, neoForge, frames);
        else if (owner.equals(n.simple())) ok = patchProgress(type, n);
        else if (owner.equals(n.reload())) ok = patchFailure(type, n);
        else return null;
        if (!ok) return null;
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        type.accept(writer);
        return writer.toByteArray();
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
        if ((type.access & ACC_INTERFACE) == 0 || method(type, n.progress(), "()F") == null) return false;
        // In older clients the interface has an abstract error checker. Leave error reporting to the game.
        for (MethodNode m : type.methods) {
            if (!m.desc.equals("()V")) continue;
            for (AbstractInsnNode insn : m.instructions.toArray()) {
                if (!(insn instanceof MethodInsnNode test) || !test.owner.equals(FUTURE)
                        || !test.name.equals("isCompletedExceptionally") || !test.desc.equals("()Z")) continue;
                if (!(nextCode(test) instanceof JumpInsnNode branch) || branch.getOpcode() != IFEQ) continue;
                AbstractInsnNode load = nextCode(branch);
                if (load == null || load.getOpcode() != ALOAD || !(nextCode(load) instanceof MethodInsnNode join)
                        || !join.owner.equals(FUTURE) || !join.name.equals("join") || !join.desc.equals("()Ljava/lang/Object;")
                        || m.instructions.indexOf(branch.label) <= m.instructions.indexOf(join)) continue;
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

    private static boolean patchRenderer(ClassNode type, StartupNames n, boolean neoForge, GuiFrames frames) {
        String clientDesc = "L" + n.client() + ";";
        List<FieldNode> fields = type.fields.stream()
                .filter(f -> (f.access & ACC_STATIC) == 0 && f.desc.equals(clientDesc)).toList();
        if (fields.size() != 1 || type.fields.stream().anyMatch(f -> f.name.equals(FIELD))
                || type.methods.stream().anyMatch(m -> m.name.equals(BEGIN) || m.name.equals(END))) return false;
        MethodNode render = method(type, n.render(), frames == null ? n.renderDesc() : "()V");
        MethodNode sample = frames == null ? render : method(type, "extract", n.renderDesc());
        if (render == null || sample == null) return false;
        boolean gatesOverlay = false;
        for (AbstractInsnNode insn : sample.instructions) {
            if (!(insn instanceof MethodInsnNode getter) || getter.getOpcode() != INVOKEVIRTUAL) continue;
            if (frames == null
                    && getter.owner.equals(n.client()) && getter.name.equals(n.getOverlay())
                    && getter.desc.equals("()L" + n.overlay() + ";")
                    && nextCode(getter) instanceof JumpInsnNode branch && branch.getOpcode() == IFNULL) gatesOverlay = true;
            if (frames != null && getter.owner.equals(frames.owner()) && getter.name.equals("extractRenderState")
                    && getter.desc.equals(guiExtractDescriptor(n))) gatesOverlay = true;
        }
        if (!gatesOverlay) return false;
        AbstractInsnNode last = render.instructions.getLast();
        while (last != null && last.getOpcode() < 0) last = last.getPrevious();
        if (last == null || last.getOpcode() != RETURN) return false;
        type.fields.add(new FieldNode(ACC_PRIVATE | ACC_SYNTHETIC, FIELD, "Z", null, null));
        InsnList enter = new InsnList();
        enter.add(new VarInsnNode(ALOAD, 0));
        enter.add(new MethodInsnNode(INVOKESPECIAL, type.name, BEGIN, "()V", false));
        sample.instructions.insert(enter);
        InsnList leave = new InsnList();
        leave.add(new VarInsnNode(ALOAD, 0));
        leave.add(new MethodInsnNode(INVOKESPECIAL, type.name, END, "()V", false));
        render.instructions.insertBefore(last, leave);
        String clientField = fields.get(0).name;
        MethodNode start = new MethodNode(ACC_PRIVATE | ACC_SYNTHETIC, BEGIN, "()V", null, null);
        LabelNode done = new LabelNode();
        InsnList code = start.instructions;
        setCandidate(code, type.name, ICONST_0);
        code.add(call("observingFrames", "()Z"));
        code.add(new JumpInsnNode(IFEQ, done));
        getClient(code, type.name, clientField, clientDesc);
        String overlayDesc = "()L" + n.overlay() + ";";
        if (frames == null) {
            code.add(new MethodInsnNode(INVOKEVIRTUAL, n.client(), n.getOverlay(), overlayDesc, false));
        } else {
            code.add(new FieldInsnNode(GETFIELD, n.client(), frames.field(), "L" + frames.owner() + ";"));
            code.add(new MethodInsnNode(INVOKEVIRTUAL, frames.owner(), frames.overlayGetter(), overlayDesc, false));
        }
        LabelNode withOverlay = new LabelNode();
        code.add(new InsnNode(DUP));
        code.add(new JumpInsnNode(IFNONNULL, withOverlay));
        code.add(new InsnNode(POP));
        getClient(code, type.name, clientField, clientDesc);
        code.add(new MethodInsnNode(INVOKEVIRTUAL, n.client(), n.gameLoaded(), "()Z", false));
        code.add(new JumpInsnNode(IFEQ, done));
        code.add(call("beginFrame", "()V"));
        setCandidate(code, type.name, ICONST_1);
        code.add(new InsnNode(RETURN));

        code.add(withOverlay);
        code.add(new FrameNode(F_SAME1, 0, null, 1, new Object[]{n.overlay()}));
        code.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/Object", "getClass", "()Ljava/lang/Class;", false));
        if (neoForge) code.add(new InsnNode(DUP));
        code.add(new LdcInsnNode(Type.getObjectType(n.loadingOverlay())));
        if (neoForge) {
            LabelNode otherOverlay = new LabelNode();
            code.add(new JumpInsnNode(IF_ACMPNE, otherOverlay));
            code.add(new InsnNode(POP));
            code.add(new JumpInsnNode(GOTO, done));
            code.add(otherOverlay);
            code.add(new FrameNode(F_SAME1, 0, null, 1, new Object[]{"java/lang/Class"}));
            // The game module can display a NeoForge subclass without linking its optional owner here.
            code.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/Class", "getName", "()Ljava/lang/String;", false));
            code.add(new LdcInsnNode("net.neoforged.neoforge.client.loading.NeoForgeLoadingOverlay"));
            code.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/String", "equals", "(Ljava/lang/Object;)Z", false));
            code.add(new JumpInsnNode(IFNE, done));
        } else {
            code.add(new JumpInsnNode(IF_ACMPEQ, done));
        }
        code.add(call("useGameSplash", "()V"));
        endAt(code, done);
        type.methods.add(start);

        MethodNode finish = new MethodNode(ACC_PRIVATE | ACC_SYNTHETIC, END, "()V", null, null);
        code = finish.instructions;
        done = new LabelNode();
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new FieldInsnNode(GETFIELD, type.name, FIELD, "Z"));
        code.add(new JumpInsnNode(IFEQ, done));
        setCandidate(code, type.name, ICONST_0);
        code.add(call("frameDrawn", "()V"));
        endAt(code, done);
        type.methods.add(finish);
        return true;
    }

    private static void setCandidate(InsnList code, String renderer, int value) {
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new InsnNode(value));
        code.add(new FieldInsnNode(PUTFIELD, renderer, FIELD, "Z"));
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

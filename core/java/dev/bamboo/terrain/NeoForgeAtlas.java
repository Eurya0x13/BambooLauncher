package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import dev.bamboo.atlas.AtlasMods;
import java.io.InputStream;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.lang.module.Configuration;
import java.lang.module.ModuleReader;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.security.ProtectionDomain;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/** Supplies atlas edits to the resolved game module before loader plugins. */
final class NeoForgeAtlas {
    static final String FML = "net/neoforged/fml/loading/FMLLoader";
    static final String FORGE_FML = "net/minecraftforge/fml/loading/FMLLoader";
    static final String TRANSFORMER = "cpw/mods/modlauncher/ClassTransformer";
    static final String MODULE_LOADER = "net/neoforged/fml/classloading/transformation/TransformingClassLoader";
    private static final String BRIDGE = "dev/bamboo/terrain/NeoForgeBridge";
    private static final String TRANSFORMING_LOADER = "Lcpw/mods/modlauncher/TransformingClassLoader;";
    private final Instrumentation instrumentation;
    private final String loaderName;
    private final boolean atlas;
    private volatile boolean transformerReady;

    private NeoForgeAtlas(Instrumentation instrumentation, String loaderName, boolean atlas) {
        this.instrumentation = instrumentation;
        this.loaderName = loaderName;
        this.atlas = atlas;
    }

    static void install(Instrumentation agent, String loaderName, boolean atlas) throws Exception {
        // The launcher supplies the bridge on the bootstrap class path.
        Module bridge = Class.forName(BRIDGE.replace('/', '.'), true, null).getModule();
        NeoForgeAtlas adapter = new NeoForgeAtlas(agent, loaderName, atlas);
        // This class is in the system loader. Only the small bridge is always visible to game modules.
        NeoForgeBridge.install(adapter::afterDiscovery);
        agent.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(Module module, ClassLoader loader, String name, Class<?> type,
                    ProtectionDomain domain, byte[] input) {
                if (type != null || (!isDiscovery(name) && !TRANSFORMER.equals(name) && !MODULE_LOADER.equals(name))) return null;
                try {
                    byte[] patched = hook(name, input);
                    if (patched == null) {
                        System.err.println("Bamboo atlas: unsupported " + loaderName + " stage " + name);
                        return null;
                    }
                    Map<String, Set<Module>> exports = isDiscovery(name) && module.isNamed()
                            ? Map.of(name.substring(0, name.lastIndexOf('/')).replace('/', '.'),
                                    Set.of(NeoForgeAtlas.class.getModule())) : Map.of();
                    agent.redefineModule(module, Set.of(bridge), exports, Map.of(), Set.of(), Map.of());
                    if (!isDiscovery(name)) adapter.transformerReady = true;
                    return patched;
                } catch (Exception | LinkageError error) {
                    System.err.println("Bamboo atlas: " + loaderName + " stage unavailable (" + error + ")");
                    return null;
                }
            }
        });
    }

    private static boolean isDiscovery(String owner) {
        return FML.equals(owner) || FORGE_FML.equals(owner);
    }

    static byte[] hook(String owner, byte[] input) {
        ClassReader reader = new ClassReader(input);
        ClassNode type = new ClassNode();
        reader.accept(type, 0);
        if (!owner.equals(type.name)) return null;
        MethodNode method;
        InsnList hook = new InsnList();
        if (isDiscovery(owner)) {
            method = unique(type, "beforeStart", "(Ljava/lang/ModuleLayer;)V", true);
            if (method == null) {
                return owner.equals(FML) && hookModuleLayer(type) ? write(type, reader) : null;
            }
            hook.add(new VarInsnNode(ALOAD, 0));
            hook.add(new LdcInsnNode(Type.getObjectType(owner)));
            hook.add(new MethodInsnNode(INVOKESTATIC, BRIDGE, "beforeStart",
                    "(Ljava/lang/ModuleLayer;Ljava/lang/Class;)V", false));
        } else if (MODULE_LOADER.equals(owner)) {
            method = unique(type, "maybeTransformClassBytes", "([BLjava/lang/String;Ljava/lang/String;)[B", false);
            if (method == null || !calls(method, "net/neoforged/fml/classloading/transformation/ClassTransformer",
                    "transform")) return null;
            hook.add(new VarInsnNode(ALOAD, 0));
            addBeforeTransform(hook);
        } else {
            method = unique(type, "transform", "([BLjava/lang/String;Ljava/lang/String;)[B", false);
            List<FieldNode> loaders = type.fields.stream()
                    .filter(field -> (field.access & ACC_STATIC) == 0 && field.desc.equals(TRANSFORMING_LOADER)).toList();
            if (method == null || loaders.size() != 1) return null;
            if (!calls(method, "cpw/mods/modlauncher/LaunchPluginHandler", "offerClassNodeToPlugins")) return null;
            hook.add(new VarInsnNode(ALOAD, 0));
            hook.add(new FieldInsnNode(GETFIELD, owner, loaders.get(0).name, TRANSFORMING_LOADER));
            addBeforeTransform(hook);
        }
        method.instructions.insert(hook);
        return write(type, reader);
    }

    private static boolean hookModuleLayer(ClassNode type) {
        String layer = "Ljava/lang/ModuleLayer;";
        List<MethodNode> candidates = type.methods.stream()
                .filter(m -> m.desc.endsWith(")L" + MODULE_LOADER + ";") && (m.access & ACC_STATIC) == 0
                        && calls(m, "java/lang/ModuleLayer", "defineModules"))
                .toList();
        if (candidates.size() != 1) return false;
        MethodNode build = candidates.get(0);
        FieldInsnNode game = null;
        AbstractInsnNode exit = null;
        for (AbstractInsnNode insn : build.instructions) {
            if (insn instanceof FieldInsnNode field && field.getOpcode() == PUTFIELD && field.owner.equals(type.name)
                    && field.desc.equals(layer)) {
                if (game != null) return false;
                game = field;
            }
            if (insn.getOpcode() == ARETURN) {
                if (exit != null || game == null) return false;
                exit = insn;
            }
        }
        if (exit == null) return false;
        InsnList hook = new InsnList();
        hook.add(new VarInsnNode(ALOAD, 0));
        hook.add(new FieldInsnNode(GETFIELD, type.name, game.name, layer));
        hook.add(new LdcInsnNode(Type.getObjectType(type.name)));
        hook.add(new MethodInsnNode(INVOKESTATIC, BRIDGE, "beforeStart",
                "(Ljava/lang/ModuleLayer;Ljava/lang/Class;)V", false));
        build.instructions.insertBefore(exit, hook);
        return true;
    }

    private static void addBeforeTransform(InsnList hook) {
        hook.add(new VarInsnNode(ALOAD, 1));
        hook.add(new VarInsnNode(ALOAD, 2));
        hook.add(new MethodInsnNode(INVOKESTATIC, BRIDGE, "beforeTransform",
                "(Ljava/lang/ClassLoader;[BLjava/lang/String;)[B", false));
        hook.add(new VarInsnNode(ASTORE, 1));
    }

    private static boolean calls(MethodNode method, String owner, String name) {
        for (AbstractInsnNode insn : method.instructions) {
            if (insn instanceof MethodInsnNode call && call.owner.equals(owner) && call.name.equals(name)) return true;
        }
        return false;
    }

    private static byte[] write(ClassNode type, ClassReader reader) {
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        type.accept(writer);
        return writer.toByteArray();
    }

    private static MethodNode unique(ClassNode owner, String name, String desc, boolean staticMethod) {
        List<MethodNode> hits = owner.methods.stream()
                .filter(method -> method.name.equals(name) && method.desc.equals(desc)
                        && ((method.access & ACC_STATIC) != 0) == staticMethod).toList();
        return hits.size() == 1 ? hits.get(0) : null;
    }

    private void afterDiscovery(ModuleLayer layer, Class<?> loader) {
        try {
            if (shouldSkip(layer, loader)) return;
            if (!transformerReady) throw new IllegalStateException("game class transformation stage is unavailable");
            Module game = layer.findModule("minecraft").orElseThrow();
            Map<String, AtlasPatch.Replacement> prepared;
            var reference = layer.configuration().findModule(game.getName()).orElseThrow().reference();
            try (ModuleReader reader = reference.open()) {
                prepared = MinecraftAgent.prepareVisuals(new AtlasMappings(null), name -> {
                    var resource = reader.open(name + ".class");
                    if (resource.isEmpty()) return null;
                    try (InputStream source = resource.get()) {
                        return source.readAllBytes();
                    }
                }, atlas);
            }
            if (prepared.isEmpty()) return;
            for (Class<?> defined : instrumentation.getAllLoadedClasses()) {
                if (defined.getModule() == game && prepared.containsKey(defined.getName().replace('.', '/'))) {
                    throw new IllegalStateException("atlas class already defined: " + defined.getName());
                }
            }
            instrumentation.redefineModule(game, Set.of(AnimatedSprites.class.getModule()), Map.of(), Map.of(),
                    Set.of(), Map.of());
            NeoForgeBridge.publish(game.getClassLoader(), (name, bytes) -> {
                AtlasPatch.Replacement replacement = prepared.get(name.replace('.', '/'));
                if (replacement == null) return bytes;
                if (!Arrays.equals(replacement.original(), bytes)) {
                    throw new IllegalStateException("game class input changed after atlas preflight: " + name);
                }
                return replacement.patched();
            });
            System.err.println("Bamboo terrain: renderer hooks active (" + loaderName + ")");
        } catch (Exception | LinkageError error) {
            System.err.println("Bamboo atlas: using original " + loaderName + " uploads (" + error + ")");
        }
    }

    private boolean shouldSkip(ModuleLayer layer, Class<?> loader) throws ReflectiveOperationException {
        Object list = null;
        Class<?> listType;
        if (loaderName.equals("Forge")) {
            listType = Class.forName(loader.getPackageName() + ".LoadingModList", false, loader.getClassLoader());
        } else {
            Method getList = loader.getMethod("getLoadingModList");
            Object context = Modifier.isStatic(getList.getModifiers()) ? null : loader.getMethod("getCurrent").invoke(null);
            list = getList.invoke(context);
            if (list == null) throw new IllegalStateException("resolved mod list is unavailable");
            listType = getList.getReturnType();
            if ((boolean) listType.getMethod("hasErrors").invoke(list)) return true;
        }
        Method findMod = listType.getMethod("getModFileById", String.class);
        Object resolved = list;
        return AtlasMods.shouldSkip(loaderName, id -> findMod.invoke(resolved, id) != null
                || AtlasMods.OPTIFINE.equals(id) && hasOptiFine(layer.configuration()));
    }

    private static boolean hasOptiFine(Configuration layer) {
        // OptiFine can be present as a transformation service outside FML's mod list.
        return layer.modules().stream().anyMatch(mod -> mod.reference().descriptor().packages().contains("optifine"))
                || layer.parents().stream().anyMatch(NeoForgeAtlas::hasOptiFine);
    }
}

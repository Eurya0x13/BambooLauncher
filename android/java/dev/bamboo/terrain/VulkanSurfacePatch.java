package dev.bamboo.terrain;

import dev.bamboo.agent.ClientPatches;
import java.io.IOException;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.NoSuchElementException;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.tree.*;
import static org.objectweb.asm.Opcodes.*;

/** Connects the vanilla SDL3 renderer's surface ownership to the Android window lifecycle. */
final class VulkanSurfacePatch {
    private static final String CLIENT = "net/minecraft/client/Minecraft";
    private static final String VULKAN = "com/mojang/renderpearl/backend/vulkan/VulkanGpuSurface";
    private static final String FEATURE_SETS =
            "com/mojang/renderpearl/backend/vulkan/VulkanFeatureSets";
    private static final String FEATURE_SET =
            "com/mojang/renderpearl/backend/vulkan/init/FeatureSet";
    private static final String DEVICE = "com/mojang/renderpearl/api/device/GpuDevice";
    private static final String SURFACE = "Lcom/mojang/renderpearl/api/device/GpuSurface;";
    private static final String WINDOW = "Lcom/mojang/blaze3d/platform/Window;";
    private static final String SIGNALS = "dev/bamboo/startup/StartupSignals";
    private static final String CAPS = "org/lwjgl/vulkan/VkSurfaceCapabilitiesKHR";
    private static final String PRESENTATION = "dev/bamboo/terrain/VulkanPresentation";
    private static final String PREPARE = "bamboo$prepareVulkanSurface";
    private static final String CLOSE = "bamboo$closeWindowSurface";

    private VulkanSurfacePatch() {}

    static boolean install(Path client, ClassLoader loader,
            Instrumentation instrumentation) throws Exception {
        Map<String, byte[]> classes = ClientPatches.patchClasses(client, loader, List.of(CLIENT,
                VULKAN), VulkanSurfacePatch::patch);

        try {
            classes.putAll(ClientPatches.patchClasses(client, loader, List.of(FEATURE_SETS),
                    VulkanSurfacePatch::patch));
        } catch (IOException | NoSuchElementException | IllegalArgumentException error) {
            System.err.println("Bamboo Vulkan HUD: optional display timing unavailable (" + error +
                    ")");
        }

        return ClientPatches.install(loader, instrumentation, classes);
    }

    static byte[] patch(String name, byte[] bytes) {
        ClassReader reader = new ClassReader(bytes);
        ClassNode node = new ClassNode();
        reader.accept(node, 0);

        if (name.equals(CLIENT)) {
            patchClient(node);
        } else if (name.equals(FEATURE_SETS)) {
            patchTimingFeatures(node);
        } else {
            patchBackend(node);
        }

        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        node.accept(writer);

        return writer.toByteArray();
    }

    private static void patchBackend(ClassNode node) {
        MethodNode close = method(node, "close", "()V");
        MethodInsnNode destroy = call(close, "org/lwjgl/vulkan/KHRSurface", "vkDestroySurfaceKHR");

        if (!destroy.desc.equals(
                "(Lorg/lwjgl/vulkan/VkInstance;JLorg/lwjgl/vulkan/VkAllocationCallbacks;)V"))
            throw new IllegalArgumentException("Unexpected Vulkan surface destructor");

        // The SDL destructor releases the host's reference after destroying the Vulkan surface.
        destroy.owner = "org/lwjgl/sdl/SDLVulkan";
        destroy.name = "SDL_Vulkan_DestroySurface";

        // The game renders in SDL window coordinates. Android can rotate those buffers at
        // presentation.
        MethodNode configure = method(node, "configure",
                "(Lcom/mojang/renderpearl/api/device/GpuSurface$Configuration;)V");
        MethodInsnNode transform = call(configure, CAPS, "currentTransform");

        if (!(transform.getNext() instanceof MethodInsnNode preTransform)
                || !preTransform.owner.equals("org/lwjgl/vulkan/VkSwapchainCreateInfoKHR")
                || !preTransform.name.equals("preTransform"))
            throw new IllegalArgumentException("Unexpected Vulkan swapchain transform selection");

        configure.instructions.set(transform, new MethodInsnNode(INVOKESTATIC, PRESENTATION,
                "preTransform", "(L" + CAPS + ";)I"));

        // Observe successful creation only. Unknown overloads keep the fixed grid.
        for (AbstractInsnNode instruction : configure.instructions) {
            if (instruction instanceof MethodInsnNode create && create.getOpcode() == INVOKESTATIC
                    && create.owner.equals("org/lwjgl/vulkan/KHRSwapchain")
                    && create.name.equals("vkCreateSwapchainKHR")
                    && create.desc.equals("(Lorg/lwjgl/vulkan/VkDevice;Lorg/lwjgl/vulkan/" +
                    "VkSwapchainCreateInfoKHR;"
                            + "Lorg/lwjgl/vulkan/VkAllocationCallbacks;Ljava/nio/LongBuffer;)I")) {
                create.owner = PRESENTATION;
                create.name = "createSwapchain";
            }
        }

        MethodNode present = method(node, "present", "()V");
        MethodInsnNode queue = call(present, "org/lwjgl/vulkan/KHRSwapchain", "vkQueuePresentKHR");

        if (!queue.desc.equals("(Lorg/lwjgl/vulkan/VkQueue;Lorg/lwjgl/vulkan/VkPresentInfoKHR;)I"))
            throw new IllegalArgumentException("Unexpected Vulkan present signature");

        queue.owner = PRESENTATION;
        queue.name = "present";

        MethodNode retire = method(node, "destroySwapchain", "()V");
        MethodInsnNode destroySwapchain = call(retire, "org/lwjgl/vulkan/KHRSwapchain",
                "vkDestroySwapchainKHR");
        retire.instructions.insert(destroySwapchain,
                new MethodInsnNode(INVOKESTATIC, SIGNALS, "vulkanSwapchainDestroyed", "()V"));
    }

    private static void patchTimingFeatures(ClassNode node) {
        MethodNode optional = method(node, "optionalFeatureSets", "()Ljava/util/Set;");
        for (AbstractInsnNode insn : optional.instructions.toArray()) {
            if (insn.getOpcode() != ARETURN) continue;

            InsnList code = new InsnList();

            // Keep the game's selection and let its feature checks enable the extension only when
            // advertised.
            code.add(new TypeInsnNode(NEW, "java/util/LinkedHashSet"));
            code.add(new InsnNode(DUP_X1));
            code.add(new InsnNode(SWAP));
            code.add(new MethodInsnNode(INVOKESPECIAL, "java/util/LinkedHashSet", "<init>",
                    "(Ljava/util/Collection;)V"));
            code.add(new InsnNode(DUP));
            code.add(new TypeInsnNode(NEW, FEATURE_SET));
            code.add(new InsnNode(DUP));
            code.add(new LdcInsnNode("Bamboo display timing"));
            code.add(new LdcInsnNode("VK_GOOGLE_display_timing"));
            code.add(new MethodInsnNode(INVOKESTATIC, "java/util/Set", "of",
                    "(Ljava/lang/Object;)Ljava/util/Set;", true));
            code.add(new MethodInsnNode(INVOKESTATIC, "java/util/Set", "of", "()Ljava/util/Set;",
                    true));
            code.add(new MethodInsnNode(INVOKESPECIAL, FEATURE_SET, "<init>",
                    "(Ljava/lang/String;Ljava/util/Set;Ljava/util/Set;)V"));
            code.add(new MethodInsnNode(INVOKEINTERFACE, "java/util/Set", "add",
                    "(Ljava/lang/Object;)Z"));
            code.add(new InsnNode(POP));
            optional.instructions.insertBefore(insn, code);
        }
    }

    private static void patchClient(ClassNode node) {
        FieldNode surface = field(node, "windowSurface", SURFACE);
        FieldNode window = field(node, "window", WINDOW);
        FieldNode reconfigure = field(node, "windowSurfaceNeedsReconfiguring", "Z");
        MethodNode render = method(node, "renderFrame", "(Z)V");

        call(render, "com/mojang/renderpearl/api/device/GpuSurface", "acquireNextTexture");
        MethodNode constructor = node.methods.stream().filter(m -> m.name.equals("<init>"))
                .findFirst().orElseThrow();
        MethodInsnNode create = call(constructor, DEVICE, "createSurface");
        String supplierType = "Ljava/util/function/BooleanSupplier;";
        boolean withDxgi = create.desc.equals("(J" + supplierType + "Z)" + SURFACE);

        if (!withDxgi && !create.desc.equals("(J" + supplierType + ")" + SURFACE))
            throw new IllegalArgumentException("Unexpected Vulkan window surface factory");

        // 26.3 passes a live window callback. 26.4 adds a computed DXGI flag.
        // Preserve the actual arguments for surface recreation, including the
        // callback itself, without reproducing the client's platform policy.
        InsnList capture = new InsnList();
        FieldNode dxgi = withDxgi ? saveArgument(node, capture, "bamboo$dxgi", "Z") : null;
        FieldNode supplier = saveArgument(node, capture, "bamboo$windowCallback", supplierType);

        get(capture, supplier);
        if (dxgi != null) get(capture, dxgi);

        constructor.instructions.insertBefore(create, capture);
        surface.access &= ~ACC_FINAL;
        node.methods.add(prepareMethod(surface, window, reconfigure, create, supplier, dxgi));

        LabelNode ready = new LabelNode();
        InsnList enter = new InsnList();
        enter.add(new VarInsnNode(ALOAD, 0));
        enter.add(new MethodInsnNode(INVOKEVIRTUAL, CLIENT, PREPARE, "()Z"));
        enter.add(new JumpInsnNode(IFNE, ready));
        enter.add(new InsnNode(RETURN));
        enter.add(ready);
        enter.add(sameFrame());
        render.instructions.insert(enter);

        MethodNode close = method(node, "close", "()V");
        MethodInsnNode closeSurface = call(close, "com/mojang/renderpearl/api/device/GpuSurface",
                "close");
        close.instructions.set(closeSurface, new MethodInsnNode(INVOKESTATIC, CLIENT, CLOSE,
                "(" + SURFACE + ")V"));
        node.methods.add(closeMethod());
    }

    private static FieldNode saveArgument(ClassNode node, InsnList code, String name, String desc) {
        FieldNode field = new FieldNode(ACC_PRIVATE | ACC_FINAL | ACC_SYNTHETIC, name, desc, null,
                null);
        node.fields.add(field);
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new InsnNode(SWAP));
        code.add(new FieldInsnNode(PUTFIELD, CLIENT, name, desc));

        return field;
    }

    private static MethodNode prepareMethod(FieldNode surface, FieldNode window,
            FieldNode reconfigure, MethodInsnNode create, FieldNode supplier, FieldNode dxgi) {
        MethodNode method = new MethodNode(ACC_PRIVATE | ACC_SYNTHETIC, PREPARE, "()Z", null, null);
        InsnList code = method.instructions;
        LabelNode ready = new LabelNode();
        LabelNode stopped = new LabelNode();

        get(code, surface);
        code.add(new JumpInsnNode(IFNULL, stopped));
        code.add(new MethodInsnNode(INVOKESTATIC, SIGNALS, "vulkanSurfaceStale", "()Z"));
        code.add(new JumpInsnNode(IFEQ, ready));

        // Close on the render thread while it still owns the device. Drop the reference
        // before waiting so a failure or Activity stop cannot close the old surface twice.
        get(code, surface);
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new InsnNode(ACONST_NULL));
        code.add(new FieldInsnNode(PUTFIELD, CLIENT, surface.name, surface.desc));
        code.add(new MethodInsnNode(INVOKESTATIC, CLIENT, CLOSE, "(" + SURFACE + ")V"));
        code.add(new MethodInsnNode(INVOKESTATIC, SIGNALS, "awaitVulkanWindow", "()Z"));
        code.add(new JumpInsnNode(IFEQ, stopped));

        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new MethodInsnNode(INVOKESTATIC, "com/mojang/blaze3d/systems/RenderSystem",
                "getDevice", "()L" + DEVICE + ";"));
        get(code, window);
        code.add(new MethodInsnNode(INVOKEVIRTUAL, "com/mojang/blaze3d/platform/Window", "handle",
                "()J"));
        get(code, supplier);
        if (dxgi != null) get(code, dxgi);

        code.add(create.clone(Map.of()));
        code.add(new FieldInsnNode(PUTFIELD, CLIENT, surface.name, surface.desc));
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new InsnNode(ICONST_1));
        code.add(new FieldInsnNode(PUTFIELD, CLIENT, reconfigure.name, reconfigure.desc));

        code.add(ready);
        code.add(sameFrame());
        code.add(new InsnNode(ICONST_1));
        code.add(new InsnNode(IRETURN));
        code.add(stopped);
        code.add(sameFrame());
        code.add(new InsnNode(ICONST_0));
        code.add(new InsnNode(IRETURN));

        return method;
    }

    private static MethodNode closeMethod() {
        MethodNode method = new MethodNode(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC, CLOSE,
                "(" + SURFACE + ")V", null, null);
        LabelNode done = new LabelNode();
        method.instructions.add(new VarInsnNode(ALOAD, 0));
        method.instructions.add(new JumpInsnNode(IFNULL, done));
        method.instructions.add(new VarInsnNode(ALOAD, 0));
        method.instructions.add(new MethodInsnNode(
                INVOKEINTERFACE, "com/mojang/renderpearl/api/device/GpuSurface", "close", "()V"));
        method.instructions.add(done);
        method.instructions.add(sameFrame());
        method.instructions.add(new InsnNode(RETURN));

        return method;
    }

    private static void get(InsnList code, FieldNode field) {
        code.add(new VarInsnNode(ALOAD, 0));
        code.add(new FieldInsnNode(GETFIELD, CLIENT, field.name, field.desc));
    }

    private static FrameNode sameFrame() {
        return new FrameNode(F_SAME, 0, null, 0, null);
    }

    private static MethodNode method(ClassNode node, String name, String descriptor) {
        return node.methods.stream().filter(m -> m.name.equals(name) && m.desc.equals(descriptor))
                .findFirst().orElseThrow();
    }

    private static FieldNode field(ClassNode node, String name, String descriptor) {
        return node.fields.stream().filter(f -> f.name.equals(name) && f.desc.equals(descriptor))
                .findFirst().orElseThrow();
    }

    private static MethodInsnNode call(MethodNode method, String owner, String name) {
        MethodInsnNode selected = null;
        for (AbstractInsnNode insn : method.instructions) {
            if (!(insn instanceof MethodInsnNode call) || !call.owner.equals(owner) ||
                    !call.name.equals(name))
                continue;

            if (selected != null)
                throw new IllegalArgumentException("Ambiguous " + owner + "." + name);

            selected = call;
        }

        if (selected == null) throw new IllegalArgumentException("Missing " + owner + "." + name);

        return selected;
    }
}

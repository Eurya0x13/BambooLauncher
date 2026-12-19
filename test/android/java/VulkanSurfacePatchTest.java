package dev.bamboo.terrain;

import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.MethodInsnNode;
import static org.objectweb.asm.Opcodes.INVOKEINTERFACE;

/** Check the constructor and the Android resume path against the supplied SDL3 client. */
public final class VulkanSurfacePatchTest {
    public static void main(String[] args) throws Exception {
        String backend = "com/mojang/renderpearl/backend/vulkan/VulkanGpuSurface";
        try (ZipFile jar = new ZipFile(args[0])) {
            var window = jar.getEntry("com/mojang/blaze3d/platform/Window.class");
            if (jar.getEntry(backend + ".class") == null || window == null) return;

            ClassNode platform = new ClassNode();
            new ClassReader(jar.getInputStream(window)).accept(platform, ClassReader.SKIP_DEBUG);
            boolean sdl = false;
            for (var method : platform.methods) {
                for (var instruction : method.instructions) {
                    if (instruction instanceof MethodInsnNode call &&
                            call.owner.startsWith("org/lwjgl/sdl/"))
                        sdl = true;
                }
            }

            if (!sdl) return;

            String client = "net/minecraft/client/Minecraft";
            byte[] bytes = jar.getInputStream(jar.getEntry(client + ".class")).readAllBytes();
            VulkanSurfacePatch.patch(backend,
                    jar.getInputStream(jar.getEntry(backend + ".class")).readAllBytes());
            ClassNode node = new ClassNode();
            new ClassReader(VulkanSurfacePatch.patch(client, bytes)).accept(node, 0);
            String constructor = null;
            String resume = null;

            for (var method : node.methods) {
                for (var instruction : method.instructions) {
                    if (!(instruction instanceof MethodInsnNode call) ||
                            call.getOpcode() != INVOKEINTERFACE ||
                            !call.owner.equals("com/mojang/renderpearl/api/device/GpuDevice") ||
                            !call.name.equals("createSurface"))
                        continue;

                    if (method.name.equals("<init>")) constructor = call.desc;
                    if (method.name.equals("bamboo$prepareVulkanSurface")) resume = call.desc;
                }
            }

            if (constructor == null || !constructor.equals(resume))
                throw new AssertionError("Window recreation must use the same surface factory");

            System.out.println("Vulkan surface recreation passed " + resume);
        }
    }
}

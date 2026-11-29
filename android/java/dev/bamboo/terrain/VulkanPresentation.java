package dev.bamboo.terrain;

import dev.bamboo.startup.StartupSignals;
import org.lwjgl.system.Checks;
import org.lwjgl.vulkan.VkPresentInfoKHR;
import org.lwjgl.vulkan.VkQueue;
import org.lwjgl.vulkan.VkSurfaceCapabilitiesKHR;

/** Sends the game's present and its optional timing query through the same Vulkan device. */
public final class VulkanPresentation {
    private VulkanPresentation() {}

    public static int preTransform(VkSurfaceCapabilitiesKHR capabilities) {
        return StartupSignals.vulkanPreTransform(capabilities.currentTransform(), capabilities.supportedTransforms());
    }

    public static int present(VkQueue queue, VkPresentInfoKHR info) {
        var capabilities = queue.getCapabilities();
        long present = capabilities.vkQueuePresentKHR;
        long address = info.address();
        if (Checks.CHECKS) {
            Checks.check(present);
            VkPresentInfoKHR.validate(address);
        }
        long timing = capabilities.VK_GOOGLE_display_timing ? capabilities.vkGetPastPresentationTimingGOOGLE : 0;
        return StartupSignals.vulkanPresent(queue.getDevice().address(), queue.address(), address, present, timing);
    }
}

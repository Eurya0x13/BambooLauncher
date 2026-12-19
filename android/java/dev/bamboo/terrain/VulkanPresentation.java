package dev.bamboo.terrain;

import dev.bamboo.startup.StartupSignals;
import java.nio.LongBuffer;
import org.lwjgl.system.Checks;
import org.lwjgl.vulkan.KHRSwapchain;
import org.lwjgl.vulkan.KHRSurface;
import org.lwjgl.vulkan.VkAllocationCallbacks;
import org.lwjgl.vulkan.VkDevice;
import org.lwjgl.vulkan.VkSwapchainCreateInfoKHR;
import org.lwjgl.vulkan.VkPresentInfoKHR;
import org.lwjgl.vulkan.VkQueue;
import org.lwjgl.vulkan.VkSurfaceCapabilitiesKHR;

/** Sends the game's present and its optional timing query through the same Vulkan device. */
public final class VulkanPresentation {
    private VulkanPresentation() {}

    private static volatile long fifoSwapchain;

    public static int createSwapchain(VkDevice device, VkSwapchainCreateInfoKHR info,
                                      VkAllocationCallbacks callbacks, LongBuffer output) {
        int result = KHRSwapchain.vkCreateSwapchainKHR(device, info, callbacks, output);
        if (result == 0) {
            fifoSwapchain = info.presentMode() == KHRSurface.VK_PRESENT_MODE_FIFO_KHR
                    ? output.get(output.position()) : 0;
        }

        return result;
    }

    public static int preTransform(VkSurfaceCapabilitiesKHR capabilities) {
        return StartupSignals.vulkanPreTransform(capabilities.currentTransform(),
                capabilities.supportedTransforms());
    }

    public static int present(VkQueue queue, VkPresentInfoKHR info) {
        var capabilities = queue.getCapabilities();
        long present = capabilities.vkQueuePresentKHR;
        long address = info.address();

        if (Checks.CHECKS) {
            Checks.check(present);
            VkPresentInfoKHR.validate(address);
        }

        long timing = capabilities.VK_GOOGLE_display_timing
                ? capabilities.vkGetPastPresentationTimingGOOGLE : 0;

        return StartupSignals.vulkanPresent(queue.getDevice().address(), queue.address(),
                address, present, timing,
                info.swapchainCount() == 1 && info.pSwapchains().get(0) == fifoSwapchain);
    }
}

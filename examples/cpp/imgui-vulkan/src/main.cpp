// Dear ImGui with the GLFW and Vulkan backends. Run with --window, it opens
// a window and draws ImGui's demo with Vulkan until it is closed. Without,
// it lays out a window with no display and prints what it drew, which is
// what the repository's tests run.
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

// GLFW declares its Vulkan functions only with this defined.
#define GLFW_INCLUDE_VULKAN
#include <GLFW/glfw3.h>
#include <imgui.h>
#include <imgui_impl_glfw.h>
#include <imgui_impl_vulkan.h>

namespace {

void check(VkResult result) {
    if (result != VK_SUCCESS && result != VK_SUBOPTIMAL_KHR) {
        std::fprintf(stderr, "Vulkan error %d\n", static_cast<int>(result));
        std::exit(1);
    }
}

// The window ImGui's demo is drawn in: the Vulkan objects it needs, and
// the swapchain ImGui's helpers make.
struct Renderer {
    VkInstance instance = VK_NULL_HANDLE;
    VkPhysicalDevice gpu = VK_NULL_HANDLE;
    VkDevice device = VK_NULL_HANDLE;
    uint32_t family = 0;
    VkQueue queue = VK_NULL_HANDLE;
    ImGui_ImplVulkanH_Window window;
    bool rebuild = false;

    void start(GLFWwindow* glfw) {
        uint32_t count = 0;
        const char** needed = glfwGetRequiredInstanceExtensions(&count);
        VkInstanceCreateInfo info = {};
        info.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO;
        info.enabledExtensionCount = count;
        info.ppEnabledExtensionNames = needed;
        check(vkCreateInstance(&info, nullptr, &instance));
        gpu = ImGui_ImplVulkanH_SelectPhysicalDevice(instance);
        family = ImGui_ImplVulkanH_SelectQueueFamilyIndex(gpu);

        const float priority = 1.0F;
        VkDeviceQueueCreateInfo queue_info = {};
        queue_info.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO;
        queue_info.queueFamilyIndex = family;
        queue_info.queueCount = 1;
        queue_info.pQueuePriorities = &priority;
        const char* swapchain = VK_KHR_SWAPCHAIN_EXTENSION_NAME;
        VkDeviceCreateInfo device_info = {};
        device_info.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO;
        device_info.queueCreateInfoCount = 1;
        device_info.pQueueCreateInfos = &queue_info;
        device_info.enabledExtensionCount = 1;
        device_info.ppEnabledExtensionNames = &swapchain;
        check(vkCreateDevice(gpu, &device_info, nullptr, &device));
        vkGetDeviceQueue(device, family, 0, &queue);

        check(glfwCreateWindowSurface(instance, glfw, nullptr, &window.Surface));
        const VkFormat formats[] = {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R8G8B8A8_UNORM};
        window.SurfaceFormat = ImGui_ImplVulkanH_SelectSurfaceFormat(
            gpu, window.Surface, formats, 2, VK_COLORSPACE_SRGB_NONLINEAR_KHR);
        const VkPresentModeKHR fifo = VK_PRESENT_MODE_FIFO_KHR;
        window.PresentMode = ImGui_ImplVulkanH_SelectPresentMode(gpu, window.Surface, &fifo, 1);
        resize(glfw);
    }

    void resize(GLFWwindow* glfw) {
        int width = 0;
        int height = 0;
        glfwGetFramebufferSize(glfw, &width, &height);
        ImGui_ImplVulkanH_CreateOrResizeWindow(instance, gpu, device, &window, family, nullptr,
                                               width, height, 2, 0);
        rebuild = false;
    }

    void draw(ImDrawData* data) {
        const ImGui_ImplVulkanH_FrameSemaphores& semaphores =
            window.FrameSemaphores[static_cast<int>(window.SemaphoreIndex)];
        VkResult acquired = vkAcquireNextImageKHR(device, window.Swapchain, UINT64_MAX,
                                                  semaphores.ImageAcquiredSemaphore, VK_NULL_HANDLE,
                                                  &window.FrameIndex);
        if (acquired == VK_ERROR_OUT_OF_DATE_KHR) {
            rebuild = true;
            return;
        }
        check(acquired);
        ImGui_ImplVulkanH_Frame& frame = window.Frames[static_cast<int>(window.FrameIndex)];
        check(vkWaitForFences(device, 1, &frame.Fence, VK_TRUE, UINT64_MAX));
        check(vkResetFences(device, 1, &frame.Fence));
        check(vkResetCommandPool(device, frame.CommandPool, 0));
        VkCommandBufferBeginInfo begin = {};
        begin.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO;
        begin.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
        check(vkBeginCommandBuffer(frame.CommandBuffer, &begin));
        VkRenderPassBeginInfo pass = {};
        pass.sType = VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO;
        pass.renderPass = window.RenderPass;
        pass.framebuffer = frame.Framebuffer;
        pass.renderArea.extent.width = static_cast<uint32_t>(window.Width);
        pass.renderArea.extent.height = static_cast<uint32_t>(window.Height);
        pass.clearValueCount = 1;
        pass.pClearValues = &window.ClearValue;
        vkCmdBeginRenderPass(frame.CommandBuffer, &pass, VK_SUBPASS_CONTENTS_INLINE);
        ImGui_ImplVulkan_RenderDrawData(data, frame.CommandBuffer);
        vkCmdEndRenderPass(frame.CommandBuffer);
        check(vkEndCommandBuffer(frame.CommandBuffer));

        const VkPipelineStageFlags stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
        VkSubmitInfo submit = {};
        submit.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO;
        submit.waitSemaphoreCount = 1;
        submit.pWaitSemaphores = &semaphores.ImageAcquiredSemaphore;
        submit.pWaitDstStageMask = &stage;
        submit.commandBufferCount = 1;
        submit.pCommandBuffers = &frame.CommandBuffer;
        submit.signalSemaphoreCount = 1;
        submit.pSignalSemaphores = &semaphores.RenderCompleteSemaphore;
        check(vkQueueSubmit(queue, 1, &submit, frame.Fence));

        VkPresentInfoKHR present = {};
        present.sType = VK_STRUCTURE_TYPE_PRESENT_INFO_KHR;
        present.waitSemaphoreCount = 1;
        present.pWaitSemaphores = &semaphores.RenderCompleteSemaphore;
        present.swapchainCount = 1;
        present.pSwapchains = &window.Swapchain;
        present.pImageIndices = &window.FrameIndex;
        VkResult presented = vkQueuePresentKHR(queue, &present);
        if (presented == VK_ERROR_OUT_OF_DATE_KHR || presented == VK_SUBOPTIMAL_KHR) {
            rebuild = true;
        } else {
            check(presented);
        }
        window.SemaphoreIndex = (window.SemaphoreIndex + 1) % window.SemaphoreCount;
    }

    void stop() {
        check(vkDeviceWaitIdle(device));
        ImGui_ImplVulkanH_DestroyWindow(instance, device, &window, nullptr);
        vkDestroySurfaceKHR(instance, window.Surface, nullptr);
        vkDestroyDevice(device, nullptr);
        vkDestroyInstance(instance, nullptr);
    }
};

// Opens a window and draws ImGui's demo in it until it is closed.
int windowed() {
    if (glfwInit() == GLFW_FALSE) {
        return 1;
    }
    glfwWindowHint(GLFW_CLIENT_API, GLFW_NO_API);
    GLFWwindow* glfw =
        glfwCreateWindow(1280, 800, "cuno: Dear ImGui with Vulkan", nullptr, nullptr);
    if (glfw == nullptr || glfwVulkanSupported() == GLFW_FALSE) {
        std::fprintf(stderr, "no window with Vulkan on this machine\n");
        return 1;
    }
    Renderer renderer;
    renderer.start(glfw);

    ImGui::CreateContext();
    ImGui::GetIO().IniFilename = nullptr;
    ImGui::StyleColorsDark();
    ImGui_ImplGlfw_InitForVulkan(glfw, true);
    ImGui_ImplVulkan_InitInfo info = {};
    info.ApiVersion = VK_API_VERSION_1_0;
    info.Instance = renderer.instance;
    info.PhysicalDevice = renderer.gpu;
    info.Device = renderer.device;
    info.QueueFamily = renderer.family;
    info.Queue = renderer.queue;
    info.DescriptorPoolSize = IMGUI_IMPL_VULKAN_MINIMUM_SAMPLED_IMAGE_POOL_SIZE;
    info.MinImageCount = 2;
    info.ImageCount = renderer.window.ImageCount;
    info.PipelineInfoMain.RenderPass = renderer.window.RenderPass;
    info.PipelineInfoMain.MSAASamples = VK_SAMPLE_COUNT_1_BIT;
    info.CheckVkResultFn = check;
    ImGui_ImplVulkan_Init(&info);

    while (glfwWindowShouldClose(glfw) == GLFW_FALSE) {
        glfwPollEvents();
        if (renderer.rebuild) {
            renderer.resize(glfw);
            ImGui_ImplVulkan_SetMinImageCount(2);
        }
        ImGui_ImplVulkan_NewFrame();
        ImGui_ImplGlfw_NewFrame();
        ImGui::NewFrame();
        ImGui::ShowDemoWindow();
        ImGui::Render();
        ImDrawData* data = ImGui::GetDrawData();
        if (data->DisplaySize.x > 0.0F && data->DisplaySize.y > 0.0F) {
            renderer.draw(data);
        }
    }

    renderer.stop();
    ImGui_ImplVulkan_Shutdown();
    ImGui_ImplGlfw_Shutdown();
    ImGui::DestroyContext();
    glfwDestroyWindow(glfw);
    glfwTerminate();
    return 0;
}

// Lays out a window with no display, and prints what was drawn.
int headless() {
    ImGui::CreateContext();
    ImGuiIO& io = ImGui::GetIO();
    // No imgui.ini of window positions is written.
    io.IniFilename = nullptr;
    io.DisplaySize = ImVec2(640.0F, 480.0F);
    io.BackendFlags |= ImGuiBackendFlags_RendererHasTextures;
    // A window is laid out on its first frame and drawn from the second.
    bool pressed = false;
    for (int frame = 0; frame < 2; ++frame) {
        ImGui::NewFrame();
        ImGui::Begin("cuno");
        ImGui::Text("Hello from Dear ImGui %s", ImGui::GetVersion());
        pressed = ImGui::Button("Build") || pressed;
        ImGui::End();
        ImGui::Render();
    }
    const ImDrawData* data = ImGui::GetDrawData();
    std::printf("Dear ImGui %s\n", ImGui::GetVersion());
    std::printf("button pressed: %s\n", pressed ? "yes" : "no");
    std::printf("draw lists: %d\n", data->CmdListsCount);
    ImGui::DestroyContext();
    return 0;
}

} // namespace

int main(int argc, char** argv) {
    if (argc > 1 && std::strcmp(argv[1], "--window") == 0) {
        return windowed();
    }
    return headless();
}

# imgui-vulkan

A C++ program using Dear ImGui from the recipe index, with its GLFW and Vulkan backends. glfw and imgui were added with `cuno add`, and the backends and the installed Vulkan then written in `Cuno.toml`:

```toml
[dependencies]
glfw = "3.5.1"
imgui = { version = "1.93.1", features = ["glfw", "vulkan"] }
vulkan = { version = "1", system = true }
```

The program is then built and run with

```sh
cuno run -- --window
```

which opens a window and draws ImGui's demo with Vulkan until it is closed. Without `--window`, it lays out a window with no display and prints what it drew.

Dear ImGui has no build of its own: cuno compiles the sources its recipe lists into a static library, with the package's compiler and settings. The `glfw` and `vulkan` features add those backends' sources and bring the glfw and vulkan recipes in. The program lists glfw and vulkan itself too, because it calls them. Vulkan is used as installed: on Windows, the Vulkan SDK with `VULKAN_SDK` set; on Linux, the distribution's Vulkan development package. Building GLFW on Linux needs the X11 and Wayland development packages its CMake looks for.

What the program prints is in `expected/`, which the repository's tests compare against. They fetch and build GLFW and need Vulkan installed, so they are not run with the others; `cargo test --test examples imgui -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-installed-library-vulkan-sdk-and-the-like).

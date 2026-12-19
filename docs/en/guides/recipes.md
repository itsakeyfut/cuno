# Recipes

This page lists the libraries cuno has recipes for. Pass a name from the "Name" column to `cuno add` and the library is ready to use. How to use them is covered in [Dependencies and recipes](dependencies.md#using-an-existing-library-through-a-recipe).

A recipe says where to fetch an existing library from and how to build it. Recipes come bundled with cuno and are not fetched. New libraries arrive with cuno updates ([Dependencies specification](../specs/dependencies.md#the-index-and-recipes)).

## List

| Name | Library | Verified version | License | features | Example |
|---|---|---|---|---|---|
| `box2d` | Box2D: a 2D physics engine | 3.2.0 | MIT | — | [examples/c/box2d](https://github.com/itsakeyfut/cuno/tree/main/examples/c/box2d) |
| `catch2` | Catch2: a C++ test framework | 3.16.1 | BSL-1.0 | — | [examples/cpp/catch2](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/catch2) |
| `doctest` | doctest: a lightweight C++ test framework | 2.5.3 | MIT | — | [examples/cpp/doctest](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/doctest) |
| `entt` | EnTT: an entity component system | 4.0.0 | MIT | — | [examples/cpp/entt](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/entt) |
| `glfw` | GLFW: windows and input | 3.5.1 | Zlib | — | [examples/c/glfw](https://github.com/itsakeyfut/cuno/tree/main/examples/c/glfw) |
| `glm` | GLM: a math library for graphics | 1.0.3 | MIT | — | [examples/cpp/glm](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/glm) |
| `googletest` | GoogleTest: a C++ test framework | 1.18.0 | BSD-3-Clause | — | [examples/cpp/googletest](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/googletest) |
| `imgui` | Dear ImGui: an immediate-mode GUI | 1.93.1 | MIT | `glfw`, `sdl3`, `vulkan` | [examples/cpp/imgui-vulkan](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/imgui-vulkan) |
| `nlohmann_json` | nlohmann/json: reading and writing JSON | 3.12.0 | MIT | — | [examples/cpp/json](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/json) |
| `sdl3` | SDL3: windows, input, audio and rendering | 3.4.22 | Zlib | — | [examples/cpp/sdl3](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/sdl3) |
| `spdlog` | spdlog: logging | 1.17.0 | MIT | — | [examples/cpp/logging](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/logging) |
| `stb` | stb: header-only libraries for image loading and more | 0.0.20261119 | MIT OR Unlicense | — | [examples/c/stb](https://github.com/itsakeyfut/cuno/tree/main/examples/c/stb) |
| `tinygltf` | tinygltf: loading glTF 2.0 | 3.1.0 | MIT | — | [examples/c/gltf](https://github.com/itsakeyfut/cuno/tree/main/examples/c/gltf) |
| `vulkan` | Vulkan: the Vulkan SDK's headers and import libraries | installed SDK | Apache-2.0 | — | [examples/cpp/imgui-vulkan](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/imgui-vulkan) |

- The **verified version** is the version that cuno took from `cuno add` through `cuno run` with every compiler on Windows and Linux when the recipe was added (or verified again). Newer versions also work, but they have not been verified, and cuno does not warn about them ([Dependencies specification](../specs/dependencies.md#the-index-and-recipes)).
- stb does not publish releases, so only the versions cuno lists in the recipe (commit dates) can be used (same section).
- Vulkan is not built from source; the installed Vulkan SDK is used ([Dependencies and recipes](dependencies.md#using-an-installed-library-vulkan-sdk-and-the-like)).
- features are the options a recipe lets you choose. For Dear ImGui, they choose the backends to use ([Dependencies specification](../specs/dependencies.md#features-conditional-features)).
- Catch2, doctest and GoogleTest also work when written in `[test] framework`. In that case there is no need to write them in `[dependencies]` ([Testing](testing.md#using-googletest-catch2-and-doctest)).
- An example is a package that uses the recipe. Fetch the repository and run `cuno run` (`cuno test` for the test framework examples) in the example's directory, and it works.

## Planned

- More recipes (SDL extensions such as SDL_image, fmt, zlib and others): Planned (about five per milestone; [roadmap](../roadmap.md#recipe-candidates)).

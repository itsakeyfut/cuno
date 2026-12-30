# Examples

One small project per feature. Each `README.md` says what the example shows, gives the commands to try in it, and links the guide that explains it. The repository's tests build and run each example on every compiler, except those whose README says they fetch a dependency, which are run by hand, and `c/system-library`, which is Windows' alone.

## Building and running

- [`c/hello`](c/hello/): the smallest C package.
- [`cpp/hello`](cpp/hello/): the smallest C++ package.
- [`c/multi-file`](c/multi-file/): a package body of several C files.
- [`cpp/multi-file`](cpp/multi-file/): a C++ package body with a header under `src/`.
- [`cpp/several-bins`](cpp/several-bins/): several executables in `src/bin/`.
- [`cpp/bin-path`](cpp/bin-path/): executables listed with `[[bin]]` and their own paths.
- [`cpp/gui-subsystem`](cpp/gui-subsystem/): an executable with no console window on Windows.
- [`c/std-release`](c/std-release/): C23 and a define only the release profile sets.
- [`cpp/std-release`](cpp/std-release/): C++23 and a define only the release profile sets.

## Configuration

- [`cpp/include-dirs`](cpp/include-dirs/): headers in `include/`, through `include-dirs`.
- [`c/system-library`](c/system-library/): a Windows system library linked by name.
- [`cpp/layered-settings`](cpp/layered-settings/): settings in `[build]`, per OS and per profile.
- [`cpp/per-compiler-flags`](cpp/per-compiler-flags/): raw flags for one compiler only.

## Testing

- [`c/testing`](c/testing/): tests in C with `cuno/test.h`.
- [`cpp/testing`](cpp/testing/): tests in C++ beside the code and in `tests/`.
- [`cpp/c-in-cpp`](cpp/c-in-cpp/): a C file in a C++ package, tested with the C header.
- [`c/expect-crash`](c/expect-crash/): a test that passes when the code stops.
- [`cpp/test-timeout`](cpp/test-timeout/): a time limit on each test.
- [`cpp/test-isolation`](cpp/test-isolation/): tests run together in one process.
- [`cpp/sanitizers`](cpp/sanitizers/): tests under AddressSanitizer and UndefinedBehaviorSanitizer.
- [`c/coverage`](c/coverage/): which lines the tests ran.
- [`c/bench`](c/bench/): benchmarks in C.
- [`cpp/bench`](cpp/bench/): benchmarks in C++.
- [`cpp/googletest`](cpp/googletest/): GoogleTest tests.
- [`cpp/catch2`](cpp/catch2/): Catch2 tests.
- [`cpp/doctest`](cpp/doctest/): doctest tests.

## Dependencies and recipes

- [`c/stb`](c/stb/): stb, to write and read a PNG.
- [`c/gltf`](c/gltf/): tinygltf and stb, to load a glTF model.
- [`c/sdl3`](c/sdl3/): SDL3 from C.
- [`c/glfw`](c/glfw/): GLFW from C.
- [`c/box2d`](c/box2d/): Box2D, a box coming to rest.
- [`cpp/glm`](cpp/glm/): glm, vectors and matrices.
- [`cpp/json`](cpp/json/): nlohmann/json.
- [`cpp/logging`](cpp/logging/): spdlog.
- [`cpp/entt`](cpp/entt/): EnTT, entities and components.
- [`cpp/sdl3`](cpp/sdl3/): SDL3 from C++.
- [`cpp/imgui-vulkan`](cpp/imgui-vulkan/): Dear ImGui with GLFW and the installed Vulkan.

## Libraries and workspaces

- [`cpp/libraries`](cpp/libraries/): a static, a shared and a header-only library.
- [`cpp/workspace`](cpp/workspace/): three packages in one workspace.

## Formatting and static analysis

- [`cpp/fmt-lint`](cpp/fmt-lint/): `[fmt]` and `[lint]` with vendored code left out.

## Custom build rules

- [`c/custom-rule`](c/custom-rule/): a rule that writes a header, per OS.

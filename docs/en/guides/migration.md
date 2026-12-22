# Migrating from other tools

This page lists, tool by tool in tables, how to do in cuno what you did with CMake, Visual Studio, ctest, clang-format and others. A migration usually involves several tools at once, so everything is on one page, where the related sections can be read one after another.

## Side by side

Here is a typical `CMakeLists.txt`: C++20, an extra header directory, a macro, `d3d12` to link, and warnings as errors.

```cmake
cmake_minimum_required(VERSION 3.20)
project(mygame CXX)
set(CMAKE_CXX_STANDARD 20)
add_executable(mygame src/main.cpp src/renderer.cpp src/audio.cpp)
target_include_directories(mygame PRIVATE third_party/include)
target_compile_definitions(mygame PRIVATE NOMINMAX)
target_link_libraries(mygame PRIVATE d3d12)
if(MSVC)
  target_compile_options(mygame PRIVATE /W4 /WX)
else()
  target_compile_options(mygame PRIVATE -Wall -Wextra -Werror)
endif()
```

In cuno, the same thing is written like this:

```toml
# Cuno.toml
[package]
name = "mygame"
version = "0.1.0"
cxx-std = "c++20"

[build]
include-dirs = ["third_party/include"]
defines = ["NOMINMAX"]
links = ["d3d12"]
warnings = "all"
warnings-as-errors = true
```

There is no source list: every source under `src/` is compiled. There is no per-compiler `if` either: cuno turns `warnings` and `warnings-as-errors` into the flags of the compiler it selected ([Compiler guide](compilers.md)).

Building is one command, not the two steps of generating and building:

```sh
# CMake
cmake -S . -B build
cmake --build build

# cuno
cuno build
```

## How to read this page

The right-hand column of each table is one of the following three kinds.

| Kind | What it gives |
|---|---|
| Available now | The cuno command, option or `Cuno.toml` entry as is. |
| Not yet supported (Mn) | Something cuno does not have yet. Says what to do in the meantime and the milestone in which it is planned ([Roadmap](../roadmap.md)). One with no milestone says "no milestone yet". |
| No equivalent | A concept cuno does not have. Says what to do in cuno instead. |

cuno's configuration goes into a single `Cuno.toml`. See [Configuration files specification](../specs/manifest.md) for details of the entries and [Commands specification](../specs/commands.md) for details of the commands.

## From CMake

| In CMake | In cuno |
|---|---|
| Write `CMakeLists.txt` | Write `Cuno.toml`. `cuno new <path>` creates a package that builds with no configuration |
| Add `CMakeLists.txt` to an existing directory | `cuno init`, which writes a `Cuno.toml` for the sources already there ([Commands specification](../specs/commands.md)) |
| `cmake -S . -B build` → `cmake --build build` | `cuno build`. There is no generate step |
| `add_executable(app src/main.cpp)` | Write nothing. `src/main.cpp` (or `.c`) becomes the default executable. To change its name or path, use `[[bin]]` |
| Build several executables | Put sources in `src/bin/` (one per file), or write several `[[bin]]` |
| `add_library(...)` | `[lib]`, with `kind` choosing `static`, `shared` or `header-only` ([Configuration files specification](../specs/manifest.md)) |
| List sources with `file(GLOB ...)` or an explicit list | Write nothing. Every source under `src/` is compiled (`src/main.*` and `src/bin/` become the executables' entry files; the rest is the package body, linked into each executable) |
| `target_include_directories` | `include-dirs` in `[build]` |
| `target_compile_definitions` | `defines` in `[build]` |
| `target_compile_options` | Warning level and similar go in `[build]` entries (`warnings`, `warnings-as-errors`, etc.). Raw flags go in `flags` per compiler, such as `[build.msvc]` |
| `target_link_libraries(app d3d12)` (system libraries) | `links` in `[build]`. Search paths go in `lib-dirs` |
| `PUBLIC` / `PRIVATE` / `INTERFACE` of `target_link_libraries` | No equivalent. A package's settings apply to that whole package. The headers a library shows its users go in `[lib]`'s `public-headers` (`include/` by default) ([Project layout specification](../specs/project-layout.md)) |
| `set(CMAKE_CXX_STANDARD 20)` | `cxx-std` in `[package]` (`c++20`, etc.; for C, `c-std`) |
| `-DCMAKE_BUILD_TYPE=Release` | `cuno build --release`. Settings go in `[profile.release]` |
| Generator expressions such as `$<CONFIG:Debug>` | No equivalent. Write per-configuration settings in `[profile.dev.build]` / `[profile.release.build]`, per-compiler settings in tables such as `[build.msvc]`, and per-OS settings in tables such as `[platform.windows.build]` |
| `if(WIN32)` / `if(MSVC)` | `[platform.windows.build]`, `[build.msvc]` |
| `option()` and cache variables | No equivalent. Write values in `Cuno.toml`. Per-machine settings go in `.cuno/config.toml` |
| `CMakePresets.json` | No equivalent. `.cuno/config.toml`, and options such as `--release` and `--compiler` |
| `-G "Visual Studio 17 2022"` / `-T ClangCL` | `compiler` in `[toolchain]`, or `cuno build --compiler clang-cl` |
| `find_package(Foo)` | `cuno add <name>` for a library with a recipe (SDL3, GLFW and others); `system = true` for an installed one such as the Vulkan SDK; otherwise `include-dirs`, `links` and `lib-dirs` ([Dependencies specification](../specs/dependencies.md)) |
| `FetchContent` / `ExternalProject` | `git` / `url` in `[dependencies]` (`cuno add --git <URL>`). A library built with CMake is built by its recipe, which runs CMake behind the scenes ([Dependencies specification](../specs/dependencies.md)) |
| `add_custom_command` / `add_custom_target` | `[[build.rule]]`, which makes files during the build and runs again only when what it reads changes ([Build specification](../specs/build.md)) |
| `ctest` / `add_test` | See "From ctest and test frameworks" |
| `install()` / `export()` | Not yet supported (M15, `cuno install`) |
| `CMAKE_EXPORT_COMPILE_COMMANDS=ON` | Nothing to do. `compile_commands.json` is written to the project root on every build |
| `cmake --build build --verbose` | `cuno build -v` (shows the compiler commands that were run) |
| `rm -rf build` | `cuno clean` |

## From Visual Studio projects (`.sln` / `.vcxproj`)

| In Visual Studio | In cuno |
|---|---|
| Build the solution (Ctrl+Shift+B) | `cuno build`. No Developer Command Prompt is needed: cuno finds Visual Studio and sets up the environment |
| Switch between the Debug / Release configurations | The default is dev (equivalent to Debug). `cuno build --release` |
| Switch platforms (x64, etc.) | x64 only. Cross-compiling for other targets is not yet supported (M15, `--target`) |
| Platform Toolset (v143, ClangCL) | `compiler` in `[toolchain]` (`msvc` / `clang-cl` / `clang`). The minimum version goes in `[toolchain.version]` |
| "Additional Include Directories" in the property pages | `include-dirs` in `[build]` |
| "Preprocessor Definitions" | `defines` in `[build]`. Per configuration: `[profile.dev.build]` / `[profile.release.build]` |
| "Warning Level", "Treat Warnings As Errors" | `warnings`, `warnings-as-errors` in `[build]` |
| "Runtime Library" (/MD, /MT) | `runtime` in `[build]` (`dynamic` / `static`) |
| "Additional Dependencies" (`d3d12.lib`) | `links` in `[build]` (`d3d12`, without `.lib`) |
| "Additional Options" (compiler) | `flags` in `[build.msvc]` |
| "SubSystem" (Console / Windows) | `subsystem` in `[[bin]]` (`console` / `windows`) |
| Share settings through property sheets (`.props`) | No equivalent. Write settings in `Cuno.toml`, and per-machine settings in `.cuno/config.toml` |
| Debug with F5 | Create a Visual Studio solution with `cuno ide vs` and debug with F5 (cuno does the build; [Commands specification](../specs/commands.md#cuno-ide-vs)). For VS Code, `cuno ide vscode` ([Commands specification](../specs/commands.md#cuno-ide-vscode)) |
| Run (Ctrl+F5) | `cuno run`. The working directory is the project root |
| "Command Arguments" | `cuno run -- <args>` |
| Choose the Startup Project | `cuno run --bin <name>` |
| Put several projects in one solution | A workspace ([Workspaces](workspaces.md)) |
| Test Explorer | `cuno test`. See "From ctest and test frameworks" |
| Investigate when the environment is incomplete | `cuno doctor` |

## From Ninja / Make

| In Ninja / Make | In cuno |
|---|---|
| `ninja` / `make` | `cuno build`. cuno builds by itself, so neither Ninja nor Make is needed |
| `make -j8` | `cuno build -j 8` (the default is the number of CPU cores) |
| Rebuild only the files that changed | Nothing to do. cuno tracks changed sources and the headers they include |
| `make clean` | `cuno clean` |
| Custom targets such as `make run` | `cuno run`. A custom step that makes files is `[[build.rule]]` ([Build specification](../specs/build.md)) |
| `CFLAGS` / `CXXFLAGS` | Entries in `[build]`. Raw flags go in `flags` in `[build.msvc]` and the like |
| Handle dependency files (`-MMD`, `.d`) yourself | Nothing to do |

## From ctest and test frameworks

cuno tests are written with the bundled headers and run with `cuno test`. How to write them is in [Testing specification](../specs/testing.md). In C and in every C++ standard, use the macros in `cuno/test.h`.

| In ctest / a test framework | In cuno |
|---|---|
| `enable_testing()` and `add_test(...)` | Write nothing. Files directly under `tests/` and in-source tests wrapped in `#ifdef CUNO_TEST` are found |
| `ctest` | `cuno test` |
| `ctest -R pattern` | `cuno test pattern` (filters by a substring of the name) |
| `ctest -j8` | `cuno test -j 8`. Tests run in parallel (by default as many at once as there are CPU cores), each in its own process |
| `ctest --output-on-failure` | Nothing to do. The output of failed tests is shown by default. To always show it, use `cuno test --nocapture` |
| GoogleTest's `TEST(Suite, Name)` | `cuno_test("name") { ... }` |
| `EXPECT_EQ(a, b)` / `ASSERT_EQ(a, b)` | `cuno_check_eq(a, b)` / `cuno_require_eq(a, b)` |
| Catch2's `CHECK` / `REQUIRE`, doctest's `CHECK` / `REQUIRE` | `cuno_check` / `cuno_require` |
| Floating-point comparison (`EXPECT_NEAR`, `Approx`) | `cuno_check_approx(a, b, tolerance)` |
| `EXPECT_THROW` | Not in cuno's tests. Run tests that check exceptions as they are, with GoogleTest, Catch2 or doctest via `[test] framework` |
| `GTEST_SKIP()` | `cuno_skip(reason)` |
| Run existing GoogleTest / Catch2 / doctest tests as they are | Write the framework's name (`googletest` / `catch2` / `doctest`) in `[test] framework`. cuno fetches and builds it, and runs the tests one at a time |
| Benchmarks (Google Benchmark, etc.) | Write them in `benches/` with the bundled header `cuno/bench.h` and measure them with `cuno bench`. Benchmarks written with Google Benchmark are not run ([Testing specification](../specs/testing.md#benchmarks)) |

## From clang-format

| In clang-format | In cuno |
|---|---|
| Write `.clang-format` | Write `[fmt]` in `Cuno.toml`: `style` (`cuno`, `llvm`, `google`, `microsoft`, etc.), `indent-width`, `column-limit`, `use-tabs` |
| Other `.clang-format` options | Write clang-format options as they are in `[fmt.clang-format]` |
| `clang-format -i $(git ls-files '*.cpp' '*.h')` | `cuno fmt`. It covers the package's code (`src/`, `tests/`, `examples/`, `benches/`, etc.) |
| `clang-format --dry-run --Werror` in CI | `cuno fmt --check` (exit code 1 if any file is not formatted) |
| Exclude files from formatting | `exclude` in `[fmt]` |
| The editor reads `.clang-format` | Nothing to do. `cuno build`, `cuno fmt` and `cuno lint` write `.clang-format` from `Cuno.toml` to the project root |

## From clang-tidy

| In clang-tidy | In cuno |
|---|---|
| Write `Checks:` in `.clang-tidy` | `[lint]` in `Cuno.toml`. Choose a `preset` (`recommended` / `strict` / `none`) and adjust it with `allow` / `warn` / `deny` |
| `WarningsAsErrors:` | `deny` in `[lint]` |
| `run-clang-tidy -p build` | `cuno lint`. cuno provides `compile_commands.json` |
| `clang-tidy --fix` | `cuno lint --fix` |
| Exclude files from analysis | `exclude` in `[lint]` |
| The editor reads `.clang-tidy` | Nothing to do. `cuno build`, `cuno fmt` and `cuno lint` write `.clang-tidy` from `Cuno.toml` to the project root |

## From vcpkg / Conan

Dependencies are fetched from Git, a URL or a path, or added by name from the recipe index bundled with cuno. A recipe builds an existing library that is not in cuno's layout with CMake ([Dependencies specification](../specs/dependencies.md)).

| In vcpkg / Conan | In cuno |
|---|---|
| Declare dependencies in `vcpkg.json` / `conanfile.txt` | `[dependencies]` in `Cuno.toml` (a recipe's name and version, or Git, URL or path) |
| `vcpkg install sdl3` / `conan install` | `cuno add sdl3` (from the recipe index), or `cuno add --git <URL>` / `cuno add --url <URL>` |
| The baseline in `vcpkg-configuration.json`, `conan.lock` | `Cuno.lock` (updated by `cuno update`) |
| features (vcpkg) / options (Conan) | A dependency's `features`, choosing what its recipe offers ([Dependencies specification](../specs/dependencies.md)) |
| Binary caching | A dependency built from a recipe is kept in cuno home and shared by the projects on the machine. Sharing across a team or CI is not yet supported (no milestone yet) |
| Keep dependency sources in the repository | `cuno vendor`, which copies the dependencies' sources into `vendor/` so builds use them without fetching ([Dependencies specification](../specs/dependencies.md)) |
| Use prebuilt libraries | `include-dirs`, `lib-dirs`, `links` in `[build]` |

## From Cargo

cuno takes Cargo as its model, so many things work the same way.

| In Cargo | In cuno |
|---|---|
| `cargo new` | `cuno new` |
| `cargo init` | `cuno init` |
| `cargo build` / `cargo build --release` | `cuno build` / `cuno build --release` |
| `cargo run -- args` / `cargo run --bin name` | `cuno run -- args` / `cuno run --bin name` |
| `cargo check` | `cuno check` (`--tests` and `--all-targets` work the same) |
| `cargo test filter` | `cuno test filter`. `#ifdef CUNO_TEST` instead of `#[cfg(test)]` |
| `cargo fmt` / `cargo fmt --check` | `cuno fmt` / `cuno fmt --check` |
| `cargo clippy` / `cargo clippy --fix` | `cuno lint` / `cuno lint --fix` |
| `cargo clean` | `cuno clean` |
| `[package]`, `[[bin]]`, `[profile.release]` in `Cargo.toml` | The tables of the same name in `Cuno.toml` |
| `.cargo/config.toml` | `.cuno/config.toml` |
| `[dependencies]` | `[dependencies]` (`git`, `url`, `path`, or a name and version from the recipe index bundled with cuno) |
| `cargo add` / `cargo remove` | `cuno add <name>` (`--git`, `--url`, `--path`) / `cuno remove` |
| `cargo update` / `cargo tree` / `cargo fetch` | `cuno update` / `cuno tree` / `cuno fetch` |
| `build.rs` | A step that makes files is `[[build.rule]]` ([Build specification](../specs/build.md)). Lua build scripts are not yet supported (no milestone yet) |
| `rustup` | `cuno toolchain list` (the compilers found) and `cuno toolchain default` (the default compiler). Installing compilers is not yet supported (M15) |
| `rustup update` (updating the tool itself) | `cuno self update` |
| `cargo install --path .` | Not yet supported (M15, `cuno install`) |
| Workspaces | `[workspace]` ([Workspaces](workspaces.md)) |

## From Premake

| In Premake | In cuno |
|---|---|
| Write `premake5.lua` | Write `Cuno.toml`. No Lua script is needed |
| Generate projects with `premake5 vs2022` and build them | `cuno build`. There is no generate step. Create a solution to open in Visual Studio with `cuno ide vs` ([Commands specification](../specs/commands.md#cuno-ide-vs)) |
| `kind "ConsoleApp"` / `"WindowedApp"` | `subsystem` in `[[bin]]` (`console` / `windows`) |
| `kind "StaticLib"` / `"SharedLib"` | `[lib]`'s `kind` (`static` / `shared`) ([Configuration files specification](../specs/manifest.md)) |
| `files { "src/**.cpp" }` | Write nothing. Every source under `src/` is compiled (`src/main.*` and `src/bin/` become the executables' entry files; the rest is the package body, linked into each executable) |
| `includedirs` / `defines` / `links` / `libdirs` | `include-dirs` / `defines` / `links` / `lib-dirs` in `[build]` |
| `buildoptions` | `flags` in `[build.msvc]` and the like |
| `configurations { "Debug", "Release" }` and `filter "configurations:Debug"` | `[profile.dev.build]` / `[profile.release.build]` |
| `filter "system:windows"` | `[platform.windows.build]` |
| `cppdialect "C++20"` | `cxx-std` in `[package]` |
| `staticruntime "On"` | `runtime = "static"` in `[build]` |
| `prebuildcommands` / custom Lua logic | A step that makes files is `[[build.rule]]` ([Build specification](../specs/build.md)). Lua build scripts are not yet supported (no milestone yet) |

## From Meson

| In Meson | In cuno |
|---|---|
| Write `meson.build` | Write `Cuno.toml` |
| `meson setup builddir` → `meson compile -C builddir` | `cuno build`. There is no setup step |
| `executable('app', sources)` | Write nothing. `src/main.cpp` becomes the default executable |
| `meson test` | `cuno test` |
| `--buildtype=release` | `cuno build --release` |
| `default_options: ['cpp_std=c++20']` | `cxx-std` in `[package]` |
| `warning_level=3`, `werror=true` | `warnings`, `warnings-as-errors` in `[build]` |
| `meson_options.txt` | No equivalent. Write values in `Cuno.toml`, and per-machine settings in `.cuno/config.toml` |
| `dependency('zlib')`, wraps | `cuno add <name>` (the recipe index), or `git` / `url` in `[dependencies]`; `system = true` for an installed one ([Dependencies specification](../specs/dependencies.md)) |
| `custom_target` | `[[build.rule]]` ([Build specification](../specs/build.md)) |
| Cross files (`--cross-file`) | Not yet supported (M15, `--target`) |

## From Bazel

| In Bazel | In cuno |
|---|---|
| Write `BUILD` and `MODULE.bazel` | Write `Cuno.toml` |
| `bazel build //app:main` | `cuno build` |
| `bazel run //app:main -- args` | `cuno run -- args` |
| `bazel test //...` | `cuno test` |
| `cc_binary` | `src/main.cpp` or `src/bin/`, or `[[bin]]` |
| `cc_library` | `[lib]` ([Configuration files specification](../specs/manifest.md)) |
| `copts` / `defines` / `includes` | `flags` in `[build.msvc]` and the like, `defines` and `include-dirs` in `[build]` |
| `select({"@platforms//os:windows": ...})` | `[platform.windows.build]`. Per compiler: `[build.msvc]` and the like |
| `-c opt` | `cuno build --release` |
| `genrule` | `[[build.rule]]` ([Build specification](../specs/build.md)) |
| Remote caching / remote execution | No equivalent. No build cache either (no date set) |
| `bazel query`, tools that extract `compile_commands.json` | `compile_commands.json` is written to the project root on every build. `cuno metadata` prints package information as JSON ([Commands specification](../specs/commands.md#cuno-metadata)) |

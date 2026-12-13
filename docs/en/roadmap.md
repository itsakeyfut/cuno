# cuno Roadmap

The specification of each feature in [specs/](specs/README.md) is the source of truth; this document describes "in what order, and with what completion criteria". Timeline labels (MVP / Right after MVP / Dependency management stage / Later / Future) follow the definitions in [specs/README.md](specs/README.md).

## How we proceed

- Milestones are worked on **in order**. Work on the next milestone starts only after everything in the current milestone is complete.
- **There are no deadlines**. A milestone is complete when its completion criteria are met.
- From M8 on, each milestone adds about five libraries to the recipe index (more if needed). They are chosen from "[Recipe candidates](#recipe-candidates)" below, and each milestone gets one tracking issue for them.

## Overview

| Milestone | Content | Version | Timeline in the spec |
|---|---|---|---|
| M0 | Development foundation | — | — |
| M1 | Configuration and toolchains | — | MVP |
| M2 | Build and run | — | MVP |
| M3 | Testing | — | MVP |
| M4 | Formatting, static analysis, and finishing the MVP | v0.1.0 | MVP |
| M5 | GCC and toolchain management | v0.2.0 | Right after MVP |
| M6 | Libraries and dependency management (Git / URL) | v0.3.0 | Dependency management stage 1 |
| M7 | Recipe index and custom builds | v0.4.0 | Dependency management stage 2 / Later |
| M8 | Multi-platform | v0.5.0 | Later |
| M9 | IDE integration and build efficiency | v0.6.0 | Later |
| M10 | Expanded testing and distribution | v0.7.0 | Later |
| M11 | To be decided (decided later) | v0.8.0 | Later |
| — | Future considerations | — | Future |

- M1–M4 make up the MVP. The MVP is split into four parts.
  - Reason: the MVP is large, so this lets working pieces be built up one at a time.
- From M6 onward, items with strong dependencies come first (e.g. dependency management requires library support).
- Making existing libraries such as SDL3 usable (M7) takes priority over Linux / macOS support (M8).
  - Reason: to establish practical usefulness for game development first.
- GCC support (M5) is not urgent, but is placed before dependency management (M6).
  - Reason: adding a third compiler family early lets us check at an early stage that the compiler abstraction is not biased toward MSVC / Clang.

## M0: Development foundation

Build the groundwork for developing cuno itself.

- Skeleton of the Rust workspace and crates ([architecture.md](specs/architecture.md))
- CI (GitHub Actions Windows runners: build, test, clippy, rustfmt)
- Integration test infrastructure (tests that actually invoke MSVC / Clang can run under `tests/`)

**Completion criteria**: the empty crates are built and tested in CI.

## M1: Configuration and toolchains

Enable cuno to correctly understand the project and the environment.

- Loading and validating `Cuno.toml` / `.cuno/config.toml` (warnings for unknown keys, warnings / errors for items outside the MVP)
- Project discovery (walking up parent directories) and path resolution
- Compiler detection (Visual Studio / Build Tools, LLVM) and selection precedence
- Environment resolution on Windows (MSVC / Clang usable without the Developer Command Prompt)
- Translation from settings to compiler flags (MSVC / clang / clang-cl)
- `cuno doctor`

**Completion criteria**: `cuno doctor` correctly diagnoses the presence and versions of MSVC / Clang, and the presence of clang-format / clang-tidy.

## M2: Build and run

Enable building and running C/C++ projects.

- Source collection (entry file and package body)
- Built-in build engine (build graph, incremental builds, parallel compilation)
- Header dependency tracking (`/sourceDependencies`, `-MD`, `/showIncludes`)
- Output directory (`target/`) and profiles (`dev` / `release`)
- Generation of compile_commands.json
- `cuno build` / `cuno run` / `cuno check` / `cuno clean`

**Completion criteria**: a project with a hand-written `Cuno.toml` can be run with `cuno run` using both MSVC and Clang, and incremental builds are correct even when only a header is changed.

## M3: Testing

Enable writing and running tests.

- Bundled headers (`cuno/test.hpp` / `cuno/test.h`), and embedding them in the binary and extracting them
- Test builds (`CUNO_TEST`, excluding the entry file)
- Test runner (one process per test, parallel execution, output capture)
- `cuno test`
- `cuno new` (generates a sample with tests)

**Completion criteria**: `cuno new` → `cuno test` → `cuno run` works for both C and C++, with both MSVC and Clang.

## M4: Formatting, static analysis, and finishing the MVP

Complete the MVP workflow and ship the first release.

- `cuno fmt` / `cuno lint` (invoking clang-format / clang-tidy, preset, allow / warn / deny)
- Generation of `.clang-format` / `.clang-tidy`
- Polishing output messages and exit codes
- Distribution (binaries on GitHub Releases)

**Completion criteria**: the MVP workflow defined in [overview.md](specs/overview.md) (`cuno new` → `cuno fmt` → `cuno lint` → `cuno test` → `cuno run`) works on Windows 11 and is distributed as v0.1.0.

## M5: GCC and toolchain management

- GCC support (including documenting the steps for adding a compiler to the compiler abstraction)
- `cuno init`
- `cuno toolchain list` / `cuno toolchain default`
- `cuno self update` (updating to the latest published release; designed once v0.1.0 has settled the form of distribution, and built on that form)

**Completion criteria**: the MVP workflow works with GCC. The test environment is whichever is less effort at the time work starts (MinGW on Windows, or Linux). A cuno installed after v0.1.0 can update itself to the latest published release with `cuno self update`.

## M6: Libraries and dependency management (Git / URL)

Enable cuno-format packages to be used as dependencies of each other.

- Library projects (`[lib]`, `cuno new --lib`, static / shared / header-only)
- `[dependencies]` (Git / URL sources), `cuno add` / `remove` / `update` / `tree` / `fetch`
- `Cuno.lock` (automatic retrieval and recording of hashes)
- Version resolution (one version per library)

**Completion criteria**: a cuno-format library on Git can be added with `cuno add --git` and built without looking up its hash.

## M7: Recipe index and custom builds

Make existing libraries (SDL3, FFmpeg, etc.) usable with just `cuno add`.

- Recipe index (a Git repository) and `cuno add sdl3`
- Mechanism for invoking existing build systems (CMake, etc.) behind the scenes according to a recipe
- `cuno vendor`
- features, system libraries (`system = true`), license display and warnings
- Custom rules (`[[build.rule]]`), designed according to [design principle 9](concept.md#9-allow-complex-configuration-and-never-be-silently-wrong) (allow complex configuration, and never be silently wrong)
  - Lua build scripts move to "Future considerations" until a need is shown
    - Reason: they were placed here in the expectation that recipes would need them too, but the SDL3 and Vulkan SDK recipes needed only declarations (`[options]`, `[features]`, `[system]`), and generating files during a build was written as custom rules

**Completion criteria**: a project using SDL3 can be run with `cuno add sdl3` → `cuno run`.

## M8: Multi-platform

- Linux / macOS support (including distribution of cuno itself)
- Add five recipes: GLFW, Box2D, glm, stb and EnTT. For that, make header-only libraries expressible in a recipe

**Completion criteria**: the MVP workflow works on Linux / macOS.

Cross-compilation is taken out of M8, and no milestone is set for it ([Future considerations](#future-considerations)).

- Reason: the environments cuno runs on (hosts) are limited to three, Windows, Linux and macOS, with game development on Windows at the center. Cross-compilation is needed to ship a game to Android or iOS, but it is not needed now.

## M9: IDE integration and build efficiency

Make day-to-day development comfortable.

- IDE integration (`cuno ide vs` / `cuno ide vscode`, `cuno metadata`)
- Faster builds (precompiled headers, unity builds)
  - The build cache (sccache / ccache) is taken out of M9 ([Future considerations](#future-considerations)).
- Custom profiles (`inherits`), `[alias]`
- Workspaces (multiple packages)
- Sharing common settings (a base for `[fmt]`, `[lint]` and `[build]`) across repositories
- Add four recipes: nlohmann/json, spdlog, Dear ImGui and tinygltf. For that, make a library with no build upstream expressible in a recipe that lists its sources for cuno to build
- A public site: cuno's home page (what it is, how to install it) and its documentation, user-facing guides with the specs beside them as reference. In English and Japanese, on GitHub Pages. Done first in M9, after v0.5.0 is released
  - Reason: M8 brought the three operating systems level, so cuno is ready to be used. A place to read how to use it comes before more features

**Completion criteria**: a cuno project can be debugged with the Visual Studio debugger, and multiple packages in a workspace (e.g. engine / game / editor) can be built together. The public site carries the home page and the user-facing pages, the testing guide among them.

## M10: Expanded testing and distribution

- Expanded testing (`cuno bench`, sanitizers, coverage)
- External test frameworks (GTest / Catch2 / doctest)
- `cuno install`
- Lint rules a team sets (style-guide presets, the best practices of each C/C++ edition, forbidding functions and constructs)

**Completion criteria**: existing test suites using GTest can be run with `cuno test`.

## M11: To be decided

Its content is decided later.

OS and embedded development (freestanding) is taken out of M11, and no milestone is set for it ([Future considerations](#future-considerations)).

- Reason: cuno is centered on game development on Windows. Bare-metal targets also need cross-compilation, which has no milestone set either.

## Recipe candidates

Candidate libraries to add to the recipe index after M8, in the order they are to be added. The parentheses say what making that library a recipe needs or should watch for.

The order puts libraries commonly used in C/C++ game development first, then libraries widely used in C/C++, and last those that few people use and that have nothing to do with game development.

- Reason: cuno is centered on game development on Windows ([M8](#m8-multi-platform)).

What the current recipe format lacks (builds other than CMake, definitions handed to the dependent, a dependency on another recipe) is built in the milestone that adds that library. The order is reviewed in each milestone's tracking issue.

Commonly used in game development:

1. SDL_image, SDL_ttf and SDL_mixer (a dependency on another recipe: sdl3)
2. miniaudio (header-only)
3. assimp (many settings)
4. freetype (a dependency on another recipe: zlib; it can be turned off when not used)
5. Jolt Physics (the CMake files are not at the root of the sources)
6. raylib (linking Windows system libraries; whether the current format suffices is not yet checked)
7. tinyobjloader

Widely used in C/C++:

8. fmt
9. zlib
10. libpng (a dependency on another recipe: zlib)
11. yaml-cpp (definitions passed to the dependent's compiles)
12. tinyxml2
13. CLI11 (header-only)
14. Eigen (header-only)
15. curl (many settings; TLS uses the OS's)

What a bundled recipe has to meet is in [dependencies.md](specs/dependencies.md#the-index-and-recipes).

## Future considerations

- A custom formatter (replacing clang-format)
- Automatic compiler installation (`cuno toolchain install`)
- C++20 modules
- A public package service (dependency management stage 3, `cuno package` / `publish`)
- `cuno doc`
- Ninja backend
- A build cache (using sccache / ccache). No milestone is set
  - Reason: when tried, sccache in every mode, and ccache depending on the user's settings, could make cuno use a stale object while reporting success (the dependency record stays stale on a cache hit, a header of the same name appearing earlier on the include path goes unnoticed, and saving a header during a compile corrupts the cache so that even `cuno clean` does not fix it). cuno does not enable a cache by default. When it is designed, a cache is used only when asked for explicitly, cuno decides how the tool behaves, and it is confirmed that nothing goes silently wrong ([design principle 9](concept.md#9-allow-complex-configuration-and-never-be-silently-wrong))
- safec support
- Cross-compilation (`--target` and `[target.<target>]`; builds for Android, iOS, WebAssembly and so on). No milestone is set
  - Reason: building for a target other than the host is needed to ship a game to Android or iOS, but not for the current use (game development on Windows). Which targets to support is decided when the work starts
- OS and embedded development (freestanding): building what runs with no standard library and no OS (an OS kernel, a bootloader, microcontroller firmware) from `Cuno.toml` alone. Assembly sources, freestanding settings, link settings (entry point, linker script, output format), bare-metal targets (which require cross-compilation), running `cuno run` through QEMU or a flashing tool, and guides. No milestone is set
  - Reason: it used to be in M11, but was taken out because cuno is centered on game development on Windows
- Lua build scripts (the escape hatch for what neither `Cuno.toml` nor a custom rule can express), designed once a recipe or a project is shown to need one
  - When they are designed, a script reads and writes through cuno's API, so the incremental build stays correct ([design principle 9](concept.md#9-allow-complex-configuration-and-never-be-silently-wrong))
- Flags per file or per pattern (warnings off for a vendored library's sources only, `-mavx2` for the SIMD sources only, and so on). No milestone is set
  - Reason: many developers build their dependencies' sources inside their own build ([survey](../research/build-tool-complaints.md) (in Japanese)), but the demand is not yet measured
  - When it is designed, it is written as a named, closed table (no expression language), and a pattern that matches no file is an error ([design principle 9](concept.md#9-allow-complex-configuration-and-never-be-silently-wrong))

## About v1.0

From 1.0 onward, backward compatibility of `Cuno.toml` is guaranteed ([distribution.md](specs/distribution.md)).

Whether to release 1.0 **will be considered once production adoption is reported**. Completing milestones alone does not make a 1.0.

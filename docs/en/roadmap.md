# cuno Roadmap

The specification of each feature in [specs/](specs/README.md) is the source of truth; this document describes "in what order, and with what completion criteria". The labels in the "Timeline in the spec" column mean the following.

| Label | Meaning |
|---|---|
| MVP | The first version (M1–M4) |
| Right after MVP | Top priority after the MVP (GCC support, `cuno init`, `cuno toolchain list` / `default`, `cuno self update`) |
| Dependency management stages 1–3 | Stages of dependency management. Stage 1 is Git / URL / path, stage 2 is recipes, stage 3 is a public package service |
| Later | After "Right after MVP". The order is decided when work begins |
| Future | No plans to start. Considered when the need arises |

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
| M10 | Testing enhancements | v0.7.0 | Later |
| M11 | Build speed | v0.8.0 | Later |
| M12 | Safety | v0.9.0 | Later |
| M13 | Game development | v0.10.0 | Later |
| M14 | General C/C++ development | v0.11.0 | Later |
| M15 | Developing programming languages | v0.12.0 | Later |
| M16 | OS and embedded development | v0.13.0 | Later |
| — | Future considerations | — | Future |

- M1–M4 make up the MVP. The MVP is split into four parts.
  - Reason: the MVP is large, so this lets working pieces be built up one at a time.
- From M6 onward, items with strong dependencies come first (e.g. dependency management requires library support).
- Making existing libraries such as SDL3 usable (M7) takes priority over Linux / macOS support (M8).
  - Reason: to establish practical usefulness for game development first.
- After M10, game development comes first and general C/C++ development second ([concept.md](concept.md#priorities)). Build speed (M11), safety (M12) and game development (M13: writing and building the code of games and engines) come before the general features (M14), and developing programming languages (M15) and OS and embedded development (M16) come after that.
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
- Custom rules (`[[build.rule]]`), designed according to [design principle 9](concept.md#9-handle-complex-configuration-and-never-be-silently-wrong) (handle complex configuration, and never be silently wrong)
  - Lua build scripts move to "Future considerations" until a need is shown
    - Reason: they were placed here in the expectation that recipes would need them too, but the SDL3 and Vulkan SDK recipes needed only declarations (`[options]`, `[features]`, `[system]`), and generating files during a build was written as custom rules

**Completion criteria**: a project using SDL3 can be run with `cuno add sdl3` → `cuno run`.

## M8: Multi-platform

- Linux / macOS support (including distribution of cuno itself)
- Add five recipes: GLFW, Box2D, glm, stb and EnTT. For that, make header-only libraries expressible in a recipe

**Completion criteria**: the MVP workflow works on Linux / macOS.

Cross-compilation is taken out of M8 and placed in M14 ([M14](#m14-general-cc-development)).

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

## M10: Testing enhancements

- Expanded testing (`cuno bench`, sanitizers, coverage, a time limit for a single test)
- External test frameworks (GTest / Catch2 / doctest)
- Tests that take every build mode through the same life cycle (a first build, a build with nothing changed, a build with one thing changed, `cuno clean`)
  - Reason: in M9, defects that reported success and were wrong were found by review and experiment, not by tests. The per-feature tests did not go through steps such as `cuno clean` after a first build

Lint rules a team sets and `cuno install` are moved to M14 (the lint rules were moved to M13 on 2027-01-01).

**Completion criteria**: existing test suites using GTest can be run with `cuno test`.

## M11: Build speed

Make cuno's build as fast as Ninja running the same commands. Once it is as fast, the reason for cuno to have its own engine is that it does not report success with stale code. cuno rebuilds on changes that a build looking only at the files it read would miss (such as a header of the same name appearing in a directory searched earlier), and does not rebuild when a file is only saved again with the same contents. The [Build specification](specs/build.md#deciding-what-changed) describes this, including the cases cuno misses.

- Make cuno's engine as fast as Ninja. Fix the causes found by experiment (the up-to-date check queries a step's inputs one at a time, the link record hashes every object it read, the fixed cost before the first step, and a 2-second wait that makes a build right after an edit cause a rebuild)
- Experiments to become faster: a cache that uses cuno's own records, C++20 modules, and faster linking. These three may continue after M11 is closed
- Reason: if cuno's build is clearly slower than Ninja on a large C++ project, there is no point in cuno having its own engine. In that case, using Ninja is the honest choice. On the other hand, at the same speed as Ninja, never reporting success with stale code serves users better than being slightly faster
- On a large project with thousands of steps, a build after editing one source is slower than Ninja by the time spent checking whether each step is up to date (0.75 to 1.1 seconds when compiling Godot's 2,927 steps with MSVC, clang-cl and GCC, measured with 0.8.0-rc.2). Narrowing this gap may continue after M11 is closed

**Completion criteria**: with MSVC, clang and GCC, on generated projects of 1,000 / 5,000 sources and on a real large project (Godot), a clean build is within 5% of Ninja, a build with nothing changed takes under 0.5 seconds at 1,000 sources, and a build after changing one widely included header is within 10% of Ninja.

## M12: Safety

Make C/C++ programs run safely using the checks the toolchain already has (turning warnings into errors, runtime hardening, sanitizers, static analysis and tests). cuno's job is to make those checks easy to configure from `Cuno.toml`, to fail CI when a check fails, and to state clearly how much they can catch. cuno promises nothing beyond what the compiler, the sanitizers and static analysis verify.

- Documentation of what cuno's safety settings can and cannot catch
- Configuring the runtime hardening the toolchain has from `Cuno.toml`
- Extend the existing lint presets (`recommended` and `strict`) to cover checks for safety, and add named rules
- ThreadSanitizer (`sanitize = ["thread"]`, clang and GCC)
- Before that, prepare the ground the features sit on (found in the architecture review of 2026-12-18): gather the sanitizer decisions a compiler imposes, and the functions that refuse them, in one place; derive the key that identifies a recipe's build from what is passed to CMake; compile cuno's test and bench runtime libraries with the strictest settings on each compiler; make the build and the writing of the editor files go through the same single up-front check

**Completion criteria**: decided when the work starts.

## M13: Game development

Add to cuno features that help people who build game engines, and people who make games in code alone without an engine, when they write and build game and engine code ([concept.md](concept.md#priorities)).

On 2026-12-31, coexistence with game engines (the former M13) and making games easy to start (the former M14) were merged into one. Both had few issues, and both serve game development. The later milestones' numbers and versions each moved up by one. On 2027-01-01, the people cuno centers on were decided, and M13 was rebuilt for them. On the same day, it was decided that the command `cuno dist`, which would make a distributable, will not be made ([concept.md](concept.md#what-cuno-does-not-do)), and game templates (`cuno new --template`) were dropped. In their place, lint rules a team sets were moved from M14, and recipes for Lua and sol2 and builds of Godot's GDExtension were added.

### Enforcing rules

- A ban list a team sets (functions and headers to ban, written in `Cuno.toml` together with what to use instead and why)
- Rules for game and engine code (constructors and destructors of global variables, implicit conversion from `float` to `double`, needless copies, and so on)
- Style-guide presets, and recommendations for each C/C++ standard version
- Reason: a team building an engine decides what may be used inside the engine and enforces it. Today's `rules` are a fixed set of nine, and a team cannot write its own

### Libraries

- Recipes for Lua and for sol2, which lets C++ use Lua (a game that embeds Lua is built and linked with `cuno add` alone)
- Recipes for libraries commonly used in games (continuing "[Recipe candidates](#recipe-candidates)" below)

### Making a game

- Swapping game code without restarting (hot reload)
- Shader builds
- A recipe for the Tracy profiler, and a setting that turns profiling on with one line in a profile

### What cuno builds

- Windows resources (icon, version information, manifest), written in `.rc` and built into the executable (MSVC's rc.exe, clang's llvm-rc, GCC's windres)
- Builds for the browser (WebAssembly with Emscripten). Only this target is moved earlier from M14's cross-compilation
- Building Godot GDExtension shared libraries (a recipe for godot-cpp, and placing the library where Godot reads it). Building and packaging the engine stay with Godot

### Example

- A simple puzzle game made with Godot and GDExtension (the puzzle logic written in C++, built and tested with cuno)

**Completion criteria**: rules a team has set can be enforced by `cuno lint` from `Cuno.toml` alone, a game that embeds Lua and a Godot GDExtension can be built with cuno, and a game can be built for and run in the browser.

## M14: General C/C++ development

Features that make cuno usable for C/C++ development outside games.

- Migration from existing CMake projects
- Flags per file or per pattern (warnings off for a vendored library's sources only, `-mavx2` for the SIMD sources only, and so on)
  - Reason: many developers build their dependencies' sources inside their own build ([survey](../research/pains/README.md#調査の数字) (in Japanese)), but the demand is not yet measured
  - When it is designed, it is written as a named, closed table (no expression language), and a pattern that matches no file is an error ([design principle 9](concept.md#9-handle-complex-configuration-and-never-be-silently-wrong))
- `cuno install` (what it installs is decided once the use is clear)
- Automatic compiler installation (`cuno toolchain install`)
- Cross-compilation (`--target` and `[target.<target>]`; Android and so on; WebAssembly is moved to M13).

**Completion criteria**: decided when the work starts.

## M15: Developing programming languages

Make it possible to build interpreters and compilers with cuno. The goal is that an implementation of a language like Rust can be developed with cuno.

- Using LLVM as a library (for code generation. Whether cuno fetches it or an installed one is used is decided when this is designed)
- Building assembly sources (`.s`, `.S`, `.asm`) together with C/C++ sources. Used for a language's runtime library and for M16's kernel
- Tests that pass an input file to the language implementation and compare its output with the expected content
- A guide to using tools that generate lexers and parsers (flex, bison and so on) through custom rules
- Reason: today's cuno can already build the main part of a language implementation, but there is no LLVM recipe, and assembly sources are not built

**Completion criteria**: a small compiler that outputs executables using LLVM can be built with cuno alone and tested with `cuno test`.

## M16: OS and embedded development

From `Cuno.toml` alone, build what runs in an environment with no standard library and no OS (freestanding): an OS kernel, a bootloader, microcontroller firmware. The goal is that an OS like Linux or Barrelfish can be developed with cuno.

- Freestanding settings (not linking the standard library and the C runtime, and so on)
- Link settings (entry point, linker script, output format)
- Bare-metal targets (which require M14's cross-compilation)
- `cuno run` starting what was built on QEMU, or writing it to a microcontroller with a flashing tool
- Testing in an environment without a standard library
- Guides to OS development and embedded development
- Reason: it uses cross-compilation (M14) and assembly sources (M15), so it comes after them

**Completion criteria**: a small kernel written in C and assembly can be built with cuno alone and booted on QEMU with `cuno run`.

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

- Coexistence with Unreal Engine (formatting, static analysis and editor completion over UnrealBuildTool's compile commands, and building ThirdParty libraries with the settings Unreal Engine requires). To be considered once it is clear where C++ remains in Unreal Engine 6
  - Reason: in Unreal Engine 6, gameplay programming is reported to move from C++ to Verse, with C++ remaining in the engine's lower layers (as of 2026-12-31, not confirmed against Epic's own announcement). The C++ cuno meant to help with was that gameplay C++
- A custom formatter (replacing clang-format)
- A public package service (dependency management stage 3, `cuno package` / `publish`)
- `cuno doc`
- Ninja backend. If cuno's engine does not meet M11's completion criteria, this is chosen instead
- A build cache (using sccache / ccache). No milestone is set (a cache that uses cuno's own records is tried in M11)
  - Reason: when tried, sccache in every mode, and ccache depending on the user's settings, could make cuno use a stale object while reporting success (the dependency record stays stale on a cache hit, a header of the same name appearing earlier on the include path goes unnoticed, and saving a header during a compile corrupts the cache so that even `cuno clean` does not fix it). cuno does not enable a cache by default. When it is designed, a cache is used only when asked for explicitly, cuno decides how the tool behaves, and it is confirmed that nothing goes silently wrong ([design principle 9](concept.md#9-handle-complex-configuration-and-never-be-silently-wrong))
- Lua build scripts (the escape hatch for what neither `Cuno.toml` nor a custom rule can express), designed once a recipe or a project is shown to need one
  - When they are designed, a script reads and writes through cuno's API, so the incremental build stays correct ([design principle 9](concept.md#9-handle-complex-configuration-and-never-be-silently-wrong))

## About v1.0

From 1.0 onward, backward compatibility of `Cuno.toml` is guaranteed ([distribution.md](specs/distribution.md)).

Whether to release 1.0 **will be considered once production adoption is reported**. Completing milestones alone does not make a 1.0.

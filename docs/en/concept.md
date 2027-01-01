# cuno concept

This page explains what cuno is built for, what it aims at, and the principles behind its design.

## What cuno is

cuno is a single tool for C/C++ development. It builds, runs, tests, formats, lints and manages dependencies and toolchains, all through one command and one configuration file (`Cuno.toml`).

```text
cuno new mygame
cd mygame
cuno run
```

It runs on Windows x64, Linux x64 and macOS arm64, with MSVC, Clang and GCC. The [roadmap](roadmap.md) shows how far along it is.

## Where the name comes from

**C** plus **Uno** ("one" in Spanish and Italian). The name reflects the goal of a tool that provides everything C/C++ development needs in one place.

## Why build it

Starting a C/C++ project today means choosing each of these separately, configuring each in its own format, and wiring them together.

| Task | What C/C++ uses today |
|---|---|
| Build configuration | CMake (CMakeLists.txt, `.cmake`) |
| Running the build | Ninja / MSBuild / Make |
| Dependencies | vcpkg / Conan / by hand |
| Testing | ctest + GoogleTest / Catch2 / doctest |
| Formatting and static analysis | `.clang-format` / `.clang-tidy` |
| Getting started | The new-project wizard in Visual Studio or CLion |

In the [2024 ISO C++ developer survey](https://isocpp.org/files/papers/CppDevSurvey-2024-summary.pdf), 45.43% of respondents named managing dependencies as a major pain point, 42.86% named build times, and 30.38% named managing CMake projects. In the free-text answers of the [2025 survey](https://isocpp.org/files/papers/CppDevSurvey-2025-summary.pdf), the most common wish was a standard package manager and build system like Rust's Cargo.

A Rust developer goes from `cargo new` to `cargo build`, `cargo test`, `cargo fmt` and `cargo clippy` with one tool. C/C++ has nothing equivalent, and we believe that causes these pains:

1. Configuration is hard to read and scattered across many files
2. Getting started casually is hard without an IDE
3. Testing setups are fragmented
4. You have to memorize per-compiler flags such as `-Werror` and `/WX`
5. Every new library means looking up hashes and writing configuration

cuno brings these roles together in one command and one configuration file to reduce the pains above.

## Vision

### Definition of success

**Once C/C++ developers install cuno, they can create a C/C++ project and keep developing it with cuno's commands alone.**

### Long-term picture

At first, cuno runs existing tools such as clang-format and clang-tidy from inside cuno. Over time it replaces them, one by one, with versions rebuilt for cuno, so that no external tool has to be installed separately.

### Users three years from now

1. **Individual developers** use cuno and enjoy the experience
2. They start using cuno **at work** too
3. Bugs found in real work are filed as **issues**, and fixes arrive as **pull requests**

The target is professional C/C++ development, starting with games. cuno is meant to be adoptable even where Windows and Visual Studio are at the center.

### Priorities

1. **First class: game development.** Features and design are decided first by what they mean for people making games. At the center are people who build game engines, and people who make games in code alone, without an engine.
2. **Second class: general C/C++ development.** Features are added so cuno works for C/C++ beyond games. Support aimed at a particular domain is, as a rule, not provided.
3. **After that: developing programming languages, and OS and embedded development (freestanding).** The goal is that a language like Rust, and an OS like Linux or Barrelfish, can be built with cuno.

Reason: we see new things, such as browser and database engines, increasingly written in Rust. The games industry, on the other hand, shows no sign of leaving C/C++. cuno exists to improve the experience of people who keep writing C/C++, and we believe many of them make games.

Games built on an existing engine (Unreal Engine, Unity, Godot and others) have their building and distribution handled by the engine, so they are not what cuno centers on. When cuno is used inside an engine's project, it does not replace the engine's building and packaging either.

Reason: for people who build game engines, and for people who make games without one, nothing else takes on building C++ and the tools for developing it together, and that is where we believe cuno is most useful.

## Design principles

### 1. Base it on cargo

Cargo is the yardstick for features and feel. From the command set to the idea of the configuration file to the output format, anyone who has used cargo should feel at home. cuno departs from cargo only where cargo's shape does not fit C/C++.

Today, commands such as `cuno new`, `cuno build`, `cuno run`, `cuno test` and `cuno add` share cargo's names and roles ([Commands specification](specs/commands.md)).

### 2. Keep configuration in one place

Configuration should be written in TOML, which is easy to read and write, not in a dedicated language like CMake's.

Today, a project's settings go in `Cuno.toml`. Formatting and static analysis are configured in `Cuno.toml` too, so users never write a `.clang-format` or a `.clang-tidy` ([Development tools specification](specs/dev-tools.md)).

### 3. Work without configuration by default, and allow changes when needed

cuno does not impose a directory layout or coding rules. Whether the defaults can be departed from is the team's choice. cuno helps new and existing projects in different ways.

- **Strong defaults for new projects.** With nothing written, a tidy layout, a formatting style, static analysis and tests are in place from the start, so the project is easy to develop as is. A team that wants no way out of the defaults writes that in `Cuno.toml` (making static analysis findings errors, for example).
- **Existing projects keep their layout.** Writing a `Cuno.toml` is all it takes to move to cuno, without moving directories or sources. cuno does not coexist with CMake, but it does not make you rebuild your layout when you move from CMake either.

Today, a project made by `cuno new` builds, runs and tests without a single extra line of configuration. `Cuno.toml` can match a layout with a separate `include/`, one with headers alongside sources in `src/`, and one split Unreal Engine style into `Public/` / `Private/` ([Project layout specification](specs/project-layout.md)).

### 4. cuno absorbs compiler differences

Users should not have to memorize each compiler's flags. An escape hatch remains for when that is not enough.

Today, writing `warnings-as-errors = true` gives MSVC `/WX` and GCC / Clang `-Werror`. When the abstract settings fall short, raw flags can be written per compiler in `flags` ([Configuration files specification](specs/manifest.md)).

### 5. Treat all major compilers equally

All three families, GCC, Clang and MSVC, are targets, and Windows and MSVC are never an afterthought. A new compiler should take implementing one interface to add.

Today, on Windows, MSVC, clang, clang-cl and GCC (MinGW-w64) are supported; on Linux, GCC and Clang; on macOS, Apple Clang and LLVM's Clang ([Toolchain specification](specs/toolchain.md)).

### 6. Assume modern C/C++

Old habits should not cost newcomers their experience.

Today, C++17 / C11 and later are supported, with C++20 / C17 as the default. `cuno test` runs cuno's tests, and also tests written with GoogleTest, Catch2 and doctest. cuno's tests are written one way for both C and C++ ([Testing specification](specs/testing.md)).

### 7. Self-contained in a single binary

Installing cuno should be all it takes to start.

Today, cuno is one executable, and CMake and Ninja need not be installed separately. When a recipe needs CMake to build, cuno fetches it ([Dependencies specification](specs/dependencies.md)).

### 8. Make realistic decisions that work in practice

Working in the real world comes before the ideal.

In practice, cuno has made decisions such as these:

- The way tests are built was chosen so it does not clash with SDL3's `#define main SDL_main`
- The default C runtime was chosen so mixing in prebuilt dependencies does not cause link errors
- A mechanism independent of output language was chosen so cuno works with the Japanese edition of Visual Studio

### 9. Handle complex configuration, and never be silently wrong

Even the unusual, complex configuration of a large project should be expressible. And whenever the result could differ from what was written, cuno reports an error instead of guessing. Reporting success while doing something different damages users' trust far more than stopping with an error because something cannot be expressed. There should be little to learn, and no new concept is asked for until it is needed.

Today, there are three layers, and anything an upper layer can express is written there ([Build specification](specs/build.md#custom-build-steps-three-layers)):

1. Declarations in `Cuno.toml`
2. Custom rules (`[[build.rule]]`)
3. Lua build scripts (not implemented yet)

At every layer, these are errors:

- A pattern that matches no file
- An output that was declared but not produced
- A value that changes silently, outside the layering rules (a script overriding a declaration, for example)
- An input missed by the rebuild check

A study of complaints about existing build tools found that the most serious ones took this form: reporting success while being wrong. Examples include silently skipping a missing source file, which only surfaces later as a link error ([report on Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021)), and fetching a different tool instead of the one the configuration specifies ([report on NixOS Discourse](https://discourse.nixos.org/t/conan2-on-nixos-is-a-disaster/55231)).

The exception is unknown keys in `Cuno.toml` / `config.toml`. So that an older cuno can read items added by a newer one, they produce a warning naming the file and line, not an error ([Configuration files specification, "Unknown keys"](specs/manifest.md#unknown-keys)).

The order in which settings are read, and which layer wins, is gathered on one page: [Configuration files specification, "Settings layering"](specs/manifest.md#settings-layering).

## What cuno does not do

- **No coexistence with existing CMake projects.** cuno replaces CMake.
- **No promise of safety beyond what the tools verify.** cuno makes the checks that compilers, sanitizers and static analysis tools have easy to use from `Cuno.toml`, and aims to make CI fail when a check fails. How much they can catch is written in [Safety checks](guides/safety.md).
- **Directory layout and coding rules stay defaults.** Whether to enforce them is the team's choice, made in `Cuno.toml` (principle 3).
- **No command that makes a distributable.** cuno is a tool for making games and engines. Gathering what was made into a form to hand out is left to the people who make it, and to the engines.
- **Not a do-anything general build system.** cuno focuses on C/C++ development. Lua build scripts offer an escape hatch for complex work, but the aim is that most projects never need it. The escape hatch, too, is never silently wrong, as principle 9 says.

## How cuno differs from existing tools

cuno's design is built on cargo and on research into C/C++ developers' pains and opinions, not on hands-on comparisons of existing tools. The main differences from tools for C/C++ are below.

| Tool | Characteristics | cuno's view |
|---|---|---|
| CMake + vcpkg / Conan | The de facto standard, with the widest coverage. CMake is used by 83.24% for building ([2024 ISO C++ developer survey](https://isocpp.org/files/papers/CppDevSurvey-2024-summary.pdf)) | Several tools and formats have to be combined. cuno brings them into one |
| xmake | Builds are written in Lua. Includes package management | Configuration centers on Lua scripts. cuno centers on TOML declarations and keeps Lua as an escape hatch |
| build2 | A full toolchain aiming at a cargo-like experience. Its maintainers themselves call it "complex" ([Boost mailing list](https://listarchives.boost.org/Archives/boost/2024/04/256520.php)) | Aimed at large, complex projects, with a lot to learn. cuno puts getting started first |
| cabin (formerly Poac) | A tool strongly influenced by cargo | Both aim at cargo. cuno targets Windows / MSVC as a primary platform from the start and puts professional game development first |

## Future plans

The order and the completion criteria are in the [roadmap](roadmap.md).

| When | What |
|---|---|
| Next | Build speed (builds that are as fast as Ninja and put not reporting success with stale code first) |
| Games first | Lint rules a team sets, recipes for games, hot reload, shaders, builds for the browser, Godot's GDExtension |
| General C/C++ development | Migrating from CMake, cross-compilation (Android and others), installing compilers automatically |
| Language and OS development | Using LLVM, assembly sources, builds for environments with no standard library and no OS (freestanding) |
| Future | A formatter of cuno's own |

## License

cuno is dual-licensed under MIT and Apache-2.0. This was chosen so that cuno, including the test headers that are compiled together with users' code, can be used in commercial game development.

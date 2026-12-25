# cuno 0.6.0

*2026-12-15 · Release*

![cuno 0.6.0](../../../assets/news/thumbnail.svg)

Wouldn't you like to build your engine, your game and your editor together with a single command? And then stop that program in the Visual Studio debugger and take a look inside? With 0.6.0, you can do both!

0.6.0 is a release about making everyday development comfortable. It adds **workspaces** that group several packages together, **integration** with Visual Studio and VS Code, **faster builds** for large projects, and new ways to make settings easier to write.

## Workspaces

As a game grows, you start wanting to split it into packages: an engine, the game itself, an editor. Put a single `Cuno.toml` at the root of the workspace, and you can handle them all together.

```toml
[workspace]
members = ["engine", "game", "editor"]

[workspace.package]          # values members can inherit
version = "0.3.0"
cxx-std = "c++20"

[workspace.dependencies]     # dependencies members can use by name
sdl3 = "3.4"

[workspace.build]            # settings that apply to every member
warnings-as-errors = true
```

Run `cuno build` at the root, and the members are built together.

```sh
cuno build
```

<video src="../../../assets/news/cuno-0-6-0/workspace.webm" autoplay loop muted playsinline></video>

There is one `Cuno.lock` and one `compile_commands.json` for the whole workspace. `cuno fmt` and `cuno lint` cover all the members at once too. Even when you run a command inside a member, it uses the workspace's `Cuno.lock`.

## In Visual Studio and VS Code

`cuno ide vs` writes out a Visual Studio solution.

```sh
cuno ide vs
```

<video src="../../../assets/news/cuno-0-6-0/ide-vs.webm" autoplay loop muted playsinline></video>

The projects in the solution are built by cuno, and you can go straight to the Visual Studio debugger, set breakpoints and stop there. For VS Code, `cuno ide vscode` writes out the task and launch settings.

For editors and other tools, `cuno metadata` prints what is in the project (packages, targets, output directories, compilers) as JSON.

```sh
cuno metadata
```

<video src="../../../assets/news/cuno-0-6-0/metadata.webm" autoplay loop muted playsinline></video>

## Large projects, built fast

When the sources start to pile up, you can use precompiled headers and unity builds.

```toml
[build]
precompiled-header = "src/pch.h"
unity = true
```

For a precompiled header, cuno includes that header at the top of every source, so you do not need to write `#include "pch.h"` in your sources. It is written the same way whether you use MSVC, clang or GCC. A unity build compiles the sources in batches of eight. Both take effect only when you decide to use them.

## Easier settings

- **Your own profiles**: besides `dev` and `release`, you can create profiles of your own.

  ```toml
  [profile.profiling]
  inherits = "release"
  debug-info = true
  ```

- **`[alias]`**: you can give aliases to the commands you use often.

  ```toml
  [alias]
  b = "build"
  rr = "run --release"
  ```

- **`[base]`**: several repositories can share a common base for `[fmt]`, `[lint]` and `[build]`. A base fetched from Git is pinned in `Cuno.lock`.

  ```toml
  [base]
  git = "https://example.com/company/cuno-base.git"
  tag = "v3"
  ```

- **`cuno init`** brings hand-written `.clang-format` and `.clang-tidy` files into `Cuno.toml`.

## Four libraries in the recipe index

**Dear ImGui**, **nlohmann/json**, **spdlog** and **tinygltf** have joined the recipe index. Libraries without CMake can now be handled too, by recipes that build from a list of sources.

For example, to add nlohmann/json and read your game's settings from JSON, it looks like this.

```sh
cuno add nlohmann_json
```

```cpp
#include <cstdio>
#include <nlohmann/json.hpp>

int main() {
    auto settings = nlohmann::json::parse(R"({"width": 1280, "height": 720, "vsync": true})");
    std::printf("%s\n", settings.dump(2).c_str());
}
```

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-6-0/json.webm" autoplay loop muted playsinline></video>

## Other changes

- On Windows, link and archive arguments are passed in a response file. Large programs are no longer turned away because of the command-line length limit.
- Projects under a directory whose path contains `%` now build with clang and clang-cl too.
- Every tool now looks for programs on `PATH` in the same way. Programs that do not run are skipped rather than chosen.
- `[build] cache` is not used. Any value other than `none` is ignored with a warning. The build cache is not part of this release.

## What's next

In the next version, I will make testing richer.

- **`cuno bench`**: you will be able to measure benchmarks written the same way as tests.
- **Sanitizers and coverage**: you will be able to use sanitizers such as AddressSanitizer, and measure coverage.
- **Test time limits**: you will be able to stop tests that never finish.
- **External test frameworks**: you will be able to run GoogleTest, Catch2 and doctest tests with `cuno test`.

The goal is to run the tests you already have written in GoogleTest, as they are, with `cuno test`.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.5.0...v0.6.0) lets you follow every commit and the PRs linked to it.

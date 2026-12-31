# Guides

Want to get something done with cuno? The guides tell you exactly what to write and what to run, one goal per page. New here? Start with "Getting started" in the table below. Coming from CMake or Visual Studio? "Migrating from other tools" is your shortcut.

The guides are the specification ([specs/](../specs/README.md)) read again for a purpose, and they decide nothing new. If a guide and the specification ever disagree, the specification wins.

This page is the table of contents of the user documentation, in reading order; the published site's sidebar follows it too. Each page comes with what it covers and the specifications it rests on. A page that is not written yet carries the issue that will write it.

## Getting started

| Page | Covers | Specifications |
|---|---|---|
| [Getting started](getting-started.md) | What cuno is, installation, and creating, building and running a first program | [concept](../concept.md), [Distribution specification](../specs/distribution.md#installation), [Commands specification](../specs/commands.md#cuno-new-path), [Project layout specification](../specs/project-layout.md) |

## Using cuno

| Page | Covers | Specifications |
|---|---|---|
| [Building and running](build-and-run.md) | `cuno build` / `run` / `check` / `clean`, profiles, incremental builds, output locations, multiple executables | [Commands specification](../specs/commands.md#cuno-build--cuno-check), [Commands specification](../specs/commands.md#cuno-run), [Commands specification](../specs/commands.md#cuno-clean), [Build specification](../specs/build.md#profiles), [Build specification](../specs/build.md#incremental-and-parallel-builds), [Build specification](../specs/build.md#output-directory), [Configuration files specification](../specs/manifest.md#bin), [Project layout specification](../specs/project-layout.md) |
| [The build engine](build-engine.md) | How cuno's build engine differs from Ninja, the cases Ninja misses and cuno notices, the cases cuno misses, and its speed compared with Ninja | [Build specification](../specs/build.md#build-engine), [Build specification](../specs/build.md#deciding-what-changed) |
| [Configuration](configuration.md) | Writing `Cuno.toml`, settings per compiler, OS and profile, layering of `.cuno/config.toml` and user-level settings | [Configuration files specification](../specs/manifest.md#settings-layering), [Configuration files specification](../specs/manifest.md#two-levels-of-settings), [Configuration files specification](../specs/manifest.md#a-projects-settings-and-trust), [Build specification](../specs/build.md#settings-and-flags) |
| [Compilers and toolchains](compilers.md) | For MSVC (cl), Clang (clang / clang-cl) and GCC (MinGW-w64): how to install them, how to specify their location and version, and how they differ from the other compilers | [Toolchain specification](../specs/toolchain.md), [Build specification](../specs/build.md#settings-and-flags), [Configuration files specification](../specs/manifest.md#toolchain) |
| [Testing](testing.md) | Why cuno has its own tests and what they do, writing tests, running them with `cuno test` and its time limit, sanitizers, coverage, JUnit, `cuno bench`, running GoogleTest, Catch2 and doctest | [Testing specification](../specs/testing.md), [Build specification](../specs/build.md#sanitizers), [Dependencies specification](../specs/dependencies.md#building), [Commands specification](../specs/commands.md#cuno-bench-filter), [Commands specification](../specs/commands.md#cuno-test-filter), [Configuration files specification](../specs/manifest.md#test) |
| [Formatting and static analysis](fmt-and-lint.md) | `cuno fmt` and `cuno lint`, the `[fmt]` and `[lint]` settings, presets and allow / warn / deny, named coding rules | [Development tools specification](../specs/dev-tools.md), [Commands specification](../specs/commands.md#cuno-fmt) |
| [Safety checks](safety.md) | What compiler warnings, sanitizers, static analysis, and tests and coverage each catch and miss, and the commands to run on CI | [Build specification](../specs/build.md#sanitizers), [Testing specification](../specs/testing.md#sanitizers), [Development tools specification](../specs/dev-tools.md#lint), [Commands specification](../specs/commands.md#exit-codes) |
| [Dependencies and recipes](dependencies.md) | Writing `[dependencies]`, Git / URL / path dependencies, existing libraries used through recipes, features, system libraries, `Cuno.lock`, `cuno add` / `remove` / `update` / `tree` | [Dependencies specification](../specs/dependencies.md), [Commands specification](../specs/commands.md#cuno-add), [Commands specification](../specs/commands.md#cuno-remove-name), [Commands specification](../specs/commands.md#cuno-update-name), [Commands specification](../specs/commands.md#cuno-tree) |
| [Recipes](recipes.md) | The libraries that have recipes, the versions cuno has verified, licenses, features, and usage examples | [Dependencies specification](../specs/dependencies.md#the-index-and-recipes) |
| [Building a library](libraries.md) | `cuno new --lib`, `[lib]`, static and shared libraries, linking from other packages | [Configuration files specification](../specs/manifest.md#lib), [Commands specification](../specs/commands.md#files-generated-with---lib), [Project layout specification](../specs/project-layout.md#libraries), [Build specification](../specs/build.md#building-a-library), [Dependencies specification](../specs/dependencies.md#linking) |
| [Custom build rules](custom-rules.md) | Writing in `Cuno.toml` the steps that produce other files from sources (code generation, shaders and the like) | [Build specification](../specs/build.md#custom-build-steps-three-layers), [Build specification](../specs/build.md#custom-rules) |
| [Workspaces](workspaces.md) | `[workspace]` to group several packages into one, which packages a command acts on and `-p`, what is shared, inherited settings and dependencies | [Configuration files specification](../specs/manifest.md#workspaces-workspace), [Commands specification](../specs/commands.md#cuno-build--cuno-check) |
| [vendor](vendoring.md) | `cuno vendor` to keep dependencies in the repository, building without a network, `cuno fetch` | [Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository), [Commands specification](../specs/commands.md#cuno-vendor), [Commands specification](../specs/commands.md#cuno-fetch) |

## Moving from other tools

| Page | Covers | Specifications |
|---|---|---|
| [Migrating from other tools](migration.md) | How to do in cuno what you did with CMake, Visual Studio, ctest, clang-format and the like | Each specification |

## Game development

| Page | Covers | Specifications |
|---|---|---|
| [Settings for game development](game-development.md) | The settings games often choose, such as turning off exceptions and RTTI or building the C runtime into the executable, and what stops working once they are chosen | [Build specification](../specs/build.md#settings-and-flags), [Configuration files specification](../specs/manifest.md#build) |

## Reference

- [Commands](../specs/commands.md): every command and option, output, and exit codes.
- [Specification](../specs/README.md): the specification as it stands. The guides rest on it.

## Project

- [cuno concept](../concept.md): what cuno is for.
- [Roadmap](../roadmap.md): the milestones and what each one builds.

## Planned

- Guide to OS, kernel and embedded development: planned (M16, #366). It will be written once cuno supports freestanding builds ([roadmap](../roadmap.md#m16-os-and-embedded-development)).

## How a page is written

Each guide page takes the following form.

1. **Opening sentence**: what reading the page lets you do.
2. **Steps and examples**: what to write and what to run. Include `Cuno.toml` examples, and commands with their output.
3. **Links to the specification**: link every sentence that states behaviour to the specification section that decides it. A page decides no behaviour. Where a page and the specification disagree, the specification is right. This index says so once at its top, so a page does not repeat it at the top of its own.
4. **A "Planned" section**: placed at the end of the page. It lists features not built yet, each with its milestone and a link to its issue (e.g. `Planned (M<n>, #<issue>)`). Do not write about a feature not built yet as if it could be used in the body. When its issue closes, move it into the body and remove it from "Planned".

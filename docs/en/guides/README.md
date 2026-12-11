# Guides

While the specification ([specs/](../specs/README.md)) decides how cuno behaves, the guides read the specification again for a given purpose and explain what to write and how. The guides decide nothing new. Where they disagree, the specification is right.

This page is the table of contents of the user documentation. It lists sections and pages in reading order, and for each page says what it covers and which specifications it rests on. The sidebar of the published site follows the same order. A page that is not written yet carries the issue that will write it.

## Getting started

| Page | Covers | Specifications |
|---|---|---|
| [Getting started](getting-started.md) | What cuno is, installation, and creating, building and running a first program | [concept.md](../concept.md), [distribution.md](../specs/distribution.md#installation), [commands.md](../specs/commands.md#cuno-new-path), [project-layout.md](../specs/project-layout.md) |

## Using cuno

| Page | Covers | Specifications |
|---|---|---|
| [Building and running](build-and-run.md) | `cuno build` / `run` / `check` / `clean`, profiles, incremental builds, output locations, multiple executables | [commands.md](../specs/commands.md#cuno-build--cuno-check), [commands.md](../specs/commands.md#cuno-run), [commands.md](../specs/commands.md#cuno-clean), [build.md](../specs/build.md#profiles), [build.md](../specs/build.md#incremental-and-parallel-builds), [build.md](../specs/build.md#output-directory), [manifest.md](../specs/manifest.md#bin), [project-layout.md](../specs/project-layout.md) |
| [Configuration](configuration.md) | Writing `Cuno.toml`, settings per compiler, OS and profile, layering of `.cuno/config.toml` and user-level settings | [manifest.md](../specs/manifest.md#settings-layering), [manifest.md](../specs/manifest.md#two-levels-of-settings), [manifest.md](../specs/manifest.md#a-projects-settings-and-trust), [build.md](../specs/build.md#settings-and-flags) |
| [Compilers and toolchains](compilers.md) | For MSVC (cl), Clang (clang / clang-cl) and GCC (MinGW-w64): how to install them, how to specify their location and version, and how they differ from the other compilers | [toolchain.md](../specs/toolchain.md), [build.md](../specs/build.md#settings-and-flags), [manifest.md](../specs/manifest.md#toolchain) |
| [Testing](testing.md) | Writing tests, running and filtering them with `cuno test`, the `[test]` settings | [testing.md](../specs/testing.md), [commands.md](../specs/commands.md#cuno-test-filter), [manifest.md](../specs/manifest.md#test) |
| [Formatting and static analysis](fmt-and-lint.md) | `cuno fmt` and `cuno lint`, the `[fmt]` and `[lint]` settings, presets and allow / warn / deny | [dev-tools.md](../specs/dev-tools.md), [commands.md](../specs/commands.md#cuno-fmt) |
| [Dependencies and recipes](dependencies.md) | Writing `[dependencies]`, Git / URL / path dependencies, existing libraries used through recipes, features, system libraries, `Cuno.lock`, `cuno add` / `remove` / `update` / `tree` | [dependencies.md](../specs/dependencies.md), [commands.md](../specs/commands.md#cuno-add), [commands.md](../specs/commands.md#cuno-remove-name), [commands.md](../specs/commands.md#cuno-update-name), [commands.md](../specs/commands.md#cuno-tree) |
| [Building a library](libraries.md) | `cuno new --lib`, `[lib]`, static and shared libraries, linking from other packages | [manifest.md](../specs/manifest.md#lib), [commands.md](../specs/commands.md#files-generated-with---lib), [project-layout.md](../specs/project-layout.md#libraries), [build.md](../specs/build.md#building-a-library), [dependencies.md](../specs/dependencies.md#linking) |
| [Custom build rules](custom-rules.md) | Writing in `Cuno.toml` the steps that produce other files from sources (code generation, shaders and the like) | [build.md](../specs/build.md#custom-build-steps-three-layers), [build.md](../specs/build.md#custom-rules) |
| [Workspaces](workspaces.md) | `[workspace]` to group several packages into one, which packages a command acts on and `-p`, what is shared, inherited settings and dependencies | [manifest.md](../specs/manifest.md#workspaces-workspace), [commands.md](../specs/commands.md#cuno-build--cuno-check) |
| [vendor](vendoring.md) | `cuno vendor` to keep dependencies in the repository, building without a network, `cuno fetch` | [dependencies.md](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository), [commands.md](../specs/commands.md#cuno-vendor), [commands.md](../specs/commands.md#cuno-fetch) |

## Moving from other tools

| Page | Covers | Specifications |
|---|---|---|
| [Migrating from other tools](migration.md) | How to do in cuno what you did with CMake, Visual Studio, ctest, clang-format and the like | Each specification |

## Game development

| Page | Covers | Specifications |
|---|---|---|
| [Settings for game development](game-development.md) | The settings games often choose, such as turning off exceptions and RTTI or building the C runtime into the executable, and what stops working once they are chosen | [build.md](../specs/build.md#settings-and-flags), [manifest.md](../specs/manifest.md#build) |

## Reference

- [Commands](../specs/commands.md): every command and option, output, and exit codes.
- [Specification](../specs/README.md): the specification as it stands. The guides rest on it.

## Project

- [cuno concept](../concept.md): what cuno is for.
- [Roadmap](../roadmap.md): the milestones and what each one builds.

## Planned

- Guide to OS, kernel and embedded development: planned (no date set, #366). It will be written once cuno supports freestanding builds ([roadmap.md](../roadmap.md#future-considerations)).

## How a page is written

Each guide page takes the following form.

1. **Opening sentence**: what reading the page lets you do.
2. **Steps and examples**: what to write and what to run. Include `Cuno.toml` examples, and commands with their output.
3. **Links to the specification**: link every sentence that states behaviour to the specification section that decides it. A page decides no behaviour. Where a page and the specification disagree, the specification is right. This index says so once at its top, so a page does not repeat it at the top of its own.
4. **A "Planned" section**: placed at the end of the page. It lists features not built yet, each with its milestone and a link to its issue (e.g. `Planned (M10, #535)`). Do not write about a feature not built yet as if it could be used in the body. When its issue closes, move it into the body and remove it from "Planned".

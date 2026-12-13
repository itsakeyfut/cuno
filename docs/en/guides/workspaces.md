# Workspaces

This page shows how to group several packages, such as a library and the programs that use it, into one workspace and build them with shared settings, dependencies and output directory.

## Creating a workspace

As an example, take three packages: a game engine (a library), and a game and an editor that use it. The example in the repository is [examples/cpp/workspace](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/workspace).

```text
my-game/
├── Cuno.toml          # holds only [workspace]
├── engine/            # library
│   ├── Cuno.toml
│   ├── include/engine/engine.h
│   └── src/engine.cpp
├── game/              # program that uses engine
│   ├── Cuno.toml
│   └── src/main.cpp
└── editor/            # another program that uses engine
    ├── Cuno.toml
    └── src/main.cpp
```

In the root `Cuno.toml`, write `[workspace]` and list the member directories in `members`. The root cannot have a package ([manifest.md](../specs/manifest.md#root-and-members)).

```toml
# my-game/Cuno.toml
[workspace]
members = ["engine", "game", "editor"]
```

Each member is an ordinary package. A member depends on another member with `path`, as before.

```toml
# my-game/game/Cuno.toml
[package]
name = "game"
version = "0.1.0"

[dependencies]
engine = { path = "../engine" }
```

- A package inside the workspace that is in neither `members` nor `exclude` is an error. This keeps a package you forgot to add from being built without inheriting the workspace's settings. Write packages unrelated to the workspace in `exclude` ([manifest.md](../specs/manifest.md#locating-the-workspace-and-choosing-targets)).

## What a command acts on

Where a command is run decides what it acts on ([manifest.md](../specs/manifest.md#locating-the-workspace-and-choosing-targets)).

| Where it is run | Targets |
|---|---|
| The workspace root | Every member |
| Inside a member | That member |

```sh
cuno build             # at the root: build every member
cuno build -p game     # only game and the engine it uses
cuno run -p editor     # with two or more members that have executables, choose one with -p
cd game && cuno run    # inside a member: that member
```

- When the members built together differ in their optimization or debug-info settings, the `Finished` line shows no brackets (such as `[optimized]`) ([commands.md](../specs/commands.md#cuno-build--cuno-check)).
- Fetching the tools used to build recipes (CMake, Ninja) and the license warnings cover only the members the command acts on and their dependencies. cuno does not go to the network for members it does not build ([manifest.md](../specs/manifest.md#what-is-shared)).
- `-p <name>` (`--package`) can be repeated. It works with the build commands, `cuno lint` and `cuno fmt`. A name that is not a member is an error.
- `cuno lint` and `cuno fmt` analyse or format each chosen member with its own `[lint]` or `[fmt]`, and report the whole run in one line.

## What is shared

Members share the following ([manifest.md](../specs/manifest.md#what-is-shared)).

- **Output directory**: a single `target/` at the workspace root. The same applies when run inside a member. Two members with executables of the same name are an error.
- **`Cuno.lock`**: one at the root. The dependencies of every member are resolved as one graph, so each library settles on one version.
- **`compile_commands.json`**: one at the root. Whichever member is built, it lists the sources of every member. If one that an earlier version wrote inside a member remains, editors read it first, so cuno warns to remove it.
- **`.cuno/config.toml`**: the root's is read.
- **Compiler**: a workspace's members use one compiler. If the compiler selected differs between members, building any member is an error.

When two members built together use the same dependency, that dependency is built only once. A dependency is built with the `runtime`, `exceptions` and `rtti` of the package that uses it, so if those two members differ in these values, it is an error. To make them agree across every member, write them in `[workspace.build]`, described next.

## Inheriting settings

Settings common to several repositories can be inherited from a shared file through `[base]` ([manifest.md](../specs/manifest.md#shared-base-base)).

The following tables written in the root `Cuno.toml` are inherited by every member. The member's table of the same name is layered on top: lists are appended, single values are overridden ([manifest.md](../specs/manifest.md#inherited-settings)).

| Workspace table | Member table |
|---|---|
| `[workspace.build]` | `[build]` |
| `[workspace.build.<compiler>]` | `[build.<compiler>]` |
| `[workspace.toolchain]` | `[toolchain]` |
| `[workspace.fmt]` | `[fmt]` |
| `[workspace.lint]` | `[lint]` |

```toml
# my-game/Cuno.toml
[workspace]
members = ["engine", "game", "editor"]

[workspace.build]
warnings-as-errors = true

[workspace.toolchain]
compiler = "clang"

[workspace.lint]
deny = ["bugprone-*"]
```

- A path written in a workspace table (`include-dirs`, `lib-dirs`) is read relative to the workspace root. The `exclude` patterns of `[workspace.fmt]` and `[workspace.lint]` are also matched against paths from the root (for example `engine/src/gen/**`, or `*/src/third_party/**` for every member).
- Custom rules cannot be written in a workspace table. Write them in the member's `[[build.rule]]`.

### Aligning versions and standards

The version and the C/C++ standard can differ per member, so a member writes which keys it inherits. `[workspace.package]` can hold `version`, `c-std`, `cxx-std` and `license`.

```toml
# my-game/Cuno.toml
[workspace.package]
version = "0.3.0"
cxx-std = "c++20"
```

```toml
# my-game/engine/Cuno.toml
[package]
name = "engine"
version.workspace = true
cxx-std.workspace = true
```

A key not written with `.workspace = true` keeps the member's own value. Inheriting a key the workspace has no value for, or writing it on a key that cannot be inherited such as `name`, is an error.

## Aligning dependencies

Dependencies the members use in common go in `[workspace.dependencies]`, and members use them by name. `path` is read relative to the workspace root ([manifest.md](../specs/manifest.md#workspacedependencies)).

```toml
# my-game/Cuno.toml
[workspace.dependencies]
engine = { path = "engine" }
sdl3 = "3.4"
```

```toml
# my-game/game/Cuno.toml
[dependencies]
engine = { workspace = true }
sdl3 = { workspace = true }
```

- A member can add only `features` (appended after the workspace's) and `allow-build`. When a member writes `allow-build`, its value is used. Adding any other key, or using a name not in the workspace, is an error.
- Two members that use the same dependency share one entry in the root's `Cuno.lock`.

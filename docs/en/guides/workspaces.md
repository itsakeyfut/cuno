# Workspaces

A library plus the programs that use it: that's a workspace. Group several packages into one, and they share settings, dependencies and an output directory, all built together from the root.

## Creating a workspace

Let's take three packages: a game engine (a library), plus a game and an editor that both use it. The example in the repository is [examples/cpp/workspace](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/workspace).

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

In CMake, this is where a root `CMakeLists.txt` lists the subdirectories, and every subdirectory's own `CMakeLists.txt` spells out its targets and links:

```cmake
cmake_minimum_required(VERSION 3.20)
project(my_game CXX)
add_subdirectory(engine)
add_subdirectory(game)
add_subdirectory(editor)
```

In cuno, the root `Cuno.toml` gets a `[workspace]` with the member directories in `members`. That's the whole thing. The root cannot have a package ([Configuration files specification](../specs/manifest.md#root-and-members)).

```toml
# my-game/Cuno.toml
[workspace]
members = ["engine", "game", "editor"]
```

Each member is an ordinary package, and depends on another member with `path`, same as always. No include paths, no link lines.

```toml
# my-game/game/Cuno.toml
[package]
name = "game"
version = "0.1.0"

[dependencies]
engine = { path = "../engine" }
```

- A package inside the workspace that is in neither `members` nor `exclude` is an error. That way, a package you forgot to add never gets built quietly without the workspace's settings. Put packages unrelated to the workspace in `exclude` ([Configuration files specification](../specs/manifest.md#locating-the-workspace-and-choosing-targets)).

## What a command acts on

Where you run a command decides what it acts on. Want just one member? Pick it with `-p` ([Configuration files specification](../specs/manifest.md#locating-the-workspace-and-choosing-targets)).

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

- When the members built together differ in their optimization or debug-info settings, the `Finished` line shows no brackets (such as `[optimized]`) ([Commands specification](../specs/commands.md#cuno-build--cuno-check)).
- Fetching the tools that build recipes (CMake, Ninja) and the license warnings cover only the members the command acts on and their dependencies. cuno never hits the network for a member it isn't building ([Configuration files specification](../specs/manifest.md#what-is-shared)).
- `-p <name>` (`--package`) can be repeated. It works with the build commands, `cuno lint` and `cuno fmt`. A name that isn't a member is an error.
- `cuno lint` and `cuno fmt` analyse or format each chosen member with its own `[lint]` or `[fmt]`, and report the whole run in one line.

## What is shared

Members share all of the following, and you don't have to line any of it up yourself ([Configuration files specification](../specs/manifest.md#what-is-shared)):

- **Output directory**: a single `target/` at the workspace root, even when you run inside a member. Two members with executables of the same name are an error.
- **`Cuno.lock`**: one, at the root. Every member's dependencies are resolved as one graph, so each library settles on one version.
- **`compile_commands.json`**: one, at the root. Whichever member you build, it lists the sources of every member. If an earlier version left one inside a member, editors would read that one first, so cuno warns you to remove it.
- **`.cuno/config.toml`**: the root's is read.
- **Compiler**: a workspace's members use one compiler. If the compiler selected differs between members, building any member is an error.

When two members built together use the same dependency, that dependency is built only once. A dependency is built with the `runtime`, `exceptions` and `rtti` of the package that uses it, so if those two members disagree on these values, it's an error. To make every member agree, put them in `[workspace.build]`, coming up next.

## Inheriting settings

Writing warnings-as-errors per compiler, for every target? Like this?

```cmake
if(MSVC)
  add_compile_options(/WX)
else()
  add_compile_options(-Werror)
endif()
```

In cuno, one line, `warnings-as-errors = true`, in the root's `[workspace.build]`, and every member inherits it. cuno turns it into each compiler's flag (`/WX`, `-Werror`) for you ([Build specification](../specs/build.md#settings-and-flags)).

Settings common to several repositories can be inherited from a shared file through `[base]` ([Configuration files specification](../specs/manifest.md#shared-base-base)).

These tables in the root `Cuno.toml` are inherited by every member. The member's table of the same name is layered on top: lists are appended, single values are overridden ([Configuration files specification](../specs/manifest.md#inherited-settings)).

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

- A path written in a workspace table (`include-dirs`, `lib-dirs`) is read relative to the workspace root. The `exclude` patterns of `[workspace.fmt]` and `[workspace.lint]` are matched against paths from the root too (for example `engine/src/gen/**`, or `*/src/third_party/**` for every member).
- Custom rules can't go in a workspace table. Write them in the member's `[[build.rule]]`.

### Aligning versions and standards

The version and the C/C++ standard can differ per member, so each member says which keys it inherits. `[workspace.package]` can hold `version`, `c-std`, `cxx-std` and `license`.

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

Now a version bump is one edit at the root. A key not written with `.workspace = true` keeps the member's own value. Inheriting a key the workspace has no value for, or putting it on a key that can't be inherited such as `name`, is an error.

## Aligning dependencies

Both the game and the editor use SDL3, and you'd rather not write its version in each? Put the dependencies the members share in `[workspace.dependencies]`, and members use them by name. `path` is read relative to the workspace root ([Configuration files specification](../specs/manifest.md#workspacedependencies)).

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

- A member can add only `features` (appended after the workspace's) and `allow-build`. When a member writes `allow-build`, its value wins. Any other key, or a name not in the workspace, is an error.
- Two members that use the same dependency share one entry in the root's `Cuno.lock`.

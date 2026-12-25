# cuno 0.6.0

*2026-12-15* `Release`

![cuno 0.6.0](../../../assets/news/thumbnail.svg)

Wouldn't you like to build your engine, your game and your editor together with a single command? And then stop that program in the Visual Studio debugger and take a look inside? With 0.6.0, you can do both!

0.6.0 is a release about making everyday development comfortable. It adds **workspaces** that group several packages together, **integration** with Visual Studio and VS Code, **faster builds** for large projects, and new ways to make settings easier to write.

## Workspaces

As a game grows, you start wanting to split it into packages: an engine, the game itself, an editor. Put a `Cuno.toml` with `[workspace]` at the root of the repository, and you can handle them all as one.

```toml
# Cuno.toml at the root of the repository
[workspace]
members = ["engine", "game", "editor"]   # the members' directories
exclude = ["tools/scratch"]             # packages inside that are not members (optional)

[workspace.package]                     # values members can inherit key by key
version = "0.3.0"
cxx-std = "c++20"

[workspace.dependencies]                # dependencies members can use by name
sdl3 = "3.4"

[workspace.build]                       # settings layered onto every member
warnings-as-errors = true

[workspace.lint]
deny = ["bugprone-*"]
```

```toml
# engine/Cuno.toml
[package]
name = "engine"
version.workspace = true
cxx-std.workspace = true

[lib]

[dependencies]
sdl3 = { workspace = true }
```

Run `cuno build` at the root, and the members are built together.

```sh
cuno build
```

<video src="../../../assets/news/cuno-0-6-0/workspace.webm" autoplay loop muted playsinline></video>

### The root and the members

- A `Cuno.toml` with `[workspace]` cannot have `[package]`.
- `members` lists the members' directories as paths relative to the root (patterns such as `*` are not accepted). Each directory needs a `Cuno.toml` with `[package]`.
- When a member uses another member, it depends on it with `path`, as before.
- A package inside the workspace that is in neither `members` nor `exclude` is an error. A package in `exclude` is treated as a standalone package unrelated to the workspace.

### What a command covers, depending on where you run it

| Where you run it | What it covers |
|---|---|
| The workspace root (outside any member) | All the members |
| Inside a member | That member |

The build commands, `lint` and `fmt` gain `-p <name>` (`--package`, which can be given any number of times), so you can pick the members to cover wherever you run them. When more than one of the members `cuno run` covers has an executable, you pick one with `-p`.

### What is shared

- **Output directory**: a single `target/` at the workspace root. Two members with executables of the same name are an error.
- **`Cuno.lock`**: one, at the root. The dependencies of all the members are resolved as one graph, so each library settles on a single version.
- **`compile_commands.json`**: one, at the root, and whichever member you build, it lists the sources of all the members. If a member has an old `compile_commands.json` inside it, cuno warns you to delete it, because editors read that one first.
- **`.cuno/config.toml`**: the one at the root is read. The ones inside members are not.
- **Compiler**: a workspace uses one compiler. If different members end up selecting different compilers, it is an error.
- A dependency shared by two members is built only once, so if those two differ in `runtime`, `exceptions` or `rtti`, it is an error that tells you to align them in `[workspace.build]`.
- Members' custom rules run without `allow-build`, because a member is your own package.
- `cuno run` and tests run with that member's root as the working directory.

### Inherited settings

| Workspace table | Member table it is layered onto |
|---|---|
| `[workspace.build]` | `[build]` |
| `[workspace.build.<compiler>]` | `[build.<compiler>]` |
| `[workspace.toolchain]` | `[toolchain]` |
| `[workspace.fmt]` | `[fmt]` |
| `[workspace.lint]` | `[lint]` |

- The member's table is layered on top: arrays are added together, and single values are overwritten.
- Build settings are layered in this order: the base's `[build]` (see `[base]` below), `[workspace.build]`, `[build]`, `[platform.<OS>.build]`, the base's `[build.<compiler>]`, `[workspace.build.<compiler>]`, `[build.<compiler>]`, `[profile.<name>.build]`.
- Paths written in a workspace table (`include-dirs`, `lib-dirs`, `exclude` and so on) are relative to the workspace root.
- A member inherits a value of `[workspace.package]` only for the keys where it writes `<key>.workspace = true`. The keys that can be written are `version`, `c-std`, `cxx-std` and `license`.
- `[workspace.dependencies]` is written the same way as `[dependencies]`. A member uses an entry with `<name> = { workspace = true }`, and can add only `features` and `allow-build`.
- `[[workspace.build.rule]]` cannot be written. Custom rules go in the member's `[[build.rule]]`.

## In Visual Studio and VS Code

### `cuno ide vs`

```sh
cuno ide vs
```

<video src="../../../assets/news/cuno-0-6-0/ide-vs.webm" autoplay loop muted playsinline></video>

- Writes a Visual Studio solution, `<name>.sln`, directly under the project, and a `.vcxproj` per project in `ide/vs/` under the output directory. In a workspace, all the members go into one solution (named after the root directory).
- Each project is a Makefile project that leaves the build to cuno. There are two configurations, `Debug` (cuno's `dev`) and `Release` (`release`), and a Visual Studio build calls `cuno build` (with `--release` for `Release`).
- There is one project per executable, and F5 starts that profile's executable in the debugger, with the package root as the working directory. You can set breakpoints and stop there.
- For IntelliSense, it writes the same include paths, defines and standard as compiling with MSVC.
- The `.sln` holds the absolute path of cuno on that machine, so it is not something to commit. The `.gitignore` written by `cuno new` and `cuno init` contains `/*.sln`, and cuno warns if `.gitignore` does not.
- The Visual Studio debugger reads only PDBs, so cuno warns when GCC is selected. MSVC, clang-cl and clang (on Windows) work as they are.
- The `.vcxproj.user` that Visual Studio creates (settings such as command-line arguments) is not rewritten.
- Available only on Windows.

### `cuno ide vscode`

```sh
cuno ide vscode
```

- Writes `.vscode/tasks.json` and `.vscode/launch.json`.
- `tasks.json` contains tasks for `cuno build` (the default build task), `cuno test`, and `cuno run` for each executable. Compiler errors show up in VS Code's Problems list.
- `launch.json` contains, for each executable, a configuration that runs `cuno build` and then starts the `dev` executable in the debugger. The debugger is `cppvsdbg` for MSVC, clang-cl and Clang on Windows, and `cppdbg` otherwise (lldb on macOS, gdb elsewhere). Both come from VS Code's C/C++ extension.
- Paths are written relative to `${workspaceFolder}`, so you can commit the files and use them on other machines.

Both commands rewrite only files that carry cuno's marker. A hand-written file is left alone, with a warning.

### `cuno metadata`

For editors and other tools, `cuno metadata` prints what is in the project as JSON on standard output.

```sh
cuno metadata
```

<video src="../../../assets/news/cuno-0-6-0/metadata.webm" autoplay loop muted playsinline></video>

```json
{
  "version": 1,
  "workspace_root": null,
  "target_directory": "C:/work/app/target",
  "compiler": { "name": "msvc", "version": "19.52.37029" },
  "packages": [
    {
      "name": "app",
      "version": "0.1.0",
      "root": "C:/work/app",
      "manifest_path": "C:/work/app/Cuno.toml",
      "source": "root",
      "targets": [
        { "kind": "bin", "name": "app", "src": "C:/work/app/src/main.cpp",
          "outputs": { "dev": "C:/work/app/target/debug/app.exe", "release": "C:/work/app/target/release/app.exe" } }
      ],
      "dependencies": [ { "name": "glm", "version": "1.0.3", "source": "index" } ]
    }
  ]
}
```

| Field | Contents |
|---|---|
| `version` | The format version (currently `1`) |
| `workspace_root` | The workspace root. `null` when not in a workspace |
| `target_directory` | The output directory |
| `compiler` | The compiler a build selects. `null` when none can be selected |
| `packages` | The members and all the dependencies (dependencies of dependencies first) |
| `source` | `root` (the root or a member), or the source, as in `cuno tree` |
| `targets` | `kind` is `bin` (executable), `lib` (library) or `test` (a test in `tests/`). `outputs` gives the output paths for `dev` and `release` |

All paths are absolute, with `/` as the separator. Nothing is built.

## Large projects, built fast

### Precompiled headers: `[build] precompiled-header`

```toml
[build]
precompiled-header = "src/pch.h"   # path from the package root
```

- cuno includes this header at the top of every source in the package (`/FI` for MSVC and clang-cl, `-include` for clang and GCC). You do not need to write `#include "pch.h"` in your sources. This is so that the sources compile with the same meaning on every compiler, with or without the precompiled header.
- How the header is made differs by compiler. MSVC and clang-cl create it with `/Yc` and use it with `/Yu`, clang makes a `.pch`, and GCC makes a `.gch`. cuno takes care of these differences.
- One precompiled header is made in the package's language and used only for sources in that language (it is not included in the `.c` files of a C++ package).
- When the header changes, every source that uses it is rebuilt.
- `compile_commands.json` and `cuno check` only include the header and do not use the precompiled header (because clangd cannot read a compiler's precompiled headers).
- It is also used for test builds. It is not used for dependency packages.
- Writing `precompiled-header = ""` in a later layer turns off the one from an earlier layer (for example, to turn it off only for release in `[profile.release.build]`).

### Unity builds: `[build] unity`

```toml
[build]
unity = true
unity-exclude = ["src/legacy/*.cpp"]   # sources not to batch (optional)
```

- In the builds of `cuno build` and `cuno run`, the package body's sources are sorted by path and compiled in batches of **eight** per file, per language. Batches of eight can be compiled in parallel, and when you change one source, only its batch has to be rebuilt.
- The executable's entry file, the tests in `tests/` and sources generated by custom rules are not batched.
- Test builds for `cuno test` and `cuno check` compile the sources one by one without batching.
- Sources that match `unity-exclude` are compiled on their own, outside any batch. Use it for sources that do not compile when batched, such as ones with `static` functions of the same name. A pattern that matches no source produces a warning.
- **Watch out**: in a batch, `using namespace`, macros and `#pragma` in one source also take effect in the sources after it in the same batch. None of these causes a compile error, and they can change which function or value is used. A unity build is something you use knowing this.

Both take effect only when you decide to use them.

## Easier settings

### Your own profiles

Besides `dev` and `release`, you can create profiles of your own. Use one with `--profile <name>`.

```toml
[profile.profiling]
inherits = "release"   # parent (dev, release or another custom profile)
debug-info = true

[profile.profiling.build]
defines = ["PROFILING"]
```

- A custom profile must have `inherits`. Following the inheritance always ends at `dev` or `release`.
- Values are layered starting from the parent, and what you write overrides it. `[profile.<name>.build]` is also layered on top of the parent's.
- The output directory is `target/<name>/`. A name starts with a letter and is made of letters, digits, `-` and `_`. `debug`, `release`, `recipes`, `ide`, `cross` and Windows reserved names cannot be used.
- Dependencies are built with that profile too.

### `[alias]`: command aliases

```toml
[alias]
b = "build"                                    # split on whitespace
rr = ["run", "--release", "--bin", "my app"]   # use an array for arguments with spaces
```

- They can be written in `.cuno/config.toml` and `~/.cuno/config.toml`. For the same name, the project's wins.
- `cuno rr -- x` runs as `cuno run --release --bin "my app" -- x`. `-q`, `-v` and `--color` can be written before an alias.
- A built-in command name (such as `build`) cannot be an alias. An alias must expand to a built-in command (an alias cannot point to another alias).

### `[base]`: sharing a base across repositories

When many repositories in a company or team should use the same warnings and lint rules, they can share a single base file.

```toml
# Cuno.toml
[base]
git = "https://example.com/company/cuno-base.git"
tag = "v3"                  # exactly one of tag, rev or branch
file = "cuno-base.toml"     # file inside the repository (default: cuno-base.toml)

# or a file on disk
# [base]
# path = "../company/cuno-base.toml"
```

```toml
# cuno-base.toml (the base)
[build]
warnings = "pedantic"
warnings-as-errors = true

[toolchain]
compiler = "clang"

[lint]
deny = ["bugprone-*"]
```

- A base can contain only `[build]`, `[build.<compiler>]`, `[toolchain]`, `[fmt]` and `[lint]`. Keys that hold paths (such as `include-dirs`) and custom rules cannot be written.
- The base is layered as the lowest layer. What the project writes overrides it.
- `[base]` can be written in a standalone package or at the workspace root (not in a member).
- A Git base is fetched just like a dependency, and the commit used is recorded in `Cuno.lock`. `cuno update` picks it again.

### `cuno init` brings in hand-written settings

`cuno init` brings the hand-written `.clang-format` and `.clang-tidy` in the directory into `[fmt]` and `[lint]` of `Cuno.toml`, and replaces those files with the ones cuno writes.

- In `.clang-format`, `BasedOnStyle` becomes `style`, `IndentWidth` and `ColumnLimit` become `indent-width` and `column-limit`, and `UseTab` becomes `use-tabs`. Any other key goes into `[fmt.clang-format]` as it is.
- In `.clang-tidy`, `Checks` becomes `preset`, `allow`, `warn` and `deny`, `WarningsAsErrors` becomes `deny`, and `CheckOptions` becomes `[lint.check-options]`.
- This happens only once; after that, `Cuno.toml` is the source of truth. If there is a key that cannot be brought in (such as `HeaderFilterRegex`), cuno writes nothing and reports an error.

## Four libraries in the recipe index

**Dear ImGui**, **nlohmann/json**, **spdlog** and **tinygltf** have joined the recipe index.

| Library | What it is | Kind |
|---|---|---|
| **Dear ImGui** | A UI you put inside games and tools | Built from a list of sources |
| **nlohmann/json** | Reading and writing JSON | Header-only |
| **spdlog** | Fast logging | Header-only |
| **tinygltf** | Loading glTF models | Built from a list of sources |

For libraries whose upstream has no build system (Dear ImGui, tinygltf), the recipe lists the sources, and cuno builds a static library with your own compiler. Neither CMake nor Ninja is needed. For Dear ImGui, you choose the backends with features, as in `features = ["glfw"]`.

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

- **`[build] cache` is not used.** Any value other than `none` is ignored with a warning. The build cache is not part of this release.
- **`safec`** is no longer accepted as a compiler name. It is treated like any other unknown name.
- On Windows, link and archive arguments are passed in a response file. Large programs are no longer turned away because of the command-line length limit.
- Projects under a directory whose path contains `%` now build with clang and clang-cl too. An output directory containing `%`, which the LLVM linker cannot write to, is refused with a note on how to fix it.
- Every tool now looks for programs on `PATH` in the same way. Programs that do not run are skipped rather than chosen.
- Distributions that contain symbolic links can now be extracted on Windows. Distributions whose names tar would change are refused.
- Strings from outside that cuno displays are escaped according to their kind.

## What to do when you upgrade

When you upgrade from 0.5.0 to 0.6.0, please check these two things.

- **If you set `[build] cache` to something other than `none`, remove it.** It still works if you leave it, but you get a warning.
- **Add `/*.sln` to `.gitignore`** (if you use `cuno ide vs`). `cuno new` and `cuno init` in 0.6.0 write it, but projects created before that do not have it.

## What's next

In the next version, I will make testing richer.

- **`cuno bench`**: you will be able to measure benchmarks written the same way as tests.
- **Sanitizers and coverage**: you will be able to use sanitizers such as AddressSanitizer, and measure coverage.
- **Test time limits**: you will be able to stop tests that never finish.
- **External test frameworks**: you will be able to run GoogleTest, Catch2 and doctest tests with `cuno test`.

The goal is to run the tests you already have written in GoogleTest, as they are, with `cuno test`.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.5.0...v0.6.0) lets you follow every commit and the PRs linked to it.

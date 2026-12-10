# Configuration

This page shows you what to write in `Cuno.toml` and how, and how settings per compiler, OS and profile, and settings per machine, are layered.

## Three configuration files

| File | What it holds | Git |
|---|---|---|
| `Cuno.toml` | The project's settings, shared with the team | Committed |
| `.cuno/config.toml` | This machine's settings for this project (compiler locations, output directory and the like) | Not committed |
| `~/.cuno/config.toml` (user-level) | This machine's settings for every project | — |

- `.cuno/config.toml` and the user-level `config.toml` have the same format. The user-level one is placed in the cuno home directory (`~/.cuno` by default) ([manifest.md](../specs/manifest.md#two-levels-of-settings)).
- `cuno new` writes `.cuno/` into `.gitignore` ([commands.md](../specs/commands.md#generated-files)).
- `Cuno.toml` is searched for from the current directory upward through its parents, so `cuno build` works from a subdirectory of the project too ([manifest.md](../specs/manifest.md#locating-the-project-and-resolving-paths)).

## `Cuno.toml` basics

The `Cuno.toml` that `cuno new` writes holds only the package's name, version and standard. Any other item that is not written takes its default value ([manifest.md](../specs/manifest.md#package)).

```toml
[package]
name = "mygame"
version = "0.1.0"
cxx-std = "c++20"   # for a C package: c-std = "c17"
```

Build settings go in `[build]` ([manifest.md](../specs/manifest.md#build)).

```toml
[build]
warnings = "pedantic"             # default / all (default) / pedantic
warnings-as-errors = true         # stop on warnings in CI
defines = ["GAME_DEBUG", "VERSION=3"]
include-dirs = ["third_party/include"]
links = ["d3d12", "dxgi"]         # system libraries are written by name only
lib-dirs = ["third_party/lib"]
```

- cuno turns every item into the flags of each compiler. The same `Cuno.toml` means the same thing with MSVC, Clang and GCC ([build.md](../specs/build.md#settings-and-flags)).
- `links` takes only library names. A file name or path such as `d3d12.lib` or `libm.so` is an error, and the error shows the name to write ([manifest.md](../specs/manifest.md#build)).
- How to choose `runtime` (building in the C runtime), `exceptions` and `rtti` is covered in [Settings for game development](game-development.md).

## Adding settings per condition

Settings can be added to `[build]` per OS, compiler and profile.

```toml
[platform.windows.build]   # only when building for Windows
defines = ["NOMINMAX"]
links = ["d3d12", "dxgi"]

[platform.linux.build]
links = ["pthread"]

[build.msvc]               # raw flags passed only with MSVC
flags = ["/Zc:preprocessor"]

[profile.dev.build]        # only with the dev profile
defines = ["GAME_DEBUG"]
```

- `[platform.<OS>.build]` and `[profile.<name>.build]` take the same items as `[build]`. `<OS>` is `windows`, `linux` or `macos` ([manifest.md](../specs/manifest.md#platformosbuild)).
- `[build.<compiler>]` takes only `flags`, passed to that compiler as they are. `<compiler>` is `msvc`, `clang`, `clang-cl` or `gcc`, and the `clang` flags are also passed to Apple Clang. This is the escape hatch for when the abstracted settings are not enough ([manifest.md](../specs/manifest.md#buildcompiler)).

The layering order is `[build]`, `[platform.<OS>.build]`, `[build.<compiler>]`, `[profile.<name>.build]`. A setting layered later takes effect as follows, depending on the kind of item ([manifest.md](../specs/manifest.md#settings-layering)).

| Kind | Items | Later setting |
|---|---|---|
| List | `defines`, `include-dirs`, `links`, `lib-dirs`, `link-flags`, `flags` | Appended |
| Single value | `warnings`, `warnings-as-errors`, `runtime`, `exceptions`, `rtti` | Replaces |

## Looking up raw flags

Before writing a raw flag, check whether a cuno setting can express it. `-Werror` and `/WX` are written as `warnings-as-errors = true`, `/W4` and `-Wall` as `warnings`, and the flags that turn off exceptions or RTTI as `exceptions` and `rtti`. A cuno setting becomes a flag with the same meaning on every compiler. Which setting becomes which flag is in the table in [build.md](../specs/build.md#settings-and-flags).

Write only what cuno's settings do not cover, in `flags` of `[build.<compiler>]` and in `link-flags` of `[build]`. The flags you can write are in each compiler's documentation. `link-flags` takes linker flags as they are. With Clang and GCC, cuno passes each one with its own `-Xlinker`, so `-Wl,` is not needed ([build.md](../specs/build.md#linking)).

| Compiler | Compiler flags | Warnings | Linker flags (`link-flags`) |
|---|---|---|---|
| MSVC (`msvc`) | [Compiler options](https://learn.microsoft.com/en-us/cpp/build/reference/compiler-options-listed-by-category) | "Diagnostics" on the same page | [Linker options](https://learn.microsoft.com/en-us/cpp/build/reference/linker-options) |
| clang-cl (`clang-cl`) | [clang-cl options](https://clang.llvm.org/docs/UsersManual.html#clang-cl) (MSVC-style options plus Clang's own) | [Clang diagnostics](https://clang.llvm.org/docs/DiagnosticsReference.html) | MSVC linker options |
| Clang, Apple Clang (`clang`) | [Clang command line](https://clang.llvm.org/docs/ClangCommandLineReference.html) | [Clang diagnostics](https://clang.llvm.org/docs/DiagnosticsReference.html) | MSVC linker options on Windows, [GNU ld options](https://sourceware.org/binutils/docs/ld/Options.html) on Linux, `man ld` on macOS |
| GCC (`gcc`) | [GCC options](https://gcc.gnu.org/onlinedocs/gcc/Option-Summary.html) | [GCC warnings](https://gcc.gnu.org/onlinedocs/gcc/Warning-Options.html) | [GNU ld options](https://sourceware.org/binutils/docs/ld/Options.html) |

## Settings per machine

Settings that differ by person or machine, such as compiler locations and the output directory, do not go in `Cuno.toml`; write them in `.cuno/config.toml` or the user-level `config.toml` ([manifest.md](../specs/manifest.md#items)).

```toml
# .cuno/config.toml
[build]
target-dir = "out"              # output directory (inside the project)
jobs = 8                        # number of parallel jobs

[toolchain]
compiler = "clang"              # compiler used on this machine

[toolchain.paths]               # write only when not found automatically
clang = "C:/LLVM/bin/clang.exe"
clang-format = "C:/LLVM/bin/clang-format.exe"

[term]
color = "always"                # auto / always / never
```

When the same item is set in several places, the one highest in this list is used ([manifest.md](../specs/manifest.md#two-levels-of-settings)).

1. Command arguments (`--compiler`, `--target-dir` and the like)
2. Environment variables (`CUNO_COMPILER`, `CUNO_TARGET_DIR`)
3. `.cuno/config.toml`
4. `Cuno.toml`
5. The user-level `config.toml`
6. Default values

What the project decides in `Cuno.toml` takes precedence over a person's global settings. To change something only for this project on this machine, write it in `.cuno/config.toml`.

- A `target-dir` written in `.cuno/config.toml` or `Cuno.toml` must stay inside the project; one pointing outside is an error. To put the output outside the project (on a faster disk, say), set it in the per-user `config.toml`, `CUNO_TARGET_DIR` or `--target-dir` ([build.md](../specs/build.md#output-directory)).

- The user-level `[toolchain] compiler` can also be written with `cuno toolchain default <compiler>` ([commands.md](../specs/commands.md#cuno-toolchain-default-compiler)).
- An environment variable whose value is empty is treated as not set. Writing `CUNO_TARGET_DIR= cuno build` removes it for that run only.

## Writing paths

A relative path written in a configuration file is resolved from that file's location: the project root for `Cuno.toml` and `.cuno/config.toml`, and the cuno home directory for the user-level `config.toml` ([manifest.md](../specs/manifest.md#locating-the-project-and-resolving-paths)).

On Windows, a path that starts with `/` or `\` without a drive (`/inc`), and a path with no separator after the drive (`C:inc`), are errors. Both point to different places depending on the current drive or current directory at the time.

## When something is mistyped

- A key cuno does not know produces a warning, and cuno continues. This keeps an older cuno from stopping when it reads an item added in a newer cuno ([manifest.md](../specs/manifest.md#unknown-keys)).
- Warnings and errors about configuration files carry the file, line and column (`--> Cuno.toml:12:1`).
- `cuno doctor` does not stop when a configuration file has a mistake, and shows it as a problem ([commands.md](../specs/commands.md#cuno-doctor)).

## Before building someone else's project

A build trusts and runs the `Cuno.toml` and `.cuno/config.toml` placed in the project. Raw flags in `[build.<compiler>]` and tools in `[toolchain.paths]` can even make it run an arbitrary program. Before building someone else's project, check these two ([manifest.md](../specs/manifest.md#a-projects-settings-and-trust)).

Only `cuno fmt` chooses clang-format without using the project's `[toolchain.paths]`. Checking the formatting before reviewing someone else's changes does not run anything from the project's settings.

## Planned

- Custom profiles (`inherits` in `[profile.<name>]`) and command aliases (`[alias]`): Planned (M9, [roadmap.md](../roadmap.md#m9-ide-integration-and-build-efficiency)). For now, a custom profile is an error, and `[alias]` produces a warning and is ignored ([manifest.md](../specs/manifest.md#implemented-in-mvp)).
- Build cache (`[build] cache`), precompiled headers (`[build] precompiled-header`) and unity builds (`[build] unity`): Planned (M9, [roadmap.md](../roadmap.md#m9-ide-integration-and-build-efficiency)). For now, they produce a warning and are ignored.
- Workspaces that share settings and an output directory across several packages: Planned (M9, #516).
- A way to inherit common settings as a base across several repositories: Planned (M9, #497).
- `[platform.android.build]` and `[platform.wasm.build]`, and `[target.<target>]` for cross-compiling: Planned (no date set, #619). `[platform.android.build]` and `[platform.wasm.build]` can already be written, but as cuno cannot yet build for those OSes, they never apply.

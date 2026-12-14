# Configuration

What goes in `Cuno.toml`, how settings per compiler, OS and profile stack up, and how your own machine's settings fit on top.

## Three configuration files

| File | What it holds | Git |
|---|---|---|
| `Cuno.toml` | The project's settings, shared with the team | Committed |
| `.cuno/config.toml` | This machine's settings for this project (compiler locations, output directory and the like) | Not committed |
| `~/.cuno/config.toml` (user-level) | This machine's settings for every project | — |

- `.cuno/config.toml` and the user-level `config.toml` have the same format. The user-level one is placed in the cuno home directory (`~/.cuno` by default) ([Configuration files specification](../specs/manifest.md#two-levels-of-settings)).
- `cuno new` writes `.cuno/` into `.gitignore` ([Commands specification](../specs/commands.md#generated-files)).
- Settings common to several repositories can be inherited from a shared file through `[base]` in `Cuno.toml` ([Configuration files specification](../specs/manifest.md#shared-base-base)).
- `Cuno.toml` is searched for from the current directory upward through its parents, so `cuno build` works from a subdirectory of the project too ([Configuration files specification](../specs/manifest.md#locating-the-project-and-resolving-paths)).

## `Cuno.toml` basics

The `Cuno.toml` that `cuno new` writes holds only the package's name, version and standard. Any other item that is not written takes its default value ([Configuration files specification](../specs/manifest.md#package)).

```toml
[package]
name = "mygame"
version = "0.1.0"
cxx-std = "c++20"   # for a C package: c-std = "c17"
```

More warnings, and warnings as errors. In CMake, that meant spelling the flags out per compiler:

```cmake
if(MSVC)
  target_compile_options(mygame PRIVATE /W4 /WX)
else()
  target_compile_options(mygame PRIVATE -Wall -Wextra -Werror)
endif()
```

In cuno, you write this. cuno passes `/W4 /WX` to MSVC and clang-cl, and `-Wall -Wextra -Werror` to Clang and GCC ([Build specification](../specs/build.md#settings-and-flags)). No more juggling flags per compiler.

```toml
[build]
warnings = "all"
warnings-as-errors = true
```

Build settings like these go in `[build]` ([Configuration files specification](../specs/manifest.md#build)).

```toml
[build]
warnings = "pedantic"             # default / all (default) / pedantic
warnings-as-errors = true         # stop on warnings in CI
defines = ["GAME_DEBUG", "VERSION=3"]
include-dirs = ["third_party/include"]
links = ["d3d12", "dxgi"]         # system libraries are written by name only
lib-dirs = ["third_party/lib"]
```

- cuno turns every item into the flags of each compiler. The same `Cuno.toml` means the same thing with MSVC, Clang and GCC ([Build specification](../specs/build.md#settings-and-flags)).
- `links` takes only library names. A file name or path such as `d3d12.lib` or `libm.so` is an error, and the error shows the name to write ([Configuration files specification](../specs/manifest.md#build)).
- How to choose `runtime` (building in the C runtime), `exceptions` and `rtti` is covered in [Settings for game development](game-development.md).

## Adding settings per condition

Define `NOMINMAX` only on Windows, add a flag only for MSVC, define a macro only in debug builds. In CMake, that's a tangle of `if` blocks and generator expressions:

```cmake
if(WIN32)
  target_compile_definitions(mygame PRIVATE NOMINMAX)
  target_link_libraries(mygame PRIVATE d3d12 dxgi)
elseif(CMAKE_SYSTEM_NAME STREQUAL "Linux")
  target_link_libraries(mygame PRIVATE pthread)
endif()
if(CMAKE_CXX_COMPILER_ID STREQUAL "MSVC")
  target_compile_options(mygame PRIVATE /Zc:preprocessor)
endif()
target_compile_definitions(mygame PRIVATE $<$<CONFIG:Debug>:GAME_DEBUG>)
```

In cuno, each condition is just a table, and its settings are added to `[build]`:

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

- `[platform.<OS>.build]` and `[profile.<name>.build]` take the same items as `[build]`. `<OS>` is `windows`, `linux` or `macos` ([Configuration files specification](../specs/manifest.md#platformosbuild)).
- `[build.<compiler>]` takes only `flags`, passed to that compiler as they are. `<compiler>` is `msvc`, `clang`, `clang-cl` or `gcc`, and the `clang` flags are also passed to Apple Clang. This is the escape hatch for when the abstracted settings are not enough ([Configuration files specification](../specs/manifest.md#buildcompiler)).

The layering order is `[build]`, `[platform.<OS>.build]`, `[build.<compiler>]`, `[profile.<name>.build]`. A setting layered later takes effect as follows, depending on the kind of item ([Configuration files specification](../specs/manifest.md#settings-layering)).

| Kind | Items | Later setting |
|---|---|---|
| List | `defines`, `include-dirs`, `links`, `lib-dirs`, `link-flags`, `flags` | Appended |
| Single value | `warnings`, `warnings-as-errors`, `runtime`, `exceptions`, `rtti`, `precompiled-header`, `unity` | Replaces |

## Looking up raw flags

Tempted to write a raw flag? First check whether a cuno setting already covers it. `-Werror` and `/WX` are written as `warnings-as-errors = true`, `/W4` and `-Wall` as `warnings`, and the flags that turn off exceptions or RTTI as `exceptions` and `rtti`. A cuno setting becomes a flag with the same meaning on every compiler. Which setting becomes which flag is in the table in [Build specification](../specs/build.md#settings-and-flags).

Write only what cuno's settings do not cover, in `flags` of `[build.<compiler>]` and in `link-flags` of `[build]`. The flags you can write are in each compiler's documentation. `link-flags` takes linker flags as they are. With Clang and GCC, cuno passes each one with its own `-Xlinker`, so `-Wl,` is not needed ([Build specification](../specs/build.md#linking)).

| Compiler | Compiler flags | Warnings | Linker flags (`link-flags`) |
|---|---|---|---|
| MSVC (`msvc`) | [Compiler options](https://learn.microsoft.com/en-us/cpp/build/reference/compiler-options-listed-by-category) | "Diagnostics" on the same page | [Linker options](https://learn.microsoft.com/en-us/cpp/build/reference/linker-options) |
| clang-cl (`clang-cl`) | [clang-cl options](https://clang.llvm.org/docs/UsersManual.html#clang-cl) (MSVC-style options plus Clang's own) | [Clang diagnostics](https://clang.llvm.org/docs/DiagnosticsReference.html) | MSVC linker options |
| Clang, Apple Clang (`clang`) | [Clang command line](https://clang.llvm.org/docs/ClangCommandLineReference.html) | [Clang diagnostics](https://clang.llvm.org/docs/DiagnosticsReference.html) | MSVC linker options on Windows, [GNU ld options](https://sourceware.org/binutils/docs/ld/Options.html) on Linux, `man ld` on macOS |
| GCC (`gcc`) | [GCC options](https://gcc.gnu.org/onlinedocs/gcc/Option-Summary.html) | [GCC warnings](https://gcc.gnu.org/onlinedocs/gcc/Warning-Options.html) | [GNU ld options](https://sourceware.org/binutils/docs/ld/Options.html) |

## Settings per machine

You want Clang on your machine. Your LLVM lives somewhere unusual. Settings like these, which differ by person or machine, do not go in `Cuno.toml`; write them in `.cuno/config.toml` or the user-level `config.toml` ([Configuration files specification](../specs/manifest.md#items)).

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

When the same item is set in several places, the one highest in this list is used ([Configuration files specification](../specs/manifest.md#two-levels-of-settings)).

1. Command arguments (`--compiler`, `--target-dir` and the like)
2. Environment variables (`CUNO_COMPILER`, `CUNO_TARGET_DIR`)
3. `.cuno/config.toml`
4. `Cuno.toml`
5. The user-level `config.toml`
6. Default values

What the project decides in `Cuno.toml` takes precedence over a person's global settings. To change something only for this project on this machine, put it in `.cuno/config.toml`. Done.

- A `target-dir` written in `.cuno/config.toml` or `Cuno.toml` must stay inside the project; one pointing outside is an error. To put the output outside the project (on a faster disk, say), set it in the per-user `config.toml`, `CUNO_TARGET_DIR` or `--target-dir` ([Build specification](../specs/build.md#output-directory)).

- Want the same compiler in every project? Run `cuno toolchain default <compiler>` once; it writes the user-level `[toolchain] compiler` for you ([Commands specification](../specs/commands.md#cuno-toolchain-default-compiler)).
- An environment variable whose value is empty is treated as not set. To drop it for a single run, write `CUNO_TARGET_DIR= cuno build`.

## Writing paths

A relative path written in a configuration file is resolved from that file's location: the project root for `Cuno.toml` and `.cuno/config.toml`, and the cuno home directory for the user-level `config.toml` ([Configuration files specification](../specs/manifest.md#locating-the-project-and-resolving-paths)).

On Windows, a path that starts with `/` or `\` without a drive (`/inc`), and a path with no separator after the drive (`C:inc`), are errors. Both point to different places depending on the current drive or current directory at the time.

## When something is mistyped

- A key cuno does not know produces a warning, and cuno continues. This keeps an older cuno from stopping when it reads an item added in a newer cuno ([Configuration files specification](../specs/manifest.md#unknown-keys)).
- Warnings and errors about configuration files carry the file, line and column (`--> Cuno.toml:12:1`).
- `cuno doctor` does not stop when a configuration file has a mistake, and shows it as a problem ([Commands specification](../specs/commands.md#cuno-doctor)).

## Before building someone else's project

A build trusts and runs the `Cuno.toml` and `.cuno/config.toml` placed in the project. Raw flags in `[build.<compiler>]` and tools in `[toolchain.paths]` can even make it run an arbitrary program. Before building someone else's project, check these two ([Configuration files specification](../specs/manifest.md#a-projects-settings-and-trust)).

Only `cuno fmt` chooses clang-format without using the project's `[toolchain.paths]`. Checking the formatting before reviewing someone else's changes does not run anything from the project's settings.

## Planned

- Build cache (`[build] cache`): Not used. Any value other than `none` produces a warning and is ignored. No date set ([roadmap](../roadmap.md#future-considerations)).
- `[platform.android.build]` and `[platform.wasm.build]`, and `[target.<target>]` for cross-compiling: Planned (no date set, #619). `[platform.android.build]` and `[platform.wasm.build]` can already be written, but as cuno cannot yet build for those OSes, they never apply.

# cuno 0.4.0

*2026-12-06 · Release*

![cuno 0.4.0](../../../assets/news/thumbnail.svg)

Wouldn't you like to add a library like SDL3 with a single line, without wrestling with CMake? With 0.4.0, you can!

This release is a big milestone for cuno. With 0.3.0 you could depend on packages in cuno's format, but almost none of the C/C++ libraries out there know anything about cuno. In 0.4.0 I made **those existing libraries usable with a single line: `cuno add`**.

```sh
cuno add sdl3
```

<video src="../../../assets/news/cuno-0-4-0/add-sdl3.webm" autoplay loop muted playsinline></video>

That's it. Fetching the SDL source, building it with CMake, setting up the include path and the library, putting the DLL next to the executable: cuno does all of it.

## From `cuno add sdl3` to `cuno run`

Once you have added SDL3, you just write your code as usual.

```cpp
#include <SDL3/SDL.h>
#include <cstdio>

int main(int, char**) {
    const int v = SDL_GetVersion();
    std::printf("Hello from SDL %d.%d.%d\n", SDL_VERSIONNUM_MAJOR(v), SDL_VERSIONNUM_MINOR(v), SDL_VERSIONNUM_MICRO(v));
}
```

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-4-0/run-sdl3.webm" autoplay loop muted playsinline></video>

On the first `cuno run`, cuno fetches CMake and Ninja and builds SDL3 from the upstream release. You do not need to install CMake yourself. The built SDL3 is kept in the cuno home, and is reused by your other projects and even after `cuno clean`. From the second run on, only your own code is compiled.

The goal I set in the "What's next" section of 0.3.0 was "to get a project that uses SDL3 running with nothing more than `cuno add sdl3` and `cuno run`". It has come true here.

## Recipe index

`cuno add sdl3` works because cuno ships with a **recipe index**. A recipe says where to fetch a library from and how to build it. 0.4.0 ships two recipes: **SDL3** and the **Vulkan SDK**.

```toml
name = "sdl3"
kind = "shared"
build-system = "cmake"
license = "Zlib"
links = ["SDL3"]

[[version]]
version = "3.4.22"
url = "https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-3.4.22.tar.gz"
sha256 = "60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427"
```

- The index is built into the cuno executable and is never fetched from the network. New libraries and new versions arrive with cuno updates.
- The source is the upstream distribution, used as it is. The fetched source is checked against the recipe's SHA-256 before it is built. If it differs, nothing is built and it is an error.

### Only a name and a version in `Cuno.toml`

A recipe library is written with only its name and a version requirement. There is no need to write the URL to fetch from or how to build it.

```toml
[dependencies]
sdl3 = "3.4"                                    # at least 3.4 and below 4.0
sdl3 = { version = "3.4", features = ["vulkan"] }  # when choosing features (below)
```

- cuno picks the newest version that meets every requirement placed on that library across the dependency graph.
- The chosen version and the SHA-256 of the source are recorded in `Cuno.lock`.
- `cuno add <name>` writes the recipe's newest version into `[dependencies]`.

### How recipes are built

| | |
|---|---|
| Build system | CMake and Ninja. cuno decides their versions and fetches the official distributions the first time they are needed (`Fetching CMake 4.5.1`, `Fetching Ninja 1.13.2`). The CMake installed on your machine is not used |
| Compiler and runtime | Built with the same compiler (kind and version) and the same `runtime` as the package |
| Configuration | Always optimized and with debug info, regardless of the profile (CMake's `RelWithDebInfo`) |
| Location | Kept in `builds/` in the cuno home, and copied to `recipes/<name>/` in the project's output directory for use |
| Reuse | If the source, version, compiler, runtime, features, and CMake and Ninja versions are all the same, the build is reused without rebuilding |

- Your environment variables that could change what is built (`CC`, `CXX`, `CFLAGS`, anything starting with `CMAKE_`, `<package>_ROOT` and so on) are not passed to CMake. This keeps machine settings from producing a different library from the same `Cuno.toml`.
- Headers of recipe libraries are treated as system headers. A warning inside a library will not stop your build with `warnings-as-errors`.
- DLLs are placed next to the executable.
- If any CMake stage fails, its output is shown and the build fails.

### Trying a local recipe

If you want to write recipes yourself, you can point cuno at a local directory as an index in your user `~/.cuno/config.toml`.

```toml
[index]
path = "D:/recipes"
```

The index files are `<first two characters of the name>/<name>.toml` (`sd/sdl3.toml`). `[index]` can be written only in your user settings. If it were placed in a project, the recipes used would differ for each person who builds it.

## Choosing features: `features`

If a recipe provides features, you can choose them with `features`.

```toml
[dependencies]
sdl3 = { version = "3.4", features = ["vulkan"] }
```

- A recipe states the CMake settings each feature adds.
- When several packages ask for different features of the same library, all of them are enabled and the library is built once.
- No feature is enabled by default. Asking for a feature the recipe does not have is an error that lists the recipe's features.
- `features` can be written only for recipe libraries. It cannot be written for `path`, `git` or `url` dependencies.
- The two recipes in 0.4.0 do not have any features yet.

## Using installed libraries: `system = true`

Some things, like the Vulkan SDK, are usually installed with an installer. For libraries like that, `system = true` lets you use the copy that is already installed.

```toml
[dependencies]
vulkan = { version = "1.4", system = true }
```

- cuno finds the install location from the environment variable named in the recipe (`VULKAN_SDK` for Vulkan) and uses its headers and libraries.
- The version is read from the name of the install directory (`1.4.341` for `C:\VulkanSDK\1.4.341.1`) and checked against the `version` requirement.
- That the installed library is used, and the version found, are recorded in `Cuno.lock`. If you install a different version, the build is redone.
- `cuno tree` shows it as `vulkan v1.4.341 (system)`.
- A recipe that cannot be built from source (the Vulkan SDK) can be used only with `system = true`. `cuno add vulkan` writes `system = true` with the installed version.
- If the environment variable is missing or the version does not meet the requirement, it is an error that tells you how to install it.

## Licenses in plain sight

If you use a library, you want to know its license too. `cuno tree` lists the license of each dependency.

```sh
cuno tree
```

<video src="../../../assets/news/cuno-0-4-0/tree.webm" autoplay loop muted playsinline></video>

A license is written as an SPDX expression: in `[package] license` for a cuno-format package, and in `license` for a recipe. On every build, cuno warns in the following cases (the build does not stop).

- When an **LGPL** library is linked statically: when you distribute, you must do so in a form that lets users replace the library.
- When a **GPL** or **AGPL** library is linked: the obligations extend to the whole program.
- When a license cannot be read as an SPDX expression.

Licenses that let you choose a non-GPL license with `OR`, and licenses with an exception attached with `WITH` (such as the GCC runtime exception), are not warned about.

## `cuno vendor`: keeping dependencies in the repository

```sh
cuno vendor
```

- Copies the source of fetched dependencies into the project's `vendor/<name>-<version>/`, and writes `[vendor] dir = "vendor"` to `.cuno/config.toml`.
- Builds after that use the source in `vendor/` without fetching dependencies. Whether it is because of your company's network or for a project meant to last a long time, you can keep all of your dependencies at hand.
- What is copied is Git and URL dependencies, and the source of recipe libraries. `path` dependencies, installed libraries, and CMake and Ninja are not copied.
- If you commit `vendor/`, `.cuno/config.toml` and `Cuno.lock`, other machines can build without fetching dependencies too. The `.gitignore` from `cuno new` ignores `.cuno/`, so cuno warns about this and suggests `git add -f .cuno/config.toml`.
- You may edit the source inside `vendor/`. The build uses the edited source.

## Custom rules: `[[build.rule]]`

When you make a game, steps that make something from a source, such as compiling shaders, always come up sooner or later. You can now write those steps in `Cuno.toml` with `[[build.rule]]`.

```toml
[[build.rule]]
inputs  = ["shaders/*.frag"]
command = ["glslc", "{in}", "-o", "{out}"]
outputs = ["shaders/{stem}.spv"]
```

<video src="../../../assets/news/cuno-0-4-0/rule.webm" autoplay loop muted playsinline></video>

| Key | What to write |
|---|---|
| `inputs` | An array of globs for the files to convert (paths relative to the project root) |
| `command` | An array for the command to run. It does not go through a shell, and each element is one argument. The first element is the program |
| `outputs` | An array of files made for each input (paths relative to the rule's output directory) |

In `command` and `outputs` you can write placeholders that are replaced for each input.

| Placeholder | Value | Where it can be used |
|---|---|---|
| `{in}` | The input's path | `command` |
| `{stem}` | The input's file name without its last extension (`a.vert` for `a.vert.glsl`) | `command`, `outputs` |
| `{dir}` | The input's directory (`shaders/ui` for `shaders/ui/a.glsl`) | `command`, `outputs` |
| `{out}` | The output's path (only when `outputs` has one entry) | `command` |
| `{gendir}` | The rule's output directory | `command` |
| `{depfile}` | The path of the dependency file | `command` |

- A rule runs once per input, in the project root, in the same environment as the build.
- The output directory is `target/<profile>/gen/<package name>/`.
- **What happens to the files made**: C/C++ sources (`.c`, `.cpp`, `.cc`, `.cxx`) are compiled together with the package. The output directory is on the include path, so you can `#include` the headers made. Anything else (such as `.spv`) is only made.
- **When it runs**: a rule runs again only when its input has changed. If the command writes the files it read to `{depfile}` in Makefile form, those are tracked as inputs too.
- `build`, `run`, `test`, `check` and `lint` run the out-of-date rules before doing their own work.
- Rules in `[platform.<OS>.build]` and `[profile.<name>.build]` are added to the rules in `[build]`.
- **Rules of dependencies**: so that unknown programs do not run on their own, the rules of a dependency package run only when you write `allow-build = true` for that dependency in your own `[dependencies]`. If a dependency that is not allowed has rules, nothing runs and it is an error.

  ```toml
  [dependencies]
  shaders = { path = "../shaders", allow-build = true }
  ```

- If an input pattern matches no file, two rules make the same file, or the command's program cannot be found, nothing runs and it is an error. A rule that succeeds but does not make the outputs it declared is also a failure.

## Language standards move to `c-std` and `cxx-std`

I dropped `lang` and `edition` from `Cuno.toml`; you now write a standard for each language.

```toml
[package]
name = "game"
version = "0.1.0"
cxx-std = "c++20"
```

| Key | Default | Accepted values |
|---|---|---|
| `cxx-std` | `"c++20"` | `"c++17"`, `"c++20"`, `"c++23"` |
| `c-std` | `"c17"` | `"c11"`, `"c17"`, `"c23"` |

- Each is the standard used to compile that language's sources. `.c` files in a C++ package are compiled with `c-std`, and `.cpp` files in a C package with `cxx-std`. Sources of a language that is not written use that language's default standard.
- **The package's language** is C if only `c-std` is written, and C++ otherwise (only `cxx-std`, both, or neither). The package's language decides the default entry point (`src/main.c` or `src/main.cpp`) and which language `.h` files are treated as.
- Writing a value of the other language (`c-std = "c++20"`) is an error that points you to the correct key.
- Each standard becomes these flags on each compiler.

  | Standard | MSVC | clang-cl | clang | GCC |
  |---|---|---|---|---|
  | `cxx-std` `c++17` / `c++20` | `/std:c++17` / `/std:c++20` | `/std:c++17` / `/std:c++20` | `-std=c++17` / `-std=c++20` | `-std=c++17` / `-std=c++20` |
  | `cxx-std` `c++23` | `/std:c++23` (cl 19.52 or later) | `/clang:-std=c++23` | `-std=c++23` | `-std=c++23` (GCC 11 or later) |
  | `c-std` `c11` / `c17` | `/std:c11` / `/std:c17` | `/std:c11` / `/std:c17` | `-std=c11` / `-std=c17` | `-std=c11` / `-std=c17` |
  | `c-std` `c23` | `/std:clatest` (cl 19.37 or later) | `/clang:-std=c2x` | `-std=c2x` | `-std=c2x` |

The options of `cuno new` changed too.

| Option | Meaning | Default |
|---|---|---|
| `--std <standard>` | The standard. It also decides the language (C for `c11`, `c17`, `c23`) | `c++20` |
| `--compiler <name>` | The compiler written to `[toolchain] compiler` in `Cuno.toml` | Not written |

`--lang` and `--edition` are gone.

## Other changes

- **`[lint.check-options]`**: lets you pass options to clang-tidy checks. The options of each check are on that check's page in [Clang-Tidy Checks](https://clang.llvm.org/extra/clang-tidy/checks/list.html).

  ```toml
  [lint.check-options.readability-identifier-naming]
  ClassCase = "CamelCase"
  ```

- **`Compiling` lines for dependencies**: when a dependency package is compiled, a `Compiling` line with its name is shown too.
- **Names for crashes**: when a program ends with a Windows crash exit code, `cuno run` and `cuno test` also show what it means (`ended with exit code 0xC0000005, access violation`).

  | Exit code | Name | Common cause |
  |---|---|---|
  | `0xC0000005` | `access violation` | Access to null or freed memory |
  | `0xC00000FD` | `stack overflow` | Recursion that is too deep, a large local array |
  | `0xC0000094` | `integer division by zero` | Integer division by 0 |
  | `0xC0000095` | `integer overflow` | `INT_MIN / -1` |
  | `0xC000001D` | `illegal instruction` | An instruction the CPU does not have |
  | `0xC0000096` | `privileged instruction` | An instruction not allowed in user mode |
  | `0xC0000374` | `heap corruption` | A double free, a write out of bounds |
  | `0xC0000409` | `fail fast` | `abort()` in a Release build, `__fastfail` |
  | `0x80000003` | `breakpoint` | `__debugbreak()` without a debugger |
  | `0xC0000135` | `DLL not found` | A required DLL cannot be found |
  | `0xC0000139` | `entry point not found` | A function the program needs is missing from a DLL |

- **Colours and names in tests**: test results (`ok`, `FAILED`) are coloured. Tests written in C and with the macro style now take their name as a string (`cuno_test("add works")`). Names can contain spaces and Japanese text.
- **Test files that register nothing**: a file in `tests/` that registers no test is a failure.
- **For safety**:
  - Invisible characters and characters that change text direction in cuno's messages are shown escaped. Each message is kept on one line, so a value cannot pose as another message.
  - Dependency URLs that contain credentials are rejected, and `cuno add` does not display them.
  - clang's `CCC_OVERRIDE_OPTIONS` is not passed to the compiler.
- **Checking the standards of dependencies**: whether the compiler takes a dependency's standard, and whether it takes the standard library a C++ compilation uses, is now checked with that compilation's own settings. `cuno check` requires nothing of dependencies it does not build.

## What to do when you upgrade

When you upgrade from 0.3.0 to 0.4.0, **rewrite `lang` and `edition` in `Cuno.toml` as `c-std` or `cxx-std`.** 0.4.0 does not read `lang` and `edition`.

For a C++ package, rewrite it as follows.

```toml
# 0.3.0
[package]
name = "game"
version = "0.1.0"
lang = "c++"
edition = "c++20"

# 0.4.0
[package]
name = "game"
version = "0.1.0"
cxx-std = "c++20"
```

For a C package, turn `lang = "c"` and `edition = "c17"` into the single line `c-std = "c17"`. If a C++ package has C files and you want to set their standard, write both `cxx-std` and `c-std`.

If you have scripts that use `cuno new`, rewrite `--lang` and `--edition` as `--std` (`--lang c --edition c17` becomes `--std c17`).

## What's next

In the next version, cuno finally steps outside Windows.

- **Linux and macOS support**: the same workflow will run on Linux and macOS too, including the distribution of cuno itself.
- **Cross-compilation**: with `--target`, you will be able to build for Android and WebAssembly from Windows.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.3.0...v0.4.0) lets you follow every commit and the PRs linked to it.

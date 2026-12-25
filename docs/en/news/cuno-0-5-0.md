# cuno 0.5.0

*2026-12-09* `Release`

![cuno 0.5.0](../../../assets/news/thumbnail.svg)

At last, cuno steps outside Windows! From 0.5.0, cuno runs on **Linux** and **macOS** exactly the way it does on Windows.

Building, running, testing, formatting, static analysis. Dependency libraries and recipes too. Everything you could do on Windows up to 0.4.0, you can now do on Linux and macOS. On Linux cuno uses GCC and Clang; on macOS, Apple Clang and LLVM's Clang.

## On Linux

On Linux, what you do stays the same.

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-5-0/run.webm" autoplay loop muted playsinline></video>

cuno finds GCC and Clang on Linux and picks the one to use by default. Just as on Windows, you can check what it found with `cuno toolchain list`.

```sh
cuno toolchain list
```

<video src="../../../assets/news/cuno-0-5-0/toolchain-list.webm" autoplay loop muted playsinline></video>

### Where it runs

| | |
|---|---|
| OS | Linux x86_64 (glibc) |
| Compilers | GCC (the default when cuno picks one) and Clang |
| cuno itself | A single statically linked binary. It runs as is on any distribution |

- Compilers are looked up on `PATH` by the names `gcc` and `clang` for C, and `g++` and `clang++` for C++. Versioned names such as `gcc-13` and `clang-18` are not looked up; to use one, write it in `[toolchain.paths]`.
- What is built is the compiler's default (the host's `x86_64-linux-gnu`). A GCC or Clang whose default target is a different system is dropped from the candidates, with the reason. This keeps you from building for another system without noticing.
- When no GCC is found, cuno tells you to install it with your distribution's package manager. If a usable Clang is available, it also points out that you can use that instead.
- `msvc` and `clang-cl` cannot be selected on Linux (selecting one is an error). `cuno new --compiler msvc` and `cuno toolchain default msvc`, which only write the name, are accepted.

### Building on Linux

`Cuno.toml` stays as it is and builds with the same meaning on Linux. What changes on Linux is the following.

| | Linux |
|---|---|
| Executable | No extension (`target/debug/hello`) |
| Object | `.o` |
| `static` library | `lib<name>.a` (`ar` for GCC, `llvm-ar` from the same directory for Clang) |
| `shared` library | `lib<name>.so`. There is no import library |
| Sources of a `shared` package | Compiled with `-fPIC -fvisibility=hidden` |
| Sources of a `static` package | Compiled with `-fPIC` |
| `<NAME>_API` | For `shared`, `__attribute__((visibility("default")))` on both the exporting and the using side |
| Linker | The driver's default (the system `ld`). lld is not used |
| `subsystem` | Has no meaning on Linux, so it does nothing |

- `shared` libraries are linked with `-Wl,-rpath,$ORIGIN` (RUNPATH), so a `.so` placed next to the executable is found as is.
- `runtime = "static"` adds `-static-libgcc` (and `-static-libstdc++` for C++) with both GCC and Clang, pulling in the GCC runtime and the C++ standard library. glibc stays shared. `dynamic` adds nothing.
- `lto = true` with Clang on Linux links with `-flto -O<n>`.
- System libraries such as `links = ["m"]` are passed as `-lm`.

## On macOS

On macOS (Apple Silicon, arm64), you can use Xcode's **Apple Clang** (`apple-clang`) and **LLVM's Clang** (`clang`). The default when cuno picks one is `apple-clang`.

- Apple Clang is treated as a compiler separate from LLVM's Clang, because its version numbers are Apple's, aligned with Xcode (Apple clang 16 corresponds roughly to LLVM 17). In `[toolchain.version]`, `clang = ">=17"` is read as an LLVM number and `apple-clang = ">=16"` as an Apple number.
- Both are looked up as `clang` and `clang++` on `PATH`, and the one whose `--version` starts with `Apple clang version` is `apple-clang`. Ones in other locations are written in `[toolchain.paths] apple-clang` and `clang`.
- The SDK is found with `xcrun --show-sdk-path`. When it is not found, cuno tells you to install the Command Line Tools with `xcode-select --install`.
- cuno does not set a minimum macOS version to run on. If you set `MACOSX_DEPLOYMENT_TARGET`, it is followed.
- On macOS, as on Windows, file names are compared without regard to case.
- `msvc`, `clang-cl` and `gcc` cannot be selected on macOS.

What changes on macOS is the following.

| | macOS |
|---|---|
| `static` library | `lib<name>.a` (`ar` for Apple Clang, `llvm-ar` for LLVM's Clang) |
| `shared` library | `lib<name>.dylib` (with `@rpath`) |
| `<NAME>_API` | Same as on Linux |
| Linker | Apple's `ld` |
| `runtime = "static"` | **Not available.** Both the C runtime and the C++ standard library are shared libraries of the OS. It is an error that tells you to make it `"dynamic"` in `[platform.macos.build]` |

To keep `"static"` on other operating systems and change it only on macOS, write this.

```toml
[build]
runtime = "static"

[platform.macos.build]
runtime = "dynamic"
```

## Install with one line

On Linux and macOS, you can install cuno with one line in your shell.

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

Just as on Windows, the download is checked against the release's SHA-256 before it is put in place.

- **Where it goes**: cuno is installed in `~/.cuno/bin` (`%USERPROFILE%\.cuno\bin` on Windows).
- **`PATH`**: the installer creates a small script, `~/.cuno/env`, and adds one line that reads it (`. "$HOME/.cuno/env"`) to whichever of `~/.profile`, `~/.bashrc` and `~/.zshenv` exist. Open a new terminal and `cuno` is ready to use. If you use another shell, add the same line to that shell's startup file.
- **Installing somewhere else**: set `CUNO_HOME` before installing, and cuno goes there. Write it as an absolute path, and keep it set after installing.
- **Updating and removing**: updating is just `cuno self update`, and removing is just `cuno self uninstall`. A cuno installed with Cargo is updated by building it again with `cargo install --locked cuno`.

On macOS, only Apple Silicon (arm64) is supported. The README lists the install commands for Windows, Linux and macOS, and the new `INSTALL.md` describes in detail what each installer does.

## Five libraries in the recipe index

Five libraries that come up all the time in game development have joined the recipe index.

| Library | What it is | Kind |
|---|---|---|
| **GLFW** | Windows and input | Built with CMake |
| **Box2D** | A 2D physics engine | Built with CMake |
| **glm** | Mathematics for graphics | Header-only |
| **stb** | A collection of single-file libraries, for loading images and more | Header-only |
| **EnTT** | An entity component system | Header-only |

Box2D, for example, looks like this.

```sh
cuno add box2d
```

<video src="../../../assets/news/cuno-0-5-0/add-box2d.webm" autoplay loop muted playsinline></video>

```cpp
#include <box2d/box2d.h>
#include <cstdio>

int main() {
    b2WorldDef def = b2DefaultWorldDef();
    def.gravity = {0.0f, -10.0f};
    b2WorldId world = b2CreateWorld(&def);

    b2BodyDef bodyDef = b2DefaultBodyDef();
    bodyDef.type = b2_dynamicBody;
    bodyDef.position = {0.0f, 10.0f};
    b2BodyId body = b2CreateBody(world, &bodyDef);
    b2Polygon box = b2MakeBox(0.5f, 0.5f);
    b2ShapeDef shapeDef = b2DefaultShapeDef();
    b2CreatePolygonShape(body, &shapeDef, &box);

    for (int i = 0; i < 60; ++i) b2World_Step(world, 1.0f / 60.0f, 4);
    std::printf("After one second the box is at y = %.2f\n", b2Body_GetPosition(body).y);
    b2DestroyWorld(world);
}
```

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-5-0/run-box2d.webm" autoplay loop muted playsinline></video>

This drops a box from a height of 10 and prints its position one second later. The recording above was made on Linux, but the same code runs as is on Windows and macOS too.

### Header-only libraries

Header-only libraries such as glm, stb and EnTT can now be handled by recipes too. Nothing is built: the directory of extracted headers is added to the include path as system headers. System libraries needed on each OS (such as `m`, which stb uses on Linux) are written by the recipe in `[platform.<OS>]`.

### Finding versions from upstream tags

Recipes can now look for releases in the upstream Git tags. When a new release comes out, you can use it without waiting for a cuno update.

- `cuno add <name>` picks the newest release within the major version cuno has verified. Pre-releases are not picked.
- With `cuno add <name>@<condition>`, you choose the version yourself (`cuno add glfw@3.4`). cuno checks right then that the chosen version exists upstream.
- For a distribution fetched from upstream, the SHA-256 from the first fetch is recorded in `Cuno.lock`, and later fetches are checked against it. Versions cuno has verified are checked against the SHA-256 cuno knows, from the very first fetch.
- Libraries that do not tag releases (such as stb) list their versions in the recipe, as before.

### A one-line progress display

While a recipe's source is being fetched or built, what is running now is shown on the last line, rewritten as it updates. The first build of SDL3 takes about two minutes, and this keeps it from looking stuck. It is not shown when the output is not a terminal, or with `-q`.

## Other changes

- Writing a library's file name (such as `ssl.lib` or `libssl.so`) in `links` is now an error with every compiler, and the error suggests the name to write instead (`ssl`).
- Keys of `[dependencies]` that cannot be used yet (`link`, `default-features`) are rejected by name.
- `cuno new`, `cuno init` and `cuno vendor` run git with the variables a git hook sets (such as `GIT_DIR`) removed. Each package now gets a repository of its own.
- When another cuno is using the cuno home, cuno shows that it is waiting, and reports an error if it waits too long.
- An installed library's environment variable that names a path depending on Windows' current drive (`\x` or `C:x`) is refused.
- Import libraries of MinGW recipes are found the same way `ld` finds them.
- The test headers build without warnings even under strict GCC and Clang warning settings. The C++23 samples build even where `std::println` is not available.
- `cuno add` and `cuno remove` write nothing and stop with an error when `Cuno.toml` is read-only, on every OS. When they do rewrite it, they keep the file's permissions.

## What's next

In the next version, I will make everyday development even more comfortable.

- **IDE integration**: `cuno ide vs` and `cuno ide vscode` will let you open your project straight in Visual Studio or VS Code and debug it there. `cuno metadata` will hand project information to other tools.
- **Faster builds**: a build cache, precompiled headers and unity builds will make builds faster.
- **Profile inheritance and `[alias]`**: you will be able to create your own profiles with `inherits` and give aliases to the commands you use often.
- **Workspaces**: you will be able to build several packages, such as engine, game and editor, together.

The goal is to be able to debug a cuno project in the Visual Studio debugger, and to build several packages together in a workspace.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.4.0...v0.5.0) lets you follow every commit and the PRs linked to it.

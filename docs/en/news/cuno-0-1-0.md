# cuno 0.1.0

*2026-11-26* `Release`

![cuno 0.1.0](../../../assets/news/thumbnail.svg)

Have you ever wanted to start a C/C++ project right away, without writing a CMakeLists.txt or any configuration file? With 0.1.0, the very first version of cuno, you can!

cuno is a tool that brings everything C/C++ development needs together in one command and one configuration file. The name comes from **C** and **Uno** ("one" in Spanish and Italian). One tool that gives you everything C/C++ development needs: that is what cuno sets out to be.

```sh
cuno new mygame
cd mygame
cuno fmt
cuno lint
cuno test
cuno run
```

<video src="../../../assets/news/cuno-0-1-0/new-to-run.webm" autoplay loop muted playsinline></video>

These six lines are everything 0.1.0 makes possible. No CMakeLists.txt, no `.clang-format`, no `.clang-tidy`. And yet they take you all the way from creating a project to formatting it, running static analysis, testing it and running it.

## Why cuno

If you have written Rust, you know how good it feels to start with `cargo new` and go on to `cargo build`, `cargo test`, `cargo fmt` and `cargo clippy` without ever stopping to wonder what comes next. C/C++ has nothing like that.

Start a C/C++ project and you end up picking your tools one at a time, configuring each in its own syntax, and wiring them together: CMake to configure the build, Ninja or MSBuild to run it, vcpkg or Conan for libraries, ctest plus GoogleTest or Catch2 for tests, `.clang-format` and `.clang-tidy` for formatting and static analysis...

As a result, problems like these have become the norm:

- The configuration is hard to read and scattered across many files
- Without an IDE, getting started is not easy
- Every test setup is different, and just adopting one is a chore
- You have to memorize per-compiler flags such as `-Werror` versus `/WX`
- Every time you add a library, you have to look up its hash and write the configuration

This is not just one person's impression. In the ISO C++ developer survey, managing dependencies has ranked among the "biggest pain points" for years, and many respondents also name managing CMake projects. More than a third of C++ developers do not write unit tests, and the effort of setting them up is part of the reason.

There is nothing wrong with C/C++. It is the tools around it that are fragmented. So I wanted to bring them together into one experience.

## What cuno is aiming for

The goal is clear: **once you install cuno, you can create a C/C++ project and keep developing it with cuno's commands alone.**

The first step is for individual developers to find cuno a pleasure to use. Then those developers start using cuno at work too, the problems they run into in real projects become Issues, and improvements come back as PRs. That is the cycle I want to build.

What matters most is C/C++ in real-world work, starting with game development. So that cuno works as-is in shops built around Windows and Visual Studio, Windows and MSVC are never an afterthought. That is also why 0.1.0 starts on Windows.

## What 0.1.0 can do

From here on, I go through what 0.1.0 can do, one thing at a time and in detail. I wrote this post so that it alone is enough to start developing with 0.1.0.

### Supported platforms and installation

0.1.0 runs on **Windows x64**. It uses the compilers already on your machine.

- **MSVC**: Visual Studio, or the Build Tools (the "Desktop development with C++" workload is enough)
- **clang and clang-cl**: from LLVM
- **clang-format and clang-tidy**: used by `cuno fmt` and `cuno lint`. LLVM 17 or later is required.

There are two ways to install it.

- **From a release**: download `cuno-0.1.0-x86_64-pc-windows-msvc.zip` from [Releases](https://github.com/itsakeyfut/cuno/releases), check it against the `.sha256` next to it, extract it, and add the folder containing `cuno.exe` to `PATH`. `cuno.exe` is not code-signed, so SmartScreen may show a warning the first time you run it.

  ```powershell
  certutil -hashfile cuno-0.1.0-x86_64-pc-windows-msvc.zip SHA256
  ```

- **From Cargo**: `cargo install cuno`

`cuno doctor` tells you what was found and what is missing ([below](#cuno-doctor)).

### Creating a project: `cuno new`

```sh
cuno new mygame
```

`cuno new <path>` creates a new directory at that path and puts a package in it.

| Option | Meaning | Default |
|---|---|---|
| `--lang <language>` | `c` or `c++` | `c++` |
| `--edition <standard>` | The language standard (the values of `edition` below) | `c++20` for C++, `c17` for C |
| `--name <name>` | The package name | The directory name |
| `--vcs <kind>` | `git` or `none` | `git` |

- If you give only `--edition`, the language follows from the standard (`--edition c17` means C). A combination that does not match, such as `--lang c++ --edition c17`, is an error.
- A package name starts with a letter and consists only of letters, digits, `-` and `_`. Windows reserved names (`con`, `nul`, `com1` and so on) cannot be used.
- If the target directory already exists, it is an error.
- `--vcs git` initializes a Git repository. Inside an existing Git repository, it does not run `git init`. If git is not found, it prints a warning and creates the package anyway.

These are the files it creates:

| File | Contents |
|---|---|
| `cuno.toml` | Only `name`, `version` (`0.1.0`), `lang` and `edition` in `[package]` |
| `src/main.cpp` (`src/main.c` for C) | A `main` that calls the function in `src/calc.cpp` |
| `src/calc.cpp` and `src/calc.h` (`.c` and `.h` for C) | A small function and its test |
| `.gitignore` | `target/`, `.cuno/`, `compile_commands.json`, `.clang-format`, `.clang-tidy` |

### Project layout

cuno does not force a directory layout on you. If you write nothing, it reads the project like this:

- `src/main.cpp` (`src/main.c` for C) is the entry point of the executable.
- Each C/C++ source directly under `src/bin/` becomes its own executable (the file name is the executable name).
- All other sources in `src/` are compiled together and linked into every executable.
- Each file directly under `tests/` becomes its own test executable.
- `src/` is on the include path, so you can write `#include "calc.h"`.

Source extensions are `.c`, `.cpp`, `.cc` and `.cxx`, and the extension decides the language. You may mix C files into a C++ package. Those files are compiled with the default C standard.

To choose the executable's name or entry point yourself, write `[[bin]]` ([below](#bin)).

### Building and running

| Command | What it does |
|---|---|
| `cuno build` | Builds |
| `cuno run` | Builds and runs |
| `cuno check` | Only checks that the code compiles (does not link) |
| `cuno clean` | Removes the output directory |

`build`, `run`, `check` and `test` share these options:

| Option | Meaning |
|---|---|
| `--release` | Builds with the `release` profile |
| `--profile <name>` | Selects a profile. In 0.1.0, only `dev` and `release` |
| `--compiler <name>` | Selects the compiler (`msvc`, `clang`, `clang-cl`) |
| `--target-dir <path>` | Changes the output directory |
| `-j, --jobs <n>` | The number of jobs to run in parallel. Defaults to the number of CPU cores |

Every command accepts `-v` (verbose output; when building, it also prints the compiler commands it runs), `-q` (minimal output) and `--color <auto / always / never>`.

**`cuno run`** builds and then runs the executable.

- When there are several executables, choose one with `--bin <name>`. Without it, you get an error that lists the names you can choose.
- Arguments after `--` are passed to the program (`cuno run -- --fullscreen`).
- The program runs with the project root (where `cuno.toml` is) as its working directory. That is what relative paths are resolved against when a game loads its assets.
- The exit code of `cuno run` is the program's own exit code.

**`cuno check`** checks only the program's sources by default. `--tests` checks only the test build, and `--all-targets` checks both. With MSVC, `check` does the same compilation as a build and keeps the objects, so a following `cuno build` only needs to link.

**`cuno clean`** removes the whole output directory. With `--release` or `--profile <name>`, it removes only that profile's output. It only removes an output directory it can tell cuno created (one with a `.cuno-target` marker directly inside it).

A build recompiles only the files that changed. It tracks header changes too, and recompiles only the sources that read the changed header.

#### Output directory

The default output directory is `target/`.

| Contents | Location |
|---|---|
| `dev` executables | `target/debug/` |
| `release` executables | `target/release/` |
| Objects and the like | `target/<profile>/obj/<package name>/` |
| Test builds | `target/<profile>/test/<package name>/` |

The output directory is taken from the first of these that is set: `--target-dir`, the `CUNO_TARGET_DIR` environment variable, `.cuno/config.toml`, `[build] target-dir` in `cuno.toml`, and the user's `config.toml`. An output directory written in `cuno.toml` or `.cuno/config.toml` must be inside the project (so that a cloned project cannot make `cuno clean` remove something outside it). To put it outside, set it in the user's `config.toml`, `CUNO_TARGET_DIR` or `--target-dir`.

#### For your editor

Every time you run `build`, `run`, `check`, `test` or `lint`, cuno writes `compile_commands.json` at the top of the project. Editor completion such as clangd works as-is, with no configuration. Its contents are fixed to "`dev`, test code included" whichever profile you build with, so your editor's analysis does not shift from one build to the next.

### What you can write in `cuno.toml`

Here is every setting you can write in `cuno.toml`. Anything you leave out takes its default value.

#### `[package]`

| Key | Default | Accepted values |
|---|---|---|
| `name` | (required) | A name that starts with a letter and consists of letters, digits, `-` and `_` |
| `version` | (required) | The package version (such as `"0.1.0"`) |
| `lang` | `"c++"` | `"c"`, `"c++"` |
| `edition` | `"c++20"` for C++, `"c17"` for C | `"c++17"`, `"c++20"`, `"c++23"`, `"c11"`, `"c17"`, `"c23"` |
| `description` | None | A description |
| `license` | None | A license in SPDX syntax (such as `"MIT OR Apache-2.0"`) |

`edition` must match the language in `lang` (`lang = "c"` with `edition = "c++20"` is an error). `c++23` and `c23` work only if the compiler supports them.

These are the flags `edition` passes to each compiler:

| `edition` | MSVC | clang-cl | clang |
|---|---|---|---|
| `c++17` / `c++20` | `/std:c++17` / `/std:c++20` | `/std:c++17` / `/std:c++20` | `-std=c++17` / `-std=c++20` |
| `c++23` | `/std:c++23` (cl 19.52 or later) | `/clang:-std=c++23` | `-std=c++23` |
| `c11` / `c17` | `/std:c11` / `/std:c17` | `/std:c11` / `/std:c17` | `-std=c11` / `-std=c17` |
| `c23` | `/std:clatest` (cl 19.37 or later) | `/clang:-std=c2x` | `-std=c2x` |

The details of MSVC's `/std` are in [/std (Specify Language Standard Version)](https://learn.microsoft.com/en-us/cpp/build/reference/std-specify-language-standard-version), and clang's `-std` is in the [Clang command line argument reference](https://clang.llvm.org/docs/ClangCommandLineReference.html).

#### `[toolchain]`

| Key | Default | Accepted values |
|---|---|---|
| `compiler` | Chosen automatically (MSVC first on Windows) | `"msvc"`, `"clang"`, `"clang-cl"` |

- `msvc` is Microsoft Visual C++ (cl.exe).
- `clang` is Clang with GCC-style flags. It builds with the same ABI as MSVC (`--target=x86_64-pc-windows-msvc`), so you can link it together with libraries built with MSVC.
- `clang-cl` is Clang with MSVC-style flags.

To put a condition on the compiler version, write it in `[toolchain.version]`.

```toml
[toolchain.version]
msvc = ">=19.29"     # the cl.exe version (not the Visual Studio product version)
clang = ">=17, <19"
```

- The keys are `msvc`, `clang` and `clang-cl`.
- A value is a comparison operator (`>=`, `>`, `<=`, `<`, `=`) followed by a version. Separate several conditions with commas to combine them.
- Only the components you write are compared (`"=19.40"` matches `19.40.33811`).
- Only the condition for the compiler actually used is checked. Switching to another compiler with `--compiler` never stops on a condition that does not apply.

#### `[build]`

| Key | Default | Accepted values |
|---|---|---|
| `warnings` | `"all"` | `"default"`, `"all"`, `"pedantic"` |
| `warnings-as-errors` | `false` | `true`, `false` |
| `defines` | `[]` | An array of preprocessor definitions (`["GAME_DEBUG", "VERSION=3"]`) |
| `include-dirs` | `[]` | An array of include paths |
| `links` | `[]` | An array of names of libraries to link (`["d3d12", "dxgi"]`). Write them without `.lib` |
| `lib-dirs` | `[]` | An array of paths to search for libraries |
| `link-flags` | `[]` | An array of flags passed to the linker as they are |
| `runtime` | `"dynamic"` | `"dynamic"`, `"static"` |
| `exceptions` | `true` | `true`, `false` (C++ only) |
| `rtti` | `true` | `true`, `false` (C++ only) |
| `target-dir` | `"target"` | The output directory path (allowed only in `[build]`) |

What each value means:

- `warnings`
  - `default`: only the compiler's default warnings.
  - `all`: enables the warnings that are usually recommended. This is the default, because a new project is easier to keep clean later if it starts on the strict side.
  - `pedantic`: on top of `all`, also checks strict conformance to the standard.
- `warnings-as-errors`: `true` turns warnings into errors. It is meant for CI. The default is `false` so that code you are still writing does not stop the build.
- `runtime`
  - `dynamic`: links the C runtime as a DLL. This is the default. Every profile uses the release C runtime.
  - `static`: builds the C runtime into the executable. When you distribute it, you no longer need to ship the runtime along with it.
- `exceptions`: `false` turns off C++ exceptions. This is a common choice in game development.
- `rtti`: `false` turns off RTTI (`dynamic_cast`, `typeid`).

These are the flags each setting passes to each compiler. You do not have to memorize the hard-to-remember ones.

| Setting | MSVC | clang-cl | clang |
|---|---|---|---|
| `warnings = "default"` | None | None | None |
| `warnings = "all"` | `/W4` | `/W4` | `-Wall -Wextra` |
| `warnings = "pedantic"` | `/W4 /permissive-` | `/W4 -Wpedantic` | `-Wall -Wextra -Wpedantic` |
| `warnings-as-errors = true` | `/WX` | `/WX` | `-Werror` |
| `defines` | `/D<definition>` | `/D<definition>` | `-D<definition>` |
| `include-dirs` | `/I<path>` | `/I<path>` | `-I<path>` |
| `runtime = "dynamic"` | `/MD` | `/MD` | `-fms-runtime-lib=dll` |
| `runtime = "static"` | `/MT` | `/MT` | `-fms-runtime-lib=static` |
| `exceptions = true` | `/EHsc` | `/EHsc` | None |
| `exceptions = false` | `/we4530 /D_HAS_EXCEPTIONS=0` | `/D_HAS_EXCEPTIONS=0` | `-fno-exceptions -D_HAS_EXCEPTIONS=0` |
| `rtti = false` | `/GR- /we4541` | `/GR- -Werror=rtti` | `-fno-rtti` |
| `links` | `<name>.lib` | `<name>.lib` | `-l<name>` |
| `lib-dirs` | `/LIBPATH:<path>` | `/LIBPATH:<path>` | `-L<path>` |

With exceptions or RTTI turned off, clang rejects `try` and `typeid` with an error, but cl and clang-cl only warn, and produce a program whose destructors do not run or that crashes at run time. cuno adds `/we4530` and `-Werror=rtti` so that every compiler stops at build time.

The details of each flag are in the compiler documentation.

- MSVC: [Warning level (/W4, /WX)](https://learn.microsoft.com/en-us/cpp/build/reference/compiler-option-warning-level), [/permissive-](https://learn.microsoft.com/en-us/cpp/build/reference/permissive-standards-conformance), [/D](https://learn.microsoft.com/en-us/cpp/build/reference/d-preprocessor-definitions), [/I](https://learn.microsoft.com/en-us/cpp/build/reference/i-additional-include-directories), [/MD, /MT](https://learn.microsoft.com/en-us/cpp/build/reference/md-mt-ld-use-run-time-library), [/EH](https://learn.microsoft.com/en-us/cpp/build/reference/eh-exception-handling-model), [/GR](https://learn.microsoft.com/en-us/cpp/build/reference/gr-enable-run-time-type-information), [List of all options](https://learn.microsoft.com/en-us/cpp/build/reference/compiler-options-listed-alphabetically)
- clang and clang-cl: [Clang command line argument reference](https://clang.llvm.org/docs/ClangCommandLineReference.html), [List of warnings (Diagnostic flags)](https://clang.llvm.org/docs/DiagnosticsReference.html), [About clang-cl](https://clang.llvm.org/docs/UsersManual.html#clang-cl)

#### `[build.<compiler>]`: raw flags

When the provided settings are not enough, you can write raw flags per compiler. They are passed only when that compiler is used, after the flags built from the settings.

```toml
[build.msvc]
flags = ["/Zc:preprocessor"]

[build.clang]
flags = ["-Wshadow"]
```

`<compiler>` is `msvc`, `clang` or `clang-cl`.

#### `[platform.<OS>.build]` and `[profile.<name>.build]`

You can write the same keys as `[build]` per OS and per profile.

```toml
[platform.windows.build]
defines = ["NOMINMAX"]
links = ["d3d12", "dxgi"]

[profile.dev.build]
defines = ["GAME_DEBUG"]
```

`<OS>` can be `windows`, `linux`, `macos`, `android` or `wasm` (0.1.0 can build only on Windows).

Settings are layered in the order `[build]`, `[platform.<OS>.build]`, `[build.<compiler>]`, `[profile.<name>.build]`. For arrays such as `defines`, the later setting's contents are added; for single values such as `warnings`, the later setting overrides.

#### `[[bin]]`

| Key | Default | Accepted values |
|---|---|---|
| `name` | `package.name` | The executable name (same rules as the package name) |
| `path` | `src/main.cpp` (`src/main.c` for C) | The path of the entry source |
| `subsystem` | `"console"` | `"console"`, `"windows"` |

```toml
[[bin]]
name = "mygame"
path = "src/main.cpp"
subsystem = "windows"
```

- With `subsystem = "windows"`, the program starts without a console window. Games cannot do without this setting. It works with a plain `main`, with no need to rewrite it as `WinMain` (cuno sets the entry point too).
- Once you write even one `[[bin]]`, `src/main.cpp` (`src/main.c` in C) and `src/bin/` are no longer discovered automatically, and only the ones you write become executables.

| `subsystem` | MSVC and clang-cl | clang |
|---|---|---|
| `"console"` | `/SUBSYSTEM:CONSOLE` | `-Wl,/subsystem:console` |
| `"windows"` | `/SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup` | `-Wl,/subsystem:windows -Wl,/entry:mainCRTStartup` |

The details are in [/SUBSYSTEM](https://learn.microsoft.com/en-us/cpp/build/reference/subsystem-specify-subsystem) and [/ENTRY](https://learn.microsoft.com/en-us/cpp/build/reference/entry-entry-point-symbol).

#### `[profile.dev]` and `[profile.release]`

| Key | `dev` default | `release` default | Accepted values |
|---|---|---|---|
| `opt-level` | `0` | `3` | `0`, `1`, `2`, `3`, `"s"` (optimize for size) |
| `debug-info` | `true` | `false` | `true`, `false` |
| `debug-assertions` | `true` | `false` | `true`, `false` (`false` disables `assert`) |
| `lto` | `false` | `false` | `true`, `false` (link-time optimization) |

| Setting | MSVC | clang-cl | clang |
|---|---|---|---|
| `opt-level` `0` / `1` / `2` / `3` / `"s"` | `/Od` / `/O2` / `/O2` / `/O2` / `/O1` | Same as MSVC | `-O0` / `-O1` / `-O2` / `-O3` / `-Os` |
| `debug-info = true` | `/Z7` (link with `/DEBUG /INCREMENTAL:NO`) | `/Z7` (link with `/DEBUG`) | `-g` |
| `debug-assertions = false` | `/DNDEBUG` | `/DNDEBUG` | `-DNDEBUG` |
| `lto = true` | `/GL` (link with `/LTCG`) | `-flto` | `-flto` |

MSVC has no level that corresponds to `opt-level = 1`, so it uses `/O2`. The details are in [/O](https://learn.microsoft.com/en-us/cpp/build/reference/o-options-optimize-code), [/Z7](https://learn.microsoft.com/en-us/cpp/build/reference/z7-zi-zi-debug-information-format), [/GL](https://learn.microsoft.com/en-us/cpp/build/reference/gl-whole-program-optimization) and [/LTCG](https://learn.microsoft.com/en-us/cpp/build/reference/ltcg-link-time-code-generation).

#### Not available yet

The following settings have their names reserved but cannot be used in 0.1.0 yet. Writing them is an error.

- `compiler = "gcc"` (supported in the next version)
- `"gtest"`, `"catch2"` and `"doctest"` for `[test] framework`
- Custom profiles (`inherits`)
- `[lib]`, `[dependencies]`, `[[build.rule]]`
- `--target` and `[target.<target>]` (cross-compilation)

`[build] precompiled-header` and `[build] unity` are accepted with a warning and ignored.

If `cuno.toml` contains a key cuno does not know, cuno prints a warning and continues. Warnings and errors carry the file, line and column (`--> cuno.toml:12:1`).

### Per-machine settings: `.cuno/config.toml`

Per-machine settings, such as where the compilers are, go in `.cuno/config.toml`. `cuno new` adds it to `.gitignore`, so it stays out of the repository. A file of the same form at `~/.cuno/config.toml` applies to every project on that machine.

```toml
[build]
target-dir = "D:/fast/target"  # output directory
jobs = 16                      # number of parallel jobs

[toolchain]
compiler = "clang"             # the compiler to use on this machine

[toolchain.paths]              # where the tools are (not needed if they are found automatically)
clang = "C:/LLVM/bin/clang.exe"
clang-format = "C:/LLVM/bin/clang-format.exe"
clang-tidy = "C:/LLVM/bin/clang-tidy.exe"

[term]
color = "auto"                 # auto / always / never
verbose = false                # true prints as if -v were always given
```

- For `msvc` in `[toolchain.paths]`, write the **installation directory** of Visual Studio (or the Build Tools), such as `"C:/Program Files/Microsoft Visual Studio/2022/Community"`. For the other tools (`clang`, `clang-cl`, `clang-format`, `clang-tidy`), write the path of the executable.
- A setting is taken from the first of these that sets it: command-line arguments, environment variables, `.cuno/config.toml`, `cuno.toml`, `~/.cuno/config.toml`, and the default value.
- The environment variables read are `CUNO_HOME` (the cuno home directory; defaults to `~/.cuno`), `CUNO_COMPILER` (the compiler) and `CUNO_TARGET_DIR` (the output directory). Setting `NO_COLOR` turns off color (if `[term] color` is written, it wins).
- `[build] cache` and `[alias]` are accepted with a warning and ignored in 0.1.0.

### Tests

There are two ways to write tests.

| Style | Header | Where it works |
|---|---|---|
| Modern style | `cuno/test.hpp` | C++20 and later. Uses no macros |
| Macro style | `cuno/test.h` | C (C11 and later) and C++17. Lower-case macros |

This is the modern C++20 style:

```cpp
#ifdef CUNO_TEST
#include <cuno/test.hpp>

static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add works", [] {
        expect(eq(add(1, 2), 3));     // continues even if it fails
        require(eq(add(0, 0), 0));    // stops this test if it fails
    });
};
#endif
```

| What you can use | What it does |
|---|---|
| `suite` | A group of tests. Make it a static variable and the tests inside are registered automatically |
| `test(name, function)` | Writes one test |
| `expect(condition)` | Checks a condition. Continues even if it fails |
| `require(condition)` | Checks a condition. Stops that test if it fails |
| `eq` / `ne` / `lt` / `le` / `gt` / `ge(a, b)` | Compares. Prints both sides' values when it fails |
| `approx(a, b, tolerance)` | Compares floating-point numbers |
| `throws<ExceptionType>(function)` / `nothrow(function)` | Checks whether an exception is thrown (only when exceptions are enabled) |
| `info(...)` | Information printed along with a failure |
| `skip(reason)` | Skips that test |

This is the macro style for C and C++17:

```c
#include <cuno/test.h>

cuno_test(add_works) {
    cuno_check_eq(add(1, 2), 3);     /* continues even if it fails */
    cuno_require_eq(add(0, 0), 0);   /* stops this test if it fails */
}
```

| What you can use | What it does |
|---|---|
| `cuno_test(name)` | Writes one test |
| `cuno_check(expr)` / `cuno_require(expr)` | Checks that an expression is true |
| `cuno_check_false(expr)` / `cuno_require_false(expr)` | Checks that an expression is false |
| `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge(a, b)` | Compares (there are also versions starting with `cuno_require_`) |
| `cuno_check_approx(a, b, tolerance)` | Compares floating-point numbers |
| `cuno_info(...)` | Information printed along with a failure |
| `cuno_skip(reason)` | Skips that test |

`check` and `expect` continue after a failure; `require` stops that test when it fails. Stopping with `require` works even in a build with exceptions turned off.

How `cuno test` behaves:

- `CUNO_TEST` is defined only under `cuno test`. Wrap tests in your sources in `#ifdef CUNO_TEST` and they stay out of regular builds. Files in `tests/` do not need wrapping.
- Each test runs in its own process, in parallel. Even if one test crashes, the results of the others are kept.
- Test output is captured, and only the output of failed tests is printed. With `--nocapture`, it is always printed.
- `cuno test <string>` runs only the tests whose names contain that string.
- Tests run with the project root as their working directory.
- Tests have no time limit. Interrupt a test that hangs yourself.

```
running 3 tests
test add works ... ok
test parse rejects empty ... FAILED
test slow path ... skipped

failures:
---- parse rejects empty ----
src/parser.cpp:42: eq(result, 0) failed
  left:  -1
  right: 0

test result: FAILED. 1 passed; 1 failed; 1 skipped; finished in 0.02s
```

### Formatting: `cuno fmt`

`cuno fmt` formats with clang-format, and `cuno fmt --check` rewrites nothing and fails if any file is not formatted (meant for CI).

```toml
[fmt]
style = "cuno"         # base style
indent-width = 4       # indentation width
column-limit = 100     # maximum characters per line
use-tabs = false       # whether to indent with tabs
exclude = []           # files not to format (such as ["third_party/**"])
```

| Key | Default | Accepted values |
|---|---|---|
| `style` | `"cuno"` | `"cuno"`, `"llvm"`, `"google"`, `"microsoft"`, `"mozilla"`, `"webkit"`, `"chromium"`, `"gnu"` |
| `indent-width` | Follows `style` (4 for `cuno`) | A number |
| `column-limit` | Follows `style` (100 for `cuno`) | A number |
| `use-tabs` | Follows `style` (`false` for `cuno`) | `true`, `false` |
| `exclude` | `[]` | An array of glob patterns |

`indent-width`, `column-limit` and `use-tabs` override the `style` value only when written. The `cuno` style is based on LLVM: 4-space indentation, 100 characters per line, braces on the same line, pointers as `int* p` in C++ and `int *p` in C, and `#include` lines sorted automatically.

When that is not enough, you can write clang-format options directly in `[fmt.clang-format]`.

```toml
[fmt.clang-format]
AllowShortFunctionsOnASingleLine = "Empty"
```

The list of options you can write is in [Clang-Format Style Options](https://clang.llvm.org/docs/ClangFormatStyleOptions.html).

`exclude` patterns are matched against paths from the project root. `*` matches zero or more characters without crossing a directory separator, `**` matches zero or more directory levels, and `?` matches one character other than a separator.

### Static analysis: `cuno lint`

`cuno lint` analyzes with clang-tidy, and `cuno lint --fix` fixes the findings that can be fixed automatically. It analyzes with the commands in `compile_commands.json`, so test code is analyzed too.

```toml
[lint]
preset = "recommended" # base set of checks
allow = []             # checks to disable
warn = []              # checks to report as warnings
deny = []              # checks to report as errors
exclude = []           # files not to analyze
```

The values of `preset` and what they contain:

- `none`: no checks. Only what you write in `warn` and `deny` is checked.
- `recommended`: checks with few false positives that bear directly on bugs and performance. This is the default. `bugprone-*`, `clang-analyzer-*`, `performance-*`, part of `modernize-*` (`use-nullptr`, `use-override`, `make-unique`, `use-emplace` and so on), and `readability-isolate-declaration` (one declaration per line). `bugprone-easily-swappable-parameters`, which has many false positives, is left out.
- `strict`: on top of `recommended`, `readability-*`, `cppcoreguidelines-*` and the rest of `modernize-*`. `modernize-use-trailing-return-type` and `readability-identifier-length`, which are matters of taste, are left out.

In `allow`, `warn` and `deny`, write clang-tidy check names (`bugprone-use-after-move`) or wildcards (`modernize-*`).

- `allow`: disables the check.
- `warn`: reports findings as warnings. They do not affect the exit code.
- `deny`: reports findings as errors and sets the exit code to 1.

When the same check matches more than one entry, a specific name wins over a wildcard, and among equally specific entries `deny`, `warn` and `allow` win in that order.

The list of checks and what each one looks at is in [Clang-Tidy Checks](https://clang.llvm.org/extra/clang-tidy/checks/list.html).

cuno writes the `.clang-format` and `.clang-tidy` that editors read from `cuno.toml`. If a `.clang-format` you wrote yourself already exists, cuno leaves it in place instead of overwriting it, and prints a warning.

### `cuno doctor`

`cuno doctor` checks your machine's environment and prints how to fix each problem it finds.

- Whether the compiler that would be selected can be used (not found, does not meet the version condition, the Visual Studio environment cannot be resolved, and so on)
- Whether clang-format and clang-tidy are found
- Whether the selected Clang and clang-tidy are accepted by the MSVC standard library in use
- Whether the configuration files contain errors

Even if a configuration file has an error, `cuno doctor` does not stop; it reports that as a problem too. `--compiler <name>` selects the compiler to check. The exit code is 0 if there are no problems and 1 if there are.

### Exit codes

| Code | Meaning | Examples |
|---|---|---|
| `0` | Success | |
| `1` | A problem with the code or its outputs | A compile error, a failed test, unformatted files under `fmt --check`, a lint `deny` |
| `2` | Incorrect command usage | An unknown option, a missing argument |
| `3` | A problem with the configuration or environment | An error in `cuno.toml`, a compiler not found |
| `101` | An internal error in cuno itself | An unexpected failure |

This lets CI tell a problem with the code (1) from a problem with the environment (3).

## What's next

0.1.0 is cuno's first step. Here is what the next version takes on:

- **GCC support**: after MSVC and clang, the same flow (from `cuno new` to `cuno run`) will work with GCC too. The steps for adding a new compiler will also be written up in the documentation.
- **`cuno init`**: turn an existing directory into a cuno package as it is.
- **`cuno toolchain list` / `cuno toolchain default`**: list the compilers on your machine and choose the one you use by default.
- **`cuno self update`**: update cuno itself to the latest published version with a single command.

Further ahead, the plan is to let you add libraries with `cuno add` and keep using the same versions with `cuno.lock`.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/commits/v0.1.0) lets you follow every commit and the PRs linked to it.

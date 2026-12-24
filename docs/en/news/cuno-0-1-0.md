# cuno 0.1.0

*2026-11-26 · Release*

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

### Start with no configuration

`cuno new` creates a package with a sample, a test and a `.gitignore`. This is all the configuration it writes:

```toml
[package]
name = "mygame"
version = "0.1.0"
lang = "c++"
edition = "c++20"
```

There is no need to open a Developer Command Prompt either. cuno finds Visual Studio (or the Build Tools) and LLVM, and sets up the environment a Windows build needs by itself. Ask `cuno doctor`, and it tells you what was found and what is missing.

### Its own build engine

`cuno build` and `cuno run` build with the build engine built into cuno. It rebuilds only the files that changed, tracks header dependencies, and compiles in parallel. There are two profiles, `dev` and `release`, and cuno also writes a `compile_commands.json` for your editor.

```sh
cuno run              # build with dev and run
cuno run --release    # build with release and run
cuno check --tests    # only check that everything compiles, tests included
```

You can use any of MSVC, clang and clang-cl. None of them gets special treatment.

### Tests right next to the code

There is no test framework to install. With `cuno/test.hpp` (`cuno/test.h` for C), which ships with cuno, you can write tests right next to your code.

```cpp
#include "calc.h"

int add(int a, int b) { return a + b; }

#ifdef CUNO_TEST
#include <cuno/test.hpp>

static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add adds", [] {
        expect(eq(add(1, 2), 3));
        expect(eq(add(-1, 1), 0));
    });
};
#endif
```

`CUNO_TEST` is defined only under `cuno test`, so tests never slip into your regular builds. Tests placed in `tests/` are written the same way. `cuno test` runs each test in its own process, in parallel, and keeps their output properly.

### Formatting and static analysis in the same file

`cuno fmt` runs clang-format and `cuno lint` runs clang-tidy. Their rules simply go in the `[fmt]` and `[lint]` tables of `cuno.toml`. lint has three presets, `recommended`, `strict` and `none`, and each check can be set to `allow`, `warn` or `deny`. cuno writes the `.clang-format` and `.clang-tidy` that editors read from `cuno.toml`, so you never have to write them yourself.

## What's next

0.1.0 is cuno's first step. Here is what the next version takes on:

- **GCC support**: after MSVC and clang, the same flow (from `cuno new` to `cuno run`) will work with GCC too. The steps for adding a new compiler will also be written up in the documentation.
- **`cuno init`**: turn an existing directory into a cuno package as it is.
- **`cuno toolchain list` / `cuno toolchain default`**: list the compilers on your machine and choose the one you use by default.
- **`cuno self update`**: update cuno itself to the latest published version with a single command.

Further ahead, the plan is to let you add libraries with `cuno add` and keep using the same versions with `cuno.lock`.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/commits/v0.1.0) lets you follow every commit and the PRs linked to it.

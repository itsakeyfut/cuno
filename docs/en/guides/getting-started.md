# Getting started

This page gets you to install cuno, create your first program, build it, run it and test it.

Everything written here is in the specification ([concept.md](../concept.md), [distribution.md](../specs/distribution.md#installation), [commands.md](../specs/commands.md#cuno-new-path), [project-layout.md](../specs/project-layout.md)). This page decides nothing new. Where they disagree, the specification is right.

## What cuno is

cuno is a tool that builds, runs, tests, formats and lints C and C++ from one `Cuno.toml`. Whether you use MSVC, Clang or GCC, it produces flags with the same meaning from the same `Cuno.toml`. CMake and Ninja are not needed: cuno calls the compiler itself ([concept.md](../concept.md), [build.md](../specs/build.md#build-engine)).

## Installation

On Windows, run the following in PowerShell ([distribution.md](../specs/distribution.md#the-powershell-one-liner)).

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

On Linux (x86_64) and macOS (Apple silicon), run the following in a shell. There is no cuno for Intel macOS, and this script stops with an error there ([distribution.md](../specs/distribution.md#the-shell-one-liner-linux-and-macos)).

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

- cuno is installed in `~/.cuno/bin` (`%USERPROFILE%\.cuno\bin` on Windows) and added to `PATH`. `cuno` can be used from a newly opened terminal ([distribution.md](../specs/distribution.md#cuno-home-directory)).
- If you use Rust, `cargo install --locked cuno` installs it too ([distribution.md](../specs/distribution.md#installation)).
- To move to a newer version later, run `cuno self update`. A cuno installed with `cargo install` is updated by running `cargo install --locked cuno` again ([commands.md](../specs/commands.md#cuno-self-update)).

cuno does not include a compiler. Install Visual Studio or LLVM on Windows (see [Compilers and toolchains](compilers.md) for how), GCC or Clang on Linux, and Apple Clang (the Xcode Command Line Tools) or LLVM's Clang on macOS ([toolchain.md](../specs/toolchain.md#supported-compilers)). Once it is installed, check with `cuno doctor` that cuno can find it ([commands.md](../specs/commands.md#cuno-doctor)).

```sh
cuno doctor
```

If there are problems, it shows how to fix each one and ends with exit code 1. Besides anything that would prevent a build, it reports clang-format and clang-tidy, which `cuno fmt` and `cuno lint` use, as problems when they are not found. To build only, you can do without those two.

## Your first program

Create a package with `cuno new` ([commands.md](../specs/commands.md#cuno-new-path)).

```sh
cuno new hello
cd hello
```

```text
hello/
├── Cuno.toml
├── .gitignore
└── src/
    ├── main.cpp
    ├── calc.cpp
    └── calc.h
```

`Cuno.toml` contains only the package's name and version and the C++ standard ([commands.md](../specs/commands.md#generated-files)).

```toml
[package]
name = "hello"
version = "0.1.0"
cxx-std = "c++20"
```

- `src/main.cpp` is the file with `main` (the entry file), and the other sources in `src/` are built with it as the package body. There is no need to list sources in `Cuno.toml` ([project-layout.md](../specs/project-layout.md)).
- To start in C, run `cuno new hello --std c17`. This creates `src/main.c` and `src/calc.c` ([commands.md](../specs/commands.md#cuno-new-path)).
- To turn an existing directory into a package, run `cuno init` ([commands.md](../specs/commands.md#cuno-init-path)).

## Building and running

`cuno run` builds and then runs ([commands.md](../specs/commands.md#cuno-run)). The output on this page is from Windows with MSVC.

```sh
cuno run
```

```text
   Compiling hello v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.43s
     Running `target\debug\hello.exe`
1 + 2 = 3
```

- The `Compiling` line shows the compiler used and its version. If you do not choose a compiler, MSVC is chosen on Windows, GCC on Linux and Apple Clang on macOS ([toolchain.md](../specs/toolchain.md#selection)).
- What is built is placed in `target/`. To only build, run `cuno build`; for an optimized build, run `cuno run --release` ([commands.md](../specs/commands.md#cuno-build--cuno-check)).

## Testing

`src/calc.cpp` has tests written alongside its function. Run them with `cuno test` ([commands.md](../specs/commands.md#cuno-test-filter)).

```sh
cuno test
```

```text
   Compiling hello v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 0.48s
     Running `target\debug\test\hello\bin\hello.exe`

running 1 test
test add adds ... ok

test result: ok. 1 passed; 0 failed; 0 skipped; finished in 0.01s
```

How to write tests is in [Testing](testing.md).

## What to read next

- [Compilers and toolchains](compilers.md): how to install and choose a compiler.
- [Testing](testing.md): how to write and run tests.
- [Migrating from other tools](migration.md): how to do in cuno what you did with CMake or Visual Studio.

## Planned

- Installing with winget and Scoop: Planned (no date set, [distribution.md](../specs/distribution.md#installation)).

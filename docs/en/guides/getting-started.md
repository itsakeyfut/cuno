# Getting started

Install cuno, create your first program, build it, run it, test it. Three commands get you there: `cuno new`, `cuno run` and `cuno test`.

## What cuno is

cuno builds, runs, tests, formats and lints C and C++ from one `Cuno.toml`. MSVC, Clang or GCC: the same `Cuno.toml` produces flags that mean the same thing on every one of them. No CMake, no Ninja: cuno calls the compiler itself ([concept](../concept.md), [Build specification](../specs/build.md#build-engine)).

Starting a project with CMake, you wrote a `CMakeLists.txt`, configured, built, then went looking for the executable:

```sh
cmake -S . -B build -G Ninja
cmake --build build
./build/hello
```

With cuno, that's one line:

```sh
cuno run
```

Using MSVC on Windows? No Developer Command Prompt required. cuno finds Visual Studio and sets up the environment it needs by itself ([Toolchain specification](../specs/toolchain.md#environment-resolution-on-windows)).

## Installation

On Windows, run this in PowerShell ([Distribution specification](../specs/distribution.md#the-powershell-one-liner)):

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

On Linux (x86_64) and macOS (Apple silicon), run this in a shell. There is no cuno for Intel macOS, and the script stops with an error there ([Distribution specification](../specs/distribution.md#the-shell-one-liner-linux-and-macos)).

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

- cuno lands in `~/.cuno/bin` (`%USERPROFILE%\.cuno\bin` on Windows) and is added to `PATH`. Open a new terminal and `cuno` is ready ([Distribution specification](../specs/distribution.md#cuno-home-directory)).
- Rust user? `cargo install --locked cuno` works too ([Distribution specification](../specs/distribution.md#installation)).
- Want the latest version? Just run `cuno self update`. If you installed with `cargo install`, run `cargo install --locked cuno` again instead ([Commands specification](../specs/commands.md#cuno-self-update)).

cuno does not ship a compiler. Install Visual Studio or LLVM on Windows (see [Compilers and toolchains](compilers.md) for how), GCC or Clang on Linux, and Apple Clang (the Xcode Command Line Tools) or LLVM's Clang on macOS ([Toolchain specification](../specs/toolchain.md#supported-compilers)).

Not sure cuno can see your compiler? Run `cuno doctor` ([Commands specification](../specs/commands.md#cuno-doctor)).

```sh
cuno doctor
```

If anything is wrong, it tells you how to fix each problem and exits with code 1. Besides anything that would stop a build, it also flags clang-format and clang-tidy, which `cuno fmt` and `cuno lint` use, when they are missing. Only building? You can live without those two.

## Your first program

Create a package with `cuno new` ([Commands specification](../specs/commands.md#cuno-new-path)).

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

Here's the whole `Cuno.toml`: the package's name, its version and the C++ standard ([Commands specification](../specs/commands.md#generated-files)).

```toml
[package]
name = "hello"
version = "0.1.0"
cxx-std = "c++20"
```

The CMake version of the same thing lists every source by hand:

```cmake
cmake_minimum_required(VERSION 3.20)
project(hello CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
add_executable(hello src/main.cpp src/calc.cpp)
```

In cuno, you never list sources in `Cuno.toml`. `src/main.cpp` is the file with `main` (the entry file), and every other source in `src/` is built along with it as the package body. New file? Drop it in `src/`. Done ([Project layout specification](../specs/project-layout.md)).

- Prefer C? Run `cuno new hello --std c17` and you get `src/main.c` and `src/calc.c` ([Commands specification](../specs/commands.md#cuno-new-path)).
- Already have a directory? `cuno init` turns it into a package ([Commands specification](../specs/commands.md#cuno-init-path)).

## Building and running

`cuno run` builds, then runs ([Commands specification](../specs/commands.md#cuno-run)). The output on this page is from Windows with MSVC.

```sh
cuno run
```

```text
   Compiling hello v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.43s
     Running `target\debug\hello.exe`
1 + 2 = 3
```

That's it.

- The `Compiling` line shows which compiler was used, and its version. If you don't pick one, you get MSVC on Windows, GCC on Linux and Apple Clang on macOS ([Toolchain specification](../specs/toolchain.md#selection)).
- Everything built goes into `target/`. Build without running: `cuno build`. Optimized build: `cuno run --release` ([Commands specification](../specs/commands.md#cuno-build--cuno-check)).

## Testing

`src/calc.cpp` already has tests, right next to the function they test. No test framework to install, nothing to wire into the build: the test header ships with cuno and works straight after `cuno new` ([Testing specification](../specs/testing.md#requirements-for-a)). Run them with `cuno test` ([Commands specification](../specs/commands.md#cuno-test-filter)).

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

How to write tests is covered in [Testing](testing.md).

## What to read next

- [Compilers and toolchains](compilers.md): want Clang or GCC instead? Start here.
- [Testing](testing.md): writing and running tests.
- [Migrating from other tools](migration.md): how to do in cuno what you did with CMake or Visual Studio.

## Planned

- Installing with winget and Scoop: Planned (no date set, [Distribution specification](../specs/distribution.md#installation)).

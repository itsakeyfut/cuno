# Getting started

This page walks through installing cuno, creating a first program, building and running it, and testing it. It uses three commands: `cuno new`, `cuno run` and `cuno test`.

## What cuno is

cuno is a tool that builds, runs, tests, formats and lints C and C++ from one `Cuno.toml`. Whether you use MSVC, Clang or GCC, the same `Cuno.toml` produces flags with the same meaning. CMake and Ninja are not needed; cuno calls the compiler itself ([concept](../concept.md), [Build specification](../specs/build.md#build-engine)).

With CMake, you write a `CMakeLists.txt`, configure, build, and then find the executable and run it.

```sh
cmake -S . -B build -G Ninja
cmake --build build
./build/hello
```

With cuno, this is one line.

```sh
cuno run
```

Using MSVC on Windows does not require opening a Developer Command Prompt either. cuno finds Visual Studio and assembles the environment variables it needs by itself ([Toolchain specification](../specs/toolchain.md#environment-resolution-on-windows)).

## Installation

On Windows, run this in PowerShell ([Distribution specification](../specs/distribution.md#the-powershell-one-liner)):

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

On Linux (x86_64) and macOS (Apple silicon), run this in a shell. There is no cuno for Intel macOS, and the script stops with an error there ([Distribution specification](../specs/distribution.md#the-shell-one-liner-linux-and-macos)).

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

- cuno is installed in `~/.cuno/bin` (`%USERPROFILE%\.cuno\bin` on Windows) and added to `PATH`. `cuno` is available from a newly opened terminal ([Distribution specification](../specs/distribution.md#cuno-home-directory)).
- If you use Rust, `cargo install --locked cuno` installs it too ([Distribution specification](../specs/distribution.md#installation)).
- To update cuno to a new version, run `cuno self update`. If you installed it with `cargo install`, run `cargo install --locked cuno` again instead ([Commands specification](../specs/commands.md#cuno-self-update)).

cuno does not include a compiler. Install Visual Studio or LLVM on Windows (see [Compilers and toolchains](compilers.md) for how), GCC or Clang on Linux, and Apple Clang (the Xcode Command Line Tools) or LLVM's Clang on macOS ([Toolchain specification](../specs/toolchain.md#supported-compilers)).

To check that cuno can see a compiler, run `cuno doctor` ([Commands specification](../specs/commands.md#cuno-doctor)).

```sh
cuno doctor
```

If there are problems, it shows a fix for each one and exits with code 1. Besides problems that prevent building, it also reports missing clang-format and clang-tidy, which `cuno fmt` and `cuno lint` use, as problems. For building only, those two are not needed.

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

`Cuno.toml` holds only the package's name, its version, the C++ standard and hardening at run time (`hardening`) ([Commands specification](../specs/commands.md#generated-files)). `hardening = "standard"` stops the program on an out-of-bounds access or a buffer overflow ([Safety checks](safety.md)).

```toml
[package]
name = "hello"
version = "0.1.0"
cxx-std = "c++20"

[build]
hardening = "standard"
```

Add other `[build]` items to this table. Writing a second `[build]` defines the table twice, which is an error.

Writing the same thing in CMake means listing the sources one by one.

```cmake
cmake_minimum_required(VERSION 3.20)
project(hello CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
add_executable(hello src/main.cpp src/calc.cpp)
```

In cuno, there is no need to list sources in `Cuno.toml`. `src/main.cpp` is the file with `main` (the entry file), and the other sources in `src/` are built along with it as the package body. To add a file, put it in `src/` ([Project layout specification](../specs/project-layout.md)).

- A C package is created with `cuno new hello --std c17`, which makes `src/main.c` and `src/calc.c` ([Commands specification](../specs/commands.md#cuno-new-path)).
- To turn an existing directory into a package, use `cuno init` ([Commands specification](../specs/commands.md#cuno-init-path)).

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

- The `Compiling` line shows the compiler used and its version. When no compiler is chosen, MSVC is selected on Windows, GCC on Linux and Apple Clang on macOS ([Toolchain specification](../specs/toolchain.md#selection)).
- What is built is placed in `target/`. To build only, use `cuno build`; for an optimized build, `cuno run --release` ([Commands specification](../specs/commands.md#cuno-build--cuno-check)).

## Testing

`src/calc.cpp` has tests written alongside its function. There is no need to install a test framework or add it to the build: the test header is included with cuno and can be used right after `cuno new` ([Testing specification](../specs/testing.md#requirements-for-a)). Run them with `cuno test` ([Commands specification](../specs/commands.md#cuno-test-filter)).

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

- [Compilers and toolchains](compilers.md): how to switch to Clang or GCC.
- [Testing](testing.md): writing and running tests.
- [Migrating from other tools](migration.md): how to do in cuno what you did with CMake or Visual Studio.

## Planned

- Installing with winget and Scoop: Planned (no date set, [Distribution specification](../specs/distribution.md#installation)).

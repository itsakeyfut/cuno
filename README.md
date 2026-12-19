<h1 align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/logo-stacked-dark.svg"><img src="assets/logo-stacked.svg" width="160" alt="cuno"></picture></h1>

<p align="center">
  <a href="https://crates.io/crates/cuno"><img src="https://img.shields.io/crates/v/cuno.svg" alt="Crates.io"></a>
  <a href="https://github.com/itsakeyfut/cuno/releases/latest"><img src="https://img.shields.io/github/v/release/itsakeyfut/cuno" alt="GitHub Release"></a>
  <a href="https://github.com/itsakeyfut/cuno/actions/workflows/ci.yml"><img src="https://github.com/itsakeyfut/cuno/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="#platforms-and-compilers"><img src="https://img.shields.io/badge/platform-Windows%20x64%20%7C%20Linux%20x64%20%7C%20macOS%20arm64-0078D6.svg" alt="Platform"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="License"></a>
</p>

**One tool for your whole C and C++ workflow.** Build, run, test, format and lint, all driven by a single `Cuno.toml`.

No CMake to write. No `.clang-format` or `.clang-tidy` to babysit. And the same settings mean the same thing everywhere: MSVC, Clang or GCC.

![cuno new and cuno run in a terminal](assets/demo-new-and-run.gif)

## Install

**Windows** (PowerShell):

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

**Linux and macOS**:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

Stay up to date with `cuno self update`.
Prefer Cargo? `cargo install --locked cuno` works too; run it again to upgrade.
More options are in [INSTALL.md](INSTALL.md).

cuno uses the compilers you already have. Not sure what's installed? Run `cuno doctor` and it will tell you what it found and what's missing.

## Hello, cuno

```sh
cuno new hello
cd hello
cuno run
```

`cuno new` starts a C++ project by default. Want C instead? Use `cuno new hello --std c17`.

From there, every chore is one short command:

| Still doing this? | With cuno |
|---|---|
| `cmake -S . -B build && cmake --build build` | `cuno build` |
| `cmake --build build && ./build/hello` | `cuno run` |
| `ctest --test-dir build` | `cuno test` |
| `clang-format -i src/*.cpp` | `cuno fmt` |
| `clang-tidy -p build src/*.cpp` | `cuno lint` |

No `CMakeLists.txt`, no `.clang-format`, no build directory to remember. That's it. Head to [Getting started](https://itsakeyfut.github.io/cuno/guides/getting-started.html) for the full tour.

## Features

- **Fast builds**: incremental and parallel, with `dev` and `release` profiles.
- **One config file**: layer settings per OS, compiler and profile on top of `[build]`. Write `warnings-as-errors = true` once and cuno turns it into `/WX` or `-Werror`.
- **Testing built in**: write tests in C or C++, next to your code or in `tests/`, with nothing to install. Every test runs in its own process under a time limit, so a crash or a hang fails that test alone. Sanitizers and coverage are one line in a profile, which cuno turns into each compiler's flags and tools; JUnit reports and benchmarks are built in too, and GoogleTest, Catch2 and doctest tests run the same way.
- **Formatting and linting**: clang-format and clang-tidy, configured straight from `Cuno.toml`.
- **Dependencies**: `cuno add` builds any library or SDK that has a recipe. cuno packages come from Git, a URL or a local path, locked in `Cuno.lock`.
- **Made for games**: build without exceptions or RTTI, with the C runtime linked right into your executable.

Coming from CMake, Visual Studio, ctest, vcpkg or Conan? [Migrating from other tools](https://itsakeyfut.github.io/cuno/guides/migration.html) shows how what you know maps to cuno.

## Platforms and compilers

cuno runs on Windows x64, Linux x64 and macOS arm64.

Fair warning: cuno is Windows-first. Start a C/C++ project in seconds and grow it from there. Game development is where cuno aims to shine.

| Platform | Compilers |
|---|---|
| Windows x64 | MSVC, clang, clang-cl, GCC (MinGW-w64) |
| Linux x64 | GCC, Clang |
| macOS arm64 | Apple Clang, LLVM Clang |

See [Compilers and toolchains](https://itsakeyfut.github.io/cuno/guides/compilers.html) for setup instructions and how cuno picks a compiler.

## Documentation

- [English](https://itsakeyfut.github.io/cuno/)
- [日本語](https://itsakeyfut.github.io/cuno/ja/)

## Contributing

Contributions of every kind are welcome: build benchmarks, bug reports, security reports and more.
We'd especially love to hear from people who can take an issue all the way from discovery to pull request, and from anyone who shares cuno's vision and wants to help maintain it.

cuno takes cues from Rust's Cargo, but it's more than a Cargo clone. It's built for people who love C and C++, and for people whose job keeps them there, with developer experience first, always.
If you've felt the pain of C/C++ tooling, you're exactly who we're looking for.

The specifications in [`docs/en/specs/`](docs/en/specs/README.md) and the [website](https://itsakeyfut.github.io/cuno/) describe how cuno behaves.
Want a feel for it first? [`examples/`](examples/) has one small project per feature.

The terminal recording above is made with [VHS](https://github.com/charmbracelet/vhs) from WSL, running cuno on Windows: `vhs assets/demo-new-and-run.tape`.

## License

cuno is free and open source, dual-licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.

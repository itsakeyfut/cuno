<p align="center"><img src="assets/logo.svg" width="96" alt="cuno"></p>

<h1 align="center">cuno</h1>

<p align="center">
  <a href="https://crates.io/crates/cuno"><img src="https://img.shields.io/crates/v/cuno.svg" alt="Crates.io"></a>
  <a href="https://github.com/itsakeyfut/cuno/releases/latest"><img src="https://img.shields.io/github/v/release/itsakeyfut/cuno" alt="GitHub Release"></a>
  <a href="https://github.com/itsakeyfut/cuno/actions/workflows/ci.yml"><img src="https://github.com/itsakeyfut/cuno/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="#platforms-and-compilers"><img src="https://img.shields.io/badge/platform-Windows%20x64%20%7C%20Linux%20x64%20%7C%20macOS%20arm64-0078D6.svg" alt="Platform"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="License"></a>
</p>

cuno builds, runs, tests, formats and lints C and C++ from one `Cuno.toml`, the way Cargo does for Rust. There is no CMake to write, no `.clang-format` to keep, and the same settings mean the same thing on MSVC, Clang and GCC.

**Documentation: [English](https://itsakeyfut.github.io/cuno/) · [日本語](https://itsakeyfut.github.io/cuno/ja/)**

![cuno new, build, test and run in a terminal](assets/demo.gif)

## Install

**Windows**, in PowerShell:

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

**Linux and macOS**:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

`cuno self update` keeps it current. With Cargo, `cargo install --locked cuno` also works, and is updated by running it again. Where each installer puts cuno is in [INSTALL.md](INSTALL.md).

cuno uses the compiler already on the machine; `cuno doctor` says what it finds and what is missing.

## A first program

```sh
cuno new hello
cd hello
cuno run
```

`cuno new` writes a `Cuno.toml`, a `main` and a small function with its test beside it; `cuno test` runs that test. See [Getting started](https://itsakeyfut.github.io/cuno/guides/getting-started.html).

## What it does

- **Build and run** with incremental, parallel builds and `dev` / `release` profiles. [Building and running](https://itsakeyfut.github.io/cuno/guides/build-and-run.html)
- **One configuration file**: settings per OS, compiler and profile layer over `[build]`, and `warnings-as-errors = true` becomes `/WX` or `-Werror` for you. [Configuration](https://itsakeyfut.github.io/cuno/guides/configuration.html)
- **Tests with nothing to install**: write them beside the code or in `tests/`, in C or C++; each runs in its own process. [Testing](https://itsakeyfut.github.io/cuno/guides/testing.html)
- **Formatting and static analysis** with clang-format and clang-tidy, configured from `Cuno.toml`. [Formatting and static analysis](https://itsakeyfut.github.io/cuno/guides/fmt-and-lint.html)
- **Dependencies**: `cuno add sdl3` builds SDL3 from a recipe; cuno packages come from Git, a URL or a path, pinned in `Cuno.lock`. [Dependencies and recipes](https://itsakeyfut.github.io/cuno/guides/dependencies.html)
- **Settings for games**: no exceptions or RTTI, and the C runtime built into the executable. [Settings for game development](https://itsakeyfut.github.io/cuno/guides/game-development.html)

Coming from CMake, Visual Studio, ctest, vcpkg or Conan? [Migrating from other tools](https://itsakeyfut.github.io/cuno/guides/migration.html) shows, tool by tool, what you do in cuno instead.

## Platforms and compilers

cuno is made first for Windows, and runs on Windows x64, Linux x64 and macOS arm64.

| System | Compilers |
|---|---|
| Windows x64 | MSVC, clang, clang-cl, GCC (MinGW-w64) |
| Linux x64 | GCC, Clang |
| macOS arm64 | Apple Clang, LLVM's Clang |

[Compilers and toolchains](https://itsakeyfut.github.io/cuno/guides/compilers.html) says how to install each and how cuno picks one.

## Contributing and the specification

The specifications under [`docs/en/specs/`](docs/en/specs/README.md) decide how cuno behaves; the Japanese documents under [`docs/ja/`](docs/ja/) are their source of truth. [`examples/`](examples/) holds small projects, one per feature, built on every compiler in CI.

The terminal recording above is re-recorded on Linux with [VHS](https://github.com/charmbracelet/vhs): `vhs assets/demo.tape`.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.

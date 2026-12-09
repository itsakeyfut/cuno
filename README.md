# cuno

[![Crates.io](https://img.shields.io/crates/v/cuno.svg)](https://crates.io/crates/cuno)
[![GitHub Release](https://img.shields.io/github/v/release/itsakeyfut/cuno)](https://github.com/itsakeyfut/cuno/releases/latest)
[![CI](https://github.com/itsakeyfut/cuno/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/itsakeyfut/cuno/actions/workflows/ci.yml)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64%20%7C%20Linux%20x64%20%7C%20macOS%20arm64-0078D6.svg)](#installation)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

**Everything C/C++ development needs, in one tool.**

cuno brings package management, build management, toolchain management, and developer tools for C and C++ together under a single command.

```
cuno new mygame
cd mygame
cuno fmt
cuno lint
cuno test
cuno run
```

## Installation

cuno runs on Windows x64, Linux x64 and macOS arm64, and builds with the compilers already on the machine: MSVC, clang or clang-cl on Windows, GCC or Clang on Linux, Apple Clang or LLVM's Clang on macOS. `cuno doctor` says what it finds and what is missing.

Install with the script for your system (recommended; `cuno self update` keeps it current).

**Windows**, in PowerShell:

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

**Linux and macOS**:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

**With Cargo**: `cargo install --locked cuno` (updated by running it again, not by `cuno self update`).

Where each installer puts cuno, and the `PATH` and `CUNO_HOME` settings, are in [INSTALL.md](https://github.com/itsakeyfut/cuno/blob/main/INSTALL.md).

## Concept

- **Cargo as the model**
  - Commands, configuration, and output follow Cargo.
  - If you have used Cargo, you already know your way around.
  - cuno departs from Cargo only where C/C++ needs something different.
- **One config file, zero setup**
  - Everything lives in `Cuno.toml`.
  - A project created with `cuno new` builds without writing a single line of config.
  - Directory layout and coding rules are never forced on you.
- **Every major compiler, on equal terms**
  - GCC, Clang, and MSVC are all first-class. Windows is not an afterthought.
  - Settings like `warnings-as-errors = true` become each compiler's own flags.

See [docs/en/concept.md](docs/en/concept.md) for the full concept and design principles.

## Why

- Build configuration (CMakeLists.txt, `.cmake` files) is hard to read and scattered across many files.
- Starting a C/C++ project without an IDE is harder than it should be.
- Testing setups (ctest, GoogleTest, Catch2, ...) are fragmented.
- Compiler flags such as `-Werror` / `/WX` are not intuitive.
- Adding a library often means looking up hashes and wiring things up by hand.

cuno replaces CMake, Ninja, ctest, and hand-written `.clang-format` / `.clang-tidy` files with one `Cuno.toml`.

## Documentation

| Language | Contents | Concept | Roadmap | Specifications | Guides |
|---|---|---|---|---|---|
| English | [docs/en/index.md](docs/en/index.md) | [docs/en/concept.md](docs/en/concept.md) | [docs/en/roadmap.md](docs/en/roadmap.md) | [docs/en/specs/](docs/en/specs/README.md) | [docs/en/guides/](docs/en/guides/README.md) |
| 日本語 | [docs/ja/index.md](docs/ja/index.md) | [docs/ja/concept.md](docs/ja/concept.md) | [docs/ja/roadmap.md](docs/ja/roadmap.md) | [docs/ja/specs/](docs/ja/specs/README.md) | [docs/ja/guides/](docs/ja/guides/README.md) |

Coming from CMake, Visual Studio, ctest, clang-format, clang-tidy, vcpkg, Conan, Cargo, Premake, Meson or Bazel? The migration guide shows, tool by tool, what you did there and what you do in cuno.

The Japanese documents are the source of truth. The English version is a translation for public readers; if the two disagree, the Japanese version prevails.

## Examples

[`examples/`](examples/) holds small C and C++ projects, one per feature cuno supports today: a single file, several files and headers, several executables, `[[bin]]`, `include-dirs`, the language edition and the release profile, per-compiler flags, C inside a C++ package, `[fmt]` and `[lint]` for a package with vendored code, settings layered by OS and profile with warnings as errors and the static C runtime, a Windows system library, a GUI-subsystem executable, and static, shared and header-only libraries used through path dependencies. Each builds, checks, runs and lints on MSVC, Clang, clang-cl and GCC in CI, and is formatted in cuno's default style.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.

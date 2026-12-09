# Installing cuno

cuno runs on Windows x64, Linux x64 and macOS arm64 (Apple silicon). It
builds with the compilers already on the machine; `cuno doctor` says what it
finds and what is missing. The rules behind everything here are in
[distribution](docs/en/specs/distribution.md).

- [Windows](#windows)
- [Linux](#linux)
- [macOS](#macos)
- [With Cargo](#with-cargo)
- [A given version, or a release candidate](#a-given-version-or-a-release-candidate)
- [Updating and uninstalling](#updating-and-uninstalling)

## Windows

**What it needs.** Visual Studio's MSVC (the Build Tools with "Desktop
development with C++" are enough) or LLVM's clang and clang-cl. `cuno fmt`
and `cuno lint` use LLVM's clang-format and clang-tidy, 17 or later.

**With the installer.** In PowerShell:

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

It puts `cuno.exe` in `%USERPROFILE%\.cuno\bin` (or `%CUNO_HOME%\bin`),
checked against the release's SHA-256, and adds that folder to your user
`PATH`. Open a new terminal to use it.

**From a release.** Download `cuno-<version>-x86_64-pc-windows-msvc.zip`
from [Releases](https://github.com/itsakeyfut/cuno/releases), check it
against the `.sha256` beside it, unzip it, and put the folder holding
`cuno.exe` on your `PATH`:

```powershell
certutil -hashfile cuno-<version>-x86_64-pc-windows-msvc.zip SHA256
```

`cuno.exe` is not code-signed, so Windows SmartScreen may warn the first
time it runs.

## Linux

**What it needs.** GCC or Clang for x86_64 Linux (glibc), from your
distribution's packages; GCC is chosen when both are there. `cuno fmt` and
`cuno lint` use clang-format and clang-tidy, 17 or later. The installer
needs `curl`, `tar` and `sha256sum` (or `shasum`).

**With the installer.**

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

It puts `cuno` in `~/.cuno/bin` (or `$CUNO_HOME/bin`), checked against the
release's SHA-256, writes `~/.cuno/env`, which puts that folder first on
`PATH`, and adds one line reading it to each of `~/.profile`, `~/.bashrc`
and `~/.zshenv` that exists. Open a new terminal to use it.

cuno for Linux is one statically linked file, so it runs on any
distribution whatever its glibc version.

**From a release.** Download
`cuno-<version>-x86_64-unknown-linux-musl.tar.gz` from
[Releases](https://github.com/itsakeyfut/cuno/releases), check it, unpack
it, and put `cuno` on your `PATH`:

```sh
sha256sum -c cuno-<version>-x86_64-unknown-linux-musl.tar.gz.sha256
tar -xzf cuno-<version>-x86_64-unknown-linux-musl.tar.gz
```

## macOS

**What it needs.** Apple Clang, from Xcode's Command Line Tools
(`xcode-select --install`), or LLVM's Clang (`brew install llvm`, with
`$(brew --prefix llvm)/bin` on your `PATH`); Apple Clang is chosen by
default. `cuno fmt` and `cuno lint` use LLVM's clang-format and clang-tidy,
17 or later, which Homebrew's LLVM includes. cuno for macOS is arm64 (Apple
silicon); Intel Macs are not supported.

**With the installer.** The same command as on Linux:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

It installs and sets up `PATH` as on Linux.

**From a release.** Download `cuno-<version>-aarch64-apple-darwin.tar.gz`
from [Releases](https://github.com/itsakeyfut/cuno/releases), check it and
unpack it as on Linux (`shasum -a 256` in place of `sha256sum`). cuno is
not signed with an Apple Developer ID, so a file a browser downloaded is
blocked from starting until you remove its quarantine attribute:

```sh
xattr -d com.apple.quarantine cuno
```

The installer downloads with `curl`, which sets no such attribute.

## With Cargo

On any system with Rust:

```sh
cargo install --locked cuno
```

## A given version, or a release candidate

The installers take a version, which can be a release candidate
(`x.y.z-rc.n`); this is how to try one.

```powershell
# Windows: save the script, then run it with -Version.
irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 -OutFile install.ps1
powershell -ExecutionPolicy Bypass -File install.ps1 -Version 0.5.0-rc.1
```

```sh
# Linux and macOS
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh -s -- --version 0.5.0-rc.1
```

## Updating and uninstalling

```sh
cuno self update      # to the latest release
cuno self uninstall   # removes cuno's home, and an installer's cuno and PATH entry
```

How cuno was installed is told by where it is:

- **By the installer**: `cuno self update` replaces it, and
  `cuno self uninstall` removes it with its home and `PATH` entry.
- **With Cargo**: update with `cargo install --locked cuno` and remove with
  `cargo uninstall cuno`; `cuno self uninstall` removes only cuno's home.
- **Unpacked by hand**: cuno does not rewrite itself; install the new
  version the same way, or switch to the installer.

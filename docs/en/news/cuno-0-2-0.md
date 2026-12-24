# cuno 0.2.0

*2026-11-29 · Release*

![cuno 0.2.0](../../../assets/news/thumbnail.svg)

Would you like to use cuno with GCC, not just MSVC and clang? Starting with 0.2.0, you can! It comes just three days after 0.1.0, but it is a big step.

With this release, **GCC** joins MSVC, clang and clang-cl. And cuno can now **install, update and remove itself**.

## GCC is here

From the very beginning, cuno has cared about "treating every major compiler the same way". 0.1.0 started with MSVC and LLVM on Windows, but with GCC still missing, I could not say that promise was kept.

0.2.0 finds GCC from MinGW (UCRT64) on Windows, and you can choose it with `--compiler gcc`.

```sh
cuno run --compiler gcc
```

<video src="../../../assets/news/cuno-0-2-0/run-gcc.webm" autoplay loop muted playsinline></video>

`cuno build`, `run`, `test`, `lint` and `doctor` all work with GCC as they are. It is fine even if the project's path contains non-ASCII characters, such as Japanese. `warnings-as-errors = true` in the configuration file is passed to MSVC as `/WX` and to GCC as `-Werror`. The compiler may change, but the configuration you write does not.

## Which compiler to use

`cuno toolchain list` lists the compilers and tools cuno found on your machine.

```sh
cuno toolchain list
```

<video src="../../../assets/news/cuno-0-2-0/toolchain-list.webm" autoplay loop muted playsinline></video>

You can set the compiler you normally use with `cuno toolchain default`.

```sh
cuno toolchain default clang
```

<video src="../../../assets/news/cuno-0-2-0/toolchain-default.webm" autoplay loop muted playsinline></video>

This setting is written to your user-level configuration file, so there is no need to write it again for each project.

## The configuration file is now `Cuno.toml`

I renamed the configuration file to `Cuno.toml`. Like `Cargo.toml`, its name starts with a capital letter. On Windows, the old `cuno.toml` is still read as it is.

## Turn an existing directory into cuno as it is

`cuno init` turns the directory you are in into a cuno package.

```sh
cuno init
```

<video src="../../../assets/news/cuno-0-2-0/init.webm" autoplay loop muted playsinline></video>

If you already have code in `src/main.cpp`, cuno writes only `Cuno.toml`, and you can `cuno run` right away. It never overwrites the files you already have.

## cuno in a single command

Installing cuno now takes a single line of PowerShell.

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

The downloaded file is checked against the SHA-256 attached to the release before it is put in place. Once it is installed, cuno takes care of itself from then on.

```sh
cuno self update      # update to the latest published version
cuno self uninstall   # remove cuno
```

Before each release, I decided to publish a release candidate (`x.y.z-rc.n`) as a GitHub pre-release. You can try one by specifying it with the installer's `-Version`. The usual one-line install and `cuno self update` never install a release candidate.

## More guides

I added guides to the documentation.

- **Per-compiler guides**: how to install MSVC, Clang and GCC, and how they differ
- **Migrating from other tools**: how to do with cuno what you did with CMake, Visual Studio, ctest and clang-format
- **Settings for game development**: settings games often choose, such as turning off exceptions and RTTI, or linking the C runtime into the executable

I also added more sample projects (`examples/`) and split them into C and C++. Every one of them is built and run with every compiler on CI.

## What's next

In the next version, cuno will finally handle libraries.

- **Library projects**: `[lib]` and `cuno new --lib` will let you create static, shared and header-only libraries.
- **Dependencies**: you will write dependencies in `[dependencies]` by Git or URL, and manage them with `cuno add`, `remove`, `update`, `tree` and `fetch`.
- **`Cuno.lock`**: no need to look up hashes yourself; cuno fetches and records them. Whenever you build, the same versions are used.

The goal is to turn "adding a library", the most tedious part of C/C++, into a single line: `cuno add`.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.1.0...v0.2.0) lets you follow every commit and the PRs linked to it.

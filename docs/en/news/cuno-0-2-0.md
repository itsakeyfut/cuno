# cuno 0.2.0

*2026-11-29 · Release*

![cuno 0.2.0](../../../assets/news/thumbnail.svg)

Would you like to use cuno with GCC, not just MSVC and clang? Starting with 0.2.0, you can! It comes just three days after 0.1.0, but it is a big step.

With this release, **GCC** joins MSVC, clang and clang-cl. And cuno can now **install, update and remove itself**.

This post goes through what has changed since 0.1.0, one thing at a time and in detail. What was already there in 0.1.0 is covered in the [0.1.0 post](cuno-0-1-0.md).

## GCC is here

From the very beginning, cuno has cared about "treating every major compiler the same way". 0.1.0 started with MSVC and LLVM on Windows, but with GCC still missing, I could not say that promise was kept.

0.2.0 finds GCC from MinGW-w64 (UCRT64) on Windows, and you can choose it with `--compiler gcc`.

```sh
cuno run --compiler gcc
```

<video src="../../../assets/news/cuno-0-2-0/run-gcc.webm" autoplay loop muted playsinline></video>

`cuno build`, `run`, `check`, `test`, `lint` and `doctor` all work with GCC as they are. It is fine even if the project's path contains non-ASCII characters, such as Japanese. GCC does not use the MSVC toolset, so it works without Visual Studio.

### Installing GCC

Install [MSYS2](https://www.msys2.org/), then install the UCRT64 GCC from the MSYS2 shell.

```sh
pacman -S mingw-w64-ucrt-x86_64-gcc
```

- GCC 10 or later is required. `edition = "c++23"` needs GCC 11 or later.
- cuno looks for GCC in this order: the location written in `[toolchain.paths] gcc`, `PATH`, and the standard MSYS2 locations (`C:\msys64\ucrt64\bin`, `C:\msys64\mingw64\bin`). Among the usable ones, it picks the newest.
- Only a GCC whose C runtime is UCRT is used. If only an MSVCRT GCC, such as MSYS2's mingw64, is found, cuno reports an error and tells you to install the UCRT64 GCC.
- `g++` is taken from the same directory as the `gcc` in use.

### Settings and GCC flags

The settings in `Cuno.toml` work for GCC in the same way. The tables in the 0.1.0 post gain a GCC column.

| Setting | GCC |
|---|---|
| `edition` `c++17` / `c++20` / `c++23` | `-std=c++17` / `-std=c++20` / `-std=c++23` (GCC 11 or later) |
| `edition` `c11` / `c17` / `c23` | `-std=c11` / `-std=c17` / `-std=c2x` |
| `warnings` `default` / `all` / `pedantic` | None / `-Wall -Wextra` / `-Wall -Wextra -Wpedantic` |
| `warnings-as-errors = true` | `-Werror` |
| `defines` | `-D<definition>` |
| `include-dirs` | `-I<path>` |
| `exceptions = false` | `-fno-exceptions` |
| `rtti = false` | `-fno-rtti` |
| `opt-level` `0` / `1` / `2` / `3` / `"s"` | `-O0` / `-O1` / `-O2` / `-O3` / `-Os` |
| `debug-info = true` | `-g` |
| `debug-assertions = false` | `-DNDEBUG` |
| `lto = true` | `-flto -ffat-lto-objects` (link with `-flto=auto`) |
| `links` | `-l<name>` |
| `lib-dirs` | `-L<path>` |
| `subsystem = "console"` / `"windows"` | `-mconsole` / `-mwindows` |
| `link-flags` | Each one as `-Xlinker <flag>`, at the end |

Only `runtime` works a little differently with GCC. The MinGW GCC runtime (libgcc, libstdc++ and winpthread) is built into the executable whether you choose `dynamic` or `static`. The resulting executable runs without the MinGW DLLs next to it. The C runtime (UCRT) is the one that ships with Windows.

The details of each GCC flag are in the GCC documentation.

- [Warning options (-Wall, -Wextra, -Wpedantic, -Werror)](https://gcc.gnu.org/onlinedocs/gcc/Warning-Options.html)
- [C dialect (-std)](https://gcc.gnu.org/onlinedocs/gcc/C-Dialect-Options.html), [C++ dialect (-std, -fno-rtti)](https://gcc.gnu.org/onlinedocs/gcc/C_002b_002b-Dialect-Options.html)
- [Optimization (-O, -flto)](https://gcc.gnu.org/onlinedocs/gcc/Optimize-Options.html), [Debugging information (-g)](https://gcc.gnu.org/onlinedocs/gcc/Debugging-Options.html)
- [Preprocessor (-D)](https://gcc.gnu.org/onlinedocs/gcc/Preprocessor-Options.html), [Directories (-I, -L)](https://gcc.gnu.org/onlinedocs/gcc/Directory-Options.html), [Linking (-l, -static-libgcc)](https://gcc.gnu.org/onlinedocs/gcc/Link-Options.html)
- [Windows options (-mconsole, -mwindows)](https://gcc.gnu.org/onlinedocs/gcc/x86-Windows-Options.html)
- [Code generation (-fno-exceptions)](https://gcc.gnu.org/onlinedocs/gcc/Code-Gen-Options.html)

You can now write `"gcc"` in `[toolchain] compiler`, `--compiler` and `CUNO_COMPILER`, and `gcc` in `[toolchain.version]` and `[build.<compiler>]`.

```toml
[toolchain.version]
gcc = ">=13"

[build.gcc]
flags = ["-Wshadow"]
```

## Which compiler to use: `cuno toolchain`

`cuno toolchain list` lists the compilers and tools cuno found.

```sh
cuno toolchain list
```

<video src="../../../assets/news/cuno-0-2-0/toolchain-list.webm" autoplay loop muted playsinline></video>

- It prints one line per kind (in the order `msvc`, `clang`, `clang-cl`, `gcc`, `clang-format`, `clang-tidy`), with the version and location of the one that would be used if that kind were chosen.
- The line of the compiler that would be selected ends with `(selected: <reason>)`. The reason is `CUNO_COMPILER`, the configuration file that chose it, or `automatic selection`.
- A tool that is not found shows `not found`, and one that is found but cannot be used shows `not usable: <reason>`.
- It works outside a project too. As long as it can print the list, the exit code is 0, even if nothing is found.

You can set the compiler you normally use with `cuno toolchain default <compiler>`.

```sh
cuno toolchain default clang
```

<video src="../../../assets/news/cuno-0-2-0/toolchain-default.webm" autoplay loop muted playsinline></video>

- It rewrites only `[toolchain] compiler` in your user-level `~/.cuno/config.toml`. The other lines and comments in the file are left as they are.
- Where a project's settings (`Cuno.toml` or `.cuno/config.toml`) choose a different compiler, it still writes the setting, and warns that the project's choice is used there.
- If that compiler is not found on this machine, it still writes the setting, and warns with instructions for installing it.

## The configuration file is now `Cuno.toml`

I renamed the project configuration file to `Cuno.toml`. Like `Cargo.toml`, its name starts with a capital letter.

- On Windows, the file system does not distinguish upper and lower case, so the old `cuno.toml` is still read as it is.
- On a case-sensitive file system, if there is no `Cuno.toml` and only a name such as `cuno.toml` exists, cuno stops looking for the project there and reports an error that tells you to fix the name. This keeps cuno from silently using a different project in a directory further up.
- The lock file it generates is named `Cuno.lock` too.

## Turn an existing directory into cuno as it is: `cuno init`

`cuno init [path]` turns an existing directory into a cuno package (without a path, the directory you are in).

```sh
cuno init
```

<video src="../../../assets/news/cuno-0-2-0/init.webm" autoplay loop muted playsinline></video>

The options are the same as for `cuno new` (`--lang`, `--edition`, `--name`, `--vcs`). What it writes depends on what the directory contains.

| In the directory | What it writes |
|---|---|
| `src/` has an entry point for an executable (`src/main.*` or a source directly under `src/bin/`) | Only `Cuno.toml` |
| There are no C/C++ sources at all | `Cuno.toml`, plus the same `src/main.*` and `src/calc.*` as `cuno new` |
| There are sources, but only outside `src/`, or `src/` has no entry point | Nothing; it reports an error (telling you what to put where) |

- Without `--lang` and `--edition`, the language is decided from the sources in `src/`. If there is even one C++ source, it is C++; if there are only `.c` files, it is C.
- **It never overwrites existing files.** If a file it would write already exists, it writes nothing and reports an error.
- `.gitignore` is the one exception: if it already exists, the missing lines (such as `target/`) are appended to the end.
- In a directory that already has a `Cuno.toml`, it is an error.

## cuno in a single command

Installing cuno now takes a single line of PowerShell.

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

The installer does the following:

1. It looks up the latest release, downloads the zip and its `.sha256`, and checks the SHA-256. If they do not match, it stops without putting anything in place.
2. It puts `cuno.exe` in `%USERPROFILE%\.cuno\bin`. If `CUNO_HOME` is set, it puts it in `<CUNO_HOME>\bin` instead.
3. It appends that folder to the end of your user `PATH`. `cuno` is available in any terminal you open afterwards.

When you run a saved `install.ps1`, you can pass arguments too.

- `-Version <x.y.z>`: chooses the version to install. Release candidates (`x.y.z-rc.n`) can be chosen too.
- `-Releases <URL>`: changes where releases are fetched from (an internal mirror, for example). Only `https://` and `file://` are accepted.

Once it is installed, cuno takes care of itself from then on.

### `cuno self update`

```sh
cuno self update
```

- It looks up the latest release, and if it is newer than the running cuno, downloads the zip and its `.sha256`, checks them, and replaces `cuno.exe`.
- If the running cuno is already the latest, it prints `Unchanged cuno 0.2.0 is the latest release` and does nothing. It never goes back to an older version.
- It does not update a cuno installed with `cargo install`. Instead, it tells you to run `cargo install --locked cuno` again.

```
 Downloading cuno 0.2.0
     Updated cuno 0.1.0 -> 0.2.0
```

### `cuno self uninstall`

```sh
cuno self uninstall
```

- It removes the cuno home directory (`~/.cuno`, which holds the settings and the extracted bundled headers) and, if cuno was installed with the installer, the `PATH` entry too. It does not touch anything inside your projects (`.cuno/`, `target/`).
- Before removing anything, it lists what it will remove and asks `Continue? [y/N]`. With `-y` (`--yes`), it does not ask.
- If the cuno home directory points at the root of a drive or at the home directory itself, or is a link, it removes nothing and reports an error.

### Release candidates

Before each release, I decided to publish a release candidate (`x.y.z-rc.n`) as a GitHub pre-release. You can try one by specifying it with the installer's `-Version`. The usual one-line install and `cuno self update` never install a release candidate.

## Other changes

- **The `cuno new` sample**: its output now matches the language standard. C++17 and C++20 use `std::cout`, C++23 uses `std::println`, and C uses `printf`.

  ```cpp
  #include <print>

  #include "calc.h"

  int main() {
      std::println("1 + 2 = {}", add(1, 2));
      return 0;
  }
  ```

- **`cuno lint`** accepts `--target-dir` and `-j`, like the build commands (`--target` is reserved; specifying it is an error).
- **`cuno fmt`** does not run a clang-format written in `[toolchain.paths]` of the project's `.cuno/config.toml`. It uses only the user's settings and the one found automatically. This is so that formatting someone else's repository just to check it never runs a program that repository provided. If the project names a different clang-format, it prints a warning.
- **Paths that are too long**: if you try to build into a path longer than Windows can handle (more than 259 characters), cuno stops before compiling anything and tells you to use an output directory with a shorter path. Each compiler used to fail partway through in its own way; now every compiler fails the same way.
- Output directory paths starting with `\\?\` work too.
- If a package contains another package (a directory with a `Cuno.toml`), `build`, `fmt` and `lint` all treat its contents as a separate package.
- A test registered twice from the same location within one translation unit is an error.
- Tool output quoted inside an error is cut down to a few lines by one common rule.

## More guides

I added guides to the documentation.

- **Per-compiler guides**: how to install MSVC, Clang and GCC, and how they differ
- **Migrating from other tools**: how to do with cuno what you did with CMake, Visual Studio, ctest and clang-format
- **Settings for game development**: settings games often choose, such as turning off exceptions and RTTI, or linking the C runtime into the executable

I also added more sample projects (`examples/`) and split them into C and C++. Every one of them is built and run with every compiler on CI.

## What to do when upgrading

Here is what to do when upgrading from 0.1.0 to 0.2.0.

- **Rename the configuration file to `Cuno.toml`.** On Windows, `cuno.toml` still works, but I recommend renaming it now, ready for the day you take the project to Linux or macOS.

  ```sh
  git mv cuno.toml Cuno.toml
  ```

- **If you installed with Cargo, add `--locked`.** This installs cuno with the same dependency versions it was tested with.

  ```sh
  cargo install --locked cuno
  ```

- If you installed 0.1.0 by hand from the zip, reinstall it with the PowerShell line above, and from then on you can update with `cuno self update`.

## What's next

In the next version, cuno will finally handle libraries.

- **Library projects**: `[lib]` and `cuno new --lib` will let you create static, shared and header-only libraries.
- **Dependencies**: you will write dependencies in `[dependencies]` by Git or URL, and manage them with `cuno add`, `remove`, `update`, `tree` and `fetch`.
- **`Cuno.lock`**: no need to look up hashes yourself; cuno fetches and records them. Whenever you build, the same versions are used.

The goal is to turn "adding a library", the most tedious part of C/C++, into a single line: `cuno add`.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.1.0...v0.2.0) lets you follow every commit and the PRs linked to it.

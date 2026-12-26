# Compiler guide

This page covers MSVC (cl), Clang (clang and clang-cl) and GCC (MinGW-w64), the compilers cuno can use on Windows: for each one, how to install it so cuno finds it, how to tell cuno where it is, and how it differs from the others. Whichever you use, `Cuno.toml` is written the same way.

## No need to write flags per compiler

Settings such as warnings are written in `Cuno.toml` in a form that does not depend on the compiler.

```toml
# Cuno.toml
[build]
warnings = "all"
warnings-as-errors = true
```

cuno passes `/W4 /WX` to MSVC and clang-cl, and `-Wall -Wextra -Werror` to clang and GCC. Optimisation, debug info and the C++ standard work the same way: one setting becomes flags in the form the selected compiler takes ([Build specification](../specs/build.md#compiling)).

### Switching compilers

In CMake, you generate a separate build directory again.

```sh
cmake -S . -B build-clang -T ClangCL
cmake --build build-clang
```

In cuno, you choose it with `--compiler`.

```sh
cuno build --compiler clang-cl
```

To keep using that compiler from now on, put it in `[toolchain] compiler` in `Cuno.toml` (next section). Switching compilers changes the command lines, so cuno rebuilds what they affect and does not use objects made by the previous compiler ([Build specification](../specs/build.md#deciding-what-changed)).

## Which compiler is used

When nothing is specified, cuno uses MSVC on Windows. To change it, use any of the following; earlier entries win ([Toolchain specification](../specs/toolchain.md#selection)).

1. The command's `--compiler`
2. The environment variable `CUNO_COMPILER`
3. `[toolchain] compiler` in the project's `.cuno/config.toml`
4. `[toolchain] compiler` in `Cuno.toml`
5. `[toolchain] compiler` in the user-level `config.toml`
6. Automatic selection (MSVC on Windows)

```toml
# Cuno.toml
[toolchain]
compiler = "clang-cl"   # msvc / clang / clang-cl / gcc
```

- `cuno toolchain list` lists the compilers found, and marks the one a build where it is run would select ([Commands specification](../specs/commands.md#cuno-toolchain-list)).

  ```text
  msvc          19.52.37029  C:\Program Files\Microsoft Visual Studio\18\Community\VC\Tools\MSVC\14.52.37025\bin\Hostx64\x64\cl.exe  (selected: automatic selection)
  clang         22.1.8       C:\Program Files\LLVM\bin\clang.exe
  clang-cl      22.1.8       C:\Program Files\LLVM\bin\clang-cl.exe
  gcc           16.2.0       C:\msys64\ucrt64\bin\gcc.exe
  clang-format  22.1.8       C:\Program Files\LLVM\bin\clang-format.exe
  clang-tidy    22.1.8       C:\Program Files\LLVM\bin\clang-tidy.exe
  ```

- `cuno doctor --compiler <name>` diagnoses whether that compiler can build, and gives a fix for each problem ([Commands specification](../specs/commands.md#cuno-doctor)). After installing a compiler, check with this first.
- `cuno toolchain default <name>` writes the default compiler for all of your projects into the user-level `config.toml` ([Commands specification](../specs/commands.md#cuno-toolchain-default-compiler)). If a project selects a compiler in `Cuno.toml`, that one takes precedence.

## Specifying the location and version

### Location (`[toolchain.paths]`)

cuno looks for compilers in the usual places, so usually nothing needs to be written. To use one installed somewhere else, write its location in a per-machine settings file (the project's `.cuno/config.toml` or the user-level `config.toml`) ([Configuration files specification](../specs/manifest.md#toolchainpaths)). Do not write it in `Cuno.toml`.

- Reason: locations differ from machine to machine.

```toml
# .cuno/config.toml
[toolchain.paths]
msvc = "C:/Program Files/Microsoft Visual Studio/18/Community"   # Visual Studio installation directory
clang = "C:/LLVM/bin/clang.exe"
clang-cl = "C:/LLVM/bin/clang-cl.exe"
gcc = "C:/msys64/ucrt64/bin/gcc.exe"
```

- For `msvc`, write the installation directory of Visual Studio (or Build Tools), not cl.exe.
  - Reason: cuno assembles the environment from there.
- Only what you write is used, even when a newer one exists elsewhere.
- If what you wrote cannot be used (the file does not exist, the version is too old, clang-cl is written for `clang`, and so on), it is an error that names that setting ([Toolchain specification](../specs/toolchain.md#llvm-clang--clang-cl--clang-format--clang-tidy)).

### Version (`[toolchain.version]`)

Write the compiler versions the project needs in `Cuno.toml` ([Configuration files specification](../specs/manifest.md#toolchainversion)).

```toml
[toolchain.version]
msvc = ">=19.37"   # cl.exe version
clang = ">=18"
gcc = ">=13"
```

- Only the constraint for the compiler actually used is checked. Switching to another compiler with `--compiler` does not fail on an unrelated constraint.
- When several installations of the same compiler exist, the newest one that satisfies the constraint is selected. Previews and prereleases are not selected ([Toolchain specification](../specs/toolchain.md#selection)).
- Write the MSVC version as the cl.exe version (`19.37` and so on), not the Visual Studio product version (`17.7` and so on).

### Minimum versions

| Compiler | Minimum version | Needed for `c-std` / `cxx-std` |
|---|---|---|
| MSVC | cl.exe 19.29 (VS 2019 16.11) | `c++23` needs cl 19.52 or later, `c23` needs cl 19.37 or later |
| Clang | 17, and one that the MSVC standard library in use accepts | — |
| GCC | 10 | `c++23` needs GCC 11 or later |

If the version is too old, it is an error before the build, showing the version needed ([Toolchain specification](../specs/toolchain.md#minimum-compiler-versions)).

## What is the same for every compiler

**Environment variables that the compiler or linker reads by itself are not used.** The following environment variables are removed from the environment of builds, the standard library check, `cuno doctor`, and GCC and LLVM detection.

| Environment variable | Read by |
|---|---|
| `CL` / `_CL_` | cl and clang-cl |
| `LINK` / `_LINK_` | link.exe and lld-link |
| `CCC_OVERRIDE_OPTIONS` | clang and clang-cl |
| `CPATH` / `C_INCLUDE_PATH` / `CPLUS_INCLUDE_PATH` | Clang and GCC |
| `LIBRARY_PATH` / `GCC_EXEC_PREFIX` / `COMPILER_PATH` | GCC |
| `DEPENDENCIES_OUTPUT` / `SUNPRO_DEPENDENCIES` / `GCC_COMPARE_DEBUG` | GCC |

Build commands warn about each one that was set.

- Reason: so that flags that never appear on a command line do not produce a build that differs from `Cuno.toml`.

Write flags in `Cuno.toml` ([Toolchain specification](../specs/toolchain.md#how-it-is-resolved)).

**On Linux, choosing mold or lld makes linking faster.** Write `linker = "mold"` (or `"lld"`) in `[platform.linux.build]` in `Cuno.toml`, and GCC and Clang links use it. In a build after editing one source, the link takes most of the time, so the bigger the program, the bigger the difference. mold works with GCC 12.1 or later or with Clang, and on Ubuntu `sudo apt install mold` installs it. When it is not installed, cuno reports an error. mold and lld differ from GNU `ld` in things such as how static libraries are searched, so being installed is not enough for cuno to use them ([Build specification](../specs/build.md#the-linker-on-linux)).

## MSVC (cl)

The compiler used on Windows when nothing is selected.

### Installing

- Install **Build Tools for Visual Studio** with the **"Desktop development with C++"** workload (https://visualstudio.microsoft.com/visual-cpp-build-tools/ ). Installing the same workload into Visual Studio itself works too.
- cuno finds Visual Studio with vswhere and assembles the environment (`INCLUDE`, `LIB`, `PATH` and so on) itself. There is no need to open a Developer Command Prompt, and `vcvars64.bat` is not run ([Toolchain specification](../specs/toolchain.md#environment-resolution-on-windows)).
- To check: `cuno doctor --compiler msvc`.

There is no step to set up the environment with vcvars64.bat; run `cuno build` from an ordinary terminal.

```bat
:: Before: set up the environment (Developer Command Prompt or vcvars64.bat) first
call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"
cl /EHsc /W4 src\main.cpp

:: cuno: straight from an ordinary terminal
cuno build
```

### How it differs from the other compilers

- **`cuno check` compiles the same way as a build** (it only skips linking). This makes `check` slower than with clang and clang-cl, but the objects it produces are used as they are by the build that follows ([Build specification](../specs/build.md#always-on-flags)).
  - Reason: cl's syntax check (`/Zs`) does not produce diagnostics that come from the code generation stage, such as a function that returns no value, so `check` would report success and the build would then fail.
- **Even with `exceptions = false`, cl cannot detect a `throw` with no `try`.** cuno raises cl's warnings for exceptions being turned off to errors to stop `try` / `catch`, but a `throw` with no `try` is something no flag makes cl detect ([Build specification](../specs/build.md#rationale)).
- **The difference between `warnings = "pedantic"` and `"all"` is small.**
  - Reason: with cl, the standard selection for C++20 and later and for C already includes `/permissive-`.
- **The linker is `link.exe`.** With `debug-info = true` and `opt-level = 0` (the `dev` default), it links incrementally (`/INCREMENTAL`), rewriting the previous executable to link faster. A `.ilk` appears beside the executable. A DLL's link, an optimized profile, coverage tests, AddressSanitizer, LTO and any `link-flags` turn it off. When a static library it links changed, the link is a full one ([Build specification](../specs/build.md#incremental-linking)).

### What it cannot do

- cuno does not assemble the headers and libraries of the .NET Framework SDK (`metahost.h`, `mscoree.lib` and so on), nor the environment needed by C++/CLI (`/clr`) and C++/CX (`/ZW`) ([Toolchain specification](../specs/toolchain.md#how-it-is-resolved)).

## Clang (clang / clang-cl)

Clang on Windows builds with the same ABI as MSVC (target `x86_64-pc-windows-msvc`), so it can be linked together with libraries built with MSVC. It comes under two names, so pick whichever flag style you already know.

| | Flag style | `[build.<compiler>]` key |
|---|---|---|
| `clang` | GCC style (`-O2`, `-Wall`) | `[build.clang]` |
| `clang-cl` | MSVC style (`/O2`, `/W4`) | `[build.clang-cl]` |

### Installing

- Install the **LLVM release for Windows** with the official installer (https://github.com/llvm/llvm-project/releases ). In the default location (`%ProgramFiles%\LLVM\bin`), it is found without adding it to `PATH`.
- The Clang bundled with Visual Studio (`VC\Tools\Llvm\x64\bin`) is found too ([Toolchain specification](../specs/toolchain.md#llvm-clang--clang-cl--clang-format--clang-tidy)).
- **Visual Studio (or Build Tools) is needed too.** Install the same thing as for MSVC above.
  - Reason: Clang on Windows uses MSVC's headers and libraries and the Windows SDK.
- To check: `cuno doctor --compiler clang`, or `--compiler clang-cl`. If Clang can be used, the line `Accepted by the MSVC standard library` is shown for a C++ project and outside any project.
- A Clang whose default target is not MSVC (`*-windows-msvc`), such as a Clang for MinGW, is not used.
  - Reason: it cannot be linked together with MSVC.

### How it differs from the other compilers

- **Which Clang can be used is decided by the Visual Studio version.** The MSVC standard library rejects a Clang older than the version it requires with an error (STL1000), and that lower bound rises as Visual Studio is updated (for example, MSVC 14.52 requires Clang 22). cuno asks the standard library itself before the build, and stops if the Clang is not accepted ([Toolchain specification](../specs/toolchain.md#minimum-compiler-versions)).

  ```text
  error: clang 20.1.8 is not accepted by the MSVC standard library in use (STL1000)
  help: install Clang 22 or newer, or select another compiler
  ```

  After updating Visual Studio, you may have to update LLVM as well. For a C-only project, this check is not made.
- **Clang uses one MSVC toolset as well.** It is the one with the newest cl among the complete, non-preview Visual Studio toolsets.
  - `[toolchain.version] msvc` is checked only when MSVC is selected, so it does not constrain the toolset Clang uses.
  - Writing `[toolchain.paths] msvc` limits the Visual Studio that Clang uses to that one as well ([Toolchain specification](../specs/toolchain.md#selection), [Configuration files specification](../specs/manifest.md#toolchainpaths)).
- **The linker is `lld-link`** (bundled with LLVM).
- **`warnings = "pedantic"` can flag Windows SDK headers.** It warns about `__uuidof`, used by `IID_PPV_ARGS` and others, as an extension, so combined with `warnings-as-errors` it becomes an error. cl does not flag it ([Build specification](../specs/build.md#rationale)).
- **Mixing up `clang` and `clang-cl` in `[toolchain.paths]` is an error.**
  - Reason: even though they are the same executable, its behaviour changes with its name, so it would be given flags in the other style ([Toolchain specification](../specs/toolchain.md#llvm-clang--clang-cl--clang-format--clang-tidy)).

## GCC (MinGW-w64)

cuno uses MSYS2's UCRT64 GCC (target `x86_64-w64-mingw32`). It does not use the MSVC toolset, so **it can be used without Visual Studio**.

### Installing

- Install **MSYS2** (https://www.msys2.org/ ), then install the UCRT64 GCC from an MSYS2 shell.

  ```sh
  pacman -S mingw-w64-ucrt-x86_64-gcc
  ```

- In the default location (`C:\msys64\ucrt64\bin`), it is found without adding it to `PATH` ([Toolchain specification](../specs/toolchain.md#mingw-gcc)).
- To check: `cuno doctor --compiler gcc`.
- **A GCC whose C runtime is MSVCRT** (MSYS2's mingw64, older distributions) is not used. If only such a GCC exists, it is an error, with guidance to install the UCRT64 GCC.

### How it differs from the other compilers

- **GCC's runtime is always built into the executable.** GCC's runtime (`libgcc`, `libstdc++`) and the threading library (`winpthread`) are linked statically, and the C runtime (UCRT) is the one in Windows.
  - Reason: Windows does not ship these DLLs, so without building them in, the executable would not start outside cuno.
- **`runtime = "static"` and `"dynamic"` behave the same.**
  - Reason: MinGW cannot link UCRT statically ([Build specification](../specs/build.md#rationale)).
- **Libraries written in `links` are not made static.** cuno links whatever `ld` finds, so, for example, `links = ["pthread"]` links `libpthread.dll.a`, and the executable built needs `libwinpthread-1.dll`.
- **For C++ with GCC 14 or later, `libstdc++exp` is linked too.**
  - Reason: MinGW's libstdc++ keeps the part of C++23's `std::print` / `std::println` that writes to the terminal in this library.
  - It also makes `std::stacktrace` and others linkable.
- **`cuno check` compiles the same way as a build** (as with MSVC).
  - Reason: diagnostics such as out-of-bounds array accesses (`-Warray-bounds`) only come from the optimisation stage.
- **`lto = true` makes compiling slower.**
  - Reason: cuno adds `-ffat-lto-objects` so that diagnostics from the optimisation stage still appear with LTO.
- **`subsystem = "windows"` is `-mwindows`**, and no entry point needs to be specified.
- **`exceptions = false` is only `-fno-exceptions`.** With that alone, GCC's standard library uses its non-throwing implementation (the MSVC standard library's macro `_HAS_EXCEPTIONS` is not defined).
- **`g++` is taken from the same directory as the `gcc` in use.** There is no setting to give the location of `g++` separately ([Toolchain specification](../specs/toolchain.md#mingw-gcc)).
- **GCC's DLLs are not added to the environment of the executables you build.** cuno adds GCC's directory to `PATH` only when it starts GCC.
  - Reason: so that an executable that needs those DLLs does not work only inside cuno.

### Non-ASCII paths

MinGW's assembler (`as`) and linker (`ld`) run in the ANSI code page, so they cannot open files whose paths are not ASCII. cuno makes building possible even in a directory with a Japanese name, for example by passing paths inside the project as relative paths. When a non-ASCII path would still have to be passed, it is an error before compiling, showing that path ([Toolchain specification](../specs/toolchain.md#mingw-gcc)).

| Case | What to do |
|---|---|
| The output directory (`target-dir`) path is not ASCII, even after cuno makes it relative to the root when it is inside the project (outside the project, as it is) | Build into an ASCII directory (`--target-dir`, `CUNO_TARGET_DIR`, `[build] target-dir`). |
| The path of a `lib-dirs` directory is not ASCII even after cuno makes it relative to the project root | Put the library in an ASCII directory. Only when linking (anything other than `cuno check`). |
| The executable name taken from a file name in `src/bin/` is not ASCII | Rename it to an ASCII name, or write it in `[[bin]]` with an ASCII name. Only when linking a program (`cuno build`, `cuno run`). |
| The temporary directory (`TMP`, or `TEMP` if that is not set) is not ASCII, has no short 8.3 name, and either LTO is used or the path cannot be represented in the ANSI code page | Set `TMP` and `TEMP` to an ASCII directory. Only when linking. |

Even when the temporary directory is not ASCII, cuno uses its short name if it has one. If it has no short name and the path can be represented in the ANSI code page (such as a Japanese user name on a Japanese edition of Windows), ordinary linking succeeds, so cuno does not stop.

However, if the link command line is very long (around 30,000 characters), linking fails with an `ld` error about a garbled path. There is no reliable way to check for that in advance, so cuno does not stop in this case either.

## fmt and lint

`cuno fmt` and `cuno lint` use LLVM's clang-format and clang-tidy whichever compiler is selected ([Development tools specification](../specs/dev-tools.md)). Even for a project built only with MSVC or GCC, install LLVM to use fmt and lint.

The minimum version of clang-format and clang-tidy is 17 ([Development tools specification](../specs/dev-tools.md#tool-versions)). In a C++ project with MSVC or Clang selected, the standard library check above applies to clang-tidy too ([Toolchain specification](../specs/toolchain.md#minimum-compiler-versions)).

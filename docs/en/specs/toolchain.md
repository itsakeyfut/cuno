# Toolchain

This page defines the compilers cuno supports, and how they are detected and selected, their minimum versions and version pinning. It also defines how cuno builds the MSVC environment on Windows, and the steps for adding a compiler.

## Supported compilers

All three major families are supported.

| Family | Compilers |
|---|---|
| GCC family | GCC, MinGW-w64 |
| Clang family | Clang, clang-cl, Apple Clang, Emscripten (not implemented), Android NDK (not implemented), Intel oneAPI (icx) (not implemented) |
| MSVC family | cl.exe |

Option syntax is largely shared between the GCC and Clang families, and shared between MSVC and clang-cl.

NVCC (CUDA) is not implemented.

Console SDKs (PS5 / Switch, etc.) are not officially supported, because of NDAs. We think the design should allow supporting them through extensions.

### Windows

- OS: Windows 11
- Compilers: **MSVC** and **Clang (including clang-cl)**

On Windows, cuno supports GCC as MinGW-w64 (target `x86_64-w64-mingw32`). MinGW does not use the MSVC toolset and runs on its own runtime, so it works without Visual Studio.

- Reason: cuno itself stays on Windows and only the set of compilers grows.

GCC on Linux is covered in [Linux](#linux).

### Linux

The OS is Linux x86_64. The compilers are **GCC** and **Clang**.

cuno looks them up on `PATH` by the names `gcc` / `clang` for C and `g++` / `clang++` for C++. It does not look for versioned names such as `gcc-13` or `clang-18`. A compiler in another location or of another version is given with `[toolchain.paths]`.

- Reason: looking for every versioned name would add rules for which one to pick, and the same `Cuno.toml` would pick a different compiler depending on how the machine was set up.

The target is the compiler's default (the host, `x86_64-unknown-linux-gnu`); cuno does not pass `--target`. Neither the MSVC toolset nor Visual Studio is needed. The C++ standard library is the compiler's default (usually libstdc++ for both GCC and Clang).

Only a GCC whose `-dumpmachine` names x86_64 Linux with glibc (one starting with `x86_64-` and ending in `-linux-gnu` or `-linux`: Debian's `x86_64-linux-gnu`, GCC's own `x86_64-pc-linux-gnu`, Fedora's `x86_64-redhat-linux` and the like) is used. Any other (MinGW's `x86_64-w64-mingw32` and the like) is left out with the reason, as a GCC that is not UCRT is on Windows.

Likewise, only a Clang whose default target (the `Target:` line of `--version`) names x86_64 Linux with glibc (`x86_64-unknown-linux-gnu`, `x86_64-pc-linux-gnu` and the like; judged as for GCC) is used.

- Any other (a wrapper that runs Clang with `--target=x86_64-w64-windows-gnu`, a Clang whose configuration file changes its default target, and the like) is left out with the reason `it targets <target>, not x86_64-linux-gnu`.
- One with no `Target:` line is left out too, with the reason `it reports no target`.

Reason: cuno passes no `--target` on Linux, so selecting a Clang whose default target is another system would silently build for that system and report success.

When no `gcc` is found, or none is usable, the `help:` says to install GCC with the distribution's package manager or to write where it is in `[toolchain.paths] gcc`. If a Clang that would be used when selected was found, it continues with ``, or build with the clang found (--compiler clang, or [toolchain] compiler = "clang")``, to show the way through Clang as well. Without a usable Clang it is not added.

- Reason: GCC is the default on Linux, so this error is met by users who have not chosen a compiler. On a machine with only Clang installed, selecting Clang builds without installing GCC.

The default for automatic selection is GCC ("Selection" below).

On an OS cuno does not support yet (anything but Windows, Linux and macOS for now), a command that builds or depends on the build (`build`, `check`, `run`, `test`, `clean`, `lint`, `doctor`, the dependency commands) is an error (exit code 3). `<OS>` is Rust's name for it, such as `macos`.

```text
error: cuno cannot build on <OS> yet
help: cuno builds on Windows, Linux and macOS
```

`new`, `init`, `fmt`, `toolchain` and `self` do not depend on the OS and work as they do elsewhere.

When `msvc` or `clang-cl` is selected on Linux, it is an error (exit code 3). cuno does not silently build with another compiler.

```text
error: `<name>` is not available on Linux
help: use gcc or clang
```

It is an error when the compiler is selected (the build commands, `cuno doctor`). `cuno new --compiler msvc` and `cuno toolchain default msvc`, which only write the name, accept it on Linux too (`toolchain default` warns, as it does for any compiler that cannot be used; [Commands specification](commands.md#cuno-toolchain-default-compiler)).

- Reason: so the same `Cuno.toml` or user-level config can be shared with Windows. Writing a name does not depend on the OS.

Of what is read when GCC is found ("MinGW (GCC)"), whether the C runtime is UCRT (`_mingw.h`) is asked only on Windows. On Linux cuno checks only that GCC can preprocess an empty input (`-dM -E -x c /dev/null`), and a GCC that cannot is treated as one that cannot run.

- Reason: a Linux GCC has no `_mingw.h`, so with `-include _mingw.h` preprocessing fails and every GCC would be judged as not running. Whether the runtime is UCRT is a question about Windows' C runtime; selection on Linux is decided by `-dumpmachine` and the version alone.

### macOS

The OS is macOS arm64 (Apple silicon). The compilers are **Apple Clang** (`apple-clang`) and **LLVM Clang** (`clang`). The default for automatic selection is `apple-clang`.

Apple Clang is treated as a separate compiler that Apple ships with Xcode, based on LLVM Clang. Its version numbers are Apple's, aligned with Xcode (Apple clang 16 roughly corresponds to LLVM 17), and the features it supports do not map one-to-one onto LLVM versions.

- Reason: if `[toolchain.version]` and `--compiler` used the same name `clang` for both, a constraint written with LLVM's numbers in mind would be satisfied by Apple's numbers, and cuno could silently build with a version other than the one intended. With separate names, the name tells whose numbers a constraint is written in.

cuno looks them up on `PATH` by the names `clang` / `clang++`, and treats one whose `--version` output starts, on its first line, with `Apple clang version` as `apple-clang` and any other as `clang`. As on Linux, versioned names are not looked for. One in another location is given with `[toolchain.paths] apple-clang` / `clang`. On macOS, `/usr/bin/clang` points to the Apple Clang of Xcode or the Command Line Tools.

- One whose default target (the `Target:` line of `--version`) is not arm64 macOS (one starting with `arm64-apple-darwin` or `arm64-apple-macosx`) is left out with the reason, as on Linux. cuno does not pass `--target`.
- To either Clang, the SDK that `xcrun --show-sdk-path` reports is passed as `SDKROOT` in the environment the compiler is started with (Clang reads `SDKROOT` when there is no `-isysroot`). `xcrun` follows `SDKROOT` when it is already set. When no SDK is found, it is an error (exit code 3).

```text
error: cannot find the macOS SDK: `xcrun --show-sdk-path` named none
help: install Xcode's Command Line Tools: xcode-select --install
```

- Reason: LLVM Clang does not find the SDK by itself.

The commands in `compile_commands.json` name the same SDK as `-isysroot <SDK>`.

- Reason: clangd in an editor, or clang-tidy started by hand, does not have cuno's environment, so without `SDKROOT` it reads a different SDK or cannot find one.

The oldest macOS version the program runs on (the deployment target) is not specified; it is left to the compiler's default (`MACOSX_DEPLOYMENT_TARGET` if set, otherwise decided from the SDK and the version of the host).

The command's identity includes the following ([Build specification](build.md#deciding-what-changed)).

- The first line of the compiler's `--version`
  - Reason: Apple Clang updates its contents without changing its version number (from `clang-1600.0.26.3` to `.6` while staying Apple clang 16.0.0). The first line contains the build number.
- `SDKROOT`, the SDK version that `xcrun --show-sdk-version` reports, and the header directories the driver reports
  - Reason: `xcrun --show-sdk-path` returns a path without a version (`MacOSX.sdk`), so the path alone does not show that the SDK was updated.
- `MACOSX_DEPLOYMENT_TARGET`
  - Reason: changing it changes the oldest macOS version the program runs on and the library features available.

When no compiler is found, the `help:` says to install Xcode's Command Line Tools (`xcode-select --install`) for `apple-clang`, and Homebrew's LLVM (`brew install llvm`) for `clang`, clang-format and clang-tidy, and to add its `bin` (`$(brew --prefix llvm)/bin`) to `PATH`.

- Reason: Homebrew's LLVM is not put on `PATH` (it is keg-only). cuno searches `PATH` only, so installing it is not enough for cuno to find it.

GCC is not searched for on macOS (not even by `cuno toolchain list`).

- Reason: starting `/usr/bin/gcc` on a machine without Xcode's tools opens a dialog to install them.

On macOS, file and directory names are compared without regard to case, as on Windows. Wherever this specification says a comparison on Windows is case-insensitive, the same holds on macOS.

- Reason: macOS's default file system (APFS) is case-insensitive. Comparing with case would treat the same directory as two, like `Target/` and `target/`, and could slip past the protection of the output directory. On a case-sensitive volume, cuno errs the other way: it treats two different files as the same and stops with a readable error.

The C++ standard library is the compiler's default (libc++). `apple-clang` takes flags in the same form as `clang`, and the `flags` of `[build.clang]` are passed to `apple-clang` too ([Configuration files specification](manifest.md)).

When `msvc`, `clang-cl` or `gcc` is selected on macOS, it is an error (exit code 3). As with `msvc` on Linux, this happens only when the compiler is selected; writing the name alone is accepted.

```text
error: `<name>` is not available on macOS
help: use apple-clang or clang
```

- Reason: `gcc` on macOS is in most cases another name for Apple Clang, and treating it as GCC would silently build with a different compiler. Support for a real GCC (Homebrew's `gcc-14` and the like) is not implemented; we think it can be added when it is needed.

When `apple-clang` is selected on Linux or Windows, it is the same form of error (exit code 3). The `help:` is `use gcc or clang` on Linux and `use msvc, clang, clang-cl or gcc` on Windows.

clang-format and clang-tidy are not included with Apple Clang, so fmt and lint on macOS use a separately installed LLVM ([Development tools specification](dev-tools.md)). The LLVM tools (`clang`, clang-format and clang-tidy) are looked for on `PATH` and in `[toolchain.paths]` only, as on Linux. Homebrew's LLVM location (`$(brew --prefix llvm)/bin`) is not searched.

- Reason: adding places to look on one system would let the same `Cuno.toml` select different tools depending on how the machine was set up. When none is found, the `help:` says how to add it to `PATH` (above).

## Language standards

| | Minimum supported | `cuno new` default |
|---|---|---|
| C++ | C++17 | C++20 |
| C | C11 | C17 |

If the compiler in use does not accept the standard specified in `c-std` / `cxx-std` (e.g. `c++23` below cl 19.52, `c23` below cl 19.37, `c++23` below GCC 11), it is an error, and cuno indicates the required compiler version.

What is checked is each key that is written, and the standard of the package's language ([Configuration files specification](manifest.md#package); C with `c-std` alone, C++ otherwise), the default if it is not written. The default of the other language, when not written, is not checked (there are often no sources in that language).

A dependency's standards are checked the same way, from `c-std` / `cxx-std` in that dependency's `Cuno.toml` (its sources are compiled with them; [Dependencies specification](dependencies.md#building-together-with-dependencies)). A header-only dependency (`[lib] kind = "header-only"`) is not checked: its headers are compiled inside the sources that use them, at those sources' standard, and nothing is compiled at its own.

If a dependency's standard is not accepted, it is an error with the dependency's name and the place of its `Cuno.toml` before it.

```text
error: `<name>` (<path>): <the error above>
```

cl only warns about a `/std` it does not know and ignores it, so whether it is accepted is decided from the compiler's version.

The mapping from `c-std` / `cxx-std` to each compiler's standard flag is in [Build specification](build.md#settings-and-flags).

### Minimum compiler versions

A compiler must accept a C++20 specification.

| Compiler | Minimum version |
|---|---|
| MSVC | VS 2019 16.11 or later (cl.exe 19.29 or later) |
| Clang | 17 or later, and on Windows accepted by the MSVC standard library in use |
| GCC | 10 or later |
| Apple Clang | 16 or later (Xcode 16 or later) |

Reason: Clang must be 17 or later to give a floor common to every OS, as the oldest Clang cuno supports. 17 is the version the VS 2022 17.10 to 17.12 standard library (MSVC STL) requires, and older Clang is not covered. Also, `-fms-runtime-lib`, which specifies the C runtime kind for GNU-style `clang`, is only available in Clang 16 and later (without it, the default is the static runtime, which conflicts with the `runtime = "dynamic"` default). 17 is a floor, and on Windows the check below can raise it.

Apple Clang must be 16 or later to match the floor of LLVM Clang (17). Apple Clang 15 corresponds to LLVM 16: with C++23 specified, its `__cplusplus` is `202101L`, which differs from LLVM Clang's `202302L`.

**On Windows, the Clang must also be accepted by the MSVC standard library (MSVC STL).** The MSVC STL errors out (STL1000) on a Clang older than its own floor, and that floor rises as Visual Studio is updated. It cannot be expressed as a fixed number, so cuno asks the standard library itself.

- Reason: reading the header's condition, or keeping a table of MSVC versions in cuno, could judge an unusable pairing as fine once a new Visual Studio changes how the header is written or which version it requires. The probe compile takes tens of milliseconds and uses the standard library's own result.

Examples of the floor (MSVC STL's `yvals_core.h`):

| Standard library | Clang floor |
|---|---|
| VS 2022 17.0 | 12 |
| VS 2022 17.7 | 16 |
| VS 2022 17.10 | 17 |
| VS 2022 17.13 | 18 |
| VS 2022 17.14 | 19 |
| MSVC 14.51 | 20 |
| MSVC 14.52 | 22 |

**How it is checked**: a file that includes only `<yvals_core.h>` is syntax-checked **as C++** under the same conditions as the build's compile command (the same Clang, the resolved Windows environment, the target `x86_64-pc-windows-msvc`, and every compile flag of the build except those naming inputs and outputs, including the language standard, the RTTI and exception settings, the include paths, the `defines`, and the user's `flags`): `/TP /Zs` for `clang-cl`, `-x c++ -fsyntax-only` for `clang`.

- Reason: it is done as C++ because, treated as C, the standard library stops with a different error (STL1003).
- Reason: the build's flags are passed because the MSVC STL's verdict depends on flags and macros. It does not emit STL1000 when `_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH` is defined (a pairing the user has deliberately allowed passes, as the real build does), and a project with `rtti = false` that defines `_HAS_STATIC_RTTI=0` stops with another error without `/GR-`. Passing only some of the flags would give a verdict the real build does not.

The file is placed outside the project (in a temporary directory), and the compiler runs in the project root as the build's does (outside a project, the current directory).

- Reason: so that relative paths in `flags` mean what they mean to the build.

**Verdict**: if the exit code is not 0 and `STL1000:` appears on either stdout or stderr, the pairing cannot be used. The Clang version needed is taken from `<version>` in the standard library's message `expected Clang <version> or newer` and shown in the form written (it may be `22` or `17.0.0`). If it cannot be extracted, the standard library's message is shown in `help:` as is.

**When no verdict is possible**: if the probe fails for a reason other than STL1000 (headers not found, another STL error, etc.), or does not finish within 30 seconds, whether the pairing works cannot be decided. It is not treated as passing; the compiler's output is shown as an environment problem (with the exit codes below).

**The same check applies to clang-tidy.** clang-tidy analyzes with the commands in compile_commands.json and reads the MSVC standard headers, so an old clang-tidy fails on every file with STL1000.

Method: clang-tidy analyzes the same file with `--checks=-*,readability-braces-around-statements` (with no check enabled it stops without analyzing, so one harmless check is enabled) and, after `--`, the command compile_commands.json would write for that file. That is, the compile conditions of the `dev` profile with `CUNO_TEST` defined, plus the MSVC / Windows SDK include paths and the MSVC version (`-fms-compatibility-version`), rewritten into the form clang-based tools read ([Build specification](build.md#output)).

- Reason: `cuno lint` runs clang-tidy with the commands in compile_commands.json. Checking under other conditions (for example the build's profile, no `CUNO_TEST`, or giving the include paths only through the `INCLUDE` environment variable) could let a clang-tidy that `cuno doctor` reported as fine fail in `cuno lint`, which analyzes with a different command.

The project's `.clang-tidy` is not read. clang-tidy reports STL1000 on stdout. The verdict is as above.

Unlike compile_commands.json, the command after `--` has no compiler program name. So a cl-style command (MSVC, clang-cl) is given `--driver-mode=cl` to be read as a clang-cl command, and when MSVC is selected the target `x86_64-pc-windows-msvc` is passed too (cl's conditions do not specify a target).

**Where it is checked**:

| Command | What is checked | C package (only `c-std` in `[package]`) |
|---|---|---|
| Build commands | The selected Clang | Not checked (the C++ standard library is not used). But checked, with that dependency's settings, when a dependency's package language is C++ (header-only libraries excepted), since that dependency's sources are compiled with the C++ standard library |
| `cuno lint` | clang-tidy | Not checked (what is analyzed is the package's own code; the same with a C++ dependency). The dependencies from the recipe index it builds are still checked with the selected Clang, as the build commands check them (below) |
| `cuno doctor` (inside or outside a project) | The selected Clang and clang-tidy | The selected Clang is checked under the same condition as the build commands. clang-tidy is not checked |

The check is made for each package whose language is C++, with that package's settings: the package itself (when it is C++), and each compiled dependency that is C++ (dependencies of dependencies included, header-only libraries excepted). The `.cpp` files of a package whose language is C are not covered by this check.

- Reason: a dependency's sources are compiled with its own settings (the flags and defines of its `[build]` included), so checking with another package's settings would give a different result from the build.

`cuno check` and `cuno lint` compile no dependency, so they make no check with a dependency's settings. Both still build the dependencies from the recipe index ([Dependencies specification](dependencies.md#building)), so those are checked as the build commands check them.

A check with a dependency's settings that fails is an error with the dependency's name and the place of its `Cuno.toml` before it.

```text
error: `<name>` (<path>): <the error above>
```

When GCC is selected, none of these checks run, because GCC does not use the MSVC standard library.

A Clang that is not selected (Clang while MSVC is selected, etc.) is not checked.

The minimum versions and the check above are one decision, used by both `cuno doctor` and the build commands. `cuno doctor` reports a "problem" when it is not met or cannot be decided (exit code 1); the build commands and `cuno lint` make it an error before doing anything (exit code 3).

What is shown when a pairing is rejected:

```text
error: clang 20.1.8 is not accepted by the MSVC standard library in use (STL1000)
help: install Clang 22 or newer, or select another compiler
```

For clang-tidy, it is as follows.

```text
error: clang-tidy 20.1.8 is not accepted by ...
help: install clang-tidy 22 or newer
```

Inside cuno, in `[toolchain.version]` of `Cuno.toml`, and in output messages, MSVC versions are expressed as the **cl.exe version** (e.g. `19.29`). The Visual Studio product version (e.g. `16.11`) is not used.

## Compiler abstraction

Differences between compiler families (detection, translating `Cuno.toml` settings into flags, obtaining header dependency information, parsing diagnostic output) are **confined behind a single interface**.

The kinds of compiler are one enumeration (`CompilerKind`), and how each kind is handled is decided in `match`es that name every kind. Adding a kind makes every place that must decide for it a compile error. Since additions by other developers are expected, the steps are written below.

`[build]` settings in `Cuno.toml` (e.g. `warnings-as-errors = true`) are translated into each family's flags (`-Werror` / `/WX`).

### Adding a compiler

What adding GCC (MinGW-w64) needed, in order. The pull requests were three (and the fixes after them): steps 1 and 2, 3 to 6, and 7 to 9.

- Reason: adding the kind makes the `match`es of steps 3 to 6 compile errors all at once, and tests run with the real compiler fail on CI unless CI installs it, so neither group can be split further.

1. **Write the spec first.** In this document, write where it is looked for and in what order, how its version is read, the conditions for choosing it, and its minimum version.
   - Add a column to every table in [Build specification](build.md#settings-and-flags), and check every flag against the real compiler.
   - What the tables do not decide (how the runtime is chosen, how `check` works, LTO) is written with its reasons.
2. **Detection** (`cuno-toolchain`). Make a detection module for the compiler (GCC's is `gcc.rs`).
   - The search order: the `[toolchain.paths]` setting, `PATH`, then the distribution's standard places. The same file is listed once.
   - Read what choosing it needs, such as its version, whether it is a pre-release, its target and its runtime, from output that no language setting changes (GCC's `-dumpfullversion`, `-dumpmachine`). Run it in the environment the build gives it (GCC with its own directory added to `PATH`, and the variables a compiler is not given removed; [Internal structure specification](architecture.md), "Environment of a child program"), and in a working directory where it reads none of the project's files.
   - Look for it only when it is used: when it is chosen (`toolchain::ready` in `cuno-build`), and in `cuno doctor` and `cuno toolchain list`. Builds with other compilers, `fmt` and `lint` do not start it.
   - The `[toolchain.paths]` setting is read through an accessor on `Settings` in `cuno-manifest` (GCC's is `Settings::gcc_path`). Check that `Tool` in `config.rs` has the tool, and add it to the settings table's test.
3. **The kind** (`compiler.rs` in `cuno-toolchain`). Add the kind to `CompilerKind` and to `CompilerKind::ALL`, and write the result of every `match` that no longer compiles. Add a family (`Family`), a syntax (`Syntax`) or a way of reporting header dependencies (`Dependencies`) if it needs a new one. The main decisions:
   - Its name, its minimum version, whether it uses the MSVC toolset and the MSVC standard library, whether `check` compiles, and the driver it links with (`g++` for GCC's C++).
   - Its mapping to `CompilerName` in `cuno-manifest`, and where its `[toolchain.version]` lives (`Constraints::slot`).
4. **Selection** (`select.rs`). Add the detection results to `Found`, and write the conditions for choosing a copy in `copy_of`.
   - A copy written in `[toolchain.paths]` is the only one used, and one that cannot be used is an error naming the setting.
   - The `help:` for none found and none usable says how to install it (`error.rs`).
   - For a compiler that uses no MSVC toolset, check that a missing Visual Studio does not stop its build (`toolchain::ready`) and that `cuno doctor` does not report it as a problem.
5. **Environment** (`prepare.rs`). Build the environment it runs in.
   - Add the environment variables it reads for itself to the list of variables a compiler is not given (`Child::Compiler` in `cuno-core`), so they are left out.
   - Give `Prepared` what identifies its commands for deciding what changed: its standard header directories (`Prepared::include_dirs`) and the runtime files it links into every program, so that a file of the same name appearing is not missed ([Build specification](build.md#deciding-what-changed)).
6. **Flags** (`flags/`). Every row in `compile.rs` and `link.rs`, plus `library_files` (the file names its linker tries for a library, in the order it tries them), the color flags, the header dependency file, and the versions that accept each standard (`check_edition`).
   - The command given to clang-based tools (`clang_tools.rs`) names the target and the version macro the build sees (`-fgnuc-version` for GCC; which version is told through which macro is decided in the per-family `match` of `ToolContext::of`).
   - For a compiler that does not use the MSVC standard library, clang-tidy's standard library check (`toolchain::tidy_compile`) is not made.
7. **The test runtime** (`headers/cuno/` in `cuno-build`). Check that tests register with it (the `constructor` attribute, or MSVC's `.CRT$XCU`), that a normal build links without the runtime, that values such as a `long double` are shown right, and any `#pragma` it does not know.
8. **Tests.**
   - Add the compiler's row to each module's unit test tables.
   - Add it to `Compiler` in `tests/support/compilers.rs`, with a `CUNO_TEST_*` variable to point at it.
   - Add it to the tests run with the real compilers (`tests/compile_flags.rs`, `tests/examples.rs`, `tests/test_headers.rs`, `tests/lint.rs`), and take a package from `cuno new` through `lint` in a test of its own (GCC's is `tests/gcc.rs`).
   - Add its `[build.<compiler>]` to the `examples/cpp/per-compiler-flags` example.
   - Try it on paths that are not ASCII. Name the project directory, a source, an executable and the temporary directory outside ASCII, and check, in the compiler's own test (GCC's is `paths_that_are_not_ascii_build_or_are_refused` in `tests/gcc.rs`), that each program the compiler starts (the compiler proper, the assembler, the linker and so on) can open them, or that cuno refuses before building what it cannot.
     - Pass on a Windows whose ANSI code page holds those characters (Japanese, CP932) and on one whose code page does not (English, CP1252, which CI's Windows uses).
     - Reason: for GCC, the failure caused by the project directory's name was found only in review, and the one caused by the temporary directory only in CI. The second passed locally on CP932 and failed on CI's CP1252 ([MinGW (GCC)](#mingw-gcc), "Paths that are not ASCII").
9. **CI.** In the test job of `.github/workflows/ci.yml`, install it where users install it. The tests fail if it is not found.
10. **Documents.** Add it to the lists of compiler names in [Commands specification](commands.md) and [Configuration files specification](manifest.md).

## Environment resolution on Windows

Users can use MSVC without opening a Developer Command Prompt. cuno automatically resolves the location of Visual Studio (or Build Tools) and the required environment (environment variables, etc.).

**The same resolution also applies to Clang (`clang` / `clang-cl`)**.

- Reason: Clang on Windows also uses the MSVC headers, libraries, and Windows SDK.

If Visual Studio / Build Tools is not found, it is an error even if Clang is selected, and cuno shows the same guidance as `cuno doctor`.

### How it is resolved

**cuno builds the environment from the toolset and Windows SDK directories.** `vcvars64.bat` is not run.

- Reason: running `vcvars64.bat` takes about 1.75 seconds each time, and its output is in the console code page (CP932 on Japanese Windows), which silently breaks Japanese paths unless decoded correctly. Building it takes around 10 milliseconds and has no encoding problem. The directory layout has not changed since Visual Studio 2017, and cuno's tests compare the result with `vcvars64.bat`'s, so a change of layout is caught on CI.

Where the Windows SDK is: `KitsRoot10` under `HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots` in the registry, then `%ProgramFiles(x86)%\Windows Kits\10`, in that order; the first that holds a usable version is used (the registry value can be stale, with no SDK left there). A location that is not an absolute path is not searched.

Which Windows SDK version: the newest `Include\<version>` for which `um\windows.h`, `ucrt\stdio.h`, `Lib\<version>\um\x64` and `Lib\<version>\ucrt\x64` all exist (versions are compared as numbers, and a directory whose name is not numeric is not a version).

- Reason: choosing a partly installed version would fail later with headers or libraries not found.

The values built (`<MSVC>` is the MSVC toolset directory, `<SDK>` the SDK location, `<version>` the SDK version):

| Variable | Value |
|---|---|
| `INCLUDE` | `<MSVC>\include`, Visual Studio's `VC\Auxiliary\VS\include` (if present), and `ucrt` / `um` / `shared` / `winrt` / `cppwinrt` under `<SDK>\Include\<version>\` |
| `LIB` | `<MSVC>\lib\x64`, `<SDK>\Lib\<version>\ucrt\x64`, `<SDK>\Lib\<version>\um\x64` |
| `LIBPATH` | `<MSVC>\lib\x64` |
| `PATH` (prepended) | `<MSVC>\bin\Hostx64\x64`, `<SDK>\bin\<version>\x64` |

**Environment variables compilers and linkers read for themselves are not passed on.** The following variables are removed from the environment of the build, the standard library check, `cuno doctor`, and GCC's and LLVM's detection.

| Variable | What it holds |
|---|---|
| `CL` / `_CL_` | Options of cl.exe and clang-cl |
| `LINK` / `_LINK_` | Options of link.exe and lld-link |
| `CCC_OVERRIDE_OPTIONS` | Edits clang and clang-cl make to their own command line |
| `CPATH` / `C_INCLUDE_PATH` / `CPLUS_INCLUDE_PATH` | The include paths of Clang and GCC |
| `LIBRARY_PATH` / `GCC_EXEC_PREFIX` / `COMPILER_PATH` | Where GCC looks for libraries and its own programs |
| `DEPENDENCIES_OUTPUT` / `SUNPRO_DEPENDENCIES` | An additional header dependency file GCC writes |
| `GCC_COMPARE_DEBUG` | Makes GCC add `-fcompare-debug` |

The build commands warn about each one that was set.

```text
warning: CL is set in the environment and is not used
help: write the flags in Cuno.toml
```

- Reason: they add flags without appearing on the command line, so the build would run with flags other than `Cuno.toml`'s and report success (with `_CL_=-DNDEBUG`, for example, `NDEBUG` is defined in the dev profile too). `-v` would not show them either. They are not an error so that a user who sets `CL=/MP` globally need not unset it every time they use cuno.
- Reason: they are removed from LLVM's detection because `CCC_OVERRIDE_OPTIONS` changes what `--version` and `/?` print (the target, the version, whether it is cl-style), and a usable clang would be judged unusable.

`SOURCE_DATE_EPOCH` (which GCC and Clang take `__DATE__` and `__TIME__` from) is passed on.

- Reason: it adds no flags, and a user sets it on purpose, for a reproducible build.

**Developer Command Prompt variables are removed**: `VSINSTALLDIR`, `VCINSTALLDIR`, `VCToolsInstallDir`, `EXTERNAL_INCLUDE`, `WindowsSdkDir`, `WindowsSDKVersion`, `UniversalCRTSdkDir`, `UCRTVersion`.

- Reason: clang / clang-cl look for the toolset and linker through them, so running cuno from another Visual Studio's Developer Command Prompt would succeed with a toolset other than the one cuno chose.

Of what `vcvars64.bat` sets, the following is not set (using it fails with an error).

- The headers and libraries of the .NET Framework SDK (`NETFXSDK`), such as `metahost.h` and `mscoree.lib`.
- The `LIBPATH` entries for C++/CLI (`/clr`) and C++/CX (`/ZW`).

If no Windows SDK is found, it is an error (exit code 3) with guidance on installing the Windows SDK of Build Tools.

### Clang on Windows runs in MSVC-compatible mode

For both `clang` / `clang-cl`, the target is `x86_64-pc-windows-msvc` (same ABI as MSVC). Libraries built with MSVC can be mixed and linked.

MinGW-based Clang is out of scope.

### Linker

| Compiler | Linker | Reason |
|---|---|---|
| `msvc` | `link.exe` | MSVC standard |
| `clang` / `clang-cl` | `lld-link` (bundled with LLVM) | Faster than `link.exe` |

**Directories containing `%`.** On Windows, `lld-link`, and `llvm-lib`, which builds libraries for clang and clang-cl, fail to create a file when the directory of the file they write has a `%` in it (LLVM writes to a temporary file whose path is the output path with every `%` replaced by a random character, then renames it; when a `%` in the directory is replaced, it tries to write into a directory that does not exist). A `%` in the file name alone can be written, since after replacement the file is still in the same directory. cuno handles this as follows.

- Output paths passed to clang and clang-cl are written relative to the project root when they are inside the project (compiling and linking run in the root). If the `%` is only in a directory above the project, the build works.
- If the directory of a file written while linking or building a library still contains `%` (when the output directory is inside a directory containing `%`), cuno fails with an error (exit code 3) before compiling and shows that path. A build that neither links nor builds a library (`cuno check`, a header-only library) is not refused.

  ```text
  error: the build would write <path>, which holds `%`, which LLVM's linker and archiver cannot write
  help: build into a directory whose path has no `%` (--target-dir, CUNO_TARGET_DIR or [build] target-dir), or build with msvc
  ```

## Detection

cuno searches PATH, Visual Studio installation locations (vswhere), LLVM's standard installation location, and environment variables. `cuno toolchain list` lists the detected compilers.

**Every program cuno looks for on `PATH` is looked for by the same rule** (compilers and LLVM tools, curl, unzip and git used to fetch dependencies, and the commands of custom rules).

- Only the absolute directories in `PATH` are searched, in the order they are written ([how LLVM is looked for](#llvm-clang--clang-cl--clang-format--clang-tidy)).
- Outside Windows, a file without execute permission is skipped even if its name matches, and the search moves on. As in a shell, a non-executable file of the same name earlier in `PATH` does not stop the real one after it from being used. Any one execute bit is enough, whoever it belongs to; whether the current user may run the file is not checked. A directory never counts. Windows has no execute permission, so any file will do.
  - Reason: without the skip, cuno would pick the non-executable file, fail to start it (`Permission denied`), and never use the real one further on.
- Adding `.exe` to the name happens on Windows only. Which names are looked for is decided per program (`gcc.exe` and so on for compilers; [Build specification](build.md#custom-rules) for custom rules).

**A tool cuno runs for detection and checking is stopped if it does not finish within 30 seconds** (vswhere, reading cl.exe's version, each tool's `--version`, the standard library probe compile). A tool cut off this way is stopped and treated as having failed to run (never as success).

- Reason: a tool stuck on an antivirus scan or a broken installation would otherwise stop cuno with it. These normally take under a second, so 30 seconds is long enough not to cut off a working tool on a machine whose first start is slow, and matches the probe compile's limit.

### Visual Studio / Build Tools

**Found through vswhere only.** `%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe` is run with `-all -products * -prerelease -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -utf8 -format json`, which gives every installation that contains the C++ x64 tools.

- Reason: vswhere always comes with Visual Studio 2017 and later and with Build Tools, and is the one way that knows the installations correctly. `-utf8 -format json` makes the output readable regardless of the console code page (CP932 on Japanese Windows).

An installation's MSVC toolsets are the directories `VC\Tools\MSVC\<version>` that contain `bin\Hostx64\x64\cl.exe`. The default toolset is the version written in `VC\Auxiliary\Build\Microsoft.VCToolsVersion.default.txt`.

**The cl.exe version is read from the first `<n>.<n>.<n>` in what cl.exe prints when run with no arguments.** The toolset directory name (e.g. `14.52.37025`) does not match the cl.exe version (e.g. `19.52.37029`), so it is not used.

- Reason: the digits are the same whatever the display language (including the Japanese edition of Visual Studio).

The environment variables `CL` / `_CL_` are not passed to it then.

- Reason: cl.exe reads options from them, and a user's `CL=/nologo` would stop the banner from being printed.

A toolset whose cl.exe does not tell its version is left out as unusable, and detecting the other toolsets continues. If no usable toolset remains, it is an error.

**Build commands (`build` / `run` / `check` / `test`) remember what vswhere and cl.exe printed in the output directory, and do not run them again on the next build if nothing has changed.** Only the output of a successful run is remembered, and it is written to `.cuno-msvc` directly in the output directory.

- vswhere's output is used only when the size and modification time of vswhere.exe, the list of directories in `%ProgramData%\Microsoft\VisualStudio\Packages\_Instances`, and the size and modification time of each of their `state.json` files are all the same as when it was remembered. When that location does not exist or cannot be read, nothing is remembered and vswhere is run every time.
- cl.exe's output is used only when the path, size and modification time of that cl.exe are the same as when it was remembered.
- When the cuno version differs from the one that remembered the output, none of it is used. A file that does not exist, cannot be read or is corrupt is treated as if nothing had been remembered.
- It is written only when the build has started using the output directory as cuno's own (when `.cuno-target` exists; [Build specification](build.md#output-directory)). Failing to write it is not an error.
- Other commands (`cuno toolchain`, `cuno metadata`, `fmt`, `lint`, `ide`, and so on) do not use the remembered output and run the tools every time.
- Reason: running these two takes about 50 ms of a build that has nothing to do. The cl.exe version is used to decide what changed ([Build specification](build.md#deciding-what-changed)), so using stale output would treat old objects as up to date even after the compiler was updated. Therefore only things that are certain to change when Visual Studio is added, updated or removed, or when a cl.exe is replaced, are compared. `_Instances` is where the Visual Studio installer writes and is not documented, so when it is not found, cuno errs on the side of not remembering.
- clang's `--version` is not remembered. Reason: a forwarding program (shim), such as scoop's, does not change itself when the compiler behind it is updated, so there is nothing to compare.
- When the remembered output is in doubt, `cuno clean` deletes it along with the whole output directory.

Preview installations and incomplete installations (those vswhere does not report as complete and launchable: an error in setup, or a reboot pending) are detected too (so `cuno doctor` can show them). Whether to choose one is decided by "Selection", which chooses neither. When vswhere does not report this information, the installation is treated as a preview and incomplete.

If there is no installation with the C++ x64 tools, or no vswhere, it is an error (exit code 3) with guidance on installing the "Desktop development with C++" workload of Build Tools.

### LLVM (clang / clang-cl / clang-format / clang-tidy)

Each of the four tools is looked for in the following order, and every one found is recorded.

1. The path written in `[toolchain.paths]` ([Configuration files specification](manifest.md))
2. Each directory on `PATH` (absolute ones only; an empty or relative entry would point at cuno's working directory, often the project, where a file named like the tool would then be used, so it is not searched)
3. On Windows, `%ProgramFiles%\LLVM\bin` (the default location of the official LLVM installer)
4. On Windows, `VC\Tools\Llvm\x64\bin` of each detected Visual Studio (the Clang bundled with Visual Studio)

The same file found from several places counts as one.

**The version is read from what the tool prints when run with `--version`**: the first `<n>.<n>.<n>` after `version` on the line that contains `version` (`clang version 22.1.8`; clang-tidy prints `LLVM version 22.1.8`). Numbers on later lines (an install path, etc.) are not read.

- If characters follow the number directly (`19.1.0-rc1`, `23.0.0git`), it is recorded as a pre-release.
- If there is a `Target:` line, its default target (such as `x86_64-pc-windows-msvc`) is recorded.
- A tool that cannot be started, or exits with an error, is recorded as "failed to run", and no version is read. One with no version line is recorded as "no version". Both stay in the list (so that `cuno doctor` can show them).

Which one is used when several are found is decided by "Selection". It chooses, among those that run, are not pre-releases, and have an MSVC default target (`*-windows-msvc`) on Windows or an x86_64 Linux one on Linux ([Linux](#linux)), the newest that satisfies the version conditions (a Clang for MinGW cannot be linked together with MSVC; the list keeps this search order).

- For clang-format and clang-tidy the default target does not matter (clang-tidy prints none).

**A tool whose path is written in `[toolchain.paths]` is used from that file only.** Other copies found are not used, even if they are newer.

- Reason: silently using another tool in place of the one written would build or lint with a tool other than the one the user named and report success.

If the written path has no file, or the tool written does not meet the conditions above (it does not run, prints no version, is a pre-release, is a Clang not targeting MSVC, or does not satisfy the version conditions), it is an error (exit code 3; a problem in `cuno doctor`) naming the setting and the reason.

A written file that is a different LLVM tool than its key is likewise an error (e.g. a clang-cl path for `clang`). The tools are told apart as follows.

- For clang-format the `--version` output contains `clang-format version`; for clang and clang-cl it contains `clang version`. One that contains neither but contains `LLVM (http://llvm.org` or `LLVM version` (with a vendor's name in front, such as `Ubuntu LLVM version`) is clang-tidy. `--version` is run once, and its output gives both the kind of tool and its version.
- clang and clang-cl are the same executable whose behavior is decided by its file name, so `--version` cannot tell them apart. The written path is run with `/?`; if it succeeds and returns output starting with `OVERVIEW:`, it is clang-cl, otherwise it is clang.

Reason: using clang-cl in place of clang (or the reverse) passes flags in the other form, so it either fails with an error that does not point at the setting, or compiles with flags that mean something else and reports success. The tools are told apart by actual behavior rather than by name so that a wrapper with another name (such as `ccache`) is not wrongly rejected. A tool found by detection is not checked, because it was searched for by name.

A tool not being found is not itself an error in detection. Whether it is needed is decided by each command that uses it (`cuno doctor`, `cuno fmt` / `cuno lint`, the build commands).

**Each command looks for and runs only the compilers and tools it uses.**

| Command | What it looks for and runs |
|---|---|
| The build commands (`build` / `run` / `check` / `test` / `bench`), `cuno metadata` | The selected compiler (for clang / clang-cl on Windows, also the Visual Studio whose toolset it borrows) |
| `cuno fmt` | clang-format |
| `cuno lint` | The selected compiler and clang-tidy |
| `cuno doctor`, `cuno toolchain list` | Everything looked for on that OS (except what that OS does not look for, such as GCC on macOS) |

A path written in `[toolchain.paths]` is likewise checked only by the commands that look for that tool. For example, when building with MSVC, a clang-tidy path that was written but has no file there does not make the build an error (it is an error in `cuno lint` and `cuno doctor`).

- Reason: running tools that are not used with `--version` as well takes about 200 ms on Windows even for a build in which everything is up to date and nothing is compiled (#893). And a mistake in the setting of a tool should not stop a command that does not use that tool.

### MinGW (GCC)

GCC (`gcc` and `g++`) is looked for in the following order, and every one found is recorded.

1. The path written in `[toolchain.paths] gcc` ([Configuration files specification](manifest.md))
2. Each directory on `PATH` (absolute ones only, as for LLVM)
3. On Windows, the standard MSYS2 locations (`C:\msys64\ucrt64\bin`, then `C:\msys64\mingw64\bin`)

Reason: installing MSYS2 is enough to use it, without setting `PATH`. This is the same idea as searching the location of the official LLVM installer.

The same file found from several places counts as one.

For each GCC found, the following is recorded. Each is read from output that does not depend on the language setting.

- Version: what `-dumpfullversion` prints (`14.2.0`).
- Whether it is a pre-release: whether the first line of `--version` contains `experimental` or `prerelease`.
- Target: what `-dumpmachine` prints (`x86_64-w64-mingw32`).
- Whether the C runtime is UCRT: whether `_UCRT` is among the macros after MinGW-w64's header `_mingw.h` is read (what is printed by preprocessing an empty input with `-dM -E -include _mingw.h`). `_UCRT` is defined by `_mingw.h`, not by the compiler.

Reason: the first number on the first line of `--version` can be a number in the name the distributor gave (`2023.02.1` in `gcc (Buildroot 2023.02.1) 12.3.0`). The `gcc version` line of `-v` is translated according to the language setting.

GCC is run in an environment with that GCC's directory added to the front of `PATH`. Only the environment of the GCC that cuno starts changes; the user's and the system's `PATH` do not.

- Reason: GCC's compiler proper (`cc1`) uses DLLs in the same directory. When that directory is not on `PATH`, preprocessing and compiling fail without printing anything (MSYS2 does not change `PATH` by default).

When these are read, GCC is run with that GCC's directory as its working directory.

- Reason: `-include` searches the working directory first. Run in the project's directory, a `_mingw.h` in the project would be read instead of GCC's, and the C runtime would be judged differently.

Detection, like the build, runs GCC in an environment without the variables compilers read for themselves ([Environment resolution on Windows](#environment-resolution-on-windows)).

- Reason: with `CPATH` or a similar variable pointing at another `_mingw.h`, a UCRT GCC would be judged MSVCRT, and the user told to install the GCC they already have. With `GCC_EXEC_PREFIX` or `COMPILER_PATH` set, detection would inspect a different `cc1` from the one the build runs.

A GCC whose preprocessing (`-dM -E`) fails is treated as one that cannot run, not as MSVCRT.

- Reason: a GCC that cannot preprocess cannot build either. Treating it as MSVCRT would tell a user who has a UCRT GCC installed to install a UCRT GCC.

One whose `--version` first line contains `clang version` (a Clang named `gcc`, such as a `gcc -> clang` symbolic link) is not GCC, and is left out with the reason `it is clang, not gcc`, whatever its response to `-dumpfullversion`.

- Reason: a Clang named `gcc` prints nothing for `-dumpfullversion` (Ubuntu's Clang 18 prints `no input files` and exits with success), so it would otherwise be left out as printing no version, which is not what is wrong. Even if it printed one, that would be Clang's version, and selecting it as GCC would run Clang with GCC's flags.

Which one is used when several are found is decided by "Selection", as for LLVM: among those that run, are not pre-releases, target `x86_64-w64-mingw32` and use the UCRT C runtime, the newest that satisfies the version conditions.

A GCC whose C runtime is MSVCRT (MSYS2's mingw64, older distributions, etc.) is not used. If only such GCCs are found, it is an error (exit code 3) with guidance on installing a UCRT GCC (MSYS2's ucrt64).

- Reason: UCRT is the standard C runtime since Windows 10, and MSVC uses it too. An MSVCRT GCC and a UCRT GCC report the same target, so choosing the newest without telling them apart would make which runtime the executable is built against depend on whichever GCCs happen to be installed.

GCC is looked for only when GCC is used (when choosing GCC) and when everything is shown (`cuno doctor`, `cuno toolchain list`). Building with MSVC or Clang, `cuno fmt` and `cuno lint` do not start GCC.

`g++` is the one in the same directory as the `gcc` used. There is no separate setting for where `g++` is.

Before building, cuno asks the chosen GCC for its include directories (between `#include <...> search starts here:` and `End of search list.` when an empty input is preprocessed with `-E -v -x c++`) and its library directories (the `libraries: =` line of `-print-search-dirs`). The language setting is `LC_ALL=C`, and GCC is run in that GCC's directory. If either cannot be read, it is an error (exit code 3).

- Reason: deciding what changed uses these as it uses MSVC's `INCLUDE` ([Build specification](build.md#deciding-what-changed)). Without them, cuno would not notice when a `sys/stat.h` placed in the project starts being read instead of GCC's `sys/stat.h`, and would report success with the old code.

When building (compiling and linking), too, GCC is run in an environment with its directory added to the front of `PATH` (for the same reason as above). The environment in which `cuno run` and the like run the built executable does not get it.

- Reason: with it added, the built executable would run inside cuno even if it needed GCC's DLLs, and that it does not start outside cuno would go unnoticed ([Build specification](build.md#rationale)).

**Paths that are not ASCII.** In MSYS2's GCC, `gcc` and the compiler proper (`cc1`) work in UTF-8, while the assembler (`as`) and the linker (`ld`) work in the ANSI code page (CP932 on Japanese Windows). `as` and `ld` read the UTF-8 paths that `gcc` passes them as different characters, so they cannot open files whose paths are not ASCII (a directory with a Japanese name, the temporary directory of a user with a Japanese user name). cuno handles this as follows.

- Compiling gets `-pipe`. Without it, GCC writes the assembly to a file in the temporary directory and passes that file to `as`, so when the temporary directory is not ASCII (as happens with a Japanese user name), every compile fails.
- Of the paths passed to GCC, those that `as` and `ld` open (objects, executables, `lib-dirs`) are written relative to the project root when they are inside the project (GCC is run in the root). This is so that a project whose directory name is not ASCII can still be built.
- File names inside the output directory have their characters that are not ASCII rewritten ([Build specification](build.md#output-directory)). This is so that sources and tests whose names are not ASCII can still be built.
- If a path that is not ASCII would still have to be passed to `as` or `ld`, it is an error (exit code 3) before compiling, naming that path.
  - The path of the output directory is not ASCII, written relative to the root when it is inside the project, or as it is when outside:

    ```text
    error: the target directory <path> is not ASCII, which MinGW's assembler and linker cannot open
    help: build into a directory whose path is ASCII (--target-dir, CUNO_TARGET_DIR or [build] target-dir)
    ```

  - The path of a `lib-dirs` directory is not ASCII even when written relative to the project root. Only when linking (not for `cuno check`):

    ```text
    error: `lib-dirs` names <path>, which is not ASCII, which MinGW's linker cannot open
    help: move the libraries to a directory whose path is ASCII
    ```

  - The name of an executable, taken from a file name under `src/bin/`, is not ASCII. Only when linking the program (`cuno build`, `cuno run`). `<path>` is that file. The executable's name is the user's to use, so it is not rewritten:

    ```text
    error: <path> names an executable that is not ASCII, which MinGW's linker cannot write
    help: rename the file to an ASCII name, or list it in [[bin]] with an ASCII name
    ```

  - When linking, the temporary directory (below) is not ASCII, has no ASCII short name, and either LTO is used or its path cannot be written in the ANSI code page:

    ```text
    error: the temporary directory <path> is not ASCII and has no short name, which GCC's linker cannot use
    help: set TMP and TEMP to a directory whose path is ASCII
    ```

- **The temporary directory.** The temporary directory GCC uses is, as Windows decides it, `TMP`, else `TEMP`, else `USERPROFILE`. GCC's link creates files there (`collect2` runs in the ANSI code page), and an LTO link or a long link hands such a file to `ld`.
  - So when the temporary directory's path is not ASCII, cuno starts GCC with its short name (8.3 form, which is ASCII) as `TMP` and `TEMP`. Short names exist when the volume is set to create them (usually so on the system drive).
  - Without a short name, a path the ANSI code page can hold (a Japanese name on Japanese Windows) is left as it is, since a plain link works. With a very long link command line (around 30,000 characters), though, GCC writes the arguments to a file in that temporary directory and hands it to `ld`, which then fails with `ld`'s error about a garbled path. There is no reliable way to tell beforehand, so cuno does not refuse it.

Reason: failing silently would show only an error from GCC's assembler with a garbled path. When a source's name is not ASCII, `as` writes the object under a garbled name, and the object cuno recorded never appears, so cuno compiles and links again every time even when nothing has changed.

GCC does not use the MSVC toolset, so choosing GCC does not need Visual Studio. Nor is the MSVC environment (`INCLUDE`, `LIB`, `LIBPATH`) built.

When `[toolchain.paths] gcc` is written, only that file is used, as for LLVM, and if it does not meet the conditions it is an error (exit code 3).

## Selection

Precedence (higher wins):

1. Command-line argument `--compiler`
2. Environment variable `CUNO_COMPILER`
3. Project-level `.cuno/config.toml`
4. `[toolchain]` in `Cuno.toml`
5. User-level `<cuno home>/config.toml`
6. Automatic selection

Settings decided by the project (`Cuno.toml`) take precedence over personal global settings (user-level config).

Outside a project (for example when `cuno doctor` runs outside one), there are no project layers (`.cuno/config.toml` and `[toolchain]` in `Cuno.toml`), so the compiler is chosen in the order `--compiler` → `CUNO_COMPILER` → user-level config → automatic selection.

- Reason: to match the compiler a `cuno build` in a new project would use. Looking only at automatic selection could diagnose MSVC for a user whose user-level config selects clang, return "no problem", and leave the following build to fail.

If a compiler name cuno does not know is selected, it is an error (exit code 3). cuno does not warn and build with another compiler.

- Reason: to prevent silently building with a different compiler.

Automatic selection defaults: MSVC on Windows, GCC on Linux, Apple Clang (`apple-clang`) on macOS.

On Windows, if Visual Studio / Build Tools is not found, it is an error (Clang also requires Visual Studio, so switching to Clang does not solve it).

**When multiple versions of the same compiler are installed**, the newest one that satisfies the version constraint is selected. Preview versions are not selected.

**When clang / clang-cl is selected on Windows, one MSVC toolset is still used** (for the headers, libraries and the resolved environment): the toolset with the newest cl.exe among the complete, non-preview Visual Studio installations. The MSVC version constraint is checked only when MSVC is selected ([Configuration files specification](manifest.md)).

## Version pinning

Write a per-compiler range or exact version in `[toolchain.version]` of `Cuno.toml` ([Configuration files specification](manifest.md)).

Only the constraint for the compiler actually used is checked. If it is not satisfied, it is an error, and cuno indicates how to resolve it.

No separate file like rust-toolchain.toml is created (policy of not adding configuration files).

## Automatic installation

Automatic installation of compilers is not implemented. We think of the methods as follows.

| Compiler | Method |
|---|---|
| LLVM / Clang | Download the official distribution and place it under cuno's management |
| MinGW (GCC) | Same as above |
| MSVC | Cannot be redistributed by cuno due to licensing. Launch the official Build Tools installer with the required configuration |

## Cross-compilation

Cross-compilation is not implemented. Today the target is always the machine that builds, and the `--target` option is only reserved ([Commands specification](commands.md)). We think of it taking the following shape.

- Specified with `--target <target>`. Names follow Rust / LLVM notation (e.g. `x86_64-pc-windows-msvc`, `aarch64-linux-android`, `wasm32-unknown-emscripten`).
- Locations of each environment's tools (Android NDK, Emscripten, etc.) are written in `.cuno/config.toml` or auto-detected.
- Build scripts (not implemented) are written in Lua, so no compiler for the building machine is needed.

## Open questions

- List of supported targets, and how to detect each target's tools

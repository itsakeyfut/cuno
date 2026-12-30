# Commands

This page defines cuno's commands, their common and per-command options, the output format and the exit codes. The command structure is based on cargo, with additions for C/C++ and for circumstances specific to cuno.

## List

| Category | Command | Description |
|---|---|---|
| Project | `new` | Create a project in a new directory |
| | `init` | Turn an existing directory into a project |
| Build | `build` | Build only |
| | `run` | Build and run |
| | `check` | Syntax and type check only (flags in [Build specification](build.md#settings-and-flags)). Fast, since no object files are produced (MSVC and GCC alone run the build's own compile without linking). By default checks the program's sources (the package body and entry files); `--tests` checks the test code (the package body with `CUNO_TEST` defined, and `tests/`), and `--all-targets` checks both |
| | `clean` | Delete the output directory |
| Test | `test` | Run tests |
| | `bench` | Run benchmarks |
| Development tools | `fmt` | Format. `--check` only verifies that files are formatted (for CI) |
| | `lint` | Static analysis. `--fix` applies automatic fixes |
| | `doc` | Generate documentation (not implemented) |
| | `ide vs` / `ide vscode` | Generate IDE files ([Development tools specification](dev-tools.md)) |
| Dependencies | `add` / `remove` | Add / remove dependencies |
| | `update` | Update the lock file |
| | `tree` | Display the dependency tree |
| | `fetch` | Download dependencies in advance (for offline work) |
| | `vendor` | Copy dependencies into the repository (an approach we think is favored in game development) |
| Toolchain | `toolchain list` / `toolchain default` | List detected compilers / select the default |
| | `toolchain install` | Automatic compiler installation (not implemented) |
| Environment diagnostics | `doctor` | Diagnose whether VS / Clang / clang-format, etc. are usable, and suggest fixes |
| Distribution | `install` | Install built executables (not implemented) |
| | `package` / `publish` | Package / publish (not implemented) |
| cuno itself | `self update` / `self uninstall` | Update or uninstall cuno itself ([Distribution specification](distribution.md#self-update)) |
| Information | `metadata` | Output project information as JSON (for IDE and external tool integration) |

## cuno-specific commands

- **`doctor`**: Immediately shows what is missing and how to fix it, addressing the "can't start casually" pain point.
  - Reason: C/C++ development on Windows often stumbles on the initial environment setup.
- **`toolchain`**: Toolchain management is integrated into cuno itself rather than split into a separate tool.

## Common options

### Available for all commands

| Option | Description |
|---|---|
| `-v, --verbose` | Verbose output. For build commands, also prints the compiler commands that were run, and why each step ran ([Build specification](build.md#deciding-what-changed)) |
| `-q, --quiet` | Minimal output |
| `--color <when>` | Coloring (auto / always / never) |

`-q` leaves out only status lines. Status lines are progress and summary lines (`Compiling`, `Running`, `Finished`, `Created`, `Removed`, `cuno doctor`'s `Selected`, `Found` and `Info`, and so on).

Even with `-q`, errors, warnings, `help:`, a command's results (`cuno test`'s line for each test and its `test result:` line, and so on), and the output of other programs such as the compiler are kept. The note on `-q` in each command's section applies this rule, and new commands follow it too.

`-v` and `-q` cannot be given together (a usage error, exit code 2). Between `[term] verbose = true` in a configuration file and `-q`, `-q` wins.

- Reason: as with `--color`, a setting given explicitly in command arguments takes precedence over the configuration files.

After the arguments are parsed, every command reads the configuration files ([Configuration files specification](manifest.md)) before it starts its own work. So `[term] color` and `[term] verbose` apply to every command (`--help`, `cuno` with no command, and usage errors are printed before the files are read, as below).

A configuration file that cannot be read, or has an error, is an error (exit code 3), and the command's work does not start. `cuno doctor`, however, reports it as a problem and goes on diagnosing ([`cuno doctor`](#cuno-doctor)).

`cuno new` alone reads only the user's `<cuno home>/config.toml`, and does not read the `Cuno.toml` and `.cuno/config.toml` of a project around the current directory. When the user's `config.toml` cannot be read or has an error, it is an error (exit code 3) as for other commands, and nothing is created.

- Reason: what `cuno new` creates is a new package, and the surrounding project's settings do not belong to that package. Even if that project's settings are broken, that is no reason to stop creating the new package.

### Available for build commands (`build` / `run` / `check` / `test` / `bench`)

| Option | Description |
|---|---|
| `--release` | Build with the release profile |
| `--profile <name>` | Build with the specified profile: `dev`, `release`, or a custom profile in `Cuno.toml` ([Build specification](build.md#profiles)). One that does not exist is an error (exit code 3) |

`cuno lint` does not accept these two (specifying one is an unknown option, exit code 2). The reason is in [Development tools specification](dev-tools.md#target-files).

### Available for build commands and `lint` (`build` / `run` / `check` / `test` / `lint`)

| Option | Description |
|---|---|
| `--compiler <name>` | Compiler to use (msvc / clang / clang-cl / gcc / apple-clang). See `compiler` in [Configuration files specification](manifest.md) for the values |
| `--target <target>` | Cross-compilation (not implemented). Reserved only; specifying it is an error (exit code 3) ([Toolchain specification](toolchain.md)) |
| `--target-dir <path>` | Output directory ([Build specification](build.md)). Relative paths are resolved against the current directory (the same applies to the `CUNO_TARGET_DIR` environment variable) |
| `-j, --jobs <n>` | Number of parallel jobs. Defaults to the number of CPU cores |
| `--priority <priority>` | Priority the build steps run at (`low` / `normal`). Defaults to `low` ([Build specification](build.md#parallelism-and-priority)) |
| `--locked` | Error (exit code 3) if `Cuno.lock` would need rewriting. For CI ([Dependencies specification](dependencies.md#when-sources-are-fetched-and-what-is-used)). `fetch` and `tree` accept it too |
| `--offline` | Do not use the network. Error (exit code 3) if a dependency is not in the cache. `add`, `remove`, `fetch` and `tree` accept it too |
| `-p, --package <name>` | Workspace member to target. Repeatable. `fmt` accepts it too. Without it, the targets depend on where cuno is run ([Configuration files specification](manifest.md#locating-the-workspace-and-choosing-targets)) |

Values of `--color`:

| Value | Meaning |
|---|---|
| `auto` | Color only when writing to a terminal. The default |
| `always` | Always color |
| `never` | Never color |

Coloring follows the highest of the following.

1. `--color`
2. `[term] color` in a configuration file ([Configuration files specification](manifest.md#term))
3. The `NO_COLOR` environment variable. If it is set, it is treated as `never`, even when its value is empty
4. The default `auto`

Reason: under the NO_COLOR convention, a setting the user gave explicitly in arguments or a configuration file takes precedence over NO_COLOR. You can keep `NO_COLOR` set for the whole environment and still color cuno alone.

The `CLICOLOR` / `CLICOLOR_FORCE` environment variables are not read. To color output that is not a terminal, use `--color always` or `[term] color = "always"`.

- Reason: there are already two ways to always color, and this avoids adding more environment variables to read and more precedence rules.

`--help`, `cuno` with no command, and usage errors (exit code 2) are printed before the configuration files are read, so `[term] color` does not apply; they follow `--color`, `NO_COLOR` and the default `auto`, in that order. When the value of `--color` itself is invalid, the color of that usage error is decided as if `--color` were absent.

Errors shown before the configuration files have been read (such as errors in a configuration file itself) are colored as decided by `--color` and `NO_COLOR` alone.

### Without a command (`--version` / `--help` / no arguments)

| Invocation | Stream | Output | Exit code |
|---|---|---|---|
| `cuno --version` (`-V`) | stdout | First line is `cuno <version> (<commit> <date> <target>)` | `0` |
| `cuno --help` (`-h`) | stdout | Usage (English) | `0` |
| `cuno` (no command) | stdout | The same usage as `--help` | `0` |

`cuno` with no command is not treated as a usage error (same as cargo).

The first line of `--version` starts with `cuno <version>`. The parentheses that follow give these values, separated by spaces.

```text
cuno 0.8.0 (1a2b3c4d5 2026-12-24 x86_64-pc-windows-msvc)
```

- `<commit>`: the first 9 digits of the hash of the commit that was built.
- `<date>`: the date of that commit (`YYYY-MM-DD`).
- `<target>`: the target that was built for (`x86_64-pc-windows-msvc`, `x86_64-unknown-linux-musl`, `aarch64-apple-darwin`, and so on).
- A value that is not known is left out, never filled with a guess. When built from the crates.io package (`cargo install cuno`), there is no git history, so the commit recorded in the package is used and the date is left out. When no value is known, the parentheses are left out too.
- The `cuno <version>` part keeps its form. Any other information goes in the parentheses after it and on the second and later lines.
- Reason: to tell apart, for the same version, a release binary, a `cargo install` from a later commit, and a local build. A bug report or a CI log then shows which commit and which OS the binary was built for.
- Reason (the first part keeps its form): scripts read the leading `cuno <version>`.

## Per-command options

### `cuno new <path>`

| Option | Description |
|---|---|
| `--std <standard>` | The standard. It also decides the language (C for `c11` / `c17` / `c23`, C++ for `c++17` / `c++20` / `c++23`). One C and one C++ standard can be given together, separated by `,` (`--std c17,c++20`). Default `c++20` |
| `--compiler <name>` | The compiler written to `[toolchain] compiler` in `Cuno.toml` (the values are those of the build commands' `--compiler`). Not written if omitted |
| `--name <name>` | Package name. Defaults to the directory name |
| `--vcs <kind>` | Version control (git / none). Default git |
| `--lib` | Create a library package (`kind = "static"`; change the kind in `Cuno.toml` after creation) |

**Package name rules**: Only alphanumerics, `-`, and `_`. Must start with a letter. Violations are an error (exit code 2). If `--name` is omitted and the directory name does not satisfy the rules, it is also an error, and the user is directed to specify the name with `--name`.

- Windows reserved names (`con`, `prn`, `aux`, `nul`, `com1` to `com9`, `lpt1` to `lpt9`, in any case) are also an error, on every OS.
  - Reason: a package name becomes a directory name and an executable name. On Windows, files or directories with these names cannot be created, or are hard to remove once created.
- The names of the directories cuno makes in the profile's directory (`bench`, `coverage`, `gen`, `lib`, `obj`, `test`, in any case) are also an error (exit code 2), on every OS, and nothing is created. With `--lib` they are not, since no default executable is made.
  - Reason: the package name becomes the default executable's name, and the build commands refuse an executable of that name (exit code 3; [Project layout specification](project-layout.md#entry-files-and-package-body)). That a package just made would not build is shown before it is made. The exit code is also the build's.

**If the target directory already exists**, it is an error (exit code 2). Turning an existing directory into a project is handled by [`cuno init`](#cuno-init-path).

On Windows, if `<path>` depends on the drive (`/x`, which starts with `\` or `/` without a drive, or `C:x`, which has no separator after the drive), it is an error (exit code 3) and nothing is created.

```text
error: the path is `<path>`, which depends on the current drive
help: write an absolute path, or a path relative to the current directory
```

- Reason: where it would be created changes with the drive, and the per-drive current directory, at the time. This is the same treatment as paths such as `--target-dir` ([Configuration files specification](manifest.md)).

The standard given by `--std` is written to `Cuno.toml` as its language's key (`c-std` for C, `cxx-std` for C++) ([Configuration files specification](manifest.md)). When both C and C++ are given, both keys are written and the package is a C++ package. The generated sample has C++ code calling C code ("Generated files" below).

- Reason: both are given to mix C sources into a C++ package. For C++ to call a C function, the declaration must be enclosed in `extern "C"`, and the sample shows how to write it.
- Separating with `,` is the only way to write it. Repeating `--std` is an error (exit code 2). With spaces around `,` (`--std "c17, c++20"`), each item between the `,` is read with its spaces as one standard, and the unknown-standard error is shown.
  - Reason: there is one way to write it. A string in quotes looks like one value, not like two standards in a list.
- The same standard written twice (`--std c17,c17`) counts as one.
- Two different standards of one language (`--std c17,c23`) are an error (exit code 2), and nothing is created, since which one to use cannot be decided.
- A space-separated list (`--std c17 c++20`) is not accepted. The last argument of `cuno new` is the path, so `c++20` could not be told apart from the path.

A valid `--compiler` name is written as it is. Whether that compiler is on this machine is not checked (if it is not found, the first build reports it as a selection error; [Toolchain specification](toolchain.md)). An unknown name gives the same error as the build commands' `--compiler` (exit code 3), and nothing is created.

- Reason: the detected compiler is not written when none is given, because `Cuno.toml` is shared by the team and the build would fail for a member who lacks that compiler. A per-machine choice goes in `.cuno/config.toml` or the user-level config.

`--lib` creates a library package ([Project layout specification](project-layout.md#libraries)). What it creates is listed in "Files generated with `--lib`" below.

Values of `--vcs`:

| Value | Meaning |
|---|---|
| `git` | Initialize as a Git repository and generate `.gitignore`. The default |
| `none` | Do not initialize version control |

With `git`:

- If git is not installed, a warning is printed and the behavior is the same as `none`.
- When creating inside an existing Git repository, `git init` is not run (same as cargo). `.gitignore` is still generated.
- git is run as it is for fetching dependencies ([Dependencies specification](dependencies.md), "Fetching and the cache"): it is found on `PATH` the same way, and the variables that point at another repository (`GIT_DIR` and the like) are not passed to it.
  - Reason: when `cuno new` runs inside a git hook, it does not initialize another repository instead of the package it made and report success.

#### Generated files

| File | Contents |
|---|---|
| `Cuno.toml` | `name` / `version` (`0.1.0`) under `[package]`, and the key for `--std`'s language (`c-std` or `cxx-std`, both when both are given; `cxx-std = "c++20"` without `--std`). `hardening = "standard"` under `[build]` (a new project starts hardened; [Configuration files specification](manifest.md#build)). `compiler` under `[toolchain]` only when `--compiler` is given. Otherwise no compiler is written (left to automatic selection) |
| `src/main.cpp` (`src/main.c` for C) | A `main` that calls a function in `src/calc.cpp` (`src/calc.c` for C, and for both C and C++) and prints the result. The output fits the standard: `std::cout << ... << '\n'` for C++17 / C++20, `std::println` for C++23, the sample itself switching with `#if` to `std::cout << std::format(...)` where the standard library has no `std::println` (no `__cpp_lib_print`, as with GCC 13's libstdc++), `printf` for C |
| `src/calc.cpp` / `src/calc.h` (`.c` / `.h` for C; `.c` / `.h` for both C and C++) | A small function and its in-source tests ([Testing specification](testing.md)). With both C and C++, it is a C function called by `src/main.cpp`, and the declaration in `src/calc.h` is enclosed in `extern "C"` under `#ifdef __cplusplus`. Names that clash with standard headers (`math.h`, etc.) are avoided (since `src/` is on the include path, a clash would cause the standard library's `#include <math.h>` to pick up this file instead) |
| `.gitignore` | `target/`, `.cuno/`, `compile_commands.json`, `.clang-format`, `.clang-tidy`, `/*.sln` (the last four are generated by cuno; see [Development tools specification](dev-tools.md) and [`cuno ide vs`](#cuno-ide-vs)) |

Empty `tests/` / `examples/` / `benches/` directories are not created.

#### Files generated with `--lib`

| File | Contents |
|---|---|
| `Cuno.toml` | The same `[package]` as above, and `kind = "static"` under `[lib]` |
| `include/<name>/<name>.h` (`.h` for C too) | The declaration of the public function, marked with `<NAME>_API` |
| `src/<name>.cpp` (`.c` for C) | That function's implementation, and its in-source tests |
| `tests/<name>.cpp` (`.c` for C) | An integration test that reads only the public header, with `#include <name/name.h>`, and calls the function |
| `src/<name>-c.c` / `src/<name>-c.h` (only with both C and C++) | A C function called by the function in `src/<name>.cpp` (`my_lib_add` for `my-lib`), and its in-source tests. The header is not public (it is inside `src/`). The declarations are enclosed in `extern "C"` under `#ifdef __cplusplus` |
| `.gitignore` | The same as above |

No `main` is created. Right after creation, `cuno build`, `cuno fmt --check`, `cuno lint` and `cuno test` pass without warnings on every compiler (MSVC, clang-cl, clang, GCC) and every standard.

The public function is `int add(int a, int b)`, as in the `cuno new` sample. File and directory names use the package name as it is (`include/my-lib/my-lib.h` for `my-lib`). Inside the code, the identifier made from the package name with `-` turned into `_` is used (`my_lib` for `my-lib`).

With `--lib`, a name the generated code would break on is an error (exit code 2), and nothing is created.

```text
error: `<name>` cannot name a library: <reason>
help: name the package with --name
```

Whatever the language, these names are refused.

- The keywords of C and C++ (`int`, `class`, `and_eq` and so on). Whatever `--std` is, the keywords of every standard cuno handles (up to C23 and C++23) are refused. Compared with case.
- `std` (the C++ standard library's namespace). Compared with case.
- The names of these macros (those cuno defines and those the standard headers read by the samples and the test runtime define): `NDEBUG`, `assert`, `errno`, `NULL`, `EOF`, `stdin`, `stdout`, `stderr`, `offsetof`, `setjmp`, `va_arg`, `va_copy`, `va_end`, `va_start`. Only these, compared with case.
- A name whose identifier contains `__` or ends with `_` (`a__b`, `a-_b`, `a_`, `a-` and so on). C and C++ reserve such identifiers.
- `cuno`, or a name beginning with `cuno_` or `cuno-` (in any case). This keeps them from colliding with cuno's own names (`CUNO_TEST`, `<cuno/...>`).
- `main` (in any case). `src/main.*` would be an entry file, not part of the library's body.

Reason: the name becomes a C++ namespace, a C prefix and file names. With these names `cuno new` would report success while the generated package does not build (with `std` it builds, with undefined behaviour).

The code is written the way its language writes a library.

- C++: the header uses `#pragma once`. `add` is in the identifier's namespace (`my_lib::add` for `my-lib`).
  - Reason: so that packages that depend on one another do not collide in their names.
- C: the header uses an include guard (`<NAME>_<NAME>_H`; `MY_LIB_MY_LIB_H` for `my-lib`).
  - The function name has the identifier as its prefix (`my_lib_add` for `my-lib`).
    - Reason: C has no namespaces. When two libraries with a function of the same name are linked, one of them is used silently, by link order.
  - The declarations are enclosed in `extern "C"` under `#ifdef __cplusplus`.
    - Reason: so that a C++ package depending on this library does not fail to link because of how names are mangled.
- Both C and C++: the public header, `src/<name>.cpp` and the integration test are those of C++. `add` in `src/<name>.cpp` calls the C function in `src/<name>-c.c`. The C function's name and the header's include guard (`<NAME>_C_<NAME>_H`; `MY_LIB_C_MY_LIB_H` for `my-lib`) follow the C style.
  - Reason: the C function, though not public, goes into the library and is linked. So that its name does not collide with other libraries, it gets a prefix, as in C.
  - Reason: the C files are not put in a directory under `src/`. `src/` is searched before the public headers on the include path, so a directory with the package's name (`src/c/c.h` for the name `c`) would hide the public header `<name>/<name>.h`. The include guard also differs from the public header's (`<NAME>_<NAME>_H`) for every name.

As with `cuno new`, the tests are written with the `cuno/test.h` macros in every standard ([Testing specification](testing.md)). No `main` is written (`cuno test` provides it).

#### Output and errors

Once everything is created, the following line is printed (not under `-q`).

```text
     Created `<name>` package
```

The errors in the table below are exit code 2. A file or directory that cannot be created is exit code 3.

| Case | Message |
|---|---|
| The name does not satisfy the rules | `` error: `<name>` is not a valid package name `` and `help: a package name starts with a letter and has only letters, digits, - and _`. If the name came from the directory name, `help: name the package with --name` is also printed |
| The name is a Windows reserved name | `` error: `<name>` is a reserved name on Windows `` and `help: choose another name` |
| The name is the name of a cuno directory | `` error: `<name>` cannot name a package: its executable would take the name of cuno's `<directory>` directory `` and `help: choose another name; bench, coverage, gen, lib, obj and test are cuno's`. If the name came from the directory name, `help: name the package with --name` is also printed |
| The target already exists | `` error: `<path>` already exists `` |
| `--std` is a standard cuno does not know | `` error: `<standard>` is not a standard cuno knows `` and `help: use one of c11, c17, c23, c++17, c++20, c++23` |
| `--std` gives two different standards of one language | `` error: --std gives two <language> standards, `<standard>` and `<standard>` `` and `help: give at most one C standard and one C++ standard` (`<language>` is `C` or `C++`) |

If git is not found, the following warning is printed.

```text
warning: git was not found; the package is not under version control
```

If `git init` fails, this too is only a warning (the files have already been created, so what was created is not removed).

```text
warning: git init failed: <git's output>
```

### `cuno init [path]`

Makes an existing directory (the current directory by default) into a package. The options are those of `cuno new` (`--std`, `--compiler`, `--name`, `--vcs`, `--lib`). The package name rules, the handling of `--std` and `--compiler`, and the rejection of a `[path]` that depends on the drive are also those of `cuno new`.

What it writes depends on what the directory holds.

| In the directory | What it writes |
|---|---|
| An entry file in `src/` (`src/main.*`, or a source directly in `src/bin/`; [Project layout specification](project-layout.md#entry-files-and-package-body)) | `Cuno.toml` only |
| No source at all (`.c` / `.cpp` / `.cc` / `.cxx`) | `Cuno.toml`, plus the same `src/main.*` and `src/calc.*` as `cuno new` |
| Sources, but neither of the above (sources only outside `src/`, or no entry file in `src/`) | Nothing; an error (exit code 2) |

- Reason: a source outside `src/` is not written into `[[bin]]` because cuno gathers the package body only from `src/`. Writing only the entry point would leave the other sources unbuilt, and the link would fail.

The language is decided by `--std`, and is C++ when both C and C++ are given (as for `cuno new`). Without `--std`, it is decided from the sources in `src/`: C++ if there is any C++ source (`cxx-std = "c++20"`), C if there are only `.c` files (`c-std = "c17"`), and C++ when there are no sources (as for `cuno new`).

`Cuno.toml` holds what `cuno new` writes (`name` / `version` of `[package]`, the language's key, and `hardening = "standard"` under `[build]`; `[toolchain]` only when `--compiler` is given).

With `--lib`, a name that cannot name a library is an error, as with `cuno new --lib`. `Cuno.toml` also gets the `[lib]` that `cuno new --lib` writes, and the table above reads as follows.

- No source at all: the files `cuno new --lib` makes are written.
- Sources in `src/`: only `Cuno.toml` is written. Having no entry file is not an error (the error `src/ has no executable to build`, for the table's third row when there is no entry file, does not happen with `--lib`). With an entry file, the package has both a library and an executable.
- That `src/` cannot become a library (only entry files, so a `static` library has no body source, for example): the same error the build gives (exit code 3; [Project layout specification](project-layout.md#libraries)), and nothing is written. Every error the build gives when it collects the sources is treated this way.
- Sources only outside `src/`: the same error as without `--lib`.

> [!NOTE]
> When existing sources define `<NAME>_API` themselves (`#define <NAME>_API __declspec(dllexport)` and the like, common in Windows libraries), it overlaps cuno's definition (`<NAME>_API` on the command line), and the build may give a redefinition warning (an error with `warnings-as-errors`). `cuno init --lib` does not look for this. The user removes that definition and leaves it to cuno's ([Project layout specification](project-layout.md#libraries)).

**No existing file is overwritten.** If any file it would write is already there, it writes nothing and reports an error. The exceptions are `.gitignore` and "Importing a hand-written `.clang-format` / `.clang-tidy`" below.

**Importing a hand-written `.clang-format` / `.clang-tidy`.** When the directory itself holds a `.clang-format` / `.clang-tidy` without the mark cuno puts on the files it generates ([Development tools specification](dev-tools.md#configuration)), its settings are imported into `[fmt]` / `[lint]` of `Cuno.toml`, and the file is replaced with the one cuno generates. The import happens once; from then on, `Cuno.toml` is the source of truth.

- Reason: if the file were kept, editors would go on reading the hand-written file, and their results would diverge from `cuno fmt` / `cuno lint`. Keeping both in sync would make two sources of truth. The original content moves into `Cuno.toml`, and under Git it can be restored from the history.
- How `.clang-format` maps.
  - `BasedOnStyle` goes to `style` (case-insensitive; `llvm`, `google`, `microsoft`, `mozilla`, `webkit`, `chromium`, `gnu`). Without it, `style = "llvm"`, the same as clang-format's default.
  - `IndentWidth` and `ColumnLimit` go to `indent-width` and `column-limit`. `UseTab: Never` becomes `use-tabs = false`, and `UseTab: ForIndentation` becomes `use-tabs = true`. Without `TabWidth`, the style's tab width (4 for `microsoft`, 8 for the others) is written to `[fmt.clang-format]`.
  - Every other key (including the other values of `UseTab`) goes to `[fmt.clang-format]` as written (nested tables and lists included).
  - Several documents split by `Language` are read as clang-format reads them. The one with `Language: Cpp` is imported over the leading document that has no `Language`. If the `Language: Cpp` one sets `BasedOnStyle`, however, the first document is not used. Without a `Language: Cpp` document, the first one with no `Language` is imported.
- How `.clang-tidy` maps.
  - It sets `preset = "none"`; the patterns in `Checks` that start with `-` go to `allow`, and the others to `warn`.
  - Every `warn` pattern that a `WarningsAsErrors` pattern contains whole moves to `deny`. A pattern narrower than a `warn` pattern is added to `deny` as it is.
  - `CheckOptions` go to `[lint.check-options.<check>]` (a `<check>.<option>` name is split at its last `.`).
- The following are not imported, and each is named in a warning.
  - A name or value that `[fmt.clang-format]`, `allow` and the others do not accept.
  - `BasedOnStyle: InheritParentConfig`, and a document for another `Language`.
  - A `.clang-tidy` key that `[lint]` does not have, such as `HeaderFilterRegex`, `ExtraArgs` or `FormatStyle`.
  - In `Checks`, two overlapping patterns of opposite sign that cuno would put in the reverse of the written order (cuno puts the broader pattern first; [Development tools specification](dev-tools.md#allow--warn--deny)). If the later pattern contains the earlier one whole, the earlier is not imported; otherwise the later is not. The former gives the same result as clang-tidy.
  - In `WarningsAsErrors`, a pattern that no pattern in `Checks` enables, a pattern that covers only part of a `Checks` pattern, a narrower pattern that also covers checks in `allow`, and a pattern that starts with `-` (cuno has no way to exempt a check from errors).
- A leading BOM is skipped. A file that is not UTF-8, YAML that cannot be read, and a file that uses an alias (`*name`), is larger than 1 MiB, or nests tables and lists more than 32 deep, is an error (exit code 3), and nothing is written.
  - Reason: `cuno init` may be run in a repository fetched from elsewhere. An alias can expand without end in a few lines.
- For each file imported it prints the status line `Imported .clang-format into [fmt]` (`into [lint]` for `.clang-tidy`), not under `-q`.
- It does not read the settings of other build tools, such as `CMakeLists.txt`.

With `--vcs git` (the default), the `.gitignore` lines of `cuno new` (`target/` and the others) that an existing `.gitignore` lacks are added at its end (its existing lines, line endings and BOM are kept). Without a `.gitignore`, one is created.

- Reason: making an existing project into a package creates new files that cuno generates (`target/` and the others). Without these lines they are easy to commit by mistake.

Git is handled as by `cuno new` (inside an existing repository there is no `git init`; when git is missing or `git init` fails, there is only a warning).

When done, it prints the following line (not under `-q`).

```text
     Created `<name>` package
```

| Case | Message |
|---|---|
| The directory does not exist | `` error: `<path>` does not exist `` and `help: use cuno new to create a package in a new directory` |
| The path is not a directory | `` error: `<path>` is not a directory `` |
| A `Cuno.toml` is already there | `` error: `<path>` already has a Cuno.toml `` |
| Sources only outside `src/` | `` error: sources found outside src/: <sources found> `` and `help: move them under src/, with the program's main in src/main.cpp (or src/main.c)` |
| Sources in `src/` but nothing that becomes an executable (no entry file) | `` error: src/ has no executable to build `` and `help: put the program's main in src/main.cpp (or src/main.c), or each program in src/bin/` |
| Something else is already where a file it would write, or a directory above it, goes (`src` is a file when `src/main.cpp` is to be written, for example) | `` error: <file> already exists `` and `help: cuno init writes no file that is there; move it aside, or add Cuno.toml by hand` |
| With `--vcs git`, an existing `.gitignore` cannot be added to (not a file, a link, or not readable as UTF-8) | `` error: cannot add to .gitignore: <reason> `` and `help: make it a text file in UTF-8, or use --vcs none` |

When many sources are found, the first 5 are named, with the number of the rest (`and 2 more`).

Inside `src/`, sources are looked for by the same rules the build uses to collect them (a directory whose name starts with `.` is read too; [Project layout specification](project-layout.md#entry-files-and-package-body)).

- Reason: if init and the build looked by different rules, they could disagree, for example init writing the template because it found "no source" while the build then collected other sources too and linked them.

As in the build, the following are errors (exit code 3), and nothing is written. These are decided before other mistakes, such as in the name or the language.

| Case | Message |
|---|---|
| `src/` itself has its own `Cuno.toml` | `error: src/ has its own Cuno.toml, which would make it another package` |
| A directory in `src/` cannot be read | ``error: cannot read <directory>: <reason>`` |

Outside `src/`, where the package body is not collected from, sources are not looked for in the top-level `target/`, in a directory whose name starts with `.` (where tools keep their files, such as `.git/`), in a directory with its own `Cuno.toml` (another package), or through a link. Whether a directory is `src/` and whether it is `target/` are decided by the file system's rules, as the build decides them (on Windows, `Src/` is `src/` and `Target/` is `target/`).

Every error is decided before anything is written. When it stops on an error, nothing half-written is left behind.

### `cuno run`

| Option | Description |
|---|---|
| `--bin <name>` | The executable to run (required if there are several; if omitted, an error lists the candidates) |
| `-- <args...>` | Everything after `--` is passed to the program |

The working directory at run time is **the project root** (where `Cuno.toml` is). This is the base for loading game assets with relative paths.

Builds as `cuno build` does (with the same output and the same handling of failures), then runs the chosen executable.

How the executable is chosen: if there is only one, that one; with `--bin`, the one of that name. On Windows, names are compared without regard to case, as when checking for duplicate executable names (`--bin APP` runs `app`; see [Project layout specification](project-layout.md#entry-files-and-package-body)). Both are checked before building.

- Reason: comparing the same way as the duplicate check means exactly one executable matches, and it is the same file in the output directory too.

If there are several and no `--bin`, it is an error (exit code 2), and `help:` lists the candidates' names.

```text
error: several executables can be run; choose one with --bin
help: available: app, tool
```

When there is no executable of the name given to `--bin`, it is also an error (exit code 2), with the same `help:`.

```text
error: no executable named `x`
```

Before running, a `Running` line shows the executable's path (relative to the current directory; absolute if it is not under it). Not printed with `-q`.

```text
    Finished `dev` profile [unoptimized + debuginfo] in 1.24s
     Running `target\debug\app.exe`
```

The program is given the environment variables cuno received, as they are (not the Windows environment resolved for the compiler). stdin, stdout and stderr stay connected.

The exit code is the program's exit code ([Exit codes](#exit-codes)).

When the program ends with one of the exit codes in the table below (a crash, or a DLL that failed to load), the exit code is still returned as it is, and the following line is written to standard error. With an exit code not in the table, nothing is written.

```text
error: `target\debug\app.exe` ended with exit code 0xC0000005, access violation
```

The path is the one in the `Running` line. The DLL rows are failures before the program starts, so no line says it crashed.

`cuno test` gives the same names to the exit code of a test that ended without writing its result, and of a test executable whose `--list` failed ([Testing specification](testing.md#output)).

| Exit code | Name | Common causes |
|---|---|---|
| `0xC0000005` | `access violation` | Accessing null or freed memory |
| `0xC00000FD` | `stack overflow` | Recursion too deep, a large local array |
| `0xC0000094` | `integer division by zero` | Dividing an integer by 0 |
| `0xC0000095` | `integer overflow` | `INT_MIN / -1` |
| `0xC000001D` | `illegal instruction` | An instruction the CPU does not have (a build for another CPU) |
| `0xC0000096` | `privileged instruction` | An instruction not usable in user mode |
| `0xC0000374` | `heap corruption` | A double free, writing outside an allocation |
| `0xC0000409` | `fail fast` | `abort()` in a Release build, `__fastfail`, a failed security check |
| `0x80000003` | `breakpoint` | `__debugbreak()` without a debugger |
| `0xC0000135` | `DLL not found` | A DLL that is needed cannot be found |
| `0xC0000139` | `entry point not found` | A function the program needs is missing from a DLL (a different version of the DLL) |
| `0xC0000142` | `DLL initialization failed` | A DLL failed to initialize |

- Reason: these exit codes cannot be read without knowing Windows' exception codes (NTSTATUS).
- Reason: `0xC0000409` is `STATUS_STACK_BUFFER_OVERRUN` in Windows, but its main causes are `abort()` and an uncaught exception, so it is called by the name of the mechanism that raises it (fail fast).
- Reason: codes not in the table get no name because they cannot be told apart from an ordinary exit (`abort()` in an MSVC Debug build ends with `3`, the same as `exit(3)`).
- Reason: `0xC000013A`, from stopping with `Ctrl+C`, is not in the table, because the user knows they stopped it.

On Linux and macOS, when the program is ended by a signal, the exit code is 128 + the signal number (139 for `SIGSEGV`), and the following line goes to standard error. A name is given for `SIGSEGV`, `SIGABRT`, `SIGFPE`, `SIGILL`, `SIGBUS`, `SIGTRAP`, `SIGKILL`, `SIGTERM` and `SIGINT`; for any other signal only the number is shown. The numbers are that system's (`SIGBUS` is 7 on Linux and 10 on macOS).

```text
error: `target/debug/app` was killed by signal 11 (SIGSEGV)
```

- Reason: using the same number as the shell lets a script tell it apart from a normal exit. Returning 1 for a signal would make it indistinguishable from a program that exited normally with 1.

### `cuno test [filter]`

| Option | Description |
|---|---|
| `[filter]` | Run only tests whose names contain the given string |
| `--nocapture` | Always show stdout and stderr during tests (by default, only for failed tests) |
| `--junit <path>` | Also write the results as JUnit-format XML ([Testing specification](testing.md#junit-report)). The exit code does not change |
| `--timeout <seconds>` | Time limit for one test. Takes precedence over `[test] timeout` in `Cuno.toml`. `0` means no limit ([Testing specification](testing.md#execution)) |
| `--fail-fast` | Once a test has failed, start no new tests ([Testing specification](testing.md#execution)) |

The common options for build commands (`--release`, `--profile`, `--compiler`, `--target-dir`, `-j`) are also available.

cuno builds the test build ([Build specification](build.md#output-directory)) the same way as `cuno build` (with the same output and the same handling of failures). Then, for each test executable, a `Running` line shows the executable's path before it runs, and the results are shown in the format of [Testing specification](testing.md#output).

The executable path on the `Running` line is relative to the current directory, as for `cuno run` (absolute if it is not under it). With `-q`, the `Running` line is not printed (the test lines, the failure details and the `test result:` line still are).

The filter applies to every test executable alike. An executable with no matching tests still prints `running 0 tests`.

Exit codes: `0` when everything passes (including when the filter matches no tests). `1` if even one test fails. A test executable whose list cannot be taken ([Testing specification](testing.md#output)) also gives `1`. A build failure is also `1` ([Exit codes](#exit-codes)).

### `cuno bench [filter]`

| Option | Description |
|---|---|
| `[filter]` | Run only benchmarks whose names contain the given string |
| `--timeout <seconds>` | Time limit for one benchmark. Takes precedence over `[test] timeout` in `Cuno.toml`. `0` means no limit |

The common options for build commands (`--profile`, `--compiler`, `--target-dir`, `-j`, `-p`) are also available. The default profile is `release` (`--release` is not needed).

cuno builds the benchmark executables, one per file in `benches/` ([Build specification](build.md#output-directory)), the same way as `cuno build`. Then, for each executable, a `Running` line shows the executable's path before it runs, and the results are shown in the format of [Testing specification](testing.md#benchmarks). With `-q`, the `Running` line is not printed.

- Reason (`release` by default): timing unoptimized code is of little use. To measure with `dev`, choose it by writing `--profile dev`.

Exit codes: `0` when everything was measured (including when the filter matches nothing, or there is no `benches/`). `1` if even one benchmark exited abnormally or was stopped by the time limit. An executable whose list cannot be taken also gives `1`. A build failure is also `1`.

### `cuno clean`

| Option | Description |
|---|---|
| `--release` / `--profile <name>` | Delete only that profile's output. If not specified, the entire output directory is deleted |
| `--target-dir <path>` | The output directory to delete (follows the precedence in [Build specification](build.md)) |

Without a profile, the entire output directory is deleted; with one, only `<output dir>/<profile dir>` (`debug` for `dev`). Nothing outside the output directory is deleted.

Before deleting, the output directory is checked by the rules in [Build specification](build.md#output-directory). An output directory that is the project itself or above it, or one outside the project set by the project's own settings (`Cuno.toml`, `.cuno/config.toml`), is an error (exit code 3), and nothing is deleted.

Run outside a project, it is the same error as `cuno build` (exit code 3).

If the output directory exists and has no cuno marker (`.cuno-target`, [Build specification](build.md#output-directory)) directly in it, nothing is deleted and it is an error (exit code 3). With a profile too, it is the marker directly in the output directory that is checked.

```text
error: `<output dir>` was not made by cuno; not removing it
help: remove it yourself, or set target-dir to a directory cuno builds into
```

If the directory to delete does not exist, nothing is done and it succeeds.

If a removal fails (a file is in use by another program, for example), it is an error (exit code 3). What was already removed stays removed.

At the end, the number of files deleted is shown (`file` for one; not printed with `-q`).

```text
     Removed 42 files
```

### `cuno fmt`

| Option | Description |
|---|---|
| `--check` | Do not format; fail if any file is not formatted (for CI) |

At the end, the number of files rewritten is shown (`file` for one; not printed with `-q`).

```text
   Formatted 3 files
```

`--check` writes nothing. For each file that is not formatted it prints an `error:` line, then ends with a `help:` line and exit code 1. If every file is formatted, it prints nothing and exits with code 0.

```text
error: `src/main.cpp` is not formatted
help: run cuno fmt to format them
```

- Reason: clang-format's own check prints several lines for each place that is off, so even a single misformatted line takes a dozen or more lines. There is only one way to fix it, `cuno fmt`, so the file names are enough.

A file that could not be formatted is reported in the following form and left as it was. The other files are still formatted, the `Formatted` line is still printed, and the exit code is 1.

```text
error: could not format `src/main.cpp`: <reason>
```

A file that changed while it was being formatted, and a non-empty file for which clang-format printed nothing, are also reported in this form and not rewritten.

- Reason: a file is not rewritten in place; the new content is written next to it and then replaces it. If cuno stops partway, no half-written file is left behind, and changes saved during formatting are not lost.

If clang-format does not accept `[fmt.clang-format]` (an unknown key, for example), it is an error (exit code 3) before any formatting starts.

### `cuno lint`

| Option | Description |
|---|---|
| `--fix` | Fix findings that can be fixed automatically |

Findings are printed as clang-tidy shows them (`file:line:column: warning: ... [check name]` and an excerpt of the code). clang-tidy runs for each source in parallel according to `-j`, and its output is grouped per source so that it does not interleave.

clang-tidy's summary lines (`N warnings generated.` and the like) are not printed. When the same finding in the same header comes from several sources, it is printed only once. Findings in files outside the package are not printed, but compile errors (`clang-diagnostic-*` errors) are printed and counted whichever file they are in (because that source could not be analyzed).

- Reason: keeping the findings in their original form lets editors and CI read them as they are. Rebuilding them risks missing findings when a clang-tidy version changes how they are shown.

Before analyzing, the rules and recipe builds that are not up to date run, as in a build ([Build specification](build.md#custom-rules)). They are shown as `cuno build` shows them: for each package that runs something, one `Compiling` line before its first step starts, with the output of that package's steps under it (including output an up-to-date step printed before and did not run again to print) ([`cuno build` / `cuno check`](#cuno-build--cuno-check)). When nothing runs, no line is printed. No `Finished` line is printed.

- Reason: a warning a dependency's rule prints can be read as that package's.

The sources analyzed are those with a command in compile_commands.json (the package body, entry files, and the sources in `tests/` and `benches/`). Sources that cuno does not build, such as those in `examples/`, are not analyzed. A header is analyzed through the sources that include it.

Each file is analyzed and counted once (also when two `[[bin]]` name the same file). Files are analyzed and shown in path order (as `cuno fmt` does, without regard to case on Windows).

`--fix` fixes only findings in the source files themselves. Headers are not rewritten, and findings in headers are not shown (check them with `cuno lint` without `--fix`).

- Reason: clang-tidy's `--fix` rewrites every header whose findings it is allowed to show. A regular expression that narrows this to the package's own headers cannot be built reliably given the variations in spelling on Windows (letter case, separators), and would end up rewriting third-party headers in `include-dirs`.

With `--fix`, sources are analyzed one at a time. A finding it fixed is shown but counted as neither a warning nor an error.

- Reason: analyzing in parallel could let two analyses rewrite the same file at the same time.

`--fix` does not fix the following sources, and prints a warning.

| Source not fixed | Warning |
|---|---|
| A source that is a symbolic link to a file | ``warning: `src/x.cpp` is a link; cuno lint --fix leaves it`` |
| A source whose fix would reach a file outside the package (such as a declaration in an `include-dirs` header) | ``warning: `src/main.cpp` is not fixed: a fix would change `C:\vend\v.h`, which is not the package's`` |
| A source whose fix would reach a symbolic link inside the package (a header that is a symbolic link, for example), since the symbolic link may lead outside the project | ``warning: `src/main.cpp` is not fixed: a fix would change `C:\proj\include\v.h`, which is a link cuno does not write through`` |

- Reason: allowing a fix that reaches a file outside the package would rewrite third-party headers in `include-dirs`.

A source that `--fix` could not write (read-only, for example) is reported as `error: could not lint`.

When no check is enabled (`preset = "none"` and `warn` / `deny` are both empty), clang-tidy is not run; the following warning is printed, and the exit code is 0. The files for editors (`.clang-format`, `.clang-tidy` and compile_commands.json) are still written for every chosen package, as when there are checks ([Build specification](build.md#output)). Custom rules run too, as when there are checks. So when the compiler cannot be prepared, when the build refuses a setting, or when a rule fails, it is the same error as when there are checks. clang-tidy is not looked for. When compile_commands.json cannot be written, it is only a warning, as for the build, because clang-tidy, which reads it, is not run.

```text
warning: no checks are enabled ([lint] preset = "none" and no warn / deny); nothing was analysed
```

When a name written in `allow` / `warn` / `deny` is not known to the clang-tidy in use (for a wildcard, when it matches no check), the following warning is printed and the analysis continues. `clang-diagnostic-*` (the compiler's own warnings) is exempt from this check, because clang-tidy does not list those as checks.

```text
warning: `bugprone-typoo` in `lint.deny` names no check this clang-tidy has
```

- Reason: clang-tidy silently ignores names it does not know, so a misspelled `deny` that does nothing would go unnoticed.

clang-tidy is stopped after 10 minutes per source, and that source is reported in the following form (exit code 1). The same form is used when clang-tidy exits with a non-zero status and no error finding explains it.

```text
error: could not lint `src/x.cpp`: <reason>
```

At the end, the number of files analyzed and the number of findings are shown (not printed with `-q`).

```text
      Linted 12 files: 3 warnings, 1 error
```

### `cuno build` / `cuno check`

`cuno build` takes common options only. `cuno check` also accepts the following options, which choose what to check.

| Option | Description |
|---|---|
| (none) | Check the program's sources (the package body and entry files) |
| `--tests` | Check only the test build (the package body with `CUNO_TEST` defined, and the sources in `tests/`; [Testing specification](testing.md#execution)) |
| `--all-targets` | Check both the program and the tests |

- Reason: test code is not checked by default because checking the tests means checking the package body again (with `CUNO_TEST` defined), which would slow down everyday checks.

Giving both `--tests` and `--all-targets` is the same as `--all-targets`.

Checking the test build uses the same output location as `cuno test` (where the test build goes). On MSVC it runs the same compile as `cuno test`, so a following `cuno test` only links and runs.

Run outside a project, it is an error (exit code 3). When the settings are also wrong (a wrong output directory setting, a user's `config.toml` that cannot be read or has an error, and so on), only the missing project is reported. `cuno run`, `cuno test` and `cuno clean` do the same.

```text
error: could not find Cuno.toml in <directory> or any parent directory
```

- Reason: outside a project these commands can do nothing. Only the one thing to fix (run inside a project) is reported.

Before building, the compiler's selection and its pairing with the standard library are checked ([Toolchain specification](toolchain.md#minimum-compiler-versions)). If they fail, nothing is built and it is an error (exit code 3).

The output is in the form of [Output](#output).

```text
   Compiling mylib v0.2.0 (path ../mylib)
   Compiling app v0.1.0 (msvc 19.52.37029)
     Running `cl.exe /nologo /utf-8 ... /c src\main.cpp /Fo...`
    Finished `dev` profile [unoptimized + debuginfo] in 1.24s
```

One `Compiling` line is printed for each package, before its first step starts. The lines come in the order each package's first step starts. With `-j 1` steps start in build order, so a dependency's line comes first; in parallel, the project's compiles, which do not wait for a dependency, can start first and put its line first (the link waits for the dependency).

- The project's package: its name and version, the compiler and its version.
- A dependency: its name, version and source, written as `cuno tree` writes it (`(path ../mylib)` and the like).
- A package that is up to date and runs nothing gets no line. When everything is up to date and nothing runs, only the `Finished` line is printed.

Reason: which dependencies were compiled, and when something fails, whose step it was, can be seen before reading the error.

With `-v`, a `Running` line shows the command before each step (a compile, a link) starts.

A `Finished` line comes at the end. Inside the brackets is `unoptimized` when `opt-level` is `0` and `optimized` otherwise, followed by `+ debuginfo` when `debug-info` is on. When the workspace members built together differ in this, the brackets are left out (``Finished `dev` profile in 1.34s``).

With `-q`, only errors, warnings and the compilers' output are shown.

When a compile or a link fails, the compiler's output is followed by an `error: could not compile` line (`could not link` for a link; both followed by the package's name), exit code 1. After the first failure no new step starts; the steps running are waited for and their output shown too.

After the error line, the command of each step that failed follows, one line each after ` --> `, in the order they failed. It is in the same form as the `Running` line of `-v`, except in the two points below. It is part of the error, so it is shown with `-q` too. The same holds when `cuno lint` stops on a custom rule's failure.

- A response file ([Build specification](build.md#response-files)) is not expanded: `@` is followed by its path. The file stays where it was written, so it can be opened and read whole.
  - Reason: in a large link its contents make one line of hundreds of thousands of characters, which pushes the linker's own explanation out of the screen and the log.
- For a custom rule with several commands, only the command that failed is shown, not the ones that succeeded before it or the ones that did not run after it.

- Reason: without knowing which flags, defines and include directories a step failed with, a user cannot tell a mistake in their code from a mistake in what `Cuno.toml` was turned into. Running again with `-v` buries the command among every step's, and a failure that came from the state of the moment (a file being written, a step run in parallel) may not happen again.

```text
error: could not compile `app`
 --> `cl.exe /c /nologo /utf-8 ... /TP src\main.cpp /Fo...`
```

The output of steps run in parallel is shown step by step, each when it finishes, so their lines do not mix.

`--target` is reserved for cross-compiling; giving it is an error (exit code 3).

```text
error: --target is not supported yet
```

`cuno check` checks the same sources as the build with syntax-and-type-check-only flags ([Build specification](build.md#settings-and-flags)); it produces no object files and does not link (MSVC and GCC are the exception; see below). Its output has a `Checking` line instead of `Compiling`, and the same `Finished` line. A failure shows, as a failed compile in a build does, a `could not compile` line (followed by the package's name) and the line of the command that failed, exit code 1.

- By the same mechanism as the build, unchanged sources are not checked again ([Build specification](build.md#deciding-what-changed)).
- On MSVC and GCC, `check` runs the build's own compile without linking and produces the build's own objects. The build that follows only links.
  - Reason: `/Zs` does not emit the diagnostics raised during code generation, nor `-fsyntax-only` those raised during optimization, so `check` could succeed where the build fails ([Build specification](build.md#always-on-flags)).

### `cuno doctor`

Diagnoses the environment and shows a fix for each problem.

| Option | Description |
|---|---|
| `--compiler <name>` | The compiler to diagnose. Same as `--compiler` of the build commands. If not specified, diagnoses the compiler chosen by the same selection precedence as the build commands ([Toolchain specification](toolchain.md#selection)) |

Can be run outside a project (where no `Cuno.toml` is found). In that case, the compiler is chosen by the precedence without the project layers ([Toolchain specification](toolchain.md#selection)).

Inside a workspace (at the root or in a member), the compiler is selected for each member as that member selects it, as for the build commands ([Configuration files specification](manifest.md#what-is-shared)). Inside a member, the compiler diagnosed is the one that member selects; at the root, the one the first member selects. The reason on the `Selected` line names that member's layer.

- When a member selects a different compiler, the same text as the build's error is reported as a problem, and diagnosis continues.
- When a member cannot select a compiler, the same reason the build gives is reported as a problem.
- Reason: a workspace build builds every member with one compiler. Selecting from the root's settings alone would diagnose a compiler the build does not use and answer "no problems".

Even if a configuration file (`Cuno.toml`, `.cuno/config.toml`, the user-level config) has an error, or a compiler name cuno does not know is selected, `doctor` does not stop: it reports it as a problem (exit code `1`) and continues diagnosing the other items.

- Reason: `doctor` is what users run when the environment or settings are wrong, so stopping at a configuration error would make it useless.

When a configuration file cannot be read, the compiler is chosen from `--compiler`, `CUNO_COMPILER` and automatic selection only. When that comes to automatic selection, the reason on the `Selected` line says `automatic selection; the configuration could not be read`, so it is not taken for the compiler the configuration chose.

| Result | Condition | Exit code |
|---|---|---|
| Problem | Cannot build with the selected compiler (not found, does not satisfy the version requirement, Visual Studio environment cannot be resolved, etc.) | `1` |
| Problem | clang-format / clang-tidy not found | `1` |
| Problem | The selected Clang / clang-tidy is not accepted by the MSVC standard library in use, or this cannot be decided (in C++ projects and outside a project; [Toolchain specification](toolchain.md#minimum-compiler-versions)) | `1` |
| Problem | An error in a configuration file, or a compiler cuno does not know selected | `1` |
| Problem | Workspace members select different compilers, or a member cannot select a compiler | `1` |
| Problem | A tool written in `[toolchain.paths]` cannot be used (even a compiler that is not selected; [Toolchain specification](toolchain.md#llvm-clang--clang-cl--clang-format--clang-tidy)) | `1` |
| Info | A compiler that is not used is not found (e.g. no Clang in an environment that uses MSVC) | No effect |

If there are no problems, the exit code is `0`.

#### What `cuno doctor` prints

One line per item, in the same form as the status lines of the other commands ([Output](#output)). Everything goes to stderr (stdout is kept free for when an output that programs read is added).

```text
    Selected clang-cl 22.1.8 (--compiler)
             C:\Program Files\LLVM\bin\clang-cl.exe
       Using MSVC 19.52.37029 (C:\Program Files\Microsoft Visual Studio\18\Community)
       Using Windows SDK 10.0.28000.0
    Accepted by the MSVC standard library
       Found clang-format 22.1.8
       Found clang-tidy 22.1.8
        Info msvc 19.52.37029 (not selected)
        Info clang 22.1.8 (not selected)
    Finished no problems found
```

- `Selected`: the compiler chosen, its version, and why it was chosen (`--compiler`, `CUNO_COMPILER`, one of the configuration files, or `automatic selection`). Its executable on the next line.
- `Using`: the MSVC toolset used (cl's version and the Visual Studio location; when MSVC is selected, the `Selected` line serves for it) and the Windows SDK. On Linux, when `"mold"` or `"lld"` is chosen in `[build] linker`, that linker (the value the `dev` profile resolves to; `Using linker mold 2.30.0 (/usr/bin/ld.mold)`; the location is the one found in the build's search order; [Build specification](build.md#the-linker-on-linux)). When it is not found, the same error as the build's is printed as a problem.
- `Accepted`: when Clang is selected, that the MSVC standard library accepts it ([Toolchain specification](toolchain.md#minimum-compiler-versions)).
- `Found`: clang-format and clang-tidy.
- `Info`: the compilers other than the one asked for: the version of the copy selecting it would use, `not found` when there is none, or `not usable` with the reason when one is found but cannot be used (below cuno's minimum, for example).
  - It is judged as selection judges, except that `[toolchain.version]` is not applied.
    - Reason: it applies only to the compiler actually used.
  - It does not affect the exit code. But when the one written in `[toolchain.paths]` cannot be used, it is printed as a problem instead of `Info`.
    - Reason: so that it is not first found out when switching to that compiler.

On Linux neither an MSVC toolset nor a Windows SDK is used, so the only `Using` line is the one for the linker, when one is chosen, and there is no `Accepted` line. The `Info` lines are for gcc and clang only (msvc and clang-cl are not available on Linux; [Toolchain specification](toolchain.md#linux)).

```text
    Selected gcc 13.3.0 (automatic selection)
             /usr/bin/gcc
       Found clang-format 18.1.3
       Found clang-tidy 18.1.3
        Info clang 18.1.3 (not selected)
    Finished no problems found
```

A problem is printed where it is found, as an `error:` and a `help:` line, and diagnosis continues. Warnings about configuration files come first, as `warning:`.

With `-q`, only the configuration file warnings and the problems (`error:` and `help:`) are printed. When there is no problem, nothing is printed (the exit code tells).

The last line is `Finished no problems found`, or `Finished <n> problems found` (`problem` for one).

### `cuno toolchain list`

Lists the compilers cuno detects, and clang-format and clang-tidy.

It can run outside a project. Which compiler is selected follows the same selection precedence as the build commands ([Toolchain specification](toolchain.md#selection)).

One line per kind, in this order: `msvc`, `clang`, `clang-cl`, `gcc`, `apple-clang`, `clang-format`, `clang-tidy`. Each line gives the version and location of the copy that selecting that kind would use (the one in `[toolchain.paths]` if one is written there, otherwise the newest usable one).

- The line of the compiler that is selected shows the copy chosen by the same judgement selection makes (cuno's minimum and `[toolchain.version]`). It ends with `(selected: <reason>)`. The reason is the one on `cuno doctor`'s `Selected` line (`CUNO_COMPILER`, one of the configuration files, or `automatic selection`; this command takes no `--compiler`).
- Inside a workspace, the compiler is selected for each member as that member selects it, as in `cuno doctor`. When every member selects the same compiler, that compiler's line is marked as selected. When a member selects a different compiler, or a member cannot select a compiler, no line is marked, and the same text as the build's error is printed as a warning (the list is still printed, and the exit code is `0`).
  - Reason: a build there fails, so no compiler is selected. This matches `cuno metadata`, which sets `compiler` to `null` and prints the same text as a warning.
  - Only each member's `Cuno.toml` is read, and dependencies are not resolved. `cuno toolchain default` does the same.
    - Reason: the compiler a member selects depends only on that member's settings. This lets the list be printed for a project whose dependencies are not fetched yet.
- The other lines are judged as `cuno doctor`'s `Info` lines are, without `[toolchain.version]`.
  - Reason: it applies only to the compiler actually used.
- When nothing is found the line says `not found`. When copies are found but cannot be used it says `not usable: <reason>`. A copy written in `[toolchain.paths]` that cannot be used is also `not usable: <reason>` (reporting it as a problem is `cuno doctor`'s job).
- When the compiler that should be selected cannot be (not found, or the version does not meet the requirement), its line gives the reason and ends with `(would be selected: <reason>)`.
- On Linux the `msvc` and `clang-cl` lines are printed too, and say why they cannot be used, as in ``not usable: `msvc` is not available on Linux`` ([Toolchain specification](toolchain.md#linux)).

Names and versions are padded with spaces to the longest of each.

```text
msvc          19.52.37029  C:\Program Files\Microsoft Visual Studio\18\Community\VC\Tools\MSVC\14.52.37025\bin\Hostx64\x64\cl.exe  (selected: automatic selection)
clang         22.1.8       C:\Program Files\LLVM\bin\clang.exe
clang-cl      22.1.8       C:\Program Files\LLVM\bin\clang-cl.exe
gcc           not found
clang-format  22.1.8       C:\Program Files\LLVM\bin\clang-format.exe
clang-tidy    22.1.8       C:\Program Files\LLVM\bin\clang-tidy.exe
```

The list goes to standard output (it is this command's result, and `-q` does not remove it). Configuration warnings and the like go to standard error, as for every other command.

- Reason: so the list can be redirected (`cuno toolchain list > toolchains.txt`) or piped into another command. A format for programs to read would be added as a separate option, such as `--format json`.

The exit code is `0` whenever the list can be printed, whatever is missing. A configuration that cannot be read is an error (exit code 3), as for every other command.

### `cuno toolchain default <compiler>`

Writes the default compiler to `[toolchain] compiler` in the per-user `<cuno home>/config.toml` ([Configuration files specification](manifest.md#cunoconfigtoml)). It applies to every build by this user where no other layer chooses a compiler.

Only `[toolchain] compiler` is changed. The file's other keys, its comments and its order are kept. The file and the cuno home are created if they do not exist.

`<compiler>` takes the same names as `--compiler`. A name cuno does not know gives the same error as with `--compiler` (exit code 3), and nothing is written.

A configuration file that cannot be read, or a `[toolchain]` that is not a table, is an error (exit code 3), and nothing is written.

If the configuration file to be rewritten is read-only, nothing is written and it is an error (exit code 3), as with `Cuno.toml` in `cuno add`. When it is rewritten, it keeps the original file's permissions.

Once written, an `Updated` status line names the key written and the file (on standard error).

```text
     Updated [toolchain] compiler = "gcc" in C:\Users\me\.cuno\config.toml
```

In these cases the default is written and a warning follows (exit code `0`).

- Where the command runs, a layer with higher precedence (`--compiler`, `CUNO_COMPILER`, the project's `.cuno/config.toml` or `Cuno.toml`) selects another compiler. Inside a workspace, each member is checked, and the warning is about the first member this applies to.

  ```text
  warning: gcc is the default, but here [toolchain] compiler in Cuno.toml selects clang
  ```

- The compiler is not found on this machine, or cannot be used: the `warning:` gives the reason a build would give, and `help:` says how to install it.

Reason: the default is a setting for all of this user's builds, and choosing a compiler before installing it is a legitimate use, so the write itself is not stopped. A mismatch with what the next build will select should still be visible when the default is written.

### `cuno self update`

Updates cuno to the latest release.

Runs outside a project too. It does not ask first (installing again the same way undoes it).

On Linux, read `cuno.exe` in this section as `cuno`, and the zip as `cuno-<version>-x86_64-unknown-linux-musl.tar.gz` ([Distribution specification](distribution.md#distribution-format)).

By how cuno was installed ([Distribution specification](distribution.md#self-update)):

- By cuno's own installer: it finds the latest version, and when that is newer than the running cuno, downloads the zip and its `.sha256`, checks them, and replaces `cuno.exe`.
- By `cargo install`: it does nothing, with the following error (exit code 3).

  ```text
  error: cuno was installed by cargo install, so cargo updates it
  help: run cargo install --locked cuno
  ```

- Otherwise: it does nothing, with the following error (exit code 3). `<exe>` is where the running `cuno.exe` is.

  ```text
  error: <exe> was not installed by cuno's installer, so cuno cannot update it
  help: install cuno with: powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
  ```

  On Linux and macOS, `help:` gives the shell one-liner ([Distribution specification](distribution.md#the-shell-one-liner-linux-and-macos)).

  ```text
  help: install cuno with: curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
  ```

Reason: with exit code 0, a script left to update cuno would take it as updated.

The latest version is learnt from where `https://github.com/itsakeyfut/cuno/releases/latest` redirects to (`…/releases/tag/v<version>`), and compared with the running one as `x.y.z`. Anything not of the form `x.y.z` is an error (exit code 3).

When the running cuno is a release candidate (`x.y.z-rc.n`, [Distribution specification](distribution.md#release-process)), a final release of `x.y.z` or later counts as newer. For a release candidate, the version shown includes `-rc.n`.

```text
   Unchanged cuno 0.3.0-rc.1 is newer than the latest release, 0.2.0
```

When the latest is the running version, or the running one is newer (a build before a release, say), nothing is done (exit code 0). It never goes back to an older version. The first line below is shown when they are the same, the second when the running one is newer.

```text
   Unchanged cuno 0.2.0 is the latest release
   Unchanged cuno 0.3.0 is newer than the latest release, 0.2.0
```

Replacing: the new `cuno.exe` is written to `bin\cuno.exe.new`, then `bin\cuno.exe` is renamed aside to `bin\cuno.exe.old` (a running file cannot be deleted, but can be renamed) and `cuno.exe.new` renamed to `cuno.exe`.

If that last rename fails, `cuno.exe.old` is renamed back, and if that fails too, the error says the previous cuno is at `cuno.exe.old`. The next `cuno self update` or `cuno self uninstall` deletes `cuno.exe.old`.

- Reason: so that a run stopped part way leaves `cuno.exe` missing or half-written only between two renames.

Output (standard error):

```text
 Downloading cuno 0.2.0
     Updated cuno 0.1.0 -> 0.2.0
```

These are errors (exit code 3), and `cuno.exe` is not replaced.

- `curl` cannot be run, or the download fails ([Distribution specification](distribution.md#downloads)).
- The SHA-256 does not match. `<zip>` is the zip's name.

  ```text
  error: <zip> does not match its checksum
  ```

- The zip holds no `cuno.exe`, or it cannot be taken out or put in place: the reason and the place are shown.

### `cuno self uninstall`

Removes cuno's home and, for a cuno installed by cuno's own installer, its `cuno.exe` and `PATH` entry too.

| Option | Description |
|---|---|
| `-y` / `--yes` | Remove without asking |

What it removes: the whole cuno home (`config.toml`, the unpacked bundled headers, compilers installed automatically and so on) and, when cuno's own installer installed it, `<cuno home>\bin` on the user's `PATH`. Nothing in a project (`.cuno/`, `target/`) or anywhere else is touched.

If the cuno home is the root of a drive or of a share (`\\server\share`), the user's home directory (`USERPROFILE`, `HOME`) or a directory holding one of them (spelled with `\\?\` or not), nothing is removed and it is an error (exit code 3). `<home>` is the cuno home.

```text
error: refusing to remove <home>: it is not a directory of cuno's own
```

- Reason: a mistaken `CUNO_HOME` would otherwise remove the user's files wholesale.

If the cuno home or `<cuno home>\bin` is a link (a junction, a symbolic link), nothing is removed and it is an error (exit code 3). A link inside the cuno home is removed itself, and what it leads to is not followed.

```text
error: refusing to remove <path>: it is a link; remove it and what it leads to by hand
```

- Reason: following a symbolic link would remove files outside the cuno home.

Before removing, it shows what it will remove, one line each, and asks `Continue? [y/N]` (standard error). `y` or `yes`, in any case, goes on; anything else ends with nothing removed (exit code 0).

- With `-y`, it does not ask.
- Without `-y`, when standard input is not a terminal, nothing is removed and it is an error (exit code 2).

  ```text
  error: cuno self uninstall asks before deleting, and standard input is not a terminal
  help: pass -y to remove without asking
  ```

Reason: so that it never waits for a response that cannot come.

By how cuno was installed:

- By cuno's own installer: it takes the entry out of `PATH` and removes the cuno home. The running `cuno.exe` cannot delete itself, so cuno removes everything else, then starts a PowerShell process that waits for cuno to exit and removes `cuno.exe` and the directories left.
- By `cargo install`: it removes the cuno home only, and shows the following line (exit code 0).

  ```text
  help: cuno itself was installed by cargo install; run cargo uninstall cuno to remove it
  ```

- Otherwise: it removes the cuno home only, and shows the following line (exit code 0).

  ```text
  help: cuno itself is at <exe>; remove it yourself
  ```

With no cuno home, it shows the following line (exit code 0).

```text
warning: nothing to remove: <home> does not exist
```

Output (standard error):

```text
This removes:
  C:\Users\me\.cuno
  C:\Users\me\.cuno\bin from PATH
Continue? [y/N] y
     Removed C:\Users\me\.cuno\bin from PATH
     Removed C:\Users\me\.cuno
```

Anything it cannot remove (other than `cuno.exe`) is an error (exit code 3), naming the place and the reason.

On Linux, instead of `PATH`, it removes the line `install.sh` added. Whatever the install method, this line is removed whenever the cuno home is removed (including when run from a cuno installed with `cargo install`). From whichever of `~/.profile`, `~/.bashrc` and `~/.zshenv` exist, it removes every line that is exactly `. "<cuno home>/env"`, and touches no other line. The running `cuno` can be deleted, so the cuno home is removed directly, and no process is started to wait for cuno to exit.

```text
This removes:
  /home/me/.cuno
  the line that reads /home/me/.cuno/env from /home/me/.bashrc
Continue? [y/N] y
     Removed the line that reads /home/me/.cuno/env from /home/me/.bashrc
     Removed /home/me/.cuno
```

- Reason: only the line exactly as the installer wrote it is removed, so that a line the user added, or a similar but different line, is not.
- Reason: the line only reads `env` in the cuno home, and means nothing once the cuno home is gone. Left in place, it makes dash and other shells stop with an error every time a shell is opened.

### `cuno add`

Adds a dependency to `[dependencies]` in `Cuno.toml`, fetches it and records it in `Cuno.lock` ([Dependencies specification](dependencies.md#using-cuno-format-packages-from-git--url--path)).

| Option | Description |
|---|---|
| `--git <URL>` | From a Git repository |
| `--tag <tag>` / `--rev <commit>` / `--branch <branch>` | What to check out with `--git`. One of these. With none, the default branch |
| `--url <URL>` | From an archive (.zip / .tar.gz) |
| `--path <path>` | From a local package |
| `--version <condition>` | Writes down a condition the fetched package's version must satisfy |
| `--offline` | As in the common options above (`--locked` is not accepted, as `add` always rewrites `Cuno.lock`) |

Exactly one of `--git`, `--url` and `--path` is required. None, or two or more, is a usage error (exit code 2). So is giving two or more of `--tag`, `--rev` and `--branch`, or any of them without `--git`. The error when none is given is the following.

```text
error: give one of --git, --url and --path
```

The name is the fetched package's `[package] name`. The key is that name, written as an inline table at the end of `[dependencies]`. If there is no `[dependencies]`, it is created.

A relative path given to `--path` is resolved from the current directory, and is written as a path relative to the directory of `Cuno.toml`, separated by `/`.

Each value goes through the same checks as a dependency written in `Cuno.toml` (the value rules in [Dependencies specification](dependencies.md), the form of `url`, how `version` is written), before anything is fetched. If a check fails, it is an error (exit code 3): nothing is fetched and nothing is written.

The exit code is the one the same value written in `Cuno.toml` gives (as with an unknown name given to `--compiler`, the value is wrong, not the way the option is used). The error names the option typed, not a key that is not in `Cuno.toml` yet. The reason part is the same as in the `Cuno.toml` error.

```text
error: --tag is "a..b", which git cannot take as a reference name
error: --url is "<value>", which is not an https:// or file:// URL
error: --version "<value>" is not a version requirement: <reason>
```

If `--path` depends on the drive (`/x`, `C:x`), it is the same error as `cuno new`.

```text
error: the path is `<path>`, which depends on the current drive
```

`cuno add <name>` with only a name (`<name>@<condition>` may be written too) adds from the recipe index ([Dependencies specification](dependencies.md#using-existing-libraries-through-recipes)). Without a condition, it writes the newest version (pre-releases left out; one specified with `@` can be used) as `<name> = "<version>"` (as in Cargo, meaning that version or a compatible later one); with `@<condition>`, it writes that condition. The newest version is chosen from the upstream tags for an `[upstream]` recipe (asked at that moment; if it has `verified`, within the same major version as that), and from the versions listed in the recipe for a `[[version]]` recipe. If no upstream version meets the condition, it is an error (exit code 3).

A name the index does not have, or a condition no version meets, is the same error as written in `Cuno.toml` (exit code 3), and nothing is written. It prints the following line.

```text
      Adding <name> v<version> (index)
```

- Giving a name together with `--git`, `--url` or `--path` is a usage error (exit code 2).
  - Reason: the name is determined by what is fetched.
- A name with `--version` is a usage error too (the condition is written with `@`).

To learn the name, the source is fetched first. Since there is no name yet, the fetching line then shows only the source. Resolution uses what was fetched as is, without fetching it again.

```text
    Fetching <source>
```

If a dependency with the same name already exists, only its source keys (`git`, `tag`, `rev`, `branch`, `url`, `path`) are replaced, keeping the way it is written (an inline table, a `[dependencies.<name>]` table, and so on), and the other keys (such as `version`) are kept. `version` is replaced only when `--version` is given.

When adding by name (`cuno add <name>`), however, `version` is replaced too, since setting its version or condition is the point; an entry written as a string (`<name> = "1.0"`) has only its value replaced, keeping its comments and spacing.

If `Cuno.toml` is read-only, nothing is written and it is an error (exit code 3). This is the same on every OS. When the file is rewritten, it keeps the original file's permissions.

```text
error: cannot write <file>: it is read-only
help: make it writable to let cuno change it
```

- Reason: a file is made read-only by a user who does not want it changed. Replacing it by writing a new file and renaming it succeeds on Linux even when the file is read-only, and drops the attribute as well.

If a dependency with the same name exists, the following line is displayed.

```text
    Replacing <name> in Cuno.toml
```

Otherwise, the following line is displayed. `<source>` is written as in `cuno tree`.

```text
      Adding <name> v<version> (<source>)
```

The `Cuno.lock` lines follow ([Dependencies specification](dependencies.md#when-sources-are-fetched-and-what-is-used)).

The other keys, comments and order in `Cuno.toml` are kept as they are. The line endings follow whichever (`\r\n` or `\n`) the original file mostly uses, and the BOM also follows the original. When the dependencies are written as an inline table, `dependencies = { … }`, a dependency is added and replaced in the same way (and `remove` removes one in the same way).

If fetching or resolution fails, neither `Cuno.toml` nor `Cuno.lock` is rewritten. `Cuno.toml` is written first, and `Cuno.lock` only if that succeeded (if `Cuno.toml` cannot be written, both stay as they were). A resolution error does not point at lines of the `Cuno.toml` that has not been written yet.

### `cuno remove <name>...`

Removes each `<name>` from `[dependencies]` and updates `Cuno.lock` to match. `Cuno.toml` and `Cuno.lock` are written as in `add`. For each name (once for a name given more than once), the following line is displayed.

```text
    Removing <name> from Cuno.toml
```

If any of the names is not a dependency, it is an error (exit code 3), and none is removed.

```text
error: `<name>` is not a dependency in <file>
help: cuno tree shows the dependencies
```

`--locked` is not accepted (for the same reason as `add`).

A comment on the line just before a removed dependency is not removed; it is kept before the next dependency.

If fetching or resolution fails, neither `Cuno.toml` nor `Cuno.lock` is rewritten.

### `cuno update [name]`

With no name, every dependency, and with a name, `<name>` and every package reachable from it through the records in `Cuno.lock` (including those shared with other dependencies), is fetched again and resolved without using the record, and `Cuno.lock` is rewritten. What is reachable is decided before resolution starts, and does not depend on the order in which dependencies are followed. The current commit of a tag or branch, and the current contents of a URL, are recorded.

For each dependency that changed, the following line is displayed. The record is the first 12 digits of the commit for Git, and the first 16 digits of the SHA-256 for a URL.

```text
    Updating <name> <previous record> -> <new record>
```

If nothing changed, nothing is displayed (the fetching lines still appear). `Updating` is displayed only when the record it shows changed (never `x -> x`). A package where only another part of the record changed, and a newly added package, are displayed with `Locking`, and a package that is gone with `Removing` ([Dependencies specification](dependencies.md#when-sources-are-fetched-and-what-is-used)).

If `<name>` is not a dependency written in the root's `Cuno.toml`, it is an error (exit code 3). Dependencies of dependencies are updated together with the dependency that writes them. A `path` dependency is not fetched, but its record is rewritten if its version changed (the `Updating` line shows the previous and new versions).

It cannot be used with `--offline` or `--locked` (it fetches again and rewrites): a usage error (exit code 2).

### `cuno tree`

Displays the dependency graph, indented from the root (standard output). Children are in name order. When the same package appears a second time, it is marked `(*)` and what lies below it is omitted.

```text
app v0.1.0
├── fmt v1.2.0 (git https://github.com/example/fmt.git#4b825dc642cb)
└── mylib v1.0.0 (url https://example.com/mylib-1.0.zip)
    └── fmt v1.2.0 (*)
```

The source is shown as `git <URL>#<first 12 digits of the commit>`, `url <URL>` or `path <path>`. For a package inside a source, `:<path inside the source>` follows it (to tell apart two packages in the same repository).

When a license is written, its SPDX expression ends the line ([Dependencies specification](dependencies.md#linking)).

The fetching and `Cuno.lock` lines (status lines) go to standard error.

### `cuno vendor`

Fetches the dependencies, copies their sources to `vendor/`, and writes `[vendor] dir = "vendor"` in `.cuno/config.toml` (created when missing; its other lines and comments are kept). What is copied and how it is used: [Dependencies specification](dependencies.md#vendor-dependencies-kept-in-the-repository).

Each copy shows the following line. Nothing is shown when nothing is copied.

```text
   Vendoring <name> v<version> (<source>)
```

`Cuno.lock` is written when missing. `--offline` and `--locked` are as for a build.

The exit code is 0 on success, and 3 when it cannot copy, such as when a dependency has been edited.

### `cuno fetch`

Fetches every dependency and writes `Cuno.lock`. Does not build. Use it before working offline.

Makes the same checks as the build (name, `version`, `[lib]`, conflicts). Only the fetching and `Cuno.lock` status lines are displayed, and if there is nothing to fetch, nothing is displayed.

### `cuno metadata`

Writes information about the project (the whole workspace, in a workspace) as JSON to standard output. It lets IDE and editor extensions and external tools learn the shape of the project without reading `Cuno.toml` themselves. The dependency graph is resolved as for `cuno tree` (fetching when needed; `--offline` and `--locked` are as for a build). Does not build.

```json
{
  "version": 1,
  "workspace_root": null,
  "target_directory": "C:/work/app/target",
  "compiler": { "name": "msvc", "version": "19.52.37029" },
  "packages": [
    {
      "name": "app",
      "version": "0.1.0",
      "root": "C:/work/app",
      "manifest_path": "C:/work/app/Cuno.toml",
      "source": "root",
      "targets": [
        { "kind": "bin", "name": "app", "src": "C:/work/app/src/main.cpp",
          "outputs": { "dev": "C:/work/app/target/debug/app.exe", "release": "C:/work/app/target/release/app.exe" } }
      ],
      "dependencies": [ { "name": "glm", "version": "1.0.3", "source": "index" } ]
    }
  ]
}
```

- `version` is the version of the format, currently `1`. Adding fields does not change it; it is raised when a field changes meaning or is removed.
  - Reason: so that a reader can refuse a shape it does not know instead of misreading it.
- All paths are absolute, with `/` as the separator.
- `workspace_root` is the workspace root in a workspace, and `null` otherwise. `packages` lists the workspace members (narrowed with `-p`) and every dependency, dependencies of dependencies first.
- `source` is `root` for the root or a member, and for a dependency the same source as `cuno tree` shows (`index`, `path <path>`, etc.).
- The `kind` of a `targets` entry is `bin` (executable), `lib` (library; `outputs` are the library files) or `test` (an integration test in `tests/`). A dependency's `targets` hold only `lib` (also when the dependency is another member of the workspace).
  - A library's `outputs` are empty when it is header-only, when it comes from a recipe that CMake builds (the file names are decided by the recipe's `links`, and cuno does not name them), when it is installed (`system = true`; cuno does not write it), or when no compiler can be selected (the file names depend on the kind of compiler).
- A member that `cuno build` rejects with an error because of its sources (a package still being written that has neither an executable nor a library, an executable with a name cuno uses, and so on) gets empty `targets`; cuno prints the same reason as `cuno build` as a warning and continues. Sources are judged as the build judges them, counting the sources that custom rules make. However, when the rules cannot be planned (a dependency's rules are not allowed, a rule's inputs are not found, and so on), sources are judged without counting the sources the rules make (the build fails with an error).
  - A rule's program is not looked for.
    - Reason: the files a rule makes do not depend on where its program is. The build looks for the program in the compiler's environment (on Windows, the Visual Studio environment); if this command, which does not prepare that environment, looked for it, it would not find a program the build finds (`rc` and so on).
  - Reason: an editor may call cuno in an environment (`PATH` and so on) that differs from the terminal's. A package must not lose its shape (the executable to debug, and so on) for a reason that has nothing to do with its sources.
  - Reason: an editor needs the shape of the project most while it is still being written. One member of a workspace must not make the whole workspace unreadable.
- `outputs` are the output paths for each of `dev` and `release` (custom profiles are not included; where `cuno build` writes them; [Project layout specification](project-layout.md)).
- `compiler` is the compiler the build selects, except that `[toolchain.paths]` from the layers kept in the project is not used ([Configuration files specification](manifest.md#a-projects-settings-and-trust)). When none can be selected (none is found, none meets the conditions, or the workspace members select different ones), it is `null`, not an error. When the members select different ones, cuno prints the same text as `cuno build`'s error as a warning.
  - Reason: so that an editor can learn the shape of the project even on a machine without a compiler.

The exit code is 0 on success, and 3 when `Cuno.toml` cannot be read, the dependencies cannot be resolved, standard output cannot be written, and the like. When the reader closes first (`| head`, etc.), it is 0.

### `cuno ide vs`

Writes the Visual Studio solution `<name>.sln` directly in the project root (for a workspace, its root), and one `<name>.vcxproj` per project to `ide/vs/` in the output directory.

- Reason: the solution is the only thing the user opens, and it is found right at the top when the repository is opened. A `.vcxproj` is not something to open, so it goes in the output directory and does not clutter the repository.
- The `.sln` points at `.vcxproj` files that hold the absolute path of that machine's cuno, so it is not meant to be committed. `cuno new` and `cuno init` write `/*.sln` into `.gitignore`. When the project root has a `.gitignore` with none of the lines `/*.sln`, `*.sln`, `/<name>.sln` or `<name>.sln`, cuno shows the following warning.

  ```text
  warning: <name>.sln is not in .gitignore, though it names this machine's cuno
  help: add /*.sln to .gitignore
  ```

The solution is named after the package for a package, and after the root directory for a workspace (a workspace has no name). In a workspace, every member goes into one solution. A workspace with no members is the same error as for `cuno build`. After writing, it shows the following line.

```text
   Generated <name>.sln
```

- Each project is a Visual Studio Makefile project (one that leaves the build to an external command). There are two configurations, `Debug` and `Release`, which are cuno's `dev` and `release` profiles.
  - Build runs `cuno build` (`--release` for `Release`), and so does Rebuild (cuno decides by itself what is out of date). Clean in VS does nothing (because `cuno clean` deletes the output directory, the project files VS has open included).
  - cuno is called by the absolute path of the cuno executable that wrote the solution. The working directory is the package root.
  - Reason: cuno alone decides the build flags, so nothing is ever built with settings that differ from `Cuno.toml`. The `.vcxproj` files are in the output directory and are not committed, so they can hold paths of that machine.
- A project is named after its executable (a package without executables, after the package). When that name is the same as another project's (including a difference in case only, because on Windows that is the same file), it becomes `<package>-<executable>`, and if that collides too, `-2`, `-3`, ... is appended.
- A package with executables gets one project per executable, and the debugger (F5) starts that profile's executable with the package root as the working directory. A package without executables (a library only) gets one build-only project.
- For IntelliSense, each project carries the same include paths (including the directories of the files that custom rules make), definitions and standard as that package's MSVC compilation. The flags written in `flags` of `[build.msvc]` are written as they are into the additional options (`AdditionalOptions`); IntelliSense reads the `/D` and `/I` there too. They are made from the same settings as `compile_commands.json`. However, for a package whose rules cannot be planned (a dependency's rules are not allowed, a rule's inputs are not found, and so on), they are written without the directories the rules write to, and cuno warns with the reason (as with `cuno metadata`, so that the solution is not lost for a reason unrelated to the sources). A rule's program is not looked for, as with `cuno metadata`. Sources and headers are listed as files of the project. The files listed are the package's code files that `cuno fmt` handles ([Project layout specification](project-layout.md#where-the-packages-code-lives)); what is not read (symbolic links to directories, other packages) is warned about, as `cuno fmt` does.
- cuno writes only what it generated (marked as cuno's at the top). Every run rewrites the same content. When a file without the mark is already in that place, cuno does not rewrite it and warns. The `.vcxproj.user` that Visual Studio creates alongside (the user's settings, such as command-line arguments) is not rewritten.

  ```text
  warning: target/ide/vs/<file> was not written: it is not one cuno generated
  ```

- When the output directory does not exist yet, cuno creates it and, as a build does, places cuno's mark in it (so that `cuno clean` can delete it; see [Build specification](build.md#output-directory)).
- A `%` in the build command is written as `%%`, so that cmd.exe does not read it as an environment variable (for projects whose paths contain `%`).
- When the selected compiler does not write debug information to PDB (GCC), cuno writes the solution and warns, because the Visual Studio debugger can read only PDB. Besides MSVC and clang-cl, Clang on Windows also builds for the MSVC target and writes PDB, so it gets no warning (the same test that makes `cuno ide vscode` choose `cppvsdbg`).

  ```text
  warning: Visual Studio's debugger cannot read the debug information <compiler> writes
  help: select msvc, clang-cl or clang in [toolchain] compiler
  ```

- On anything other than Windows, it is an error (exit code 2).

  ```text
  error: cuno ide vs makes a Visual Studio solution, which runs on Windows only
  ```

`cuno clean` deletes the `.vcxproj` files in the output directory but not the `.sln` in the project root. After it, run `cuno ide vs` again (until then, Visual Studio cannot load the projects).

### `cuno ide vscode`

Writes VS Code's `.vscode/tasks.json` and `.vscode/launch.json` to the project (the workspace root, in a workspace). After writing, it shows the following line for each file.

```text
   Generated .vscode/tasks.json
```

- `tasks.json` holds tasks that call `cuno build` (the default build task) and `cuno test`, and one task per executable that calls `cuno run` (`cuno: run <executable>`, with `--bin <executable>`, and also `-p <package>` in a workspace; with several executables, `cuno run` alone does not decide which one to run). They carry the setting that puts compiler errors into VS Code's Problems list (`$msCompile` for MSVC, cuno's matcher for clang-cl, `$gcc` otherwise).
  - The clang-cl matcher reads lines of the form `<file>(<line>,<column>): error: <message>` (`warning:` and `fatal error:` too, and, under `/diagnostics:classic`, `<file>(<line>): error: <message>` with no column). Like `$gcc`, it does not read `note:`.
  - Reason: clang-cl writes the place in cl's form, but writes no space and error number after `error`. `$msCompile` requires that space, and `$gcc` requires `<file>:<line>:<column>:`, so neither reads it. Changing the form of clang-cl's output (`/clang:-fdiagnostics-format=clang`) would affect the output of every command, and Visual Studio's error list, which reads MSVC's form.
- `launch.json` holds, per executable, a configuration that runs `cuno build` and then starts the `dev` profile's executable under the debugger. The working directory is the package root. The debugger is `cppvsdbg` for MSVC, clang-cl and Clang on Windows, and `cppdbg` otherwise (lldb on macOS, gdb elsewhere). Both come from VS Code's C/C++ extension.
  - Reason: Clang on Windows builds for the MSVC target and writes debug information to PDB, which gdb cannot read.
- Paths are written relative to `${workspaceFolder}`, and cuno is called from `PATH`. The files can be committed and used on other machines.
- Only files whose first line is cuno's mark (`// Generated by cuno; ...`) are rewritten (a BOM at the start of the line is skipped). A hand-written file without the mark, and a file that cannot be read as text (one that is not UTF-8, for example), are not rewritten, and cuno warns (as for `.clang-format` and the like; [Development tools specification](dev-tools.md#configuration)). `cuno ide vs` does the same.

  ```text
  warning: .vscode/launch.json was not written: it is not one cuno generated
  ```

- A symbolic link, and something that is not a file (a directory, for example), is not written through, even with the mark, and a warning is given (as for `.clang-format` and the like). `cuno ide vs` does the same.

  ```text
  warning: could not write .vscode/launch.json: it is a link, which cuno does not write through
  ```

  - Reason: a symbolic link may lead outside the project.
- When `.vscode` itself is a symbolic link (a junction on Windows included), nothing is written in it, and a warning is given. The output directory (`target/`) is written even when it is a symbolic link, since a setting can put it elsewhere.

  ```text
  warning: could not write .vscode: it is a link, which cuno does not write through
  ```

  - Reason: so that cuno writes nothing outside the project even when a repository holds `.vscode` as a symbolic link leading outside.

## Output

### Language

Output messages are **unified in English**. Localization is not implemented.

- Reason: international users are expected, and error messages are easier to search for.

### Names of other tools

cuno's own output (the `--help` description, messages) does not name the tools cuno was modeled on (cargo, CMake, etc.).

- Reason: cuno is presented as a tool whose description stands on its own, not as "something like" another tool, so that the description makes sense to users who do not know the tools it was modeled on.

The compilers and tools cuno actually invokes (MSVC, clang, clang-format, etc.) may be named, since diagnostics and guidance need them.

### Format

A status line puts a right-aligned verb (`Compiling`, `Finished`, `Running` and so on) before its content.

```text
   Compiling mygame v0.1.0 (msvc 19.40)
    Finished `dev` profile [unoptimized + debuginfo] in 1.24s
     Running `target/debug/mygame.exe`
```

When output goes to a terminal and `--quiet` is not given, the build commands (`build` / `run` / `check` / `test` / `bench`) show the build's progress on the last line while building, rewritten as it changes. `cuno lint` shows the same line while it builds recipes or runs custom rules before clang-tidy.

```text
    Building [===>                          ] 4/5004: sdl3 [build 120/340], box2d [configure]
    Building [=============>                ] 1234/5004: cuno-demo
```

- Between `[` and `]` is a bar: as many `=` as the bar's width times the share finished, rounded down, with a `>` at its head (`=` once everything has finished). The bar's width is chosen so that the line, from its start (the indent included) to the end of the step count, is at most 50 columns, or, in a terminal narrower than 50 columns, so that it fits in the terminal's width.
- In the `<done>/<total>` that follows, `<total>` is the number of steps in the build (compiles, links, recipe builds and so on), and `<done>` is the number of steps finished. A step found to be up to date and not run counts as finished.
- After `: ` come the names of the packages (dependencies included) whose steps are running now, in the order their steps started, separated by `, `. A package with no step running is not listed. A recipe has its stage appended ([Dependencies specification](dependencies.md#fetching-and-the-cache)). If the line does not fit in the terminal's width, it is cut and its end replaced with `...`.
- The line is not shown until 0.5 seconds after the build starts. After that, it is rewritten each time 0.1 seconds have passed since the last rewrite, even while no step starts or finishes. It is never rewritten more than once in 0.1 seconds. Before another line is printed, this line is cleared, and then shown again. It is cleared when the build ends.
- It is not shown when output does not go to a terminal (CI, redirection) or with `--quiet`. The rest of the output is unchanged.
- Reason: compiling 5,000 sources takes minutes, and with only the `Compiling` line the build looks stuck. The line shows what is being built now and how far the build has come overall.
- Reason (`lint`): the first build of a recipe such as SDL3 takes minutes, and with only the `Compiling` line it looks stuck.
- Reason (counting): the number of steps that will run is not known until each step has been checked for being up to date. Counting every step fixes `<total>` from the start, and `<done>` never goes back.
- Reason (interval): in a build where nothing changed, thousands of steps are found up to date in an instant. Rewriting the line for each would slow the build down with writes to the terminal. It also keeps a quick build from flashing the line for an instant. The line is rewritten even while steps are only running so that, during a long compile or a CMake configure, it is not missing or left out of date.
- Reason (width): to leave room for the names to show. On an 80-column terminal, 27 columns are left for the names.

cuno's own errors are shown as `error: ...`, and fixes as `help: ...`.

When a cuno error quotes, as its reason, the output of a tool it started to check something (GCC not responding to what cuno asked it (such as where its headers are), the MSVC standard library check giving no verdict, and so on), the error line ends with `:` and the quote starts on the next line, not indented. Trailing whitespace in the output, newlines included, is dropped first.

If nothing is left (the output is empty or only whitespace), the error line does not end with `:` and nothing is quoted. If what is left runs past 20 lines, the first 20 lines are shown, followed on the next line by `(and <n> more lines)` (`(and 1 more line)` when `<n>` is 1). Exactly 20 lines are shown whole.

- Reason: an error line ending with `:` over empty output makes the blank line that follows look like the reason. When a tool prints thousands of lines, all of them land in one `error:` and the `help:` that matters is buried. GCC and Clang often print the fatal error first, so the start is kept.

The output of a compile or link step follows the rule for compiler errors and warnings below, not this one.

Control characters in what cuno shows on the terminal but did not write (the output of a compiler, a linker or clang-tidy, a tool's output quoted in an error, and values from `Cuno.toml` and other settings) are shown in the form `\x1b` (`\x` and two hex digits). This covers 0x00–0x1F and 0x7F, except a newline, a tab, a CR right before a newline, and the color in the output of a compiler cuno asked for color when it colors its output.

- Reason: so that what is in a project (its sources, its settings' values) cannot rewrite the terminal with escape sequences (hiding a line, changing the window title). They are shown rather than dropped so that the user can notice something was planted.
- Reason: a compiler's output may be in the console's code page (CP932, for example), where 0x80–0x9F are the first byte of a two-byte character, so only 0x00–0x1F and 0x7F, which can be judged byte by byte, are covered.

Color here is what only changes how shown text looks (an SGR, starting `ESC [` and ending in `m`, made only of bold, italic, underline, a foreground color, their undoing, and a reset) and the erase to the end of the line GCC writes after a color (`ESC [ K`). A sequence that conceals, reverses, blinks or sets a background color is not color, and is shown escaped.

- Reason: GCC writes the escape sequences written in a source as they are, so when cuno asks GCC for color, a color written in a source cannot be told from GCC's own. Color is limited as above so that even then no text can be hidden (making the foreground close to the terminal's background, so that it is hard to see, is not prevented).

The values in cuno's messages are Unicode strings, so there U+0080–U+009F are also shown, in the form `\u{9b}`. Likewise in cuno's messages, the following characters are shown in the form `\u{202e}`.

- The bidirectional controls that reorder how a line is displayed (Unicode `Bidi_Control`: U+061C, U+200E, U+200F, U+202A–U+202E, U+2066–U+2069)
- U+2028 and U+2029 (line and paragraph separators), which show a value as more than one line
- The invisible U+200B (zero-width space), U+2060–U+2064, U+206A–U+206F (deprecated format controls), U+00AD (soft hyphen), U+180E and U+FEFF

Reason: in a setting's value or a path, the bidirectional controls and the like make an error's line read in an order other than what it says. A line separator can put a second line (one that looks like `help:`, for example) inside a value.

A tool's output is handled as bytes, so these are not covered there.

- Reason: in the output of the Japanese edition of cl.exe (CP932), the same bytes can be part of correct Japanese text.

U+200C and U+200D (zero-width non-joiner and joiner) and the tag characters (U+E0020–U+E007F) are shown as they are.

- Reason: emoji (flags among them) and scripts such as Persian need them to be written correctly.

A newline in cuno's messages is also shown, as `\x0a` (and a CR right before a newline as `\x0d`). A message's text is one line, and the lines that follow it (the place in `Cuno.toml`, ` --> Cuno.toml:2:1`, the output of a tool quoted as the reason, and the like) are written by cuno as lines of their own.

What cuno puts together over several lines, such as `cuno self uninstall`'s confirmation question, is written one line at a time too. clap's text telling of a command-line mistake keeps its newlines, since clap puts it together over several lines itself (the arguments are what the user typed).

- Reason: a newline in a value can make a second line that looks like one of cuno's (`help:` and the like). Stopping every newline in a message, rather than guarding each place a value is put in, makes a place left unguarded visible as `\x0a`.

cuno's messages include the following.

- The `error:`, `warning:` and `help:` lines and the status lines
- The text that tells of a command-line mistake. clap writes it, quoting the argument as it is. The output of `--help` and `--version` is not covered.
  - clap's color is kept by the same color rule as a tool's output. Without color, clap itself drops the escape sequences in the argument it quotes.
- The line giving why a test of `cuno test` could not be started
- `cuno self uninstall`'s confirmation question

The data written to standard output (`cuno tree`, the list of `cuno toolchain list`, `compile_commands.json`) is for other tools to read and is written as it is. When standard output is a terminal, though, the values in it that cuno did not write (a dependency's source path, a license, a compiler's path, and the like) are escaped by the rule above.

- Reason: through a pipe or into a file, the tool reading it gets the values as they are. On a terminal, a project's value cannot rewrite the terminal.

The output of the programs `cuno test` and `cuno run` run (the test names and the reasons for failure `cuno test` reads from it included) is shown as it is.

- Reason: a program that runs can write to the terminal directly, so changing its output protects nothing and would only break the user's program's colors and screen control.

Compiler errors and warnings are displayed as is (control characters by the rule above).

A step that is up to date and does not run shows the output of its last successful run (warnings, for example) as is ([Build specification](build.md#deciding-what-changed)). When cuno does not color its output (the color rule below), however, the color (color in the sense above) is removed from that output. An escape sequence that is not color is not removed; it is shown escaped by the rule above.

It is shown where a step that ran would be: after the `Compiling` line in a build that runs other steps, and before the `Finished` line in a build that runs none.

- Reason: the inputs and the command are the same, so the output is the same. If it were not shown, merely building again without changing anything would make the warnings disappear, leaving no way to see a missed warning again.

The exception is the source's file name (`main.cpp`, for example) that cl.exe prints as the first line of every compile, which is not shown. It is removed only when the first line of the output is the compiled source's file name. cl prints a name with non-ASCII characters in the console's code page (CP932 on Japanese Windows), so for such a name the line counts as the file name when the ASCII parts at its start and end match and it holds no `:` (no Windows file name has a `:`, and every cl diagnostic does).

- Reason: it is neither an error nor a warning, appears once per source with MSVC alone, and makes the output differ from the other compilers'.

They are not translated (cl.exe from a Japanese-language Visual Studio stays in Japanese). Only cuno's own messages are unified in English.

Compilers that can produce colored output, such as Clang, are displayed in color. MSVC does not produce color, so its output is shown as is, without color.

Only when cuno colors its output (by the order in "Available for all commands" above) does it pass `-fcolor-diagnostics -fansi-escape-codes` to clang and clang-cl, and `-fdiagnostics-color=always` to GCC.

- Reason: cuno receives the compiler's output through a pipe, so without them Clang does not color it. GCC, too, does not color output written to a pipe unless told.
- Reason: on Windows, `-fansi-escape-codes` is also needed so that the colors are written as escape sequences.

These flags are placed first among the arguments. A `-fno-color-diagnostics` the user writes in `[build.clang] flags` or the like comes later, so it wins.

They are not passed to a link (the linker's output has no color). The command `-v` shows includes these flags too (it shows the command that was run).

These flags are kept out of both the command line used to decide what changed ([Build specification](build.md#deciding-what-changed)) and `compile_commands.json`.

- Reason: changing only the color setting should not recompile everything. The generated code does not change.

> [!NOTE]
> Clang and GCC record their command line in debug info, so in a build with debug info the object files and PDB differ by whether these flags were passed (since nothing is recompiled, the previous build's stay).

## Exit codes

| Code | Meaning | Examples |
|---|---|---|
| `0` | Success | |
| `1` | Problem with the user's code or artifacts | Compile error, test failure, unformatted files with `fmt --check`, lint `deny` violation, problems found by `doctor` |
| `2` | Incorrect command usage | Unknown option, missing argument |
| `3` | Configuration or environment problem | Error in `Cuno.toml`, compiler not found, compiler version does not satisfy the requirement |
| `101` | Internal error in cuno itself (bug) | Unexpected failure. Same value as a Rust panic |

- Reason: being able to distinguish "code problems (1)" from "environment problems (3)" in CI speeds up isolating the cause of a failure.

`cuno run` returns the exit code of the program it ran as is (same as cargo). If the build fails, the table above applies.

## Open questions

- Options for the commands not implemented (`doc`, `install`, `package`, `publish`, `toolchain install`)

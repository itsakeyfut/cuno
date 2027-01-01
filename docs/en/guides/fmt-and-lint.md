# Formatting and static analysis

This page covers formatting with `cuno fmt`, static analysis with `cuno lint`, and how to tune both. Settings go in `[fmt]` and `[lint]` in `Cuno.toml`; there is no need to prepare a configuration file for each tool yourself.

## Compared with the usual way

Using clang-format and clang-tidy directly looks something like this:

```sh
# hand-write .clang-format and .clang-tidy and commit them
find src include -name '*.cpp' -o -name '*.h' | xargs clang-format -i
clang-format --dry-run --Werror src/*.cpp           # check formatting on CI
cmake -B build -DCMAKE_EXPORT_COMPILE_COMMANDS=ON    # export the commands clang-tidy needs
run-clang-tidy -p build
```

In cuno, it looks like this:

```sh
cuno fmt           # format
cuno fmt --check   # check formatting on CI
cuno lint          # static analysis
```

cuno collects the target files and prepares the `compile_commands.json` that clang-tidy needs ([Development tools specification](../specs/dev-tools.md#target-files)).

## What is used

| Command | Underlying tool | Settings |
|---|---|---|
| `cuno fmt` | clang-format | `[fmt]` in `Cuno.toml` |
| `cuno lint` | clang-tidy | `[lint]` in `Cuno.toml` |

- clang-format and clang-tidy must be version 17 or later. They come with LLVM. When one is missing, cuno shows how to install it and fails with an error (exit code 3). `cuno doctor` shows whether they are installed ([Development tools specification](../specs/dev-tools.md#tool-versions)).
- You do not write `.clang-format` or `.clang-tidy` yourself. cuno generates them from `Cuno.toml` and places them in the project root. The editor's clangd reads them too, so the editor's formatting and diagnostics agree with the results of `cuno fmt` and `cuno lint` ([Development tools specification](../specs/dev-tools.md#configuration)).
- Edits to the `.clang-format` or `.clang-tidy` that cuno generated are overwritten the next time it generates them. When a `.clang-format` or `.clang-tidy` you wrote yourself already exists, cuno leaves it in place instead of overwriting it, and prints a warning.

## Formatting

`cuno fmt` formats.

```sh
cuno fmt
```

```text
   Formatted 1 file
```

- It formats the package's sources and headers: the same files `build` and `lint` use, so there is no need to list the targets yourself ([Development tools specification](../specs/dev-tools.md#target-files)).
- `cuno fmt` does not use a compiler. It runs on CI with no compiler installed.

To stop unformatted code on CI, use `--check`. It rewrites nothing, and exits with code 1 if any file is not formatted ([Commands specification](../specs/commands.md#cuno-fmt)).

```sh
cuno fmt --check
```

```text
error: `src/mul.cpp` is not formatted
help: run cuno fmt to format them
```

Each file that is not formatted is shown on its own line. To fix them, run `cuno fmt`.

## Formatting style

Running `cuno init` in a directory with a hand-written `.clang-format` / `.clang-tidy` imports those settings into `[fmt]` / `[lint]` in `Cuno.toml` ([Commands specification](../specs/commands.md#cuno-init-path)).

With nothing written, code is formatted in the cuno default style: indent of 4 (spaces), lines up to 100 characters, braces on the same line, pointers as `int* p` in C++ and `int *p` in C, and `#include` lines sorted ([Development tools specification](../specs/dev-tools.md#cuno-default-style-style--cuno)).

To use another style, write its name in `style`. Details can be overridden with the keys below it.

```toml
[fmt]
style = "microsoft"    # cuno (default) / llvm / google / microsoft / mozilla / webkit / chromium / gnu
indent-width = 4       # overrides the style's value only when written
column-limit = 120
use-tabs = false
exclude = ["third_party/**", "src/generated/*.cpp"]
```

- `indent-width`, `column-limit` and `use-tabs` change the value from `style` only when written. With `style = "llvm"` alone, the indent is 2 and lines are 80 characters ([Development tools specification](../specs/dev-tools.md#fmt)).
- `exclude` is a glob matched against paths from the project root. `*` does not cross directories, and `**` matches any number of directory levels ([Development tools specification](../specs/dev-tools.md#target-files)).
- Separate headers whose `#include` order matters (such as `windows.h`) with a blank line. Sorting never crosses that line.

clang-format options that cuno has no key for can be used too: write them as they are in `[fmt.clang-format]`. The available options are in [clang-format's style options](https://clang.llvm.org/docs/ClangFormatStyleOptions.html).

```toml
[fmt.clang-format]
AllowShortFunctionsOnASingleLine = "Empty"
```

## Static analysis

`cuno lint` runs static analysis.

```sh
cuno lint
```

```text
C:\work\app\src\nul.cpp:1:22: warning: use nullptr [modernize-use-nullptr]
    1 | int f(int* p){ if(p==0) return 1; return 0; }
      |                      ^
      |                      nullptr
      Linted 4 files: 1 warning, 0 errors
```

- Diagnostics are printed as clang-tidy prints them, so editors and CI can read them as they are ([Commands specification](../specs/commands.md#cuno-lint)).
- Analysis uses the same compiler as the build and the same flags as `Cuno.toml`, so there is no need to rewrite flags for analysis. Test code (inside `CUNO_TEST`) is analyzed too ([Development tools specification](../specs/dev-tools.md#target-files)).
- `cuno lint --fix` applies the fixes for diagnostics that can be fixed automatically, in sources. It does not rewrite headers; check diagnostics on headers with `cuno lint` without `--fix` ([Commands specification](../specs/commands.md#cuno-lint)).
- `cuno lint` does not accept `--release`. Analysis always uses the dev profile's settings.

## Choosing the checks

To choose the checks, select a base set with `[lint] preset` and adjust from there ([Development tools specification](../specs/dev-tools.md#lint)).

| `preset` | Checks |
|---|---|
| `none` | None. Only what is written in `warn` and `deny` |
| `recommended` (default) | Likely bugs (`bugprone-*`), static analysis (`clang-analyzer-*`), performance (`performance-*`), and uncontroversial modernization (`modernize-use-nullptr` and the like). Checks with few false positives |
| `strict` | On top of `recommended`, readability (`readability-*`), the C++ Core Guidelines (`cppcoreguidelines-*`), and the rest of modernization |

Diagnostics from preset checks are warnings, and the exit code stays 0. To turn a particular check off, or make it an error, write its name in `allow`, `warn` or `deny` ([Development tools specification](../specs/dev-tools.md#allow--warn--deny)).

```toml
[lint]
preset = "recommended"
allow = ["modernize-use-auto"]          # do not run
warn = ["readability-*"]                # make it a warning
deny = ["bugprone-use-after-move"]      # make it an error; any diagnostic gives exit code 1
exclude = ["third_party/**"]
```

- Names are clang-tidy check names, and `*` works too, as in `modernize-*`. The full list is in [clang-tidy's checks](https://clang.llvm.org/extra/clang-tidy/checks/list.html).
- When a check matches more than one entry, a specific name beats a wildcard, `deny` beats `warn`, and `warn` beats `allow`.
- A name the clang-tidy in use does not know produces a warning, so misspellings show up ([Commands specification](../specs/commands.md#cuno-lint)).

Check options go in `[lint.check-options.<check name>]`, using clang-tidy's names as they are ([Development tools specification](../specs/dev-tools.md#check-options)).

```toml
[lint.check-options.readability-identifier-naming]
ClassCase = "CamelCase"
FunctionCase = "lower_case"
```

## Enforcing coding rules

A team's coding rules can be written in `[lint] rules` by the name of their intent, without knowing the names of the checks. If any code breaks a rule, `cuno lint` ends with exit code 1 ([Development tools specification](../specs/dev-tools.md#rules)).

```toml
[lint]
rules = ["no-c-casts", "no-unsafe-buffers", "no-unsafe-functions"]
```

- The rules that can be written forbid owning raw pointers, `malloc`, C-style casts, C arrays, pointer arithmetic, subscripts on raw buffers and unsafe standard functions, or require `make_unique`, `nullptr`, `override` and `using`. For game and engine code, there are also rules that forbid global variables that run code at start-up (`no-global-constructors`), implicit conversion from `float` to `double` (`no-double-promotion`), needless copies (`no-needless-copies`) and implicit conversions that may lose a value (`no-narrowing`). Their names, and the clang-tidy checks each one uses, are in the [Development tools specification](../specs/dev-tools.md#rules).
- Rules are checked only inside `cuno lint`, and build flags are not changed. Rules that use a compiler warning, such as `no-unsafe-buffers`, are checked by giving that warning to clang-tidy too, so they work for a package built with MSVC or GCC.
- A C++-only rule cannot be written in a C package (it is an error). One inherited from the workspace or from `[base]` is dropped in a C package.
- What is checked is how code is written, not its design. Casts and arrays inside `extern "C"` are not reported either.

## Using them on CI

On CI, run these two commands:

```sh
cuno fmt --check   # exit code 1 if anything is not formatted
cuno lint          # exit code 1 if a deny check has a diagnostic
```

To make a check's diagnostics fail CI, write that check in `deny`, or write a rule that uses it in `rules`. Preset checks left as they are only warn, and CI does not stop ([Development tools specification](../specs/dev-tools.md#exit-codes)).

## Planned

- Lint rules a team decides on (style-guide presets, recommendations per C/C++ standard version, functions and headers a team bans, rules for game and engine code): Planned (M13, #496).

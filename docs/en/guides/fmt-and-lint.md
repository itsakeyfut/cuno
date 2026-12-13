# Formatting and static analysis

This page shows how to format code with `cuno fmt`, analyze it with `cuno lint`, and adjust both with `[fmt]` and `[lint]` in `Cuno.toml`.

## What is used

| Command | Underlying tool | Settings |
|---|---|---|
| `cuno fmt` | clang-format | `[fmt]` in `Cuno.toml` |
| `cuno lint` | clang-tidy | `[lint]` in `Cuno.toml` |

- clang-format and clang-tidy must be version 17 or later. They are installed with LLVM. When one is not found, cuno shows how to install it and fails with an error (exit code 3). You can check with `cuno doctor` ([dev-tools.md](../specs/dev-tools.md#tool-versions)).
- You do not write `.clang-format` and `.clang-tidy` yourself. cuno generates them from `Cuno.toml` and places them in the project root. clangd in your editor reads them too, so the editor's formatting and analysis agree with the results of `cuno fmt` and `cuno lint` ([dev-tools.md](../specs/dev-tools.md#configuration)).
- Edits to the `.clang-format` and `.clang-tidy` cuno generates are overwritten the next time they are generated. When a `.clang-format` or `.clang-tidy` you wrote yourself already exists, cuno leaves it in place instead of overwriting it, and prints a warning.

## Formatting

```sh
cuno fmt
```

```text
   Formatted 1 file
```

- What gets formatted is the package's sources and headers: the same files that `build` and `lint` use ([dev-tools.md](../specs/dev-tools.md#target-files)).
- `cuno fmt` does not use a compiler. It works on CI with no compiler installed.

On CI, use `--check`. It rewrites nothing, and exits with code 1 if any file is not formatted ([commands.md](../specs/commands.md#cuno-fmt)).

```sh
cuno fmt --check
```

```text
error: `src/mul.cpp` is not formatted
help: run cuno fmt to format them
```

## Formatting style

Running `cuno init` in a directory that has a hand-written `.clang-format` / `.clang-tidy` imports those settings into `[fmt]` / `[lint]` in `Cuno.toml` ([commands.md](../specs/commands.md#cuno-init-path)).

If you write nothing, code is formatted in the cuno default style: indent of 4 (spaces), lines up to 100 characters, braces on the same line, pointers as `int* p` in C++ and `int *p` in C, and `#include` lines sorted ([dev-tools.md](../specs/dev-tools.md#cuno-default-style-style--cuno)).

```toml
[fmt]
style = "microsoft"    # cuno (default) / llvm / google / microsoft / mozilla / webkit / chromium / gnu
indent-width = 4       # overrides the style's value only when written
column-limit = 120
use-tabs = false
exclude = ["third_party/**", "src/generated/*.cpp"]
```

- `indent-width`, `column-limit` and `use-tabs` change the value from `style` only when written. With `style = "llvm"` alone, the indent is 2 and lines are 80 characters ([dev-tools.md](../specs/dev-tools.md#fmt)).
- `exclude` is a glob matched against paths from the project root. `*` does not cross directories, and `**` matches any number of directory levels ([dev-tools.md](../specs/dev-tools.md#target-files)).
- Separate headers whose `#include` order matters (such as `windows.h`) with a blank line. Sorting does not cross such a separator.

clang-format options that cuno has no key for can be written as is in `[fmt.clang-format]`. The options you can write are listed in [clang-format's style options](https://clang.llvm.org/docs/ClangFormatStyleOptions.html).

```toml
[fmt.clang-format]
AllowShortFunctionsOnASingleLine = "Empty"
```

## Static analysis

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

- Diagnostics are printed as clang-tidy shows them, so editors and CI can read them as they are ([commands.md](../specs/commands.md#cuno-lint)).
- Analysis uses the same compiler as the build and the same flags as `Cuno.toml`. Test code (inside `CUNO_TEST`) is analyzed too ([dev-tools.md](../specs/dev-tools.md#target-files)).
- `cuno lint --fix` applies fixes for diagnostics that can be fixed automatically to the sources. It does not rewrite headers. Check diagnostics on headers with `cuno lint` without `--fix` ([commands.md](../specs/commands.md#cuno-lint)).
- `cuno lint` does not accept `--release`. Analysis always uses the settings of the dev profile.

## Choosing the checks

`[lint] preset` selects the base set of checks ([dev-tools.md](../specs/dev-tools.md#lint)).

| `preset` | Checks |
|---|---|
| `none` | None. Only what is written in `warn` and `deny` |
| `recommended` (default) | Likely bugs (`bugprone-*`), static analysis (`clang-analyzer-*`), performance (`performance-*`), and uncontroversial modernization (`modernize-use-nullptr` and the like). Checks with few false positives |
| `strict` | On top of `recommended`, readability (`readability-*`), the C++ Core Guidelines (`cppcoreguidelines-*`), and the rest of modernization |

Diagnostics from preset checks are warnings, and the exit code is 0. Each check can be changed with `allow`, `warn` and `deny` ([dev-tools.md](../specs/dev-tools.md#allow--warn--deny)).

```toml
[lint]
preset = "recommended"
allow = ["modernize-use-auto"]          # do not run
warn = ["readability-*"]                # make it a warning
deny = ["bugprone-use-after-move"]      # make it an error; any diagnostic gives exit code 1
exclude = ["third_party/**"]
```

- Names are clang-tidy check names, and `*` can be used, as in `modernize-*`. The list of checks is in [clang-tidy's checks](https://clang.llvm.org/extra/clang-tidy/checks/list.html).
- When a check matches more than one entry, a specific name takes precedence over a wildcard, `deny` over `warn`, and `warn` over `allow`.
- Writing a name the clang-tidy in use does not know produces a warning, so that you notice a misspelling ([commands.md](../specs/commands.md#cuno-lint)).

Check options are written in `[lint.check-options.<check name>]` with clang-tidy's names as they are ([dev-tools.md](../specs/dev-tools.md#check-options)).

```toml
[lint.check-options.readability-identifier-naming]
ClassCase = "CamelCase"
FunctionCase = "lower_case"
```

## Using them on CI

```sh
cuno fmt --check   # exit code 1 if anything is not formatted
cuno lint          # exit code 1 if a deny check has a diagnostic
```

Put in `deny` the checks for which `cuno lint` should stop CI. Preset checks left as they are give warnings, and CI does not stop ([dev-tools.md](../specs/dev-tools.md#exit-codes)).

## Planned

- Lint rules a team decides on (style-guide presets, recommendations per C/C++ standard version, banning functions or constructs): Planned (M10, #496).

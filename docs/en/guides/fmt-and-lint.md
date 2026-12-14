# Formatting and static analysis

Want tidy code? `cuno fmt`. Want to catch the sketchy bits? `cuno lint`. Both are configured with a few lines under `[fmt]` and `[lint]` in `Cuno.toml`. No per-tool config files to babysit.

This page covers formatting with `cuno fmt`, static analysis with `cuno lint`, and how to tune both.

## Compared with the usual way

Running clang-format and clang-tidy by hand usually looks something like this:

```sh
# hand-write .clang-format and .clang-tidy and commit them
find src include -name '*.cpp' -o -name '*.h' | xargs clang-format -i
clang-format --dry-run --Werror src/*.cpp           # check formatting on CI
cmake -B build -DCMAKE_EXPORT_COMPILE_COMMANDS=ON    # export the commands clang-tidy needs
run-clang-tidy -p build
```

Here's the cuno version:

```sh
cuno fmt           # format
cuno fmt --check   # check formatting on CI
cuno lint          # static analysis
```

That's it. cuno finds the files and hands clang-tidy the `compile_commands.json` it needs, all on its own ([Development tools specification](../specs/dev-tools.md#target-files)).

## What is used

| Command | Underlying tool | Settings |
|---|---|---|
| `cuno fmt` | clang-format | `[fmt]` in `Cuno.toml` |
| `cuno lint` | clang-tidy | `[lint]` in `Cuno.toml` |

- clang-format and clang-tidy must be version 17 or later. They come with LLVM. When one is missing, cuno tells you how to install it and fails with an error (exit code 3). Run `cuno doctor` to see what you have ([Development tools specification](../specs/dev-tools.md#tool-versions)).
- You never write `.clang-format` or `.clang-tidy` yourself. cuno generates them from `Cuno.toml` and drops them in the project root. Your editor's clangd reads them too, so what your editor formats and flags agrees with `cuno fmt` and `cuno lint` ([Development tools specification](../specs/dev-tools.md#configuration)).
- Edit the `.clang-format` or `.clang-tidy` cuno generated, and your edits are overwritten the next time it generates them. Already have a `.clang-format` or `.clang-tidy` you wrote yourself? cuno leaves it alone instead of overwriting it, and prints a warning.

## Formatting

To format, just run:

```sh
cuno fmt
```

```text
   Formatted 1 file
```

- It formats the package's sources and headers: the same files `build` and `lint` use. No file lists to maintain ([Development tools specification](../specs/dev-tools.md#target-files)).
- `cuno fmt` doesn't touch a compiler, so it runs fine on CI with no compiler installed.

Want CI to catch unformatted code? Add `--check`. It rewrites nothing, and exits with code 1 if any file is not formatted ([Commands specification](../specs/commands.md#cuno-fmt)).

```sh
cuno fmt --check
```

```text
error: `src/mul.cpp` is not formatted
help: run cuno fmt to format them
```

One line per file that needs fixing, and the fix is always the same: run `cuno fmt`.

## Formatting style

Already have a hand-written `.clang-format` / `.clang-tidy`? Run `cuno init` in that directory and it imports those settings into `[fmt]` / `[lint]` in `Cuno.toml` ([Commands specification](../specs/commands.md#cuno-init-path)).

Write nothing, and you get the cuno default style: indent of 4 (spaces), lines up to 100 characters, braces on the same line, pointers as `int* p` in C++ and `int *p` in C, and `#include` lines sorted ([Development tools specification](../specs/dev-tools.md#cuno-default-style-style--cuno)).

Prefer a style you already know? One `style` line does it. Fine-tune with the keys below it.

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

Need a clang-format option cuno has no key for? Write it as is in `[fmt.clang-format]`. The full list is in [clang-format's style options](https://clang.llvm.org/docs/ClangFormatStyleOptions.html).

```toml
[fmt.clang-format]
AllowShortFunctionsOnASingleLine = "Empty"
```

## Static analysis

Static analysis is one command, too:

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

- Diagnostics come out exactly as clang-tidy prints them, so your editor and CI read them as they are ([Commands specification](../specs/commands.md#cuno-lint)).
- Analysis uses the same compiler as the build and the same flags as `Cuno.toml`. No re-typing flags just for the linter. Test code (inside `CUNO_TEST`) gets analyzed too ([Development tools specification](../specs/dev-tools.md#target-files)).
- Want the fixes applied for you? `cuno lint --fix` fixes what can be fixed automatically, in your sources. It leaves headers alone; check diagnostics on headers with `cuno lint` without `--fix` ([Commands specification](../specs/commands.md#cuno-lint)).
- `cuno lint` does not accept `--release`. Analysis always uses the dev profile's settings.

## Choosing the checks

Picking checks starts with one key: `[lint] preset` selects the base set ([Development tools specification](../specs/dev-tools.md#lint)).

| `preset` | Checks |
|---|---|
| `none` | None. Only what is written in `warn` and `deny` |
| `recommended` (default) | Likely bugs (`bugprone-*`), static analysis (`clang-analyzer-*`), performance (`performance-*`), and uncontroversial modernization (`modernize-use-nullptr` and the like). Checks with few false positives |
| `strict` | On top of `recommended`, readability (`readability-*`), the C++ Core Guidelines (`cppcoreguidelines-*`), and the rest of modernization |

Diagnostics from preset checks are warnings, and the exit code stays 0. Want to switch a check off, or make it an error? Name it in `allow`, `warn` or `deny` ([Development tools specification](../specs/dev-tools.md#allow--warn--deny)).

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
- Write a name your clang-tidy doesn't know and you get a warning, so typos don't slip by ([Commands specification](../specs/commands.md#cuno-lint)).

Check options go in `[lint.check-options.<check name>]`, using clang-tidy's names as they are ([Development tools specification](../specs/dev-tools.md#check-options)).

```toml
[lint.check-options.readability-identifier-naming]
ClassCase = "CamelCase"
FunctionCase = "lower_case"
```

## Using them on CI

Your whole CI step is two lines:

```sh
cuno fmt --check   # exit code 1 if anything is not formatted
cuno lint          # exit code 1 if a deny check has a diagnostic
```

Want a check to fail CI? Put it in `deny`. Preset checks left as they are only warn, and CI keeps going ([Development tools specification](../specs/dev-tools.md#exit-codes)).

## Planned

- Lint rules a team decides on (style-guide presets, recommendations per C/C++ standard version, banning functions or constructs): Planned (M14, #496).

# Safety checks

This page tells you what each of the safety checks available in cuno catches and what it misses, and shows you how to line up the commands that make CI fail.

## What cuno does

cuno makes the checks that compilers, sanitizers and static analysis tools already have easy to use from `Cuno.toml`. When a check fails, the command ends with a nonzero exit code, so CI fails ([Commands specification](../specs/commands.md#exit-codes)). cuno promises no more safety than those tools verify ([What cuno is, "What cuno does not do"](../concept.md#what-cuno-does-not-do)).

## What each check catches

| Check | Settings and command | Catches | Does not catch |
|---|---|---|---|
| Compiler warnings | `warnings` and `warnings-as-errors` in `[build]`, `cuno build` | Mistakes the compiler can find in the source (type conversions, unused variables, paths that return no value and so on). `warnings-as-errors = true` turns warnings into build failures | Mistakes that show only when the program runs. Which warnings are issued differs by compiler, and some GCC warnings appear only in optimized builds |
| AddressSanitizer | `sanitize = ["address"]` in a profile, `cuno test --profile <name>` | Out-of-bounds accesses to arrays and buffers, and use of memory after it is freed, on the paths that run | Paths that do not run. Data races. Not available with MinGW GCC |
| UndefinedBehaviorSanitizer | `sanitize = ["undefined"]` | Some undefined behavior on the paths that run (signed integer overflow, out-of-range shifts and so on) | Paths that do not run. Not available with MSVC or MinGW GCC |
| ThreadSanitizer | `sanitize = ["thread"]` | Data races on the paths that run | Paths that do not run. Available only with clang and GCC on Linux and Apple Clang on macOS, and cannot be combined with `"address"` |
| Static analysis (clang-tidy) | `preset` and `deny` in `[lint]`, `cuno lint` | Likely bugs visible from how the source is written (use after move and so on), performance, outdated idioms | Mistakes that show only when the program runs. `preset` checks are warnings; only the checks listed in `deny` change the exit code |
| Formatting | `[fmt]`, `cuno fmt --check` | Departures from the chosen style | No safety-related mistakes. It exists to keep a team's code written the same way |
| Tests and coverage | `cuno test`, `coverage = true` in a profile | Behavior that contradicts the checks written in tests. Coverage shows the lines the tests did not run | What the tests do not check. Coverage does not tell whether the lines that ran behave correctly |

- Sanitizers find mistakes by running a program built with instrumentation, so they do not find mistakes on paths the tests do not take. A test that a sanitizer reports and stops fails like any other crash ([Testing specification](../specs/testing.md#sanitizers)). The compilers and combinations that are available are in the [Build specification](../specs/build.md#sanitizers).
- The set of warnings that `warnings-as-errors` covers is decided by each compiler's warning flags ([Build specification](../specs/build.md#settings-and-flags)).
- What the `preset` checks contain, and the precedence of `deny` and `allow`, are in the [Development tools specification](../specs/dev-tools.md#lint).
- How coverage is counted is in the [Testing specification](../specs/testing.md#coverage).

## Running on CI

Add a sanitizer profile to `Cuno.toml` ([Configuration files specification](../specs/manifest.md#profilename)).

```toml
[build]
warnings-as-errors = true

[profile.asan]
inherits = "dev"
sanitize = ["address", "undefined"]
```

On CI, line up the following commands. Each ends with exit code `1` when a check fails, and with `3` for a problem with the configuration or the environment ([Commands specification](../specs/commands.md#exit-codes)).

```sh
cuno fmt --check               # shows files that are not formatted
cuno lint                      # fails if a deny check reports anything
cuno build                     # build with warnings as errors
cuno test                      # tests
cuno test --profile asan       # tests with sanitizers
```

- `cuno fmt --check` formats nothing and fails if any file is not formatted ([Commands specification](../specs/commands.md#cuno-fmt)).
- `cuno lint` shows clang-tidy's findings and fails if a `deny` check reports anything ([Commands specification](../specs/commands.md#cuno-lint)).
- `cuno test` names the tests that failed ([Commands specification](../specs/commands.md#cuno-test-filter)).

There is no command that runs them all at once. Each command reports failure through its exit code, so listing them on CI is enough.

## Planned

- Runtime hardening (standard library bounds checks, `_FORTIFY_SOURCE`, stack protection) configured with `[build] hardening`: planned (M12, #979).
- Named coding rules (`[lint] rules`): planned (M12, #980).

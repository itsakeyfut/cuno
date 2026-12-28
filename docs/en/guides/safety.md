# Safety checks

This page tells you what each of the safety checks available in cuno catches and what it misses, and shows you how to line up the commands that make CI fail.

## What cuno does

cuno makes the checks that compilers, sanitizers and static analysis tools already have easy to use from `Cuno.toml`. When a check fails, the command ends with a nonzero exit code, so CI fails ([Commands specification](../specs/commands.md#exit-codes)). cuno promises no more safety than those tools verify ([What cuno is, "What cuno does not do"](../concept.md#what-cuno-does-not-do)).

## What each check catches

| Check | Settings and command | Catches | Does not catch |
|---|---|---|---|
| Compiler warnings | `warnings` and `warnings-as-errors` in `[build]`, `cuno build` | Mistakes the compiler finds in the source and warns about. `warnings-as-errors = true` turns warnings into build failures | Mistakes that show only when the program runs. Which warnings are issued depends on the compiler and the value of `warnings`, and some GCC warnings appear only in optimized builds |
| Hardening at run time | `hardening = "standard"` in `[build]` (written by `cuno new`), `cuno build` | Out-of-bounds accesses through the standard library (a `std::vector`'s `[]` and the like), buffer overflows in the functions `_FORTIFY_SOURCE` checks, and a smashed stack. It works in release builds too, and stops the program when it finds one | Accesses that do not go through the standard library (raw pointers and arrays). `_FORTIFY_SOURCE` works only in optimized builds and is not in MSVC's C runtime. The root's value applies to dependencies too, and recipes are not hardened |
| AddressSanitizer | `sanitize = ["address"]` in a profile, `cuno test --profile <name>` | Out-of-bounds accesses, use after free and so on, on the paths that run. When it finds one, it stops the program and the test fails | Paths that do not run. Data races. Not available with MinGW GCC |
| UndefinedBehaviorSanitizer | `sanitize = ["undefined"]` | Undefined behavior such as signed integer overflow on the paths that run. Its first report stops the program, and the test fails | Paths that do not run. Not available with MSVC or MinGW GCC |
| ThreadSanitizer | `sanitize = ["thread"]` | Reports data races on the paths that run. If anything is reported, the test fails when it finishes | Paths that do not run. Available only with clang and GCC on Linux and Apple Clang on macOS, and cannot be combined with `"address"` |
| Static analysis (clang-tidy) | `preset` and `deny` in `[lint]`, `cuno lint` | Likely bugs visible from how the source is written (use after move and so on), performance, outdated idioms | Mistakes that show only when the program runs. `preset` checks are warnings; only the checks listed in `deny` change the exit code |
| Coding rules | `rules` in `[lint]`, `cuno lint` | Code that breaks the rules a team chose by name (C-style casts, subscripts on raw buffers, `strcpy` and the like). If code breaks one, `cuno lint` fails | Design (whether a type owns its resources through RAII and so on). Most rules are C++ only and cannot be written in a C package |
| Formatting | `[fmt]`, `cuno fmt --check` | Departures from the chosen style | No safety-related mistakes. It exists to keep a team's code written the same way |
| Tests and coverage | `cuno test`, `coverage = true` in a profile | Behavior that contradicts the checks written in tests. Coverage shows the lines the tests did not run | What the tests do not check. Coverage does not tell whether the lines that ran behave correctly |

- The flags hardening gives, and where it cannot be used (an old MSVC toolset), are in the [Build specification](../specs/build.md#hardening).
- What each sanitizer finds is in the `sanitize` table of the [Configuration files specification](../specs/manifest.md#profilename), and the compilers and combinations that are available are in the [Build specification](../specs/build.md#sanitizers).
- Sanitizers find mistakes by running a program built with instrumentation, so they do not find mistakes on paths the tests do not take. A test that a sanitizer reports and stops fails like any other crash ([Testing specification](../specs/testing.md#sanitizers)).
- Which warnings are issued is decided by the compiler flags for each value of `warnings` ([Build specification](../specs/build.md#settings-and-flags)).
- What the `preset` checks contain, the precedence of `deny` and `allow`, and the names of the `rules` with the checks each uses are in the [Development tools specification](../specs/dev-tools.md#lint).
- How coverage is counted is in the [Testing specification](../specs/testing.md#coverage).

## Running on CI

Add a sanitizer profile to `Cuno.toml` ([Configuration files specification](../specs/manifest.md#profilename)).

```toml
[build]
warnings-as-errors = true
hardening = "standard"

[lint]
deny = ["bugprone-*"]          # makes cuno lint fail on any finding

[profile.asan]
inherits = "dev"
sanitize = ["address"]
```

`"undefined"` is not available with MSVC or MinGW GCC, so with the default compiler on Windows (MSVC), use `"address"` alone as in this example ([Build specification](../specs/build.md#sanitizers)). With clang or GCC, you can list both as `["address", "undefined"]`.

On CI, line up the following commands. Each ends with exit code `1` when a check fails, and with `3` for a problem with the configuration or the environment ([Commands specification](../specs/commands.md#exit-codes)).

```sh
cuno fmt --check               # shows files that are not formatted
cuno lint                      # fails if a deny check reports anything
cuno build                     # build with warnings as errors
cuno test                      # tests
cuno test --profile asan       # tests with sanitizers
```

For example, a test that writes past the end of an allocated array fails in the sanitizer test run and ends with exit code `1` (part of the output of a run with clang).

```text
running 1 test
test past the end ... FAILED

failures:
==17200==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x114ecc6a06c0 ...
WRITE of size 4 at 0x114ecc6a06c0 thread T0

test result: FAILED. 0 passed; 1 failed; 0 skipped; finished in 0.04s
```

- `cuno fmt --check` formats nothing and fails if any file is not formatted ([Commands specification](../specs/commands.md#cuno-fmt)).
- `cuno lint` shows clang-tidy's findings and fails if a `deny` check reports anything. `preset` checks are warnings, so only the checks listed in `deny`, as in this example, and the rules listed in `rules` make CI fail ([Commands specification](../specs/commands.md#cuno-lint), [Development tools specification](../specs/dev-tools.md#lint)).
- `cuno test` names the tests that failed ([Commands specification](../specs/commands.md#cuno-test-filter)).

There is no command that runs them all at once. Each command reports failure through its exit code, so listing them on CI is enough.

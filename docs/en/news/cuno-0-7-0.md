# cuno 0.7.0

*2026-12-18* `Release`

![cuno 0.7.0](../../../assets/news/thumbnail.svg)

Wouldn't you like to run the tests you have written in GoogleTest with cuno, as they are, without rewriting them? With 0.7.0, you can!

0.7.0 is a release about testing. GoogleTest, Catch2 and doctest tests now run with `cuno test`, and tests now have a time limit. Sanitizers and coverage take just one line in a profile, and `cuno bench` measures benchmarks too.

## The `[test]` settings

Test settings are now gathered in `[test]` in `Cuno.toml`.

```toml
[test]
framework = "googletest"   # cuno / googletest / catch2 / doctest
timeout = 60               # time limit for one test (seconds); 0 means no limit
isolation = "process"      # process / batch
```

| Key | Default | Accepted values |
|---|---|---|
| `framework` | `"cuno"` | `"cuno"`, `"googletest"`, `"catch2"`, `"doctest"` |
| `timeout` | `60` | An integer of 0 or more (seconds). `0` means no limit |
| `isolation` | `"process"` | `"process"`, `"batch"` |

## GoogleTest, Catch2 and doctest

Just write `framework`, and cuno fetches that framework from its recipe and builds it.

```cpp
#include <gtest/gtest.h>
#include "../src/calc.h"

TEST(Calc, Adds) { EXPECT_EQ(add(1, 2), 3); }
TEST(Calc, AddsNegatives) { EXPECT_EQ(add(-1, 1), 0); }
```

```sh
cuno test
```

<video src="../../../assets/news/cuno-0-7-0/googletest.webm" autoplay loop muted playsinline></video>

- The framework's version is the one its recipe has verified, and it is recorded in `Cuno.lock` as a dependency. If you write the same name in `[dependencies]` yourself, that one is used instead.
- The framework is built and linked only for test builds (`cuno test`, `cuno check --tests`). It does not go into the program's build.
- Each file directly under `tests/` becomes one test executable, linked with the framework's `main` (`gtest_main` for GoogleTest, `Catch2WithMain` for Catch2, and a `main` that cuno provides for doctest).
- As with cuno tests, the tests run **each in its own process**. Even if one test crashes, the results of the others are kept.
- A test's name is `suite.test` for GoogleTest (`Calc.Adds`), and the `TEST_CASE` name for Catch2 and doctest. They are displayed in the same form as cuno tests.
- You can write cuno tests and framework tests side by side in a file in `tests/`. Tests inside sources (`#ifdef CUNO_TEST`) are written as cuno tests.
- A file in `tests/` that has no tests at all is a failure. This keeps a run in which nothing ran from being reported as a success.
- GoogleTest and Catch2 have also joined the recipe index (so `cuno add googletest` works too).

## Running tests

### Time limits

When a test runs past `[test] timeout` (60 seconds by default), cuno stops that test's process together with the processes it started, and reports it as a failure. The remaining tests go on.

```sh
cuno test --timeout 2
```

<video src="../../../assets/news/cuno-0-7-0/timeout.webm" autoplay loop muted playsinline></video>

- `--timeout <seconds>` changes it for that run only. `0` means no limit.
- To stop a test along with the processes it started, cuno uses a job object on Windows and a process group on Linux and macOS.
- Even when a test finishes in time, the processes it started that are still left are stopped, so that they do not keep cuno waiting.

No more waiting hours for a test that hung on CI.

### `--fail-fast`

```sh
cuno test --fail-fast
```

At the first test failure, cuno stops starting new tests. Tests already running are waited for to the end, and their results are shown too. Tests that were not started are counted, as in `98 not run`, and the remaining test executables are not run.

### `isolation = "batch"`: running tests together

The default, `"process"`, runs one test per process. When there are many tests and process startup matters to you, `"batch"` runs several tests one after another in a single process.

- Tests are split into batches (up to 64 tests per batch), and the batches run in parallel.
- When a batch's process ends in a failure or a crash, every test in that batch is run again with one process per test, to find which test it was.
- State changed by one test can be left over for the next. This is something you use knowing that, in exchange for speed.
- In a profile with `coverage = true`, tests run one per process even with `"batch"`.

### `--junit`: reports for CI

```sh
cuno test --junit target/junit.xml
```

Besides the display, cuno writes the results to JUnit XML. Tests from every framework are written in the same form, so CI services can show the test results in their own screens. Tests that timed out, or ended without writing a result, become `error`.

## Sanitizers

Sanitizers take just one line in a profile.

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address", "undefined"]
```

```sh
cuno test --profile asan
```

| Value | Meaning |
|---|---|
| `"address"` | AddressSanitizer. Finds out-of-bounds accesses, use after free and the like while the program runs, and stops it |
| `"undefined"` | UndefinedBehaviorSanitizer. Reports undefined behavior such as signed integer overflow while the program runs |

The flags passed for each compiler are as follows.

| Compiler | `"address"` | `"undefined"` |
|---|---|---|
| MSVC | `/fsanitize=address /Oi /wd5072` | Not supported |
| clang-cl | `-fsanitize=address` | `-fsanitize=undefined` |
| clang (Windows) | `-fsanitize=address` | `-fsanitize=undefined` |
| GCC (Windows, MinGW) | Not supported | Not supported |
| GCC and Clang (Linux), Apple Clang | `-fsanitize=address` | `-fsanitize=undefined` |

- When both are listed, they are combined into one argument (`-fsanitize=address,undefined`). A combination that is not supported is an error before anything is built.
- Path dependencies, workspace members and recipe libraries are all built with the same sanitizer settings.
- It applies to `cuno build`, `cuno run` and `cuno test` with that profile. The output goes to that profile's output directory, so it does not mix with the output without sanitizers.
- For `"undefined"` with clang and clang-cl on Windows, when there is C++ code, use `runtime = "static"` or list `"address"` as well.
- With clang on Linux, the shared sanitizer runtime library is linked, so that sanitizer settings decided by the program take effect.
- A test that a sanitizer reports on and stops fails just like a crash, and the report appears in the captured standard error.

For the details, see [MSVC's /fsanitize](https://learn.microsoft.com/en-us/cpp/build/reference/fsanitize), [Clang's AddressSanitizer](https://clang.llvm.org/docs/AddressSanitizer.html), [UndefinedBehaviorSanitizer](https://clang.llvm.org/docs/UndefinedBehaviorSanitizer.html) and [GCC's instrumentation options](https://gcc.gnu.org/onlinedocs/gcc/Instrumentation-Options.html).

## Coverage

Coverage is one line in a profile too.

```toml
[profile.cov]
inherits = "dev"
coverage = true
```

```sh
cuno test --profile cov
```

<video src="../../../assets/news/cuno-0-7-0/coverage.webm" autoplay loop muted playsinline></video>

- cuno counts which lines of the package's `src/` the tests ran and how many times, and at the end of `cuno test` shows the line percentage overall and per file.
- It writes `target/<profile>/coverage/lcov.info` in the LCOV format, so CI services and editor extensions can read it (if you want HTML, you can make it with `genhtml` or similar).
- Only the sources in `src/` are counted. `tests/`, dependencies and test frameworks are not.
- Percentages are rounded down to one decimal place. cuno never shows `100.0%` when not every line was run.

How each compiler is instrumented, and the tools that collect the counts. When a tool is missing, it is an error before anything is built.

| Compiler | Instrumentation | Collecting tools |
|---|---|---|
| clang, clang-cl, Apple Clang | `-fprofile-instr-generate -fcoverage-mapping` | `llvm-profdata`, `llvm-cov` |
| GCC | `--coverage` | `gcov` |
| MSVC | `/PROFILE /OPT:NOREF` at link time | Visual Studio's `Microsoft.CodeCoverage.Console` |

With the clang family and GCC, lines run by a test that did not end normally (a crash, `cuno_expect_crash`, a timeout) are not counted, because the counts are written when the process ends normally. With MSVC they are counted.

## `cuno bench`

Benchmarks are written just like tests. Put them directly under `benches/` and use `cuno/bench.h`.

```cpp
#include <cuno/bench.h>
#include <string>

cuno_bench("build a string") {
    cuno_bench_loop {
        std::string s;
        for (int i = 0; i < 100; ++i) s += "cuno";
        cuno_bench_keep(s);
    }
}
```

```sh
cuno bench
```

<video src="../../../assets/news/cuno-0-7-0/bench.webm" autoplay loop muted playsinline></video>

| Macro | What it does |
|---|---|
| `cuno_bench("name")` | Writes one benchmark |
| `cuno_bench_loop { ... }` | Repeats its body as many times as cuno decides, and measures it. Setup and cleanup outside it are not measured. Write exactly one per benchmark |
| `cuno_bench_keep(value)` | Marks the value as used, so that optimization does not remove the computation |

- `cuno bench` builds the benchmarks in release and times them one by one. The result is the median time per iteration and its spread (the interquartile range).
- A benchmark without `cuno_bench_loop`, or one that leaves the loop partway, is a failure. This keeps cuno from showing a time in which nothing was measured.
- The time limit is the same as for tests: `[test] timeout` and `--timeout`.

## cuno tests

### Written with `cuno_test`

cuno tests are now written with the lowercase macros of `cuno/test.h`, in both C and C++. **The earlier style written with C++20 lambdas (`cuno/test.hpp`) can no longer be used** (see "What to do when you upgrade" below).

```c
#include <cuno/test.h>

int add(int a, int b) { return a + b; }

cuno_test("add works") {
    cuno_check_eq(add(1, 2), 3);     /* keeps going on failure */
    cuno_require_eq(add(0, 0), 0);   /* stops this test on failure */
}
```

| Macro | What it does |
|---|---|
| `cuno_test("name")` | Writes one test. The name can contain spaces and Japanese |
| `cuno_expect_crash("text")` | Expects the process to end abnormally from here on (below) |
| `cuno_check(expr)` / `cuno_require(expr)` | Checks that the expression is true |
| `cuno_check_false(expr)` / `cuno_require_false(expr)` | Checks that the expression is false |
| `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge(a, b)` | Compares (there are also ones starting with `cuno_require_`) |
| `cuno_check_approx(a, b, tolerance)` | Compares floating-point numbers |
| `cuno_info(...)` | Information shown together with a failure |
| `cuno_skip(reason)` | Skips that test |

Using cuno's check macros outside a test now stops with an error, instead of being ignored or stopping silently.

### How values are compared

| Both sides | How they are compared | What a failure shows |
|---|---|---|
| Numbers (integers, floating-point numbers, `bool`, enumerations) | By value. Integers of different signedness are also compared by their values (`-1` is less than `0u`) | The values |
| Both strings | By contents | The contents in quotes |
| Pointers (including when only one side is a string) | By address | The addresses. null is `NULL` |
| Other C++ types | With that type's operators (`==`, `<` and so on) | What `operator<<` writes. `{?}` when it cannot be written |

- Strings are `char *` and `char` arrays in C, and in C++ also string types such as `std::string` and `std::string_view`.
- In C++, wide strings and Unicode strings (`L"…"`, `u8"…"`, `std::wstring` and so on) are compared by contents too.
- When one side is a pointer, as in `cuno_check_eq(p, NULL)`, it is compared by address, so a null check can be written as it is.

### Tests that expect a crash

```c
cuno_test("null is refused") {
    cuno_expect_crash("parse: null input");
    parse(NULL);   /* prints "parse: null input" and aborts */
}
```

If the process ends abnormally after `cuno_expect_crash("text")` and its standard error contains that text, the test passes. If it runs to the end and finishes, or stops before `cuno_expect_crash`, it fails. Write a sanitizer's report (such as `heap-buffer-overflow`) as the text, and it becomes a test that checks the sanitizer stops the program.

## Additions to custom rules

```toml
[[build.rule]]
inputs  = ["assets/textures/*.png"]
commands = [
    ["texconv", "{in}", "-o", "{gendir}"],
    ["texinfo", "{out}"],
]
outputs = ["{stem}.dds"]
allow-empty = true
beside-executables = true
```

| Key | Default | Meaning |
|---|---|---|
| `commands` | — | Instead of `command`, runs several commands in the order written. If one fails, the rest are not run |
| `allow-empty` | `false` | When `true`, it is not an error if `inputs` matches no file (for writing a rule before its sources exist) |
| `beside-executables` | `false` | When `true`, copies the produced files next to the executables. A program that reads them from its own executable's location finds them under `cuno run`, when started directly, and wherever the whole output directory was copied |

Rule programs are now looked up on the `PATH` cuno was started with, before the directories of the compiler's environment.

## Other changes

- **`[workspace.profile.<name>]`**: you can write your own profiles that every member of the workspace uses.
- **Typo errors**: a typo close to a known key, such as `[depedencies]`, is an error that names the correct key. Anything not close to any key is still a warning, as before.
- Warnings for the `Cuno.toml` of members and path dependencies are shown too.
- A source that a rule has just produced is no longer recompiled by the next build when that build starts within 2 seconds.
- A C program that links a shared C++ library is linked with the C++ driver.
- The testing guide now starts with what cuno tests offer that GoogleTest and Catch2 do not, and adds time limits, coverage, benchmarks and the other frameworks.

## What to do when you upgrade

**Rewrite tests written with C++20 lambdas (`cuno/test.hpp`) using the `cuno_test` macros.** 0.7.0 has no `cuno/test.hpp`.

```cpp
// 0.6.0
#include <cuno/test.hpp>

static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add adds", [] {
        expect(eq(add(1, 2), 3));
        require(eq(add(-1, 1), 0));
    });
};

// 0.7.0
#include <cuno/test.h>

cuno_test("add adds") {
    cuno_check_eq(add(1, 2), 3);
    cuno_require_eq(add(-1, 1), 0);
}
```

| Earlier style | 0.7.0 style |
|---|---|
| `test("name", [] { ... })` | `cuno_test("name") { ... }` |
| `expect(condition)` / `require(condition)` | `cuno_check(expr)` / `cuno_require(expr)` |
| `expect(eq(a, b))` / `require(eq(a, b))` | `cuno_check_eq(a, b)` / `cuno_require_eq(a, b)` (the same for `ne`, `lt`, `le`, `gt` and `ge`) |
| `approx(a, b, tolerance)` | `cuno_check_approx(a, b, tolerance)` |
| `info(...)` / `skip(reason)` | `cuno_info(...)` / `cuno_skip(reason)` |

Tests inside sources are still wrapped in `#ifdef CUNO_TEST`, as before. If `Cuno.toml` has a typo close to a known key, it is an error in 0.7.0, so change it to the name shown.

## What's next

In the next version, I will work on build speed.

cuno has its own build engine. Then there is no point in having one unless it runs at least as fast as Ninja. In the next milestone, I will make cuno's engine as fast as Ninja running the same commands.

- **Clean builds**: within 5% of Ninja with MSVC, clang and GCC, on generated projects of 1,000 / 5,000 sources and on Godot.
- **Builds with nothing changed**: under 0.5 seconds with 1,000 sources.
- **Builds after changing one widely used header**: within 10% of Ninja.

On top of that, I will also experiment with ways to make it faster than Ninja.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.6.0...v0.7.0) lets you follow every commit and the PRs linked to it.

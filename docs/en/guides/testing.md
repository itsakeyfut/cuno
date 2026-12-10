# Testing

This page shows you how to write tests with cuno's test headers and run them with `cuno test`.

Everything written here is in the specification ([testing.md](../specs/testing.md), [commands.md](../specs/commands.md#cuno-test-filter), [manifest.md](../specs/manifest.md#test)). This page decides nothing new. Where they disagree, the specification is right.

## What cuno's testing saves you

Using GoogleTest or Catch2 means fetching the framework, adding it to the build and registering the tests. What makes testing in C++ heavy is this setup more than how tests are written ([testing.md](../specs/testing.md#background-research)). In cuno, you get the following without doing anything.

- **Nothing to fetch**: the test headers ship with cuno. They can be used right after `cuno new` ([testing.md](../specs/testing.md#requirements-for-a)).
- **Tests can live in the same file as the code**: tests are written inside `#ifdef CUNO_TEST` and are removed from the normal build. Even `static` functions, which cannot be seen from outside, can be tested ([testing.md](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).
- **When one test breaks, the others carry on**: each test runs in a process of its own. Only the test that crashed fails, and even in a build with exceptions turned off, `require` stops only that test ([testing.md](../specs/testing.md#execution-model-one-process-per-test)).
- **Output does not get mixed when tests run in parallel**: standard output and standard error are captured per test, and only those of failed tests are shown ([testing.md](../specs/testing.md#execution)).
- **A program's output is never mistaken for the result**: results are passed to cuno through a file, and whatever the program prints, cuno does not read it as a result ([testing.md](../specs/testing.md#contract-between-cuno-and-test-executables)).
- **A test that did not run is not reported as passed**: if a file in `tests/` registers no tests, it is an error. Tests written for another framework never pass silently as zero tests ([testing.md](../specs/testing.md#output)).

## Two ways to write tests

| Header | When to use it | Form |
|---|---|---|
| `cuno/test.hpp` | C++20 and later | No macros. Namespace `cuno::test` |
| `cuno/test.h` | C (C11 and later) and C++17 | Lowercase macros. Prefix `cuno_` |

Whichever you use, running and output are the same ([testing.md](../specs/testing.md#writing-tests-two-entry-points)). Each file uses the form for its own language, such as `cuno/test.h` for a `.c` file in a C++ package ([testing.md](../specs/testing.md#common-rules)).

## Writing tests in the same file as the code (C++20)

Write tests next to the functions. The file with `main` (the entry file) is not part of the test build, so write tests in the other files ([testing.md](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }

#ifdef CUNO_TEST
#include <cuno/test.hpp>
static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add works", [] {
        expect(eq(add(1, 2), 3));     // keeps going on failure
        require(eq(add(0, 0), 0));    // stops this test on failure
    });
};
#endif
```

- Placing a `suite` as a static variable registers the tests in it when the program starts. cuno does not read the sources to find tests ([testing.md](../specs/testing.md#common-rules)).
- `eq` / `ne` / `lt` / `le` / `gt` / `ge` show the values of both sides when they fail. You can also write `expect(add(1, 2) == 3)`, but then the values are not shown ([testing.md](../specs/testing.md#modern-api-c20-and-later)).
- There are also `approx` for floating-point numbers, `throws` / `nothrow` for exceptions, `info` for extra context and `skip` for skipping (the table in the same section).

## Writing tests in C

A C package writes only `c-std` in `Cuno.toml` ([manifest.md](../specs/manifest.md#package)). In C, use the macros in `cuno/test.h`. In a build where `CUNO_TEST` is not defined, `cuno_test` disappears automatically ([testing.md](../specs/testing.md#macro-api-c--c17)).

```c
// src/clamp.c
static int clamp(int v, int lo, int hi) { return v < lo ? lo : v > hi ? hi : v; }

int clamp_percent(int v) { return clamp(v, 0, 100); }

#include <cuno/test.h>

cuno_test("clamp keeps values in range") {
    cuno_check_eq(clamp(5, 0, 10), 5);
    cuno_check_eq(clamp(-1, 0, 10), 0);
    cuno_require_eq(clamp(11, 0, 10), 10);
}
```

`clamp` is `static`, so other files cannot call it. Tests written in the same file can.

## Writing tests in `tests/`

Put tests that check the public usage from outside in `tests/`. Each file directly under `tests/` becomes one test executable and is linked with the package body ([testing.md](../specs/testing.md#execution)).

Suppose the package body has the following function.

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }
```

Files in `tests/` do not need to be wrapped in `#ifdef CUNO_TEST`.

```cpp
// tests/calc_test.cpp
#include <cuno/test.hpp>

int add(int a, int b);

static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add is commutative", [] {
        expect(eq(add(2, 3), add(3, 2)));
    });
};
```

- Subdirectories of `tests/` are where helper code shared between tests goes. They do not become test executables themselves ([testing.md](../specs/testing.md#execution)).
- The recommended split is to check implementation details in the same file as the code, and the usage seen from outside in `tests/` ([testing.md](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).

## Running tests

```sh
cuno test              # all tests
cuno test add          # only tests whose name contains add
cuno test --nocapture  # also show the output of passing tests
cuno test --release    # build with the release profile and run
```

`cuno test` builds the tests and then shows the results for each test executable. `--release`, `--profile`, `--compiler`, `--target-dir` and `-j` work as they do for `cuno build` ([commands.md](../specs/commands.md#cuno-test-filter)).

```text
running 3 tests
test add works ... ok
test parse rejects empty ... FAILED
test slow path ... skipped

failures:
---- parse rejects empty ----
src/parser.cpp:42: eq(result, 0) failed
  left:  -1
  right: 0

test result: FAILED. 1 passed; 1 failed; 1 skipped; finished in 0.02s
```

- Tests run in parallel and are shown in the order they finish. `-j` sets how many run at once (the default is the number of CPU cores) ([testing.md](../specs/testing.md#execution)).
- Tests run with the project root as the working directory (as with `cuno run`).
- Tests have no time limit. Interrupt a test that hangs yourself.
- If even one test fails, the exit code is `1`. When the filter matches no tests, it is `0` ([commands.md](../specs/commands.md#cuno-test-filter)).
- A test that ends without writing its result (a crash, or a call to `exit`) fails. A crash is given a name ([testing.md](../specs/testing.md#output)).

  ```text
  the test ended without reporting a result (exit code 0xC0000005, access violation)
  ```

## Settings

`[test] framework` in `Cuno.toml` chooses the test framework. The default, `"cuno"`, is the tests described on this page. If it is not written, it is `"cuno"` ([manifest.md](../specs/manifest.md#test)).

```toml
[test]
framework = "cuno"
```

## What cuno does not have

- There are no subcases (doctest's `SUBCASE`) and no dedicated fixture mechanism. Write shared steps as ordinary functions ([testing.md](../specs/testing.md#common-rules)).
- There is no mocking. Use an external library if you need it ([testing.md](../specs/testing.md#out-of-scope)).

## Planned

- Running GoogleTest and Catch2 tests with `cuno test`: Planned (M10, #535). Until then, such tests placed in `tests/` are an error.
- Sanitizers (`cuno test --sanitize address` and the like): Planned (M10, #517).
- Tests that check that something crashes: Planned (M10, #536).
- One way to write tests for both C and C++ (the `cuno/test.h` macros): Planned (M10, #537).
- Coverage (`cuno test --coverage`) and benchmarks (`cuno bench`): Planned (M10, [roadmap.md](../roadmap.md#m10-expanded-testing-and-distribution)).
- Testing in OS, embedded and other environments without a standard library: Planned (no date set, [roadmap.md](../roadmap.md#future-considerations)).

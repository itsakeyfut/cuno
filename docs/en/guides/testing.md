# Testing

This page walks through writing tests with cuno's test headers and running them with `cuno test`. There is no step of fetching a framework, adding it to the build and registering the tests.

## Try it first

A project made by `cuno new` includes a sample with tests from the start ([Testing specification](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).

```sh
cuno new hello
cd hello
cuno test
```

The tests written next to the function in `src/calc.cpp` run as they are. There is nothing to install and nothing to add to the configuration.

## What cuno's testing saves you

To use GoogleTest with CMake, you add something like this to `CMakeLists.txt`:

```cmake
include(FetchContent)
FetchContent_Declare(googletest
  URL https://github.com/google/googletest/archive/refs/tags/v1.14.0.zip)
FetchContent_MakeAvailable(googletest)

enable_testing()
add_executable(calc_test tests/calc_test.cpp)
target_link_libraries(calc_test PRIVATE calc GTest::gtest_main)
include(GoogleTest)
gtest_discover_tests(calc_test)
```

Then you build with `cmake --build` and run with `ctest`. cuno needs none of this; with nothing added to `Cuno.toml`, tests run with this command:

```sh
cuno test
```

In C++ testing, this setup takes more effort than writing the tests ([Testing specification](../specs/testing.md#background-research)). cuno's tests have these properties:

- **Nothing to fetch**: the test headers are bundled with cuno and can be used right after `cuno new` ([Testing specification](../specs/testing.md#requirements-for-a)).
- **Tests can go in the same file as the code**: tests are written inside `#ifdef CUNO_TEST` and are removed from the normal build. `static` functions not visible from outside can be tested too ([Testing specification](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).
- **One test crashes, the rest keep going**: every test runs in its own process. Only the test that crashed fails, and even with exceptions turned off, `cuno_require` stops just that one test ([Testing specification](../specs/testing.md#execution-model-one-process-per-test)).
- **Parallel runs without mixed output**: standard output and standard error are captured per test and shown only for the tests that failed ([Testing specification](../specs/testing.md#execution)).
- **The program's output is never mistaken for a result**: results reach cuno through a file. Whatever the program prints, cuno never reads it as a result ([Testing specification](../specs/testing.md#contract-between-cuno-and-test-executables)).
- **A test that never ran is never a pass**: if a file in `tests/` registers no tests, it is an error. Tests written for another framework never silently become "0 tests, all passed" ([Testing specification](../specs/testing.md#output)).

## One way to write tests

In C and in every C++ standard, tests are written with the lowercase macros of the bundled header `cuno/test.h`. Even in a package that mixes C and C++, nothing changes ([Testing specification](../specs/testing.md#writing-tests-macro-api)).

## Writing tests in the same file as the code

A test can be written right next to the function it checks, with no separate test file. However, the file with `main` (the entry file) is left out of the test build, so write tests in the other files ([Testing specification](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }

#ifdef CUNO_TEST
#include <cuno/test.h>

cuno_test("add works") {
    cuno_check_eq(add(1, 2), 3);     // keeps going on failure
    cuno_require_eq(add(0, 0), 0);   // stops this test on failure
}
#endif
```

- Writing `cuno_test("name")` registers the test when the program starts. cuno does not read the sources to find tests ([Testing specification](../specs/testing.md#common-rules)).
- `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge` show the values of both sides when they fail. `cuno_check(add(1, 2) == 3)` can be written too, but the values are not shown ([Testing specification](../specs/testing.md#writing-tests-macro-api)).
- There are also `cuno_check_approx` for floating-point numbers, `cuno_info` for extra context and `cuno_skip` for skipping (see the table in the same section). There is nothing for checking exceptions. To check exceptions, you can use GoogleTest, Catch2 or doctest ("Settings" below).

## Writing tests in C

Tests can be written in C too. A C package writes only `c-std` in `Cuno.toml` ([Configuration files specification](../specs/manifest.md#package)). You write them the same way as in C++, with the macros in `cuno/test.h`. In a build where `CUNO_TEST` is not defined, `cuno_test` disappears on its own, so there is no need to wrap it in `#ifdef` either ([Testing specification](../specs/testing.md#writing-tests-macro-api)).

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

`clamp` is `static`, so no other file can call it. A test in the same file still can.

## Writing tests in `tests/`

To check the public usage from outside, put the tests in `tests/`. Each file directly under `tests/` becomes its own test executable, linked with the package body ([Testing specification](../specs/testing.md#execution)).

Say the package body has this function:

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }
```

Files in `tests/` do not need `#ifdef CUNO_TEST` around them. Placing the file registers its tests.

```cpp
// tests/calc_test.cpp
#include <cuno/test.h>

int add(int a, int b);

cuno_test("add is commutative") {
    cuno_check_eq(add(2, 3), add(3, 2));
}
```

- Subdirectories of `tests/` are where helper code shared between tests goes. They do not become test executables themselves ([Testing specification](../specs/testing.md#execution)).
- The recommended split is to check implementation details in the same file as the code, and the usage seen from outside in `tests/` ([Testing specification](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).

## Checking that code stops

You can also test that bad input stops the code (an `abort` or an `assert`). Call `cuno_expect_crash` before the place that should stop, and pass it the text that should appear on standard error when that happens.

```c
// src/parse.c
#include <stdio.h>
#include <stdlib.h>

int parse_length(const char *text) {
    if (text == NULL) {
        fputs("parse: null input\n", stderr);
        abort();
    }
    int n = 0;
    while (text[n] != '\0') {
        n++;
    }
    return n;
}

#include <cuno/test.h>

cuno_test("null input is refused") {
    cuno_expect_crash("parse: null input");
    parse_length(NULL);
}
```

- The test passes when the process terminates abnormally (a crash, `abort`, a sanitizer report and so on) and standard error contains the text. Make the text `""` and stopping is enough to pass.
- If it runs to the end, it fails. It also fails if it stopped for some other reason (the text is missing) or stopped before `cuno_expect_crash`, so it also checks that it stopped where expected.
- `assert` is gone under `--release`, so run a test that checks an `assert` stops the code in a development build. For the text, pick an ASCII part of the message (MSVC's `assert` writes non-ASCII characters as `?`).
- Every test runs in its own process, so only that test stops. The other tests keep going ([Testing specification](../specs/testing.md#tests-that-expect-a-crash)).

```text
test null input is refused ... ok (exit code 3)
```

How it stopped differs by OS: on Linux it reads `ok (killed by signal 6, SIGABRT)`.

## Running with sanitizers

Out-of-bounds accesses and undefined behavior can be found while tests run. Write a sanitizer profile in `Cuno.toml` and select it with `--profile`.

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address"]
```

```sh
cuno test --profile asan
```

- A build with sanitizers goes into that profile's output directory. It does not mix with the usual build, and switching does not rebuild everything.
- `"address"` (AddressSanitizer) works with every compiler except MinGW GCC on Windows. `"undefined"` (UndefinedBehaviorSanitizer) works with every compiler except MSVC and MinGW GCC. A combination that is not supported is an error ([Build specification](../specs/build.md#sanitizers)).
- On Windows, cuno puts the sanitizer DLLs on `PATH`, so there is nothing to set up.

## Running tests

To run only some of the tests, pass part of their name.

```sh
cuno test              # all tests
cuno test add          # only tests whose name contains add
cuno test --nocapture  # also show the output of passing tests
cuno test --release    # build with the release profile and run
cuno test --junit target/junit.xml  # for CI, also write the results as JUnit-format XML
```

`cuno test` builds the tests, then shows the results for each test executable. `--release`, `--profile`, `--compiler`, `--target-dir` and `-j` work just like they do for `cuno build` ([Commands specification](../specs/commands.md#cuno-test-filter)).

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

A failed test shows where it failed and the values of both sides.

- Tests run in parallel and show up in the order they finish. `-j` sets how many run at once (the default is the number of CPU cores) ([Testing specification](../specs/testing.md#execution)).
- Tests run with the project root as the working directory (same as `cuno run`).
- Tests have no time limit. If one hangs, interrupt it yourself.
- If even one test fails, the exit code is `1`. When the filter matches no tests, it is `0` ([Commands specification](../specs/commands.md#cuno-test-filter)).
- A test that ends without writing its result (a crash, or a call to `exit`) fails. Crashes get a name ([Testing specification](../specs/testing.md#output)).

  ```text
  the test ended without reporting a result (exit code 0xC0000005, access violation)
  ```

## Settings

No settings need to be written. `[test] framework` in `Cuno.toml` selects the test framework; when it is not written, it is `"cuno"`, the tests described on this page ([Configuration files specification](../specs/manifest.md#test)).

```toml
[test]
framework = "cuno"
```

If you have tests written with GoogleTest, Catch2 or doctest, put the framework's name (`"googletest"`, `"catch2"`, `"doctest"`) in `framework`. cuno fetches and builds the framework and runs the tests in `tests/` one at a time. The cuno tests from this page can be written alongside them in the same files ([Testing specification](../specs/testing.md#requirements-for-b)).

## What cuno does not have

- No subcases (doctest's `SUBCASE`) and no dedicated fixture mechanism. Write shared steps as plain functions ([Testing specification](../specs/testing.md#common-rules)).
- No mocking. Use an external library if you need it ([Testing specification](../specs/testing.md#out-of-scope)).

## Planned

- Coverage (`cuno test --coverage`) and benchmarks (`cuno bench`): Planned (M10, [roadmap](../roadmap.md#m10-testing-enhancements)).
- Testing in OS, embedded and other environments without a standard library: Planned (no date set, [roadmap](../roadmap.md#future-considerations)).

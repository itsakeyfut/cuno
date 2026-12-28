# Testing

This page first explains why cuno has its own tests and what sets them apart. It then walks through writing tests and running them with `cuno test`.

## Why cuno has its own tests

In C++ testing, the work around the tests takes more effort than writing them ([Testing specification](../specs/testing.md#background-research)). cuno has its own testing to reduce the following pains.

**Setting up takes more than writing the tests.** To use GoogleTest with CMake, you add something like this to `CMakeLists.txt`, build with `cmake --build`, then run with `ctest`.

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

Needing to know the build system is one of the major complaints of GoogleTest users (google/googletest#1666). One survey also found that more than a third of C++ developers do not write unit tests (JetBrains, "The State of C++ 2025").

**One crash stops everything.** GoogleTest and Catch2 test executables run every test in one process. A single invalid memory access means the remaining tests do not run, and it is hard to tell which test caused it. Process isolation was the most requested issue in Catch2 (catchorg/Catch2#853). Running tests separately takes a setup that registers each test with ctest, like `gtest_discover_tests` above.

**Nobody stops a hung test.** C/C++ tests often hang on a deadlock or an infinite loop. GoogleTest and Catch2 themselves have no way to end a hung test (registered with ctest, they can use ctest's time limit). Locally you wait while nothing moves; on CI the job waits until its limit and then fails without saying which test hung.

**C code ends up being checked from C++.** GoogleTest and Catch2 are C++ frameworks. C code is called from C++ tests through `extern "C"`, and `static` functions, which are not visible outside their file, cannot be checked.

## Features of cuno's tests

- **Nothing to fetch**: the test headers are bundled with cuno. With nothing written in `Cuno.toml`, `cuno test` works right after `cuno new` ([Testing specification](../specs/testing.md#requirements-for-a)).
- **Tests go next to the code, in C too**: tests can be written in the same file as the code and are removed from the normal build. C `static` functions can be checked right where they are. There is one way to write tests for both C and C++ ([Testing specification](../specs/testing.md#writing-tests-macro-api)).
- **One test breaks, the rest keep going**: every test runs in its own process. Only the test that crashed fails, and the crash is named for that test. Even in a build with exceptions turned off, `cuno_require` stops just that one test ([Testing specification](../specs/testing.md#execution-model-one-process-per-test)).
- **A hung test is ended by a time limit**: when a test runs longer than 60 seconds (configurable), cuno ends it and the processes it started, marks it failed and carries on with the rest ([Testing specification](../specs/testing.md#execution)).
- **Stopping can be checked too**: you can check that `abort` or `assert` stops the code on bad input, down to the text on standard error. This is the counterpart of GoogleTest's death tests, and it works in C tests too ([Testing specification](../specs/testing.md#tests-that-expect-a-crash)).
- **A test that never ran is never reported as passed**: results reach cuno through a file, not through the program's output. A file in `tests/` that registers no tests is an error. Even an optimized build (`lto = true`) keeps the test registrations ([Testing specification](../specs/testing.md#contract-between-cuno-and-test-executables)).
- **Parallel runs without mixed output**: standard output and standard error are captured per test and shown only for the tests that failed ([Testing specification](../specs/testing.md#execution)).
- **Sanitizers and coverage with the same settings whatever the compiler**: write one line in a profile, and cuno picks the flags and tools that fit each of MSVC, clang-cl, clang and GCC. What a compiler does not have (MSVC's UndefinedBehaviorSanitizer, for example) is reported as an error. Sanitizers apply to dependencies too ([Testing specification](../specs/testing.md#sanitizers)). The JUnit report for CI is also written in the same form for every framework's tests ([Testing specification](../specs/testing.md#junit-report)).
- **The same runs for GoogleTest, Catch2 and doctest**: tests written with these are also fetched, built and run by cuno, with one process per test, the time limit and the same output ([Testing specification](../specs/testing.md#requirements-for-b)).
- **Benchmarks are written the same way**: write them in `benches/` with the bundled header and measure them with `cuno bench` ([Testing specification](../specs/testing.md#benchmarks)).

The table below sums up the differences from GoogleTest and Catch2. The GoogleTest and Catch2 columns describe running the test executable without ctest.

| | GoogleTest | Catch2 | cuno's tests |
|---|---|---|---|
| Languages | C++ | C++ | C and C++ |
| Setup | Fetch it and add it to the build | Fetch it and add it to the build | None (bundled) |
| Default way of running | Every test in one process | Every test in one process | One process per test |
| Hung tests | Not ended | Not ended | Ended by a time limit (60 seconds by default) |
| Checking that code stops | death tests (`EXPECT_DEATH`) | None | `cuno_expect_crash` |
| Checking exceptions | `EXPECT_THROW` | `REQUIRE_THROWS` | None (can be used together with GoogleTest and others) |

cuno's tests have no macro for checking exceptions. When you want to check exceptions, or already have tests written with GoogleTest, Catch2 or doctest, you can run them with `cuno test` ("Using GoogleTest, Catch2 and doctest" below).

## Try it first

A project made by `cuno new` includes a sample with tests from the start ([Testing specification](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).

```sh
cuno new hello
cd hello
cuno test
```

The tests written next to the function in `src/calc.cpp` run as they are. There is nothing to install and nothing to add to the configuration.

## Writing tests in the same file as the code

In C and in every C++ standard, tests are written with the lowercase macros of the bundled header `cuno/test.h`. A test can be written right next to the function it checks. However, the file with `main` (the entry file) is left out of the test build, so write tests in the other files ([Testing specification](../specs/testing.md#recommended-split-and-the-cuno-new-sample)).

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
- `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge` show the values of both sides when they fail. Strings are compared by content. `cuno_check(add(1, 2) == 3)` can be written too, but the values are not shown ([Testing specification](../specs/testing.md#comparing-and-displaying-values)).
- There are also `cuno_check_approx` for floating-point numbers, `cuno_info` for extra context and `cuno_skip` for skipping (the table in [Testing specification](../specs/testing.md#writing-tests-macro-api)).

## Writing tests in C

A C package writes only `c-std` in `Cuno.toml` ([Configuration files specification](../specs/manifest.md#package)). Tests are written the same way as in C++, with the macros in `cuno/test.h`. In a build where `CUNO_TEST` is not defined, `cuno_test` disappears on its own, so there is no need to wrap it in `#ifdef` either ([Testing specification](../specs/testing.md#writing-tests-macro-api)).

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

Suppose the package body has this function.

```cpp
// src/calc.cpp
int add(int a, int b) { return a + b; }
```

```cpp
// tests/calc_test.cpp
#include <cuno/test.h>

int add(int a, int b);

cuno_test("add is commutative") {
    cuno_check_eq(add(2, 3), add(3, 2));
}
```

- Files in `tests/` do not need `#ifdef CUNO_TEST` around them. Placing the file registers its tests.
- Subdirectories of `tests/` are where helper code shared between tests goes. They do not become test executables themselves.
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
- No crash dialog appears, on Windows either ([Testing specification](../specs/testing.md#tests-that-expect-a-crash)).

```text
test null input is refused ... ok (exit code 3)
```

How it stopped differs by OS: on Linux it reads `ok (killed by signal 6, SIGABRT)`.

## Running tests

To run only some of the tests, pass part of their name.

```sh
cuno test              # all tests
cuno test add          # only tests whose name contains add
cuno test --nocapture  # also show the output of passing tests
cuno test --release    # build with the release profile and run
cuno test --fail-fast  # start no new tests after the first failure
```

`--release`, `--profile`, `--compiler`, `--target-dir` and `-j` work just like they do for `cuno build` ([Commands specification](../specs/commands.md#cuno-test-filter)).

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

- Tests run in parallel and show up in the order they finish. `-j` sets how many run at once (the default is the number of CPU cores).
- Tests run with the project root as the working directory (same as `cuno run`).
- If even one test fails, the exit code is `1`. When the filter matches no tests, it is `0` ([Commands specification](../specs/commands.md#cuno-test-filter)).
- A test that ends without writing its result (a crash, or a call to `exit`) fails. Crashes get a name ([Testing specification](../specs/testing.md#output)).

  ```text
  the test ended without reporting a result (exit code 0xC0000005, access violation)
  ```

### Time limit

When a test runs longer than 60 seconds, cuno ends it and the processes it started, marks it failed and carries on with the remaining tests ([Testing specification](../specs/testing.md#execution)).

```text
the test did not finish within 60 seconds and was stopped
help: raise `timeout` in [test] of Cuno.toml, or pass --timeout <seconds>
```

If you have long tests, change the limit in `Cuno.toml`. `0` means no limit. To change it for one run, write `cuno test --timeout 300`.

```toml
[test]
timeout = 300
```

### Running tests together

With many tests, one process per test costs the time it takes to start each process (about 14 ms per test on Windows). If you know the tests share no state, you can run several tests in one process ([Testing specification](../specs/testing.md#execution-model-running-tests-together)).

```toml
[test]
isolation = "batch"
```

- If a group's process fails, cuno runs that group's tests again, one process per test. Which test failed, and its output, are reported the same way as with one process per test.
- A global variable changed by one test stays changed for the next, so a test that would fail alone can pass. That is why the default is `"process"`.
- A profile that measures coverage runs one process per test even with `"batch"`. Grouped, the lines of a test that was run again would be counted twice ([Testing specification](../specs/testing.md#coverage)).

## Running with sanitizers

Out-of-bounds accesses and undefined behavior can be found while tests run. Write a sanitizer profile in `Cuno.toml` and select it with `--profile` ([Testing specification](../specs/testing.md#sanitizers)).

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address"]
```

```sh
cuno test --profile asan
```

- A build with sanitizers goes into that profile's output directory. It does not mix with the usual build, and switching does not rebuild everything.
- Dependencies get the same sanitizers. Besides path dependencies and workspace members, libraries from recipes built with CMake are built with the same sanitizers too ([Build specification](../specs/build.md#sanitizers), [Dependencies specification](../specs/dependencies.md#building)).
- `"address"` (AddressSanitizer) works with every compiler except MinGW GCC on Windows. `"undefined"` (UndefinedBehaviorSanitizer) works with every compiler except MSVC and MinGW GCC. On Windows, though, clang and clang-cl cannot use `"undefined"` alone with the default `runtime = "dynamic"` when there is C++ code: list it with `"address"`, or set `runtime = "static"`. `"thread"` (ThreadSanitizer) works with clang and GCC on Linux and Apple Clang on macOS, and cannot be listed with `"address"`. A combination that is not supported is an error ([Build specification](../specs/build.md#sanitizers)).
- On Windows, cuno puts the sanitizer DLLs on `PATH`, so there is nothing to set up. If a DLL cannot be found, cuno says so with a `warning:`.
- Put a sanitizer report (such as `heap-buffer-overflow`) in the text given to `cuno_expect_crash`, and the test checks that the sanitizer stops the code. ThreadSanitizer does not stop when it finds a race; it fails the test when the test ends.

## Measuring coverage

You can count which lines of the package's code the tests ran, and how many times. Write a coverage profile and select it with `--profile` ([Testing specification](../specs/testing.md#coverage)).

```toml
[profile.cov]
inherits = "dev"
coverage = true
```

```sh
cuno test --profile cov
```

After the test results, cuno shows the share of lines covered and writes an LCOV file.

```text
coverage: 82.4% of lines (412/500)
  src/calc.c: 90.0% (45/50)
  src/parse.c: 81.5% (367/450)
wrote target/cov/coverage/lcov.info
```

- Only the sources in `src/` of the tested package are counted. Files in `tests/` and dependencies are not.
- cuno picks how to instrument the code and which tool collects the counts for each compiler: `llvm-cov` for the clang family, `gcov` for GCC, and `Microsoft.CodeCoverage.Console`, which comes with Visual Studio, for MSVC. If the tool is missing, cuno reports an error before the build.
- `lcov.info` is the format CI services and editor extensions read. For HTML, generate it with a tool such as `genhtml`.
- With the clang family and GCC, lines run by a test that crashed or was stopped by the time limit are not counted.

## Using it in CI

`--junit` also writes the results as JUnit-format XML, so CI can show the test results in its own interface. cuno writes the results of every framework's tests in the same form ([Testing specification](../specs/testing.md#junit-report)).

```sh
cuno test --junit target/junit.xml
```

- The file from the previous run is removed before the build. If the build fails, no report of an earlier success is left behind.
- The exit code is the same with or without `--junit`.

## Measuring benchmarks

Measure the speed of functions with benchmarks written in `benches/`. As with tests, they are written with the lowercase macros of a bundled header ([Testing specification](../specs/testing.md#benchmarks)).

```c
// benches/sum.c
#include <cuno/bench.h>
#include <stdlib.h>

static long sum(const int *values, int n) {
    long total = 0;
    for (int i = 0; i < n; i++) {
        total += values[i];
    }
    return total;
}

cuno_bench("sum 1000") {
    int *values = calloc(1000, sizeof *values);   /* not measured */
    cuno_bench_loop {
        cuno_bench_keep(sum(values, 1000));       /* measured */
    }
    free(values);
}
```

```sh
cuno bench
```

```text
running 1 benchmark
bench sum 1000 ... 312 ns/iter (+/- 4)

bench result: ok. 1 measured; 0 failed; finished in 0.91s
```

- Only the inside of `cuno_bench_loop` is measured. The setup and cleanup outside it are not.
- A value passed to `cuno_bench_keep` is not optimized away together with its computation.
- The default profile is `release`. Write `--profile dev` only when you want to measure unoptimized code ([Commands specification](../specs/commands.md#cuno-bench-filter)).
- Benchmarks run one at a time, each in its own process. They do not run in parallel, so they do not disturb each other's timings.

## Using GoogleTest, Catch2 and doctest

When you already have tests written with these, or want to check exceptions, put the framework's name (`"googletest"`, `"catch2"`, `"doctest"`) in `[test] framework` of `Cuno.toml` ([Configuration files specification](../specs/manifest.md#test)).

```toml
[test]
framework = "googletest"
```

The files in `tests/` hold tests written the framework's way, such as `TEST(Calc, Adds)`.

cuno adds the following to the framework ([Testing specification](../specs/testing.md#requirements-for-b)).

- **Fetching and building**: cuno fetches and builds the framework and links it into each file in `tests/`. No `CMakeLists.txt` and no test registration are needed.
- **One process per test**: each test runs in its own process. Only the test that crashed fails, and the time limit applies.
- **The same output**: results are shown in the same form as cuno's tests and written to `--junit` in the same form.
- **A test that does not run is never a pass**: GoogleTest's disabled tests (`DISABLED_`) are shown as skipped. A file in `tests/` with no tests is an error.

cuno's tests can be written in the same files alongside them. Tests written in the same file as the code are written as cuno's tests, whatever the `framework`.

## What cuno does not have

- No subcases (doctest's `SUBCASE`) and no dedicated fixture mechanism. Write shared steps as plain functions ([Testing specification](../specs/testing.md#common-rules)).
- No macro for checking exceptions. Use GoogleTest, Catch2 or doctest alongside.
- No mocking. Use an external library if you need it ([Testing specification](../specs/testing.md#out-of-scope)).

## Planned

- Testing in OS, embedded and other environments without a standard library: Planned (M17, [roadmap](../roadmap.md#m17-os-and-embedded-development)).

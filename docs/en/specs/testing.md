# Testing

This page defines how tests are written in cuno, and how `cuno test` finds and runs them and shows their results. It also defines the API of the test headers cuno bundles and the contract between cuno and test executables.

## Policy: A + B

| | Description | Intended for |
|---|---|---|
| **A. cuno's own tests** | A lightweight mechanism provided by cuno | Default for new projects |
| **B. Existing frameworks** | Use GTest / Catch2 / doctest etc. as they are; cuno unifies discovery, execution, and output (not implemented) | Users with existing assets |

- Selected with `[test] framework` in `Cuno.toml` ([Configuration files specification](manifest.md)).
- Today only A is available. Choosing a framework of B is an error.

## Background (research)

- There are few complaints about how test frameworks are written. The main complaint is compile time (including GoogleTest / Catch2 alone is said to cost several hundred ms or more per file, while doctest costs a few tens of ms or less; the figures are mainly those published by doctest).
- More than one third of C++ developers do not write unit tests, and 17% write them without using a framework (JetBrains, "The State of C++ 2025").
- From the above, we think the pain point is not how tests are written but the "heaviness of adoption" (introducing a framework, integrating it into the build, registering tests).

## Requirements for A

- **Zero setup**: cuno's test header is usable right after `cuno new`.
- **Both places to write tests are allowed**. Users can choose whichever they prefer.
  - **In-source tests**: Tests can be written inside implementation files, like Rust's `#[cfg(test)]`. They are active only in test builds and are removed from normal / release builds.
  - **The `tests/` directory**: Tests can be written in files separate from the implementation.
- **Lightweight**: Keep the compile-time increase from the include on par with doctest (a few tens of ms or less per file).
- **Modern style**: Instead of the traditional style of lining up uppercase macros, use no macros in C++20 and a lowercase style in C (see below).
- `cuno test` handles discovery, building, execution, and result output.
- **The test headers are bundled with and distributed as part of cuno itself**.

### Recommended split and the `cuno new` sample

While both styles are allowed, we recommend choosing where to write tests based on the kind of test, and show this in the sample.

| Kind of test | Where to write it | Reason |
|---|---|---|
| Unit tests (checking internal functions in detail) | Same file as the implementation | Fixed together with the implementation, so tests are less likely to go stale. Functions not visible from outside (such as C `static` functions) can also be tested |
| Integration tests (checking the public usage from outside) | `tests/` | Verifies from the same standpoint as users. Less likely to break when internals are reworked |

- The `cuno new` sample: put a small function with tests in `src/calc.cpp` (`src/calc.c` for C), and call that function from `src/main.cpp` (`src/main.c` for C).
  - The file that has `main` (the entry file) is not included in test builds, so tests are written outside the entry file ("Source collection and linking" in [Project layout specification](project-layout.md)).
  - The sample also conveys the habit of "write logic and tests in the package body, and keep `main` thin".
- Usage of `tests/` is shown in the sample of a library package (`tests/<name>.cpp`, or `tests/<name>.c` for C, created by `cuno new --lib`). Integration tests written in `tests/` work in an executable package too (they are linked with the package body).

## Writing tests: two entry points

The mechanism for running tests and displaying results is shared. Only the entry point for writing tests differs by language and standard.

| Entry point | Header | Target | Form |
|---|---|---|---|
| Modern API | `cuno/test.hpp` | C++20 and later | No macros. Namespace `cuno::test` |
| Macro API | `cuno/test.h` | C (C11 and later) and C++17 | Lowercase macros. Prefix `cuno_` |

### Design rationale

- cuno's primary target is C++ (default C++20). Its public face is a modern style without macros.
- In C++20, tests can be written without macros thanks to lambdas, `std::source_location` (obtaining the call site), and inline variables (boost-ext/ut is a prior example).
- In C, macros are indispensable for registering tests and obtaining line numbers. However, the C standard `assert` is also a lowercase macro, so lowercase macros are natural in C.
- Uppercase macro names are tedious to type (heavy use of the Shift key). We standardize on lowercase.
- Making short lowercase names (`check`, `test`, etc.) into macros would collide with users' identifiers, so macros always carry the `cuno_` prefix. The modern API avoids collisions with a namespace.

### Modern API (C++20 and later)

```cpp
int add(int a, int b) { return a + b; }

#ifdef CUNO_TEST
#include <cuno/test.hpp>
static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add works", [] {
        expect(eq(add(1, 2), 3));     // continues even on failure
        require(eq(add(0, 0), 0));    // aborts this test on failure
    });
};
#endif
```

- In-source tests are enclosed in `#ifdef CUNO_TEST` (the same shape as Rust's `#[cfg(test)] mod tests { ... }`). Files in `tests/` do not need to be enclosed.
- `suite` registers the tests written inside it at program startup.

| API | Purpose |
|---|---|
| `suite` | A group of tests. When placed as a static variable, the tests inside are registered automatically |
| `test(name, function)` | Defines one test. The name is a string |
| `expect(condition)` | Checks a condition. Continues even on failure |
| `require(condition)` | Checks a condition. Aborts the test on failure |
| `eq` / `ne` / `lt` / `le` / `gt` / `ge(a, b)` | Comparisons. Display the values of both sides on failure |
| `approx(a, b, tolerance)` | Floating-point comparison |
| `throws<ExceptionType>(function)` / `nothrow(function)` | Whether an exception is thrown (only in builds with exceptions enabled) |
| `info(...)` | Supplementary information displayed together with a failure |
| `skip(reason)` | Marks the test as skipped |

- A boolean can also be passed directly, as in `expect(add(1, 2) == 3)`, but in that case the values cannot be displayed on failure. To see the values, use `eq` etc.

### Macro API (C / C++17)

```c
#include <cuno/test.h>

int add(int a, int b) { return a + b; }

cuno_test("add works") {
    cuno_check_eq(add(1, 2), 3);     /* continues even on failure */
    cuno_require_eq(add(0, 0), 0);   /* aborts this test on failure */
}
```

- `cuno_test` etc. are automatically disabled in builds where `CUNO_TEST` is not defined. Test-only helper functions can be enclosed in `#ifdef CUNO_TEST`.

| Macro | Purpose |
|---|---|
| `cuno_test("name")` | Defines one test. The name is a string literal and may hold spaces and non-ASCII characters (not empty, no line breaks) |
| `cuno_check(expr)` / `cuno_require(expr)` | Whether the expression is true. check continues, require aborts |
| `cuno_check_false(expr)` / `cuno_require_false(expr)` | Whether the expression is false |
| `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge(a, b)` | Comparisons. Display the values of both sides on failure (`cuno_require_` versions also exist) |
| `cuno_check_approx(a, b, tolerance)` | Floating-point comparison |
| `cuno_info(...)` | Supplementary information displayed together with a failure |
| `cuno_skip(reason)` | Marks the test as skipped |

### Common rules

- **Enabling define**: In test builds, cuno defines `CUNO_TEST`. When compiling a C file with MSVC, it also defines a value unique to that file as `CUNO_TEST_UNIT` (see MSVC's C under "Registration" below).
- **Warnings in normal builds**: No warnings caused by tests (unused functions, etc.) are emitted.
  - What is promised is no warning under the following flags: those of cuno's `warnings = "pedantic"` ([Build specification](build.md#settings-and-flags)) and warnings users often turn on. The header is checked under these flags with warnings made errors (`/WX` for MSVC and clang-cl, `-Werror` for Clang and GCC), with and without `CUNO_TEST`, in C and in C++.

    | Compiler | C | C++ |
    |---|---|---|
    | MSVC | `/W4` `/permissive-` | `/W4` `/permissive-` |
    | clang-cl | `/W4` `-Wpedantic` | `/W4` `-Wpedantic` |
    | Clang, Apple Clang | `-Wall` `-Wextra` `-Wpedantic` `-Wdouble-promotion` `-Wbad-function-cast` | `-Wall` `-Wextra` `-Wpedantic` `-Wdouble-promotion` `-Wold-style-cast` `-Wzero-as-null-pointer-constant` |
    | GCC | `-Wall` `-Wextra` `-Wpedantic` `-Wdouble-promotion` `-Wbad-function-cast` | `-Wall` `-Wextra` `-Wpedantic` `-Wdouble-promotion` `-Wold-style-cast` `-Wzero-as-null-pointer-constant` `-Wuseless-cast` |

  - A warning under any other flag is outside the promise and is not treated as a defect. To widen it, add the flag to this table, and the header's tests check it too.
    - Reason: without a bound, each warning found is chased one at a time, and nothing says when the work is done.
- **Normal builds and the runtime**: Normal builds do not link the bundled runtime.
  - In normal builds, the C++20-and-later entry point carries its own do-nothing versions of the runtime's functions (because GCC, when not optimizing, also compiles the tests inside a suite that is never called, and they refer to the runtime).
  - So linking objects compiled without `CUNO_TEST` and the runtime into one program makes the definitions of the same names collide under GCC, which is a link error. cuno's builds never produce this combination (a test build compiles every source with `CUNO_TEST`).
- **Builds with exceptions disabled**: Game development often builds with exceptions disabled. Aborting a test via `require` / `cuno_require_*` must work even with exceptions disabled.
  - How: each test runs in its own process (see "Execution model" below), so when `require` fails, the test writes its result and ends that process. Neither exceptions nor `longjmp` are used.
- **Registration**: Tests are registered by static initialization at program startup. cuno does not read sources to find tests.
  - The modern API registers through a static `suite` variable, the macro API through a function called at program startup. For MSVC's C, that function is placed in the area that lists those functions, `.CRT$XCU`; for Clang and GCC, it is given the `constructor` attribute.
  - Reason: reading sources can miss tests that go through macros or `#if`. A missed test would never run, and the run would still be reported as a success.
  - Registered tests are kept in order of file, then line (those at the same place in the order they were registered). The order a file's initializers run in differs between compilers (GCC runs the last first), so the order is made the same on every compiler.
- **Bundled runtime**: The registry and `main` live in a C source bundled with the headers (`cuno/test_main.c`), which is linked into every executable of a test build. Both entry points register through this C interface.
- **Mixed languages**: Each file uses the entry point for its own language. A `.c` file in a C++ package uses `cuno/test.h`; a `.cpp` file in a C package uses the entry point that fits its standard (`cuno/test.hpp` for C++20 and later). Tests written either way register with the same runtime and run in the same test executable.
- **Test identity**: Determined by the pair of "name" and "source location (file + line)". cuno makes this decision, using the location of each registration that the test executable reports in its list.
  - Multiple registrations from the same location (when a header is included by multiple translation units) are merged into one.
  - Except that registering the same name from the same location more than once within one translation unit, such as a `test` inside a loop or a function containing `test` called twice, inside a suite or outside one, is an error as a duplicate.
    - A header's tests are registered once from each translation unit, which tells the two cases apart. The modern API tells the test executable which translation unit called `test`.
    - Reason: merged, every registration after the first would never run, and the tests would be reported as passing. Giving each registration its own name runs each.
  - Whether two locations are in the same file is decided by the file system, not by how the path is spelled (same as [Project layout specification](project-layout.md)). The same header included under different spellings, such as `"util.h"` and `"../src/util.h"`, is the same location.
  - If a test with the same name exists at a different location, it is an error as a duplicate.
- **Tests in headers**: The modern API registers them only once via the identity rule above. The macro API does not support tests in headers; when multiple registrations from the same location are detected, it reports an error with guidance.
  - With MSVC in C, a macro-API registration has a single program-wide name (symbol). That name is made from the file's own `CUNO_TEST_UNIT` and the internal number below. Without `CUNO_TEST_UNIT` (a test build made outside cuno), the header makes it a compile error (`#error`).
    - Reason: this keeps the linker from discarding the registration functions. If they were discarded, an optimized build (`lto = true`) would run no tests at all and still be reported as a success. The name cannot be made from the test's name (a string), and made from the internal number alone it would clash, as a link error, with a test in another file (the number counts from 0 in every file). Allowing the duplicate (`selectany`) where there is no per-file value makes one of the tests vanish silently.
  - The internal names of a macro-API test are made from a number unique within the translation unit (`__COUNTER__`). Several tests made by one macro on one line (a test per type, for example) can be written, and so can a test on the same line as one in an included file.
    - Clang warns about `__COUNTER__` under `-Wpedantic` (`warnings = "pedantic"`), so `cuno_test` turns that warning off around itself alone. A `cuno_test` passed as an argument to a user's own macro (wrapped in `#define ONLY_ON_DESKTOP(decl) decl`, for example) is expanded before that, so under Clang's `warnings = "pedantic"` it warns (an error under `warnings-as-errors`).
    - Reason: made from the line, tests made by one macro on one line, and a test on the same line as one in an included file, would be a compile error on every compiler. The warning appears only when wrapped, under Clang's pedantic, and is visible.
- **Not provided**: Subcases (doctest's SUBCASE) and a dedicated fixture mechanism. Shared logic is written as ordinary functions.

## Execution

- `cuno test [name filter]`.
- **Unit of test executables**: In-source tests are combined into one executable per package. One executable per file **directly under** `tests/` (same as cargo).
  - Subdirectories of `tests/` are treated as places for helper code shared among tests (they do not become test executables themselves, and are linked into each test executable directly under `tests/`).
  - The executables in `tests/` link the package body too, so the in-source tests are registered there as well ("Linking rules" in [Project layout specification](project-layout.md)). In an executable in `tests/`, cuno runs only the tests whose registration place is inside `tests/`; in-source tests are run only in the in-source test executable.
- The working directory during test execution is the **project root** (same as `cuno run`).
- Tests run in parallel. The degree of parallelism is set with the common option `-j` (default is the number of CPU cores).
- Both standard output and standard error during tests are captured, and shown only for failed tests. `--nocapture` always shows them.
- Tests have no timeout (same as cargo). Users interrupt tests that hang.
- If even one test fails, the exit code is non-zero.

### Execution model: one process per test

- cuno launches the test executable **as a separate process for each test**. Parallel execution is per process, and output is captured per process.
- Reasons:
  - A process has only one standard output, so the output of tests running in parallel within the same process cannot be separated. Separating processes makes it possible to have both "parallel execution" and "show output only for failed tests".
  - Even if one test crashes (invalid memory access, etc.), the other tests continue and only that test is reported as failed. This is especially important in C/C++.
- Cost: slower by the cost of process startup (a few ms to a few tens of ms each on Windows). A "run everything in one process" mode is not implemented. We think it can be added later if this becomes a problem at the scale of thousands of tests.

### Contract between cuno and test executables

| Argument | Behavior |
|---|---|
| `--list` | Reports the registered tests, each registration with its name, file, line, entry point (modern API / macro API) and the translation unit that registered it |
| `--exact <name>` | Runs only the specified test |

- Results are returned via the exit code (`0` = success, anything else = failure).
- The list of tests and each test's result (passed, failed or skipped and why, the location and values of a failed check, and `info` notes) are written, in a format interpreted only by cuno, to the file that cuno names in the environment variable `CUNO_TEST_RESULT`. Standard output and standard error belong to the user: cuno captures and displays them but does not interpret their contents.
  - Reason: so that no string in the user's output can be mistaken for a result. If the list were written to standard output, a single library that prints something at program startup would be enough to corrupt test names and keep those tests from running.
- A test that ends without writing the result file (a crash, a call to `exit`, etc.) fails, even if its exit code is 0.
  - A crash is given the same name as in `cuno run` (an exit code on Windows, a signal on Linux; [Commands specification](commands.md#cuno-run)).
- A test that calls `skip` after a failed check fails (failure takes precedence over skip).
- Test names and the `CUNO_TEST_RESULT` path are passed independently of the code page, on Windows too (Japanese names and paths can be used as they are).

### Output

Follows cargo.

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

- Everything goes to standard error (like `Compiling` and the other status lines). Standard output is kept free for output meant to be read by programs (not implemented).
- For each test executable, the output is, in order: the `Running` line, `running <n> tests`, each test's line, the failure details, and the `test result:` line.
  - With one test the line is singular, `running 1 test`; any other count, 0 included, says `tests` (`running 0 tests`). It agrees in number, as cuno's other output does (`(and 1 more line)`, [Commands specification](commands.md#format)).
- When cuno colors its output (`--color` and its precedence in [Commands specification](commands.md#available-for-all-commands)), the verdict word of each test's line is colored: `ok` green, `FAILED` red, `skipped` yellow (the reason uncolored). The verdict word of the `test result:` line gets the same color. A test's name and what the test executable printed are not colored.
  - Reason: so a failure can be found by eye among many tests. The colors are the same bold colors as cuno's other output (`error` red, `warning` yellow, `Compiling` and the like green).
- Each test's line is printed in the order the tests finish (tests run in parallel, so this is not necessarily name order). A skipped test with a reason is shown as `test slow path ... skipped (reason)`.
- The failure details go under `failures:`, per test: `---- name ----`, then the failed checks (`file:line: message`, with the file as a path relative to the project root), then the `info` notes, then the captured standard output and standard error.
- A test that ended without writing the result file shows its exit code as follows.

  ```text
  the test ended without reporting a result (exit code 3)
  ```

  - On Windows, exit codes that mean a crash (such as `0xC0000005`, the ones that come out negative) are shown in hexadecimal. Those in the table in [Commands specification](commands.md#cuno-run) are followed by their name. Any other is shown as the code alone.

    ```text
    the test ended without reporting a result (exit code 0xC0000005, access violation)
    ```

  - On Linux, a test ended by a signal is shown as follows (the signals given a name are the same as in commands.md).

    ```text
    the test ended without reporting a result (killed by signal 11, SIGSEGV)
    ```

  - The exit code of a `--list` that ended with one other than 0 is shown in the same form.
- With `--nocapture`, each test's output is printed all together right after that test's line. Even when tests run in parallel, the output of two tests is never mixed.
- A test executable whose list cannot be taken (it cannot be started, `--list` exits with a non-zero code, a test with the same name exists at a different location, one translation unit registers the same name from the same location more than once, a macro-API test is in a header, or a file under `tests/` registers no test with cuno) is reported with `error:`, and none of that test executable's tests are run.
  - For a file under `tests/` with no test, the following error is printed. The count is of the file's own tests, taken before the name filter (a filter that leaves none is not an error, and tests registered by helper files in subdirectories of `tests/` do not count).

    ```text
    error: `tests/calc_test.cpp` registers no test with cuno
    help: write its tests with cuno/test.h or cuno/test.hpp; tests for another framework are not run by cuno test yet
    ```

    - Reason: tests written for another framework (GoogleTest's `TEST` and the like) do not register with cuno, and would otherwise make `running 0 tests` a success, reporting a pass while not one test ran. A file under `tests/` is the place for tests, so none is treated as a mistake. The test executable of the sources (sources without tests included) may have none.

## Not implemented

None of the following is implemented. We think of each taking the shape below.

- **Benchmarks**: Bundle a header for `cuno bench` (like tests, with two entry points: the modern API and the macro API).
- **Sanitizers**: Specified as in `cuno test --sanitize address`. The available kinds depend on the compiler (MSVC supports only AddressSanitizer; Clang also supports UndefinedBehaviorSanitizer etc.). Unsupported combinations produce a clear error.
- **Coverage**: `cuno test --coverage` produces an HTML report (uses llvm-cov with Clang).

## Out of scope

- No mocking features (use an external library if needed).

## Requirements for B

B is not implemented.

- cuno handles setup (fetching and building the framework) and execution.

## Open questions

- Benchmark API
- How to achieve coverage with MSVC

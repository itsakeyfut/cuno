# Testing

This page defines how tests are written in cuno, and how `cuno test` finds and runs them and shows their results. It also defines the API of the test headers cuno bundles and the contract between cuno and test executables.

## Policy: A + B

`cuno test` runs tests written with GoogleTest, Catch2 and doctest as well as cuno's tests. cuno's tests are one option, not the only one.

| | Description | Intended for |
|---|---|---|
| **A. cuno's tests** | Lightweight tests bundled with cuno. One way of writing them for both C and C++ | Default for new projects. C code, builds without exceptions or RTTI, strict warning settings, builds meant to stay light |
| **B. External frameworks** | Use GoogleTest, Catch2 and doctest as they are; cuno takes care of fetching, building, running and output | Users who have tests written with them. C++ users who need more than A offers, such as checking exceptions |

- Selected with `[test] framework` in `Cuno.toml`. The default is A ([Configuration files specification](manifest.md#test)). The tests that `cuno new` and `cuno init` write are also A.
- The execution machinery is shared by every framework: one process per test, how output is captured, filtering by name, crash names, and sanitizers.
  - Reason: many of the complaints of GoogleTest and Catch2 users (one crash stops the whole run, setup requires knowledge of the build system, no per-test time limit) are problems with execution, not with how tests are written, and cuno can solve them for any framework. What only A has is one way of writing tests for both C and C++ (C `static` functions can also be checked in place) and needing neither fetching nor building.
- A can be used whichever framework is chosen. In-source tests (`#ifdef CUNO_TEST`) are written with A, and in `tests/`, B's tests and A's tests can be written even in the same file. `framework` adds one B framework to A.
  - Reason: one B framework is enough (what GoogleTest and Catch2 can do largely overlaps). A has things B lacks, such as checking C code and `static` functions in place, checks that stop the test without using exceptions, and tests that expect a crash, and users who chose B keep them.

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
- **One way of writing**: In C and in every C++ standard, tests are written with the lowercase macro API (`cuno/test.h`). The traditional style of lining up uppercase macros is not used.
  - The C++20 modern API that existed before (written with lambdas) has been retired. Nothing corresponding to `throws` / `nothrow`, which check exceptions, is added to the macro API.
  - Reason: compared side by side, in C++ the modern API's lambda style is harder to read than Catch2's `TEST_CASE`, and the macro style is not shorter either. C++ users who need more use B. A is narrowed to a style that works without exceptions and in C.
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

## Writing tests: macro API

Tests, in C and in every C++ standard, are written with the lowercase macros of the bundled header `cuno/test.h`.

- In C, macros are indispensable for registering tests and obtaining line numbers. The C standard `assert` is also a lowercase macro, so lowercase macros are natural in C.
- Uppercase macro names are tedious to type (heavy use of the Shift key). We standardize on lowercase.
- Making short lowercase names (`check`, `test`, etc.) into macros would collide with users' identifiers, so macros always carry the `cuno_` prefix.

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
| `cuno_expect_crash("text")` | Expects the process to terminate abnormally from this point on (see "Tests that expect a crash" below) |
| `cuno_check(expr)` / `cuno_require(expr)` | Whether the expression is true. check continues, require aborts |
| `cuno_check_false(expr)` / `cuno_require_false(expr)` | Whether the expression is false |
| `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge(a, b)` | Comparisons. Display the values of both sides on failure (counterparts starting with `cuno_require_` also exist). Strings are compared by content, and C++ types with that type's operators (see "Comparing and displaying values" below) |
| `cuno_check_approx(a, b, tolerance)` | Floating-point comparison |
| `cuno_info(...)` | Supplementary information displayed together with a failure |
| `cuno_skip(reason)` | Marks the test as skipped |

### Comparing and displaying values

Comparisons such as `cuno_check_eq` choose how to compare from the kinds of the two sides.

| Both sides | How they are compared | Displayed on failure |
|---|---|---|
| Numbers (integers, floating-point numbers, `bool`, enumerations) | By value. Integers of different signedness are also compared by their values (`-1` is less than `0u`) | The value. An enumeration (including `enum class`) shows its underlying integer value |
| Both strings | By content (`lt` and the like use lexicographic byte order) | The content in quotes, with line breaks and the like escaped. Anything beyond 256 bytes is omitted, and the total byte count is added |
| Pointers (including when only one side is a string) | By address | The address. A null pointer is shown as `NULL` |
| Any other C++ type | With that type's operators (`==`, `<`, etc.) | What `operator<<` writes. `{?}` when it cannot be written |

- **Strings**: in C, `char *`, `const char *` and arrays of `char`. In C++, in addition, string types that have `data()`, `size()` and `length()` (`std::string`, `std::string_view`, etc.; not `std::vector<char>`, which has no `length()`).
  - Only when both sides are strings are they compared by content. When one side is a pointer, as in `cuno_check_eq(p, NULL)`, they are compared by address (so a null check can be written as it is). To compare the addresses of `char *`, cast them to `(const void *)` before passing them.
  - Two nulls are equal. When only one side is null, they are unequal, without reading the content.
  - C strings (pointers and arrays) must be terminated by `\0`.
  - `signed char *` and `unsigned char *` are compared by address, as sequences of bytes rather than strings.
  - In C++, strings of character types other than `char` (pointers and arrays of `wchar_t`, `char8_t`, `char16_t` and `char32_t`, and string types with `data()`, `size()` and `length()` such as `std::wstring` and `std::u16string`; `L"…"`, `u8"…"` and the like) are compared by content too. Both sides must have the same character type (comparing different character types is a compile error; C++ does not compare them with `==` either).
    - Order is decided by each character's value. Where `wchar_t` is signed (Linux), it is compared as signed, as C++ does.
    - In C++, an array is read up to its first zero within its length, and never past its end.
    - When `wchar_t` is another name for `unsigned short` under MSVC's `/Zc:wchar_t-`, `wchar_t` strings are compared by address as well (so that `unsigned short` pointers are not read as strings).
    - On failure, a `char8_t` string is shown as a `char` string is. Others are shown with printable ASCII characters as they are, newlines and the like as `\n`, and every other character one unit at a time as `\uXXXX` (16 bits or fewer) or `\UXXXXXXXX`. What goes beyond 256 units is left out, and the total number of units is added.
  - In C, strings of character types other than `char` are compared by address. C's `wchar_t`, `char16_t` and `char32_t` are other names for integer types (on Linux, `wchar_t` is `int`), so they cannot be told from pointers to integers, and reading their content could read past the end of an array. To compare them, compare element by element or convert them to `char` strings.
  - Reason: if `cuno_check_eq(name, "abc")` compared addresses, it would fail even when the contents are the same, and with a compiler that merges identical literals into one it would pass without looking at the content (reporting success and being wrong). Macros that spell out the way of comparing (GoogleTest's `EXPECT_STREQ`) make users remember which one to use.
- **Any other C++ type**: comparing a type that has no operator is a compile error that says the values cannot be compared.
  - The operators (`operator==`, `operator<<` and the like) are declared in the same namespace as the type. The header looks for them in the type's namespace (argument-dependent lookup). Ones placed anywhere else are found by MSVC but not by clang or GCC.
  - `operator<<` is used for display only when `<ostream>` (or a header that includes it, such as `<iostream>` or `<sstream>`) is included before `cuno/test.h`. Otherwise `{?}` is shown. Whether the check passes does not depend on the display; it is decided by the type's operators. What is written is cut when it is long, with `...` added.
  - Reason: if `cuno/test.h` included `<ostream>`, it would cost 160 to 470 ms per C++ test file (measured in #932 with cl, clang and GCC). cuno's header keeps its cost per file at or below doctest's ("Lightweight" under "Requirements for A" above).

### Tests that expect a crash

```c
cuno_test("null is refused") {
    cuno_expect_crash("parse: null input");
    parse(NULL);   /* prints "parse: null input" and calls abort */
}
```

- Once a test executes `cuno_expect_crash("text")`, the test passes when the process terminates abnormally after that point and standard error contains "text". If the text is empty, terminating abnormally is enough to pass.
- A test that stops before `cuno_expect_crash` fails as an ordinary test crash. This keeps setup code that stopped for some other reason from being mistaken for the expected stop.
- When a test executes it more than once, the text of the last one executed before the stop is checked.
  - Reason: with two strings side by side, a name and a text, it is hard to tell from the call which is which. As a declaration, it can be written right before the place that should stop, and the stop it expects is limited to what comes after it.
- Terminating abnormally means ending with a non-zero exit code or a signal after the test has started and before it has finished writing its result. This includes a crash (a memory violation, etc.), `abort`, a sanitizer report and `exit` with a non-zero code.
  - One that ended before the test started (no result file was made: cuno's runtime refused to run it, because no test has the given name, the result file cannot be opened, and so on) does not count as terminating abnormally.
- It fails when:
  - after `cuno_expect_crash`, it runs to the end, or ends with exit code 0 (`exit(0)`, etc.).
  - a check fails before it ends (including an abort through `cuno_require*`). What was expected is an abnormal termination, not a failed check.
  - it terminates abnormally, but standard error does not contain the text.
- One that ends with `cuno_skip` is skipped, as with any other test.
- The line of a passed test shows how the process stopped (written the same way as exit codes and signals in "Output" below).

  ```text
  test null is refused ... ok (exit code 3)
  ```

- A test that checks that an `assert` stops the code fails in a build that defines `NDEBUG` (`--release`, or any profile with `debug-assertions = false`): the `assert` is gone and the test runs to its end.
- The `assert` of MSVC's C runtime (MSVC, clang-cl, Clang) replaces each non-ASCII character of its message with `?`. When the text is taken from an `assert`'s message, choose an ASCII part of it.
- The text is searched for as part of the captured bytes of standard error, including what was written before the declaration (the runtime does not know where in standard error the declaration came). The stop is limited to what comes after the declaration, so a stop before it is never taken for the expected one. A line break is compared with a CRLF in standard error (what Windows' C runtimes write) read as LF, so a text holding `\n` works the same on every OS. This is the only place cuno interprets the user's output, and it searches only for the text the test itself declared (see "Contract between cuno and test executables" below).
- On Windows, a test executable writes the C runtime's messages (`assert`, `abort`) to standard error and shows no dialog, even on a crash. `abort` ends with exit code 3 under every one of MSVC, clang-cl, Clang and GCC (MinGW), and is not handed to Windows Error Reporting.
  - Reason: a dialog stops the test until somebody clicks a button. A message in standard error, which cuno captures, can be checked as the text.
- Reason: this is possible because each test runs in its own process. Checking the text tells apart a stop for a reason other than the expected one (another `assert`, for example). Specifying the kind of stop (memory violation, `abort`, etc.) would require deciding how Windows exception codes map to POSIX signals, and will be added when needed.
- Available only in A's tests. One written in `tests/` alongside B's framework runs in the executable that runs that file's A tests (`tests-<name>-cuno`; "Requirements for B").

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
- **Calls outside a test**: `cuno_check*`, `cuno_require*`, `cuno_info`, `cuno_skip` and `cuno_expect_crash` work only inside a test defined with `cuno_test`. Executed outside one (in a test of B's framework, during static initialization, or in the user's `main`), they print the following line to standard error and end the process with exit code 2. This holds even for a check that passes.

  ```text
  error: a cuno check at tests/parse.cpp:12 ran outside a cuno test; cuno's checks work only in a test that cuno_test defines
  ```

  - Reason: outside a test there is nowhere to write the result. Writing it anyway is, depending on the C runtime, either silently ignored (a failed check goes unreported, and the run is wrongly reported as a success) or stops the process with no message (MSVC's debug build). Even a passing check stops the process, so that a misuse is not hidden until a check fails.
- **Builds with exceptions disabled**: Game development often builds with exceptions disabled. Aborting a test via `cuno_require*` must work even with exceptions disabled.
  - How: each test runs in its own process (see "Execution model" below), so when `cuno_require*` fails, the test writes its result and ends that process. Neither exceptions nor `longjmp` are used.
- **Registration**: Tests are registered by static initialization at program startup. cuno does not read sources to find tests.
  - `cuno_test` creates a function called at program startup. For MSVC's C, that function is placed in the area that lists those functions, `.CRT$XCU`; for Clang and GCC, it is given the `constructor` attribute.
  - Reason: reading sources can miss tests that go through macros or `#if`. A missed test would never run, and the run would still be reported as a success.
  - Registered tests are kept in order of file, then line (those at the same place in the order they were registered). The order a file's initializers run in differs between compilers (GCC runs the last first), so the order is made the same on every compiler.
- **Bundled runtime**: The registry and `main` live in a C source bundled with the headers (`cuno/test_main.c`), which is linked into every executable of a test build.
  - The runtime leaves none of its own allocations behind while a test runs. The registry links static storage that `cuno_test` places for each registration, and allocates nothing before `main`. The UTF-8 copies of the arguments that the Windows `main` makes are freed once the test is found, before it runs.
  - Reason: so that the debug C runtime's leak detection (`_CrtDumpMemoryLeaks`, `_CRTDBG_LEAK_CHECK_DF`) does not report cuno's allocations as the user's leaks (#901 showed seven blocks reported for a test that allocates nothing).
- **Mixed languages**: Even in a package that mixes C and C++ files, every file is written with `cuno/test.h`. Tests written either way register with the same runtime and run in the same test executable.
- **Test identity**: Determined by the pair of "name" and "source location (file + line)". cuno makes this decision, using the location of each registration that the test executable reports in its list.
  - Whether two locations are in the same file is decided by the file system, not by how the path is spelled (same as [Project layout specification](project-layout.md)). The same header included under different spellings, such as `"util.h"` and `"../src/util.h"`, is the same location.
  - If a test with the same name exists at a different location, it is an error as a duplicate.
- **Tests in headers**: Not supported. When multiple registrations from the same location (a header included by multiple translation units) are detected, cuno reports an error with guidance.
  - Reason: merged into one, there would be no telling which translation unit's test ran, and every registration after the first would never run yet be reported as a success.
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
- **Time limit**: when a test runs longer than `[test] timeout` seconds ([Configuration files specification](manifest.md#test); the default is 60 seconds, `--timeout <seconds>` overrides it, and `0` means no limit), cuno ends the test's process and the processes it started, fails that test, and goes on with the remaining tests.
  - The failure details say so as follows.

    ```text
    the test did not finish within 60 seconds and was stopped
    help: raise `timeout` in [test] of Cuno.toml, or pass --timeout <seconds>
    ```

  - In the JUnit report it is an `error`, like a test that ended without writing its result, and its `type` is `timed out after 60s`.
  - How the processes are ended: on Windows, the test's process is put in a job object and the whole job is ended. On Linux and macOS, the test's process is started in a new process group and the whole group is ended (`SIGKILL`).
  - Even for a test that finished in time, once the test's process has ended, the processes it started and left running are ended the same way, and the output up to then is shown. This is so that a process that belongs to no test does not keep the output open and keep cuno waiting.
  - On Linux and macOS, the terminal's Ctrl+C does not reach the tests' process groups. When cuno receives Ctrl+C, `SIGTERM` or `SIGHUP`, it ends the process groups of the tests that are running, then exits with 128 plus the signal's number (130 for Ctrl+C). On Windows, Ctrl+C reaches the tests too, and when cuno exits, the whole job is ended.
  - Reason: in C/C++, tests that hang on a deadlock, an infinite loop or waiting for input happen about as often as crashes. Without a limit, cuno waits locally with nothing moving, and on CI it waits until the job's limit and then fails without saying which test it was. There is a default so that users who do not set `timeout` do not wait forever on a hung test either. Unit tests that take more than 60 seconds are rare, and when one does, it fails with the reason and how to fix it. The processes the test started are ended too so that a leftover child process holding the output open does not keep cuno waiting.
- **Stopping at the first failure**: with `--fail-fast`, once a test has failed, no new test is started. Tests already running are waited for until they finish, and their results are shown as well.
  - The `test result:` line of that test executable shows the number of tests not started as `98 not run` (counted neither as passed nor as failed). The test executables and packages still left are not run, and the following line is printed at the end.

    ```text
    note: stopped at the first failure (--fail-fast); the remaining test executables did not run
    ```

  - Tests not started are not included in the JUnit report.
  - Reason: by default, everything runs to the end so that one run shows every failure. This option is for long test runs where you want to learn about the first failure early. Running tests are not cut short so that every result shown is real. The wait is finite because of the time limit.
- If even one test fails, the exit code is non-zero.

### Execution model: one process per test

- cuno launches the test executable **as a separate process for each test**. Parallel execution is per process, and output is captured per process.
- Reasons:
  - A process has only one standard output, so the output of tests running in parallel within the same process cannot be separated. Separating processes makes it possible to have both "parallel execution" and "show output only for failed tests".
  - Even if one test crashes (invalid memory access, etc.), the other tests continue and only that test is reported as failed. This is especially important in C/C++.
- Cost: slower by the cost of process startup. In #933, on Windows it took about 14 ms per test (about 12 ms of which was starting the process itself), and 4.2 seconds for 1,000 tests (GoogleTest, running them in one process, took 11 ms). On Linux, 1,000 tests took 0.3 seconds.

### Execution model: running tests together

With `[test] isolation = "batch"` ([Configuration files specification](manifest.md#test)), several tests run one after another in one process. The default is `"process"` (one process per test, as above). When the profile has `coverage = true` ([Coverage](#coverage)), and when its `sanitize` holds `"thread"` ([Sanitizers](#sanitizers)), tests run one per process regardless of `isolation`.

- Reason (`"thread"`): ThreadSanitizer reports a race without stopping and exits non-zero at its end. Rerun one test at a time, a race between tests no longer happens, every test passes, and the run would be reported as a success.

- For each test executable, cuno splits the tests into batches, runs each batch in one process, and runs the batches in parallel. The number of batches is at least the number of parallel jobs (or the number of tests, when there are fewer), and the tests are shared out as evenly as possible. A batch holds at most 64 tests, and a batch whose names add up to more than 8,000 characters is split (because of the length limit of a command line on Windows).
- The result of each test in a batch is read from the result file that the process writes. For cuno's tests, `--exact` is passed to the runtime library several times. For GoogleTest the names are joined with `:` in `--gtest_filter`, for Catch2 with `,` in the test spec, and for doctest with `,` in `--test-case`. A test whose name contains a character that the framework uses as a separator or for filtering and that cannot be escaped (`:`, `*`, `?` and `-` in GoogleTest; `*` and `?` in doctest) is not put in a batch and runs in its own process.
- When a batch's process ends with a non-zero exit code (a failed check, a crash, the way a `cuno_expect_crash` test stops, or exceeding the time limit), every test in that batch is run again one test per process, and those results are shown. A test that reported no result in a batch that ended with 0 (such as a test after `cuno_skip` ended the process) is run again in the same way.
  - The time limit of a batch is the limit for one test multiplied by the number of tests in the batch. When tests are run again, the limit for one test is used.
  - With `--fail-fast`, once a test fails while tests are being run again, the rest of that batch's tests are not started (they count as tests not run).
  - Reason: the failed and stopped tests can be identified without interpreting output, and a failed test's details and output are that test's own. The extra cost is paid only on failure.
- The output of a batch that passed is shown, only with `--nocapture`, all together right after the line of the batch's last test.
- Reason: when several tests share one process, state changed by one test (global variables, `static` variables) remains for the next, and a test that would fail on its own can pass (reporting success wrongly). So whether to batch is the user's choice, and the default is one process per test.

### Contract between cuno and test executables

| Argument | Behavior |
|---|---|
| `--list` | Reports the registered tests, each registration with its name, file and line. The entry-point and translation-unit fields, which used to tell the modern API apart, now always hold `macro` and `0`, and are removed in the next version |
| `--exact <name>` | Runs only the specified test. When given more than once, runs those tests one after another in one process, and before each test's records writes a `start` record naming that test (see "Execution model: running tests together" above) |

- Results are returned via the exit code (`0` = success, anything else = failure).
- The list of tests and each test's result (passed, failed or skipped and why, the location and values of a failed check, and `info` notes) are written, in a format interpreted only by cuno, to the file that cuno names in the environment variable `CUNO_TEST_RESULT`. Standard output and standard error belong to the user: cuno captures and displays them but does not interpret their contents (except for searching, in a test that expects a crash, for the text the test itself declared).
  - Reason: so that no string in the user's output can be mistaken for a result. If the list were written to standard output, a single library that prints something at program startup would be enough to corrupt test names and keep those tests from running.
- A test that ends without writing the result file (a crash, a call to `exit`, etc.) fails, even if its exit code is 0. A test that expects a crash can pass in this case (see "Tests that expect a crash" above).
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
    help: write its tests with cuno/test.h, or set [test] framework to the one they are written with
    ```

    - Reason: tests written for another framework (GoogleTest's `TEST` and the like) do not register with cuno, and would otherwise make `running 0 tests` a success, reporting a pass while not one test ran. A file under `tests/` is the place for tests, so none is treated as a mistake. The test executable of the sources (sources without tests included) may have none.

### Sanitizers

A profile's `sanitize` ([Configuration files specification](manifest.md#profilename)) builds and runs the tests with sanitizers. For example, write `inherits = "dev"` and `sanitize = ["address"]` in `[profile.asan]`, and use it with `cuno test --profile asan`. There is no command-line option.

- Reason: each profile has its own output directory, so objects built with and without sanitizers do not mix, and switching does not rebuild everything. No new rule for where things go is needed either.
- It works for the tests of every framework. A test that a sanitizer reports and stops fails, like any other crash, and the report appears in the captured standard error. ThreadSanitizer does not stop the test when it reports a data race; the test runs on and returns exit code 66 when it ends, so the test fails. As it does not stop, `cuno_expect_crash` cannot check for a race (the test fails as having run to its end). Write part of a sanitizer report (`heap-buffer-overflow` and the like) as the text of `cuno_expect_crash`, and the test can check that the code stops.
- For the sanitizers available, their arguments and where the runtime library is put on Windows, see [Build specification](build.md#sanitizers).

### Coverage

A profile's `coverage = true` ([Configuration files specification](manifest.md#profilename)) counts which lines of the package's code the tests ran and how many times, and reports it at the end of `cuno test`. For example, write `inherits = "dev"` and `coverage = true` in `[profile.cov]`, and use it with `cuno test --profile cov`. There is no command-line option.

- Reason: as with sanitizers, each profile has its own output directory, so instrumented and uninstrumented objects do not mix, and no new rule for where things go is needed.

**How tests run**: even with `isolation = "batch"`, tests run one per process. Nothing is shown about this at run time. Runs without coverage still run tests together in batches, as before.

- Reason: with batches, a batch that fails and tests that report no result are run again one test per process ([Execution model: running tests together](#execution-model-running-tests-together)). The counts written by the batch's process and by the rerun process are then added together, and the reported counts are higher than the real ones (clang and GCC; the percentages do not change, so this goes unnoticed). With one process per test, each test is counted only by the one run that gave its result. On clang, this is about 7 times slower than running in batches (measured with 1,000 tests).
- Nothing is shown at run time because a message would push users to remove `isolation = "batch"`, which would slow down their usual runs without coverage.

**Forked processes**: on Linux and macOS with clang, Apple Clang and GCC, cuno's test runtime library resets the counts of a forked child process to 0 (it calls `__llvm_profile_reset_counters` or `__gcov_reset` in the child handler of `pthread_atfork`). The child counts only the lines it runs itself after the fork. For this, cuno defines `CUNO_COVERAGE` for every instrumented compile (`src/` and `tests/` included) with every compiler but MSVC; it is defined on Windows too, where the runtime library does nothing with it.

- Reason: the child inherits the parent's counts and writes them when it exits. The parent writes the same counts too, so lines run before the fork are counted twice. GCC replaces `fork` with its own function that resets the child's counts, but the replacement happens only in GNU modes that treat `fork` as a built-in function (such as `-std=gnu17`), not with the `-std=c17` that cuno passes (confirmed with GCC 13). clang does nothing.
- GoogleTest, Catch2 and doctest tests are not covered, because they do not use cuno's runtime library (when a death test forks, lines can likewise be counted twice).
- With GCC, a fork made while another thread is inside a gcov function (`__gcov_dump` and the like) leaves the child waiting on gcov's lock forever (the test's time limit stops it). GCC's own replacement re-creates the lock before resetting the counts, but the function that does so cannot be called from outside.

**What is counted**: only the sources in `src/` of the package tested (in a workspace, of each member selected). Files in `tests/`, dependencies, the test framework, cuno's runtime library and sources generated by rules are not counted. Every compile of the test build is instrumented, and the report keeps only the lines of `src/`. Dependencies are built without instrumentation.

- Reason: what one wants to know is which parts of the code under test the tests went through. Counting the test code itself makes the percentage look higher. Instrumenting only some of a package's sources would split the flags of sources that share a precompiled header.

**How instrumentation is added and collected** (the flags are added to the compilation of the test build and to the linking of the test executables):

- Reason (GCC's `-fprofile-update=atomic`): GCC adds to its counts from threads without synchronising. ThreadSanitizer reports that as a race, and a correct test with no race of its own failed (GCC 13). Atomic updates are not reported. Builds without ThreadSanitizer do not get it, so their flags and speed do not change.

| Compiler | Compile | Link | Collection tools |
|---|---|---|---|
| clang, clang-cl, Apple Clang | `-fprofile-instr-generate -fcoverage-mapping` | `-fprofile-instr-generate` | `llvm-profdata`, `llvm-cov` |
| GCC | `--coverage` (and `-fprofile-update=atomic` when `sanitize` holds `"thread"`) | `--coverage` | `gcov` |
| MSVC | (debug info only) | `/PROFILE /OPT:NOREF` | `Microsoft.CodeCoverage.Console` |

- clang family: every test process is given `target/<profile name>/coverage/raw/%p-%m.profraw` in `LLVM_PROFILE_FILE`, so that each process writes its own file. Afterwards, `llvm-profdata merge` merges them into one, and `llvm-cov export -format=lcov` reads it for all the test executables. The tools are the ones in the same directory as the compiler (for Apple Clang, found with `xcrun --find`).
- GCC: each process adds its counts to the `.gcda` beside the object (GCC locks the file while adding, so no counts are lost even when tests run in parallel; verified with MinGW GCC 16.2 running 40 processes at once). Afterwards, `gcov --json-format` reads them. The tool is the `gcov` in the same directory as `gcc`, with the same prefix and suffix (`gcov-13` for `gcc-13`). If there is none, the `gcov` in the same directory (MSYS2 has only `gcov` beside `x86_64-w64-mingw32-gcc`). The user's `GCOV_PREFIX` and `GCOV_PREFIX_STRIP` are not passed to the tests (the `.gcda` files would be written elsewhere and not counted).
  - On Windows, cuno gives each worker (each slot that runs tests in parallel) `GCOV_PREFIX` set to `target/<profile name>/coverage/gcov/<worker number>`, so that the `.gcda` files are written to a directory per worker. `GCOV_PREFIX_STRIP` removes from the paths the part common to the tested packages' test-build directories (without it a path holds the project's path twice, and in a deep project MinGW's gcov could not create the directory, wrote no counts, and 0% was reported). The run that lists the tests runs before any worker, so it writes to worker 0's directory. Afterwards, `merge` of the `gcov-tool` in the same directory as `gcc` (named by the same rule as `gcov`) merges them into one, which is placed beside the object and read with `gcov`. When `gcov-tool` succeeds but warns (when it skips a `.gcda` it cannot read, for instance), the first line is shown as a warning. If there is no `gcov-tool`, the tests write to the `.gcda` beside the object without being split by worker.
  - Reason: MinGW's gcov locks the `.gcda` with the CRT's `_locking`, and when the lock fails it waits 1 second and tries again (giving up after 10 tries). When parallel tests end at the same time and write to the same `.gcda`, they wait in 1-second steps, and tests that pass exceeded the time limit (MinGW GCC 16.2, 32 in parallel, 1,000 tests, in 1 of 3 runs). Tests in the same worker run one after another, so splitting by worker keeps the writes from overlapping. Linux's gcov waits with `fcntl` and has no 1-second steps, so it does not split.
- MSVC: uses `Common7/IDE/Extensions/Microsoft/CodeCoverage.Console/Microsoft.CodeCoverage.Console.exe` of the selected Visual Studio. An instrumented copy of each test executable is made (`instrument`) in `target/<profile name>/coverage/bin/<package name>/` and run, and a collecting process (`collect --server-mode`) receives the counts and writes them as Cobertura XML.
  - Reason: having the tool wrap the process on every run (`collect <program>`) takes about 1.4 seconds per process. With statically inserted instrumentation it takes about 50 ms (this approach was verified with cl 19.52 and version 18.13 of the tool that comes with Visual Studio 18 Community).
  - A profile with `debug-info = false` is an error (exit code 3), because instrumenting needs debug info.
  - `/OPT:NOREF`: `/PROFILE` makes the linker discard functions that nothing calls (`/OPT:REF`). In an optimized build they vanish from the report, and their lines that did not run are not counted (verified: `opt-level = 2` reported `100.0% (1/1)`).
  - A profile with `lto = true` is an error (exit code 3), because whole-program optimization inlines the code of `src/` into the test code, and not a single line of `src/` is counted.
  - Counts only say whether a line ran (1) or not (0), because the tool does not write how many times.
  - The collecting process is started in the directory it writes to, and is given only the file name. The tool passes paths unquoted to the process it restarts behind the scenes, so it does not start with a path that contains spaces.
  - The tool can exit with exit code 0 even when it fails. Success is judged by whether the file it should write exists.
- When a tool is missing, it is an error (exit code 3) before the build starts.

  ```text
  error: coverage with clang needs llvm-cov, which is not beside C:/Program Files/LLVM/bin/clang.exe
  help: install LLVM's tools beside the compiler, or remove `coverage` from profile `cov`
  ```

  ```text
  error: coverage with msvc needs Microsoft.CodeCoverage.Console, which this Visual Studio does not have
  help: use clang-cl, or a Visual Studio that includes code coverage
  ```

  - Reason: ending silently without counting delays noticing that the report is missing. Whether an environment with only the Visual Studio Build Tools has this tool has not been verified.

**Report**: after all tests have run, the line percentage is printed to standard error after the test results, and an LCOV file is written to `target/<profile name>/coverage/lcov.info`.

```text
coverage: 82.4% of lines (412/500)
  src/calc.c: 90.0% (45/50)
  src/parse.c: 81.5% (367/450)
wrote target/cov/coverage/lcov.info
```

- A line is one that the instrumentation counts as executable (blank lines and comments are not counted). When one source is linked into several test executables, the counts of the same line are added together.
- The percentage is shown to one decimal place, rounded down (`100.0%` is not shown when not every line ran). Files are in path order. With `-q`, the per-file lines are not printed.
- The LCOV file has, per file, `SF` (the path relative to the project root, separated by `/`), a `DA` per line, `LF` and `LH`. This is the format CI services and editor extensions read. No HTML is produced (it can be made from LCOV with `genhtml` and the like).
  - Reason: to produce the same thing with every compiler. llvm-cov is the only tool that can produce HTML, so what is produced would differ by compiler.
- Even when tests fail, the tests that ran are reported (also when stopped by `--fail-fast`). When the build fails, nothing is reported.
- On the clang family and GCC, lines run by a process that did not exit normally (a test that crashed, a `cuno_expect_crash` test, a test stopped by the timeout) are not counted, because the counts are written when the process exits normally (#947). On MSVC they are counted.
- When the tests wrote no counts at all (for example, when MinGW GCC cannot write `.gcda` files to a path containing non-ASCII characters), cuno prints a `warning:` and produces neither the percentage nor `lcov.info`, so that `0.0% (0/0)` is not presented as if it were a result.
- The counts of the previous run (`coverage/raw/`, GCC's `.gcda`) and `lcov.info` are removed before the tests run, so that the previous run's counts do not mix in, and no file is left that is not from the current run. `cuno test` with a profile without `coverage` also removes that profile's `coverage/`.
- The exit code is the same with or without `coverage`. When the counts cannot be collected or the file cannot be written, cuno prints a `warning:` and exits with the exit code of the test results (for the same reason as the JUnit report).

### JUnit report

`cuno test --junit <path>` writes the results as JUnit-format XML, in addition to the display. This lets CI show the results of cuno's tests in its own UI. Tests of every framework are written in the same form.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<testsuites tests="4" failures="1" errors="1" skipped="1" time="0.051">
  <testsuite name="tests-calc" tests="4" failures="1" errors="1" skipped="1" time="0.051">
    <testcase name="adds" classname="calc" time="0.010"/>
    <testcase name="add is wrong" classname="calc" time="0.012">
      <failure message="tests/calc.cpp:6: eq(add(2, 2), 5) failed">tests/calc.cpp:6: eq(add(2, 2), 5) failed
  left:  4
  right: 5</failure>
      <system-out>said before failing
</system-out>
    </testcase>
    <testcase name="crashes" classname="calc" time="0.015">
      <error type="exit code 0xC0000005, access violation" message="the test ended without reporting a result (exit code 0xC0000005, access violation)"/>
    </testcase>
    <testcase name="later" classname="calc" time="0.009">
      <skipped message="not yet"/>
    </testcase>
  </testsuite>
</testsuites>
```

- One `testsuite` is written per test executable (`name` is the executable's name, without extension), and one `testcase` per test that ran (`classname` is the package name, `time` is in seconds). Tests not run because of the name filter are not written.
- A failed test has a `failure`. Its `message` is the first line of the first failure, and its content is the failure details (the same as under `---- name ----` in the display, without the captured output).
- A test that ended without writing its result (a crash and the like) has an `error`, not a `failure`, and `type` says how it stopped (in the form "Output" uses for exit codes and signals). A test that expects a crash and stopped as expected is written as a pass.
- A skipped test has a `skipped`, with the reason in `message`.
- Only for failed tests, the captured standard output is written to `system-out` and standard error to `system-err` (as in the display, the output of passing tests is not written).
- A test executable whose list cannot be taken ("Output"), and a file under `tests/` none of whose executables has a test ("Requirements for B"), are written as a `testsuite` with no `testcase` and `errors="1"`, with the error text in `system-err`, so that a run that exits 1 is not reported as a success with no tests.
- Characters that cannot be written in XML (control characters and the like) are replaced with U+FFFD. Test output is read as UTF-8, and bytes that cannot be read also become U+FFFD.
- The file is written once, after all tests have run. It is written even when tests fail.
- A file left at the same path by an earlier run is removed before the build starts. When the build fails, or the run is stopped, no file is left.
  - Reason: so that a CI does not read an earlier run's success as this run's.
- The file is written beside its place and then renamed into it. A write stopped halfway leaves no partial file.
- The exit code is the same with or without `--junit`. When the file cannot be written, cuno prints a `warning:` and exits with the exit code of the test results.
  - Reason: the test results have already been displayed. Failing to write the report file does not change whether the tests passed.
- The path, like other paths on the command line, is relative to the directory where `cuno test` was run. A directory that does not exist is not made (the write fails, which is a `warning:`).
- A path that depends on the current drive (`/x`, `C:x`) is the same error as for `cuno new` (exit code 3; [command spec](commands.md#cuno-new-path)), and nothing is built or removed.

## Benchmarks

`cuno bench` ([Commands specification](commands.md#cuno-bench-filter)) builds the C/C++ files in `benches/` as benchmarks written with the bundled header `cuno/bench.h`, and times them one at a time.

```c
#include <cuno/bench.h>
#include "parse.h"

cuno_bench("parse small") {
    struct input in = make_input(100);   /* not measured */
    cuno_bench_loop {
        cuno_bench_keep(parse(&in));     /* measured */
    }
    free_input(&in);
}
```

| Macro | Purpose |
|---|---|
| `cuno_bench("name")` | Defines one benchmark. The rules for the name are the same as for `cuno_test` |
| `cuno_bench_loop { ... }` | Measures its body, repeated as many times as cuno decides. The setup and cleanup outside it are not measured. Write exactly one per benchmark. A `break` or `return` inside it fails the benchmark |
| `cuno_bench_keep(value)` | Marks the value as used, so that optimization does not remove the computation. In C, an integer, floating-point number or pointer (with MSVC's C, pass a function pointer converted to `uintptr_t`); in C++, any type. A value holding a comma (`P{x, 1}`) can be written as it is |

- Written the same way in C and C++. As with tests, the macros are lowercase and prefixed with `cuno_` (for the reasons in "Writing tests: macro API" above).
- Only the C/C++ files directly under `benches/` are covered. Benchmarks written in `src/` and other benchmark frameworks are not handled.
- A benchmark with no `cuno_bench_loop`, with two or more, or one that leaves its loop early, fails (so that no time is shown for something that measured nothing, or for a count it got wrong).
- A file in `benches/` that registers no benchmark, and two benchmarks of the same name in one file, are shown with `error:` as an executable whose list cannot be taken (exit code 1): the first would report success having measured nothing, and only one of the second would run.

  ```text
  error: `benches/parse.c` registers no benchmark
  help: write its benchmarks with cuno_bench from cuno/bench.h
  ```

  ```text
  error: two benchmarks are named `parse`: benches/parse.c:4 and benches/parse.c:12
  help: rename one of them
  ```

**Build**: one executable is made for each file in `benches/`, linked with the package body (without entry files), its dependencies and cuno's runtime library (`cuno/bench_main.c`). The package body used is the one compiled with the same settings as the program build (`CUNO_TEST` is not defined).

**Execution**: benchmarks run one at a time, each in its own process, in name order. They are not run in parallel.

- Reason: running them in parallel disturbs each other's times. Separate processes keep the cache and memory state left by one benchmark from affecting the next, and a crash fails only that benchmark.
- As with tests, listing and running a single benchmark are requested with `--list` and `--exact <name>`, and the results are received in a file.
- The time limit is the same as for tests: `[test] timeout` (60 seconds by default) and `--timeout`.

**Measurement**: taking one pass of the `cuno_bench_loop` body as one iteration, cuno doubles the iteration count until one measurement takes 1 ms or more, then takes 30 measurements with that count. It shows the median time per iteration, with half the interquartile range as the spread.

- The clock is `QueryPerformanceCounter` on Windows and `CLOCK_MONOTONIC` elsewhere.
- cuno does the calculation (the median and the interquartile range). The runtime library only writes each measurement's iteration count and time to the result file.

**Output**: as with tests, everything goes to standard error.

```text
     Running `target\release\bench\calc\bin\benches-parse.exe`
running 2 benchmarks
bench parse large ... 98,765 ns/iter (+/- 1,203)
bench parse small ... 1,234 ns/iter (+/- 56)

bench result: ok. 2 measured; 0 failed; finished in 3.21s
```

- Times are whole nanoseconds, with a `,` every three digits.
- A benchmark that exited abnormally or was stopped by the time limit is shown as `bench <name> ... FAILED`, and under `failures:` its reason and captured output are shown, as for tests. `bench result:` becomes `FAILED`.

## Out of scope

- No mocking features (use an external library if needed).

## Requirements for B

- The values of `[test] framework` are `googletest`, `catch2` and `doctest`.
- **Fetching and building**: just writing `framework` makes cuno fetch and build the framework with a bundled recipe ([Dependency management specification](dependencies.md#the-index-and-recipes)). The version is the one the recipe has verified; it is resolved as a dependency and recorded in `Cuno.lock` (so that every command records the same thing). It is built and linked only in test builds (`cuno test`, `cuno check --tests`), never in builds of the package body or programs. If the package writes the same name in `[dependencies]` itself, that one is used.
  - Reason: needing knowledge of the build system to set it up was a major complaint of GoogleTest users (googletest#1666). cuno has no mechanism for test-only dependencies, and adding the framework as a dependency would link it into the package body as well.
- **Test executables**: as in A, one per file directly under `tests/`. Each file is linked with the framework's `main` (GoogleTest's `gtest_main`, Catch2's `Catch2WithMain`, and for doctest the `cuno/doctest_main.cpp` bundled with cuno). So that the package body's in-source tests can register, cuno's runtime library without its `main` (`cuno/test_registry.c`) is linked as well. This executable does not run cuno's tests, so a cuno macro executed there ends with an error ("Calls outside a test" under "Common rules" above). `cuno/test_registry.c` does not include the part that writes results. In-source tests are run by cuno's runtime library in the in-source test executable.
  - From each file, cuno also builds an executable (`tests-<name>-cuno`) that links the same objects with cuno's runtime library (including its `main`) and the framework's library, and it runs that file's A tests. The framework's `main` is not linked, because a `main` already exists.
  - Reason: to run a single file's B tests and A tests each through their own machinery. Compilation is shared; only the linking is extra.
  - doctest is a single header and has no library. Its implementation is compiled from `cuno/doctest_impl.cpp` (`DOCTEST_CONFIG_IMPLEMENT`), bundled with cuno, and linked into both executables. `main` is provided by `cuno/doctest_main.cpp` and linked only into the framework's executable.
- **Execution**: as in A, one process per test. Listing the tests and running a single test use the framework's own means, and the list and the results are read from the file the framework writes (GoogleTest: `--gtest_list_tests` and `--gtest_filter` with `--gtest_output=json:<file>`; Catch2: `--list-tests --verbosity high` and test specs with the JSON reporter). doctest does not write JSON, so its XML reporter is used (`--list-test-cases` and `--test-case` with `--case-sensitive=true --reporters=xml --out=<file>`). A test's name is `suite.test` in GoogleTest and the `TEST_CASE` name in Catch2 and doctest. Output is the same as in A: the location of a failure comes from the result file, and the details from the test's output.
  - When the result file does not contain the test that was asked to run, the test fails, because GoogleTest exits normally with zero tests when a filter matches nothing.
  - Catch2 exits with exit code 4 when the tests it ran were all skipped. This is treated as a skip.
  - A GoogleTest test that is disabled (`DISABLED_`) is listed, but running it runs nothing. It is treated as a skip.
  - The verdict is the framework's. A check whose failure is expected, such as Catch2's `[!shouldfail]` and `[!mayfail]` and doctest's `should_fail`, `may_fail` and `expected_failures`, is not a failure. A doctest test marked `skip` is not run, because doctest itself does not list it.
  - Catch2 chooses a test by its name without regard to case. Tests whose names differ only in case cannot be run one at a time, so a test executable with such tests is shown with `error:`. When tests other than the one asked for also ran, the test fails (another test's result is not taken for its own).
  - In a doctest test spec, `*` and `?` in a name are wildcards and cannot be escaped (`,` and `\` are escaped). So when a `*` or `?` in a name also matches other tests' names, tests other than the one asked for also run. As with Catch2, the test fails.
  - Reason: only the crashed test fails, and the rest continue. Process isolation was Catch2's most requested issue (catchorg/Catch2#853).
- When a file in `tests/` has neither B tests nor A tests, it is an error, as in A, so that a run in which not one test ran is not reported as a success. Having only one of the two is fine.

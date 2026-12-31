# cuno 0.9.0

*2026-12-31* `Release`

![cuno 0.9.0](../../../assets/news/thumbnail.svg)

The following program reads the fourth element of a vector that has only three.

```cpp
#include <cstdio>
#include <vector>

int main() {
    std::vector<int> scores = {90, 75, 82};
    for (int i = 0; i <= 3; ++i) {
        std::printf("%d\n", scores[i]);
    }
}
```

In C++, this is undefined behavior. Even so, a normal build compiles it without complaint. When I ran a release build with GCC on Linux, the program printed `0` after `90`, `75` and `82`, and exited successfully. You might only notice the mistake much later, when something breaks somewhere else.

0.9.0 is a release about safety. Compilers, standard libraries, sanitizers and clang-tidy already have checks that find mistakes like this. cuno makes them available with one line in `Cuno.toml`, and when one of them finds a mistake, the command fails, and so does CI. In a project made with 0.9.0's `cuno new`, the program above stops at the out-of-bounds read.

That said, cuno does not turn C or C++ into a safe language. cuno promises no more than what each tool verifies. The new guide "[Safety checks](../guides/safety.md)" sets out what each check catches and what it does not.

## Stopping on out-of-bounds access: `hardening`

`[build] hardening = "standard"` turns on the runtime checks that compilers and standard libraries provide.

```toml
[build]
hardening = "standard"   # none / standard
```

<video src="../../../assets/news/cuno-0-9-0/hardening.webm" autoplay loop muted playsinline></video>

| Check | MSVC, clang-cl and clang on Windows (MSVC STL) | GCC and clang on Linux (libstdc++) | Apple Clang and clang on macOS (libc++) |
|---|---|---|---|
| Standard library bounds checks (C++) | `_MSVC_STL_HARDENING=1` | `_GLIBCXX_ASSERTIONS` | `_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_FAST` |
| `_FORTIFY_SOURCE` | None | `-U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3` | Same as left |
| Stack protection | None for cl and clang-cl (`/GS` is on by default). `-fstack-protector-strong` for clang on Windows | `-fstack-protector-strong` | Same as left |

- The standard library bounds checks stop the program when it accesses out of bounds, for example through `[]` on a `std::vector`. They work in release builds too.
- `_FORTIFY_SOURCE` checks that functions such as `memcpy` and `strcpy` do not overflow their buffers. It has no effect in unoptimized builds, so it is added only to optimized builds. It is not added in profiles that use AddressSanitizer, because AddressSanitizer checks the same functions.
- The default is `"none"`, so builds of existing projects do not change. `cuno new` and `cuno init` write `hardening = "standard"`, so new projects start hardened.
- The root package's value also applies to the dependencies built along with it (path dependencies, workspace members). Only one copy of the standard library's inline functions is linked into a program, so hardening only a dependency may not stop an out-of-bounds access inside that dependency. Recipes (dependencies built with CMake) are not hardened.
- The MSVC STL checks are available from Visual Studio 2022 17.14 (cl 19.44). Older STLs silently ignore the setting, so cuno stops with an error before building (exit code 3).

  ```text
  error: `hardening = "standard"` needs the MSVC STL of Visual Studio 2022 17.14 or later (cl 19.44); this toolset's cl is <version>
  help: use Visual Studio 2022 17.14 or later, or set hardening = "none"
  ```

- MSVC's `/sdl` is not added. `/sdl` turns the warnings about deprecated functions such as `strcpy` into errors, so compilation would stop only on MSVC. Unsafe functions are checked by the lint rule `no-unsafe-functions` below.
- How the program stops differs by compiler. When an MSVC STL bounds check stops it, the exit code is `0xC0000409` with cl, and `0xC000001D` with clang-cl and clang on Windows. The libstdc++ bounds checks, `_FORTIFY_SOURCE` and stack protection stop the program with `abort`. In tests, each of these counts as a failure, like any other crash.

The full set of flags passed, and the reason for each, are in [the "Hardening" section of the build specification](../specs/build.md#hardening).

## Finding data races: `sanitize = ["thread"]`

Write `"thread"` in a profile's `sanitize`, and cuno builds with [ThreadSanitizer](https://clang.llvm.org/docs/ThreadSanitizer.html). It finds data races between threads at run time.

```toml
[profile.tsan]
inherits = "dev"
sanitize = ["thread"]
```

In the following test, two threads each add 1 to the same variable, a thousand times, without a lock.

```cpp
#include <cuno/test.h>
#include <thread>

cuno_test("two threads count to 2000") {
    int count = 0;
    auto add = [&] { for (int i = 0; i < 1000; ++i) ++count; };
    std::thread a(add), b(add);
    a.join();
    b.join();
    cuno_check(count == 2000);
}
```

With `cuno test`, this test passes: with so few additions, the total happens to come out as `2000`. With `cuno test --profile tsan`, the test fails even though `cuno_check` passes, because ThreadSanitizer reports a data race. Here is part of the output from clang 18 on Linux, with paths and build IDs left out:

```text
running 1 test
test two threads count to 2000 ... FAILED

failures:
---- two threads count to 2000 ----
the test reported no failure, yet ended with exit code 66
==================
WARNING: ThreadSanitizer: data race (pid=1756)
  Write of size 4 at 0x7fffffffd9b4 by thread T2:
    #0 cuno_test_body_0()::$_0::operator()() const tests/counter.cpp:6:53
  ...
SUMMARY: ThreadSanitizer: data race tests/counter.cpp:6:53 in cuno_test_body_0()::$_0::operator()() const
==================

test result: FAILED. 0 passed; 1 failed; 0 skipped; finished in 0.10s
```

- ThreadSanitizer is available with clang and GCC on Linux, and with Apple Clang on macOS. Windows compilers have no ThreadSanitizer, so cuno stops with an error before building (exit code 3).
- It cannot share a profile with `"address"`, because no compiler can put both into one program.

  ```text
  error: `sanitize` in profile `tsan` cannot hold both "address" and "thread"
  help: use one of them in this profile, and the other in a profile of its own
  ```

- ThreadSanitizer does not stop the program when it reports a race; it returns a non-zero exit code when the program ends. That is the `ended with exit code 66` in the output above. For this reason, cuno runs each test in its own process even with `[test] isolation = "batch"`.
- ThreadSanitizer finds only the races that happen on the paths that ran.

## UndefinedBehaviorSanitizer stops at the first report

Programs built with `sanitize = ["undefined"]` now stop at the first report.

Until now, UndefinedBehaviorSanitizer kept the program running after a report. So a test that caused undefined behavior was reported as passing, and since the output of passing tests is not shown, the report was not visible either. Now it stops, as AddressSanitizer does: the test fails like any other crash, and the report appears in that test's output. The program is stopped by compile and link flags (`-fno-sanitize-recover=undefined`) rather than an environment variable, so it stops in the same way when run outside cuno.

## Coding rules chosen by name: `[lint] rules`

`[lint] rules` takes the names of the coding rules your team follows. cuno turns on the clang-tidy checks that verify them and makes their findings errors (as with `deny`, `cuno lint` exits with code 1). You choose rules by what you want to enforce, without needing to know the names of clang-tidy's checks.

```toml
[lint]
rules = ["no-unsafe-functions", "no-c-casts"]
```

<video src="../../../assets/news/cuno-0-9-0/rules.webm" autoplay loop muted playsinline></video>

| Rule | Meaning | Language |
|---|---|---|
| `no-owning-raw-pointers` | Do not use owning raw pointers | C++ |
| `no-malloc` | Do not use `malloc` and `free` | C++ |
| `smart-pointer-factories` | Create objects with `make_unique` and `make_shared` | C++ |
| `no-c-casts` | Do not use C-style casts | C++ |
| `no-c-arrays` | Do not use C arrays | C++ |
| `no-pointer-arithmetic` | Do not use pointer arithmetic | C++ |
| `modern-syntax` | Use `nullptr`, `override` and `using` | C++ |
| `no-unsafe-functions` | Do not use unsafe standard functions (`strcpy`, `strcat`, `gets` and so on) | C and C++ |
| `no-unsafe-buffers` | Do not use subscripts or pointer arithmetic on raw buffers | C and C++ |

- The checks each rule uses are in [the "rules" section of the development tools specification](../specs/dev-tools.md#rules).
- A C++-only rule written in a C package is an error. clang-tidy does not run C++ checks on C files, so the rule would pass without verifying anything. Rules inherited from `[workspace.lint]` or a `[base]` file are not an error; they are not applied to C packages.
- `no-unsafe-buffers` uses clang's warning `-Wunsafe-buffer-usage`. It does not change the build flags; it affects only the analysis by `cuno lint`.
- The `preset` checks (`recommended`, `strict`) are still warnings and do not change the exit code. Only the checks in `deny` and the rules in `rules` fail CI.

## What is caught, and what is not

The new guide "[Safety checks](../guides/safety.md)" puts the checks available in cuno (warnings, runtime hardening, the three sanitizers, static analysis, coding rules, formatting, tests and coverage) in one table, with what each one catches and what it does not. For example, runtime hardening does not catch accesses that do not go through the standard library (raw pointers and arrays), and sanitizers do not find mistakes on paths that did not run.

In CI, run these commands one after another. Each ends with exit code `1` when a check fails, and `3` for a problem with the settings or the environment.

```sh
cuno fmt --check               # show files that are not formatted
cuno lint                      # fail on findings of deny checks and rules
cuno build                     # a build with warnings as errors
cuno test                      # tests
cuno test --profile asan       # tests with sanitizers
```

## Why a step ran: `-v`

With `-v`, a build now says why it runs each step, in a `Dirty` line before the step's `Running` line.

```text
   Compiling app v0.1.0 (gcc 13.3.0)
       Dirty target/debug/obj/app/src/main.cpp.o: `src/answer.h` changed
     Running `/usr/bin/gcc -c ... src/main.cpp -o target/debug/obj/app/src/main.cpp.o ...`
       Dirty target/debug/app: `target/debug/obj/app/src/main.cpp.o` changed
     Running `/usr/bin/g++ -g ... -o target/debug/app ...`
    Finished `dev` profile [unoptimized + debuginfo] in 0.33s
```

(Output from a build with GCC on Linux after editing a header. Parts of the commands are left out as `...`.)

The reason is the first difference found against the record of the last build, and is one of these:

| Reason | Shown as |
|---|---|
| There is no readable record (the first build, a failure last time, an input rewritten while the step was running, and so on) | `no record of an earlier build` |
| The command line (including the compiler's location and version), or the environment that affects the compiler, differs | `the command changed (the compiler, its arguments or its environment)` |
| The output, or a file made along with it, is missing | `` `<path>` is missing `` |
| The contents of an input that was read differ | `` `<path>` changed `` |
| An input read last time cannot be read | `` `<path>` cannot be read `` |
| A file with the same name as one the step read appeared in a place that is searched for it | `` `<path>` appeared where a file the step read is searched for `` |

When a build redoes more than you expected, or relinks for no clear reason, one build with `-v` shows which file caused it. Steps found up to date get no `Dirty` line.

## Showing the command that failed

When a compile or a link fails, the error line is now followed by the failed step's command, after ` --> `.

```text
error: could not compile `app`
 --> `/usr/bin/gcc -c -pipe -std=c++20 -Wall -Wextra -O0 -g -fstack-protector-strong -D_GLIBCXX_ASSERTIONS -I.../app/src -I.../include/0.9.0 -x c++ .../app/src/main.cpp -o .../app/target/debug/obj/app/src/main.cpp.o -MD -MF .../app/target/debug/obj/app/src/main.cpp.d`
```

(The directory parts are left out as `...`.)

You can see which flags, definitions and include directories it failed with, so you can tell whether the mistake is in your own code or in what was made from `Cuno.toml`. Running again with `-v` buries it among the commands of every step, and a failure that happened only that one time may not reproduce.

- It is part of the error, so it is shown even with `-q`.
- A response file is not expanded; its path is shown after `@`. In a large link, its contents run to hundreds of thousands of characters and would push the linker's own explanation off the screen. The file is kept, so you can open it to read the whole thing.
- For a custom rule with several commands, only the command that failed is shown.

## A list of examples, and a custom rule example

[`examples/`](https://github.com/itsakeyfut/cuno/tree/main/examples) now has a list of examples (`examples/README.md`). It lists what each example shows and links to the guide that explains it in detail.

There is also a new custom rule example (`examples/c/custom-rule`). It makes the header `version.h` from `config/version.h.in` during the build, and `src/main.c` reads it. Every example is built and run by cuno's own tests, which check what it prints.

## Other changes

- **C++20 module interfaces are refused**: if a package's `src/` or `tests/` contains a `.cppm`, `.ixx`, `.mpp` or `.c++m` file, it is an error before anything is compiled (exit code 3). Previously such files were skipped silently, so all you saw was a compiler error in a source that `import`s the module, and it was not clear that cuno does not build modules. In a dependency package, cuno warns and skips the file.

  ```text
  error: `src/greet.ixx` in `modapp` is a C++20 module interface, which cuno does not build yet
  help: move it out of the package's sources; cuno builds .c, .cpp, .cc and .cxx files
  ```

- **`cuno lint` writes the files for editors even with no checks**: even with `preset = "none"` and no check enabled, it writes `.clang-format`, `.clang-tidy` and `compile_commands.json` for every selected package, and runs custom rules too.
- **`cuno lint` on macOS analyzes with `_FORTIFY_SOURCE` removed**: when `_FORTIFY_SOURCE` is enabled, the macOS SDK headers replace `strcpy` and others with other functions through macros. Because of that, the checks that report `strcpy` passed without reporting anything. The build flags do not change.

## Fixes

- On Windows, when cuno was stopped by closing its window or ending it in Task Manager, running compiles were left behind. Now they end along with cuno. On Linux and macOS, `SIGTERM` and `SIGHUP` sent to cuno also reach the running steps.
- A misspelled key in a workspace member's `Cuno.toml` stopped the build, but not `cuno fmt` and `cuno clean --profile` run at the root. Now every command reports it as an error.
- `cuno lint --fix` reported success even when it could not write clang-tidy's fixes to the file (such as a read-only source on Windows).
- Editing an input while a step was running could leave the result, built from the old contents, recorded as up to date. Now cuno checks the inputs again when recording, and if they changed, it does not record and runs the step again in the next build.
- When a library or header was found under a different spelling of its path than the record, cuno could mistake it for a different file of the same name appearing, and run the step again even though nothing had changed.
- A drive-relative path (such as `C:report.xml`) passed to `cuno test --junit` was joined to the current directory. Now it is an error, as with other path arguments.
- `cuno metadata`, `cuno ide vs` and `cuno ide vscode` now read packages through the same checks as the build, and trust the same tool paths as `cuno fmt`.

## Notes on upgrading

Most projects work as they are, without rewriting anything. Keep the following in mind.

- **Existing projects are not hardened.** The default for `hardening` is `"none"`. To use it, write `hardening = "standard"` in `[build]`. MSVC needs Visual Studio 2022 17.14 or later.
- **Tests that caused undefined behavior now fail.** In profiles with `sanitize = ["undefined"]`, tests that used to pass despite a report now stop at the first report and fail in 0.9.0.
- **C++20 module interfaces in the sources are an error.** Move `.cppm`, `.ixx`, `.mpp` and `.c++m` files out of the package's `src/` and `tests/`.
- **The first build rebuilds everything.** When the cuno version changes, the records of the previous version are not used.

## What's next

The next version is about working alongside game engines.

For Unreal Engine projects, I will make cuno's formatting, static analysis and editor completion usable without changing the engine's build. For Godot, I will make it possible to build a GDExtension shared library with cuno alone and load it from Godot. cuno does not aim to replace the engines, but to make writing C++ inside them a better experience.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.8.0...v0.9.0) lets you follow every commit and the PRs linked to it.

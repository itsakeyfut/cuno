# cuno 0.7.0

*2026-12-18 · Release*

![cuno 0.7.0](../../../assets/news/thumbnail.svg)

Wouldn't you like to run the tests you have written in GoogleTest with cuno, as they are, without rewriting them? With 0.7.0, you can!

0.7.0 is a release about testing. GoogleTest, Catch2 and doctest tests now run with `cuno test`, and tests now have a time limit. Sanitizers and coverage take just one line in a profile, and `cuno bench` measures benchmarks too.

## GoogleTest, Catch2 and doctest

Just name the framework in `Cuno.toml`.

```toml
[test]
framework = "googletest"
```

Then write your GoogleTest tests as you always do.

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

cuno fetches GoogleTest from its recipe and builds it. Each test runs in its own process, so even if one test crashes, the results of the others are kept. You can also write cuno tests and GoogleTest tests side by side in the same file. Catch2 and doctest work the same way: just change `framework`.

## Stopping tests that never finish

Tests now have a time limit (60 seconds by default). A test that runs past it is stopped, together with every process it started, and reported as a failure.

```sh
cuno test --timeout 2
```

<video src="../../../assets/news/cuno-0-7-0/timeout.webm" autoplay loop muted playsinline></video>

No more waiting hours for a test that hung on CI. You can change the limit with `[test] timeout` or `--timeout`.

You can now choose how tests run in other ways too.

- `cuno test --fail-fast`: stops starting new tests at the first failure.
- `[test] isolation = "batch"`: runs several tests together in one process. A batch that fails is run again with one process per test.
- `cuno test --junit <path>`: writes the results to JUnit XML, so you can hand them to CI.

## Sanitizers and coverage

Sanitizers and coverage each take just one line in a profile.

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address", "undefined"]

[profile.cov]
inherits = "dev"
coverage = true
```

Sanitizers build path dependencies, workspace members and recipe libraries with the same settings. Coverage works with any of MSVC, clang, clang-cl and GCC, reporting per file and writing `lcov.info`.

```sh
cuno test --profile cov
```

<video src="../../../assets/news/cuno-0-7-0/coverage.webm" autoplay loop muted playsinline></video>

## `cuno bench`

Benchmarks are written just like tests. Put them in `benches/` and use `cuno/bench.h`.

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

`cuno bench` builds the benchmarks in release and times them one by one. Only what is inside `cuno_bench_loop` is measured, so setup and cleanup time is left out.

## cuno's own tests got stronger

- With `cuno_expect_crash`, you can write a test that says "this code should stop with this message".
- Comparisons such as `cuno_check_eq` compare strings by their contents. C++ wide strings and Unicode strings are compared by their contents too, and other C++ types with their own operators.
- cuno tests are now written with the `cuno_test` macros in both C and C++. **The earlier style written with C++20 lambdas can no longer be used.**

## Other changes

- Custom rules can run several commands in order, pass even when there are no inputs (`allow-empty`), and copy what they produce next to the executable.
- With `[workspace.profile.<name>]`, you can write your own profiles that every member uses.
- A typo close to a known key, such as `[depedencies]`, is now an error that names the correct key.
- GoogleTest and Catch2 have joined the recipe index.

## What's next

In the next version, I will work on build speed.

cuno has its own build engine. Then there is no point in having one unless it runs at least as fast as Ninja. In the next milestone, I will make cuno's engine as fast as Ninja running the same commands.

- **Clean builds**: within 5% of Ninja with MSVC, clang and GCC, on generated projects of 1,000 / 5,000 sources and on Godot.
- **Builds with nothing changed**: under 0.5 seconds with 1,000 sources.
- **Builds after changing one widely used header**: within 10% of Ninja.

On top of that, I will also experiment with ways to make it faster than Ninja.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.6.0...v0.7.0) lets you follow every commit and the PRs linked to it.

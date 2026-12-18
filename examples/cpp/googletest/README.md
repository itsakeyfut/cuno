# googletest-cpp

A C++ program using GoogleTest from the recipe index: two tests of a small function, run by the program's own `main`, which prints how many passed. The dependency was added with

```sh
cuno add googletest
```

and the program is then built and run with

```sh
cuno run
```

cuno fetches GoogleTest and builds it with its CMake on the first build, with the package's compiler and runtime, and links `gtest` and `gtest_main`. A program with a `main` of its own, as this one, takes nothing from `gtest_main`; one without uses GoogleTest's.

This example uses GoogleTest as a library in a program of its own. To run GoogleTest tests with `cuno test` instead, one process per test, set `[test] framework = "googletest"` in `Cuno.toml` ([Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#using-googletest-catch2-and-doctest)).

What the program prints is in `expected/`, which the repository's tests compare against. They fetch and build GoogleTest, so they are not run with the others; `cargo test --test examples googletest -- --ignored` runs them.

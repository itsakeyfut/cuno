# catch2-cpp

A C++ program using Catch2 from the recipe index: two test cases of a small function, run by the program's own `main` with Catch2's compact report. The dependency was added with

```sh
cuno add catch2
```

and the program is then built and run with

```sh
cuno run
```

cuno fetches Catch2 and builds it with its CMake on the first build, with the package's compiler and runtime, and links `Catch2Main` and `Catch2`. A program with a `main` of its own, as this one, takes nothing from `Catch2Main`; one without uses Catch2's.

This example uses Catch2 as a library in a program of its own. To run Catch2 tests with `cuno test` instead, one process per test, set `[test] framework = "catch2"` in `Cuno.toml` ([Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#using-googletest-catch2-and-doctest)).

What the program prints is in `expected/`, which the repository's tests compare against. They fetch and build Catch2, so they are not run with the others; `cargo test --test examples catch2 -- --ignored` runs them.

# catch2-cpp

Catch2 tests run with `cuno test`. `[test] framework = "catch2"` in `Cuno.toml` is all it takes: cuno fetches Catch2, builds it with its CMake and the package's compiler and runtime, and links it into each file under `tests/`. The program in `src/` is built without it.

```sh
cuno run
cuno test
```

`tests/add.cpp` holds two Catch2 tests of `add` from the package body. cuno lists them through Catch2 and runs each in a process of its own, so a test that crashes fails alone, and shows their results the way it shows its own tests'. The same file also holds a test written with `cuno/test.h`: cuno compiles the file once and links it twice, with Catch2's `main` for its tests and with cuno's for the cuno test, so both kinds run from one source. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#using-googletest-catch2-and-doctest).

What the program prints is in `expected/`, and `expected/test.txt` holds the `test result:` line of each test executable without its time; the repository's tests compare against both. They fetch and build Catch2, so they are not run with the others; `cargo test --test examples catch2 -- --ignored` runs them.

See [Testing](../../../docs/en/guides/testing.md#using-googletest-catch2-and-doctest).

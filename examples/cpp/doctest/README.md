# doctest-cpp

doctest tests run with `cuno test`. `[test] framework = "doctest"` in `Cuno.toml` is all it takes: cuno fetches doctest, compiles its implementation once, and links it into each file under `tests/`. The program in `src/` is built without it.

```sh
cuno run
cuno test
```

`tests/add.cpp` holds two doctest test cases of `add` from the package body, and one test written with `cuno/test.h`. cuno compiles the file once and links it twice, with doctest's `main` for its test cases and with cuno's for the cuno test. Every test runs in a process of its own, so a test that crashes fails alone. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#using-googletest-catch2-and-doctest).

What each executable prints is in `expected/`, and `expected/test.txt` holds the `test result:` line of each test executable without its time; the repository's tests compare against both. The tests fetch doctest, so they are not run with the others; `cargo test --test examples doctest -- --ignored` runs them.

See [Testing](../../../docs/en/guides/testing.md#using-googletest-catch2-and-doctest).

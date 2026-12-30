# bench-cpp

Benchmarks in C++, written with `cuno/bench.h`, which cuno bundles, in `benches/`. Each file there is an executable of its own, linked with the package body.

```sh
cuno bench
```

Only the inside of `cuno_bench_loop` is measured: setting up before it and cleaning up after it are not. `cuno_bench_keep` keeps the optimizer from removing a result nobody reads. cuno runs each benchmark in a process of its own, one at a time, in the `release` profile unless another is given, and prints the time per iteration with its spread:

```text
bench count words in a short line ... 1,234 ns/iter (+/- 56)
```

The times differ from machine to machine. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#measuring-benchmarks).

What the program prints is in `expected/`, and `expected/bench.txt` holds the `bench result:` line without its time; the repository's tests compare against both.

See [Testing](../../../docs/en/guides/testing.md#measuring-benchmarks).

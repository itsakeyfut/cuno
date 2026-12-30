# test-timeout

A limit on how long one test may run, set in `Cuno.toml`:

```toml
[test]
timeout = 10
```

```sh
cuno test
cuno test --timeout 300   # this run only
cuno test --fail-fast     # start no new test after the first failure
```

A test that runs past the limit, stuck in a loop or waiting on a lock, is stopped with the processes it started and reported as failed, and the other tests go on:

```text
the test did not finish within 10 seconds and was stopped
help: raise `timeout` in [test] of Cuno.toml, or pass --timeout <seconds>
```

`0` turns the limit off. The tests here finish at once: `retry`'s loop is bounded by `max_attempts`, and a loop that is not is what the limit catches. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#time-limit).

What each executable prints is in `expected/`, and `expected/test.txt` holds the `test result:` line of each test executable without its time; the repository's tests compare against both.

See [Testing](../../../docs/en/guides/testing.md#time-limit).

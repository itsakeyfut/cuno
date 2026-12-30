# test-isolation

`cuno test` runs every test in a process of its own by default. With many tests, starting a process for each takes time, about 14 ms per test on Windows. When the tests share no state, `[test] isolation = "batch"` runs several of them in one process:

```toml
[test]
isolation = "batch"
```

```sh
cuno test
```

The results are the same either way. If a group's process fails, cuno runs that group's tests again, one process each, so the failing test and its output are reported as they would be without batching.

What batching changes is what a test can see of the tests before it in the same process. Here the second test counts on the first having run:

```cpp
static int calls = 0;

cuno_test("first call") { ++calls; }
cuno_test("second call sees the first") { cuno_check_eq(calls, 1); }
```

With one process per test, the second test starts with `calls` at zero and fails, which is right: on its own it is wrong. In a batch that holds both, it sees the first test's count and passes, so a broken test is reported as passed. Tests are grouped only when there are more of them than tests run in parallel, so a few tests may still run one per process. The tests in this example make a `Counter` of their own instead, so they pass under either setting and fail under either when they should. This is why the default is `"process"`. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#running-tests-together).

What each executable prints is in `expected/`, and `expected/test.txt` holds the `test result:` line of each test executable without its time; the repository's tests compare against both.

See [Testing](../../../docs/en/guides/testing.md#running-tests-together).

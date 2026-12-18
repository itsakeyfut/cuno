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

What batching changes is what a test can see of the tests before it. These two tests count in a `static` variable:

```cpp
static int calls = 0;

cuno_test("first call") { cuno_check_eq(++calls, 1); }
cuno_test("second call") { cuno_check_eq(++calls, 1); }
```

One process per test starts each with `calls` at zero, and both pass. In a batch, the second test sees the first one's count and fails. The tests in this example make a `Counter` of their own instead, so they pass under either setting. This is why the default is `"process"`. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#running-tests-together).

What each executable prints is in `expected/`, and `expected/test.txt` holds the `test result:` line of each test executable without its time; the repository's tests compare against both.

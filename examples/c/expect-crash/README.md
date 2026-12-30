# expect-crash

A test that passes when the code stops. `parse_length` aborts on a NULL, after writing `parse: null input` to standard error. The test calls `cuno_expect_crash("parse: null input")` just before the call that should stop, so it passes only if the process ends abnormally after that point with that text on standard error. Stopping earlier, for another reason, or not at all fails it.

```sh
cuno run
cuno test
```

Every test runs in its own process, so the stop ends that test alone, and the line shows how it stopped: `ok (exit code 3)` on Windows, `ok (killed by signal 6, SIGABRT)` on Linux. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#checking-that-code-stops).

What each executable prints is in `expected/`, and `expected/test.txt` holds the `test result:` line of each test executable without its time; the repository's tests compare against both.

See [Testing](../../../docs/en/guides/testing.md#checking-that-code-stops).

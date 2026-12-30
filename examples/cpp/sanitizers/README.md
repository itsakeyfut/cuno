# sanitizers

Tests run under AddressSanitizer and UndefinedBehaviorSanitizer, from a profile in `Cuno.toml`:

```toml
[profile.asan]
inherits = "dev"
sanitize = ["address", "undefined"]
```

```sh
cuno test                 # the tests, as usual
cuno test --profile asan  # the same tests, with both sanitizers
```

The `asan` profile's build has a directory of its own, so switching between the two rebuilds nothing. A wrong index into the ring's vector, or an overflowing sum, would stop the test that hit it, with the sanitizer's report in that test's output.

Not every compiler has both sanitizers: MSVC has no UndefinedBehaviorSanitizer, and MinGW's GCC on Windows has neither. There, `cuno test --profile asan` stops before building, with an error that names the compiler and the profile. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#running-with-sanitizers).

What each executable prints is in `expected/`, and `expected/test.txt` holds the `test result:` line of each test executable without its time; the repository's tests compare against both. `expected/test.asan.txt` holds the same for the `asan` profile, and `expected/test.asan.<compiler>.refused.txt` the error a compiler gives instead.

See [Testing](../../../docs/en/guides/testing.md#running-with-sanitizers).

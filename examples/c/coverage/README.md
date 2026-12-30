# coverage-c

Which lines of the package the tests ran, from a profile in `Cuno.toml`:

```toml
[profile.cov]
inherits = "dev"
coverage = true
```

```sh
cuno test --profile cov
```

After the test results, cuno prints the share of lines run, per file, and writes `target/cov/coverage/lcov.info` for CI services and editors. The tests here never give `grade` a score below 70, so its last `return` is not run, and the report shows it.

cuno picks each compiler's tools: `llvm-cov` for clang and clang-cl, `gcov` for GCC, and Visual Studio's `Microsoft.CodeCoverage.Console` for MSVC, which counts a line as run or not rather than how often. A compiler whose tools are missing stops before building, with an error saying which. See the [Testing guide](https://itsakeyfut.github.io/cuno/guides/testing.html#measuring-coverage).

What each executable prints is in `expected/`, and `expected/test.txt` holds the `test result:` line of each test executable without its time; the repository's tests compare against both. `expected/test.cov.txt` holds the results under the `cov` profile, and `expected/coverage.cov.txt` the report's lines (with a `.<compiler>` variant where a compiler counts differently).

See [Testing](../../../docs/en/guides/testing.md#measuring-coverage).

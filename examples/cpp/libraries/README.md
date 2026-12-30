# libraries

An executable using three libraries, one of each `[lib] kind`, through path dependencies: `shapes` is static, `greet` is shared and marks what its DLL exports with `GREET_API`, and `units` is header-only. Each library keeps its public headers in `include/`, which is what a package that depends on it can include; `Cuno.lock` records the graph.

```sh
cuno build
cuno check
cuno run
cuno tree
```

What the executable prints is in `expected/`, which the repository's tests compare against.

See [Building a library](../../../docs/en/guides/libraries.md#choosing-a-kind).

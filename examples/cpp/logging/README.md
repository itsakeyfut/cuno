# logging-cpp

A C++ program using spdlog from the recipe index: it logs at several levels to standard output, then raises the level so that a message below it is left out. The dependency was added with

```sh
cuno add spdlog
```

and the program is then built and run with

```sh
cuno run
```

spdlog is used header-only, with the copy of fmt it carries: cuno fetches its source on the first build and puts its headers on the include path, and nothing is built from it.

What the program prints is in `expected/`, which the repository's tests compare against. They fetch spdlog's source, so they are not run with the others; `cargo test --test examples logging -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

# entt-cpp

A C++ program using EnTT from the recipe index: it gives two entities a position, one of them a velocity too, moves every entity that has both by one step with a view, and prints where each one is. The dependency was added with

```sh
cuno add entt
```

and the program is then built and run with

```sh
cuno run
```

EnTT is header-only: cuno fetches its source on the first build and puts its `src` directory on the include path, and nothing is built from it. EnTT 4 requires C++20, which `Cuno.toml` asks for with `cxx-std`.

What the program prints is in `expected/`, which the repository's tests compare against. They fetch EnTT's source, so they are not run with the others; `cargo test --test examples entt -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

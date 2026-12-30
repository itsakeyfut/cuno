# json-cpp

A C++ program using nlohmann/json from the recipe index: it reads a JSON text, raises one value, adds to a list and a key, and prints the result. The dependency was added with

```sh
cuno add nlohmann_json
```

and the program is then built and run with

```sh
cuno run
```

nlohmann/json is header-only: cuno fetches its headers on the first build and puts their directory on the include path, and nothing is built from it.

What the program prints is in `expected/`, which the repository's tests compare against. They fetch nlohmann/json's headers, so they are not run with the others; `cargo test --test examples json -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

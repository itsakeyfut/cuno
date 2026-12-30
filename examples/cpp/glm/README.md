# glm-cpp

A C++ program using glm from the recipe index: it turns a vector a quarter turn with a rotation matrix and moves a point with a translation matrix. The dependency was added with

```sh
cuno add glm
```

and the program is then built and run with

```sh
cuno run
```

glm is header-only: cuno fetches its source on the first build and puts its directory on the include path, and nothing is built from it.

What the program prints is in `expected/`, which the repository's tests compare against. They fetch glm's source, so they are not run with the others; `cargo test --test examples glm -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

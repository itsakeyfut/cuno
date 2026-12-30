# box2d-c

A C program using Box2D from the recipe index: it drops a box onto the ground and checks that it comes to rest there. The dependency was added with

```sh
cuno add box2d
```

and the program is then built and run with

```sh
cuno run
```

On the first build cuno fetches Box2D's source, builds it as a shared library with the CMake and Ninja it pins, and copies it beside the program; later builds reuse it.

What the program prints is in `expected/`, which the repository's tests compare against. Building Box2D takes a while per compiler, so those tests are not run with the others; `cargo test --test examples box2d -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

# sdl3-cpp

A C++ program using SDL3 from the recipe index. The dependency was added with

```sh
cuno add sdl3
```

and the program is then built and run with

```sh
cuno run
```

On the first build cuno fetches SDL3's source, builds it with the CMake and Ninja it pins, and copies its DLL beside the program; later builds reuse it.

What the program prints is in `expected/`, which the repository's tests compare against. Building SDL3 takes minutes per compiler, so those tests are not run with the others; `cargo test --test examples sdl3 -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

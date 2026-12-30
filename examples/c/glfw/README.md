# glfw-c

A C program using GLFW from the recipe index. The dependency was added with

```sh
cuno add glfw
```

and the program is then built and run with

```sh
cuno run
```

On the first build cuno fetches GLFW's source, builds it as a shared library with the CMake and Ninja it pins, and copies it beside the program; later builds reuse it. On Linux, building GLFW needs the X11 and Wayland development packages its CMake looks for.

What the program prints is in `expected/`, which the repository's tests compare against. Building GLFW takes a while per compiler, so those tests are not run with the others; `cargo test --test examples glfw -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

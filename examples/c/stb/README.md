# stb-c

A C program using stb from the recipe index: it writes a small image as PNG with `stb_image_write.h`, reads it back with `stb_image.h`, all in memory, and checks that the pixels survived. The dependency was added with

```sh
cuno add stb
```

and the program is then built and run with

```sh
cuno run
```

stb is header-only: cuno fetches its source on the first build and puts its directory on the include path, and nothing is built from it. Each header's implementation is compiled where one source defines its `STB_*_IMPLEMENTATION` before including it, as `src/main.c` does. stb publishes no releases, so its version is the date of the commit the recipe takes.

What the program prints is in `expected/`, which the repository's tests compare against. They fetch stb's source, so they are not run with the others; `cargo test --test examples stb -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

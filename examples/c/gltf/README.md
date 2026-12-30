# gltf-c

A C program using tinygltf and stb from the recipe index: it loads `assets/triangle.gltf`, prints its meshes and nodes, and decodes the image its material uses with stb_image. The dependencies were added with

```sh
cuno add tinygltf
cuno add stb
```

and the program is then built and run with

```sh
cuno run
```

tinygltf v3 is C and has no build of its own: cuno compiles its source into a static library with the package's compiler and settings. It reads the scene and leaves images to the program, so stb decodes them beside it, and the two link together.

What the program prints is in `expected/`, which the repository's tests compare against. They fetch tinygltf and stb, so they are not run with the others; `cargo test --test examples gltf -- --ignored` runs them.

See [Dependencies and recipes](../../../docs/en/guides/dependencies.md#using-an-existing-library-through-a-recipe).

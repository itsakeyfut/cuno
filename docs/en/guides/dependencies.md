# Dependencies and recipes

This page shows how to add existing libraries such as SDL3, and cuno packages from Git, a URL or a local path, as dependencies and use them in your build.

## Two kinds of dependency

| Dependency | In `Cuno.toml` | What builds it |
|---|---|---|
| An existing library with a recipe (SDL3, GLFW and the like) | `sdl3 = "3.4"` (just a name and a version) | cuno, which calls CMake the way the recipe says |
| A cuno package (one with a `Cuno.toml`) | `mylib = { git = "...", tag = "v1.0" }` and the like | cuno itself |

In neither case do you need to write or install CMake ([dependencies.md](../specs/dependencies.md#policy-hybrid)).

## Using an existing library through a recipe

Pass just the name to add it ([commands.md](../specs/commands.md#cuno-add)).

```sh
cuno add glm
```

```text
      Adding glm v1.0.3 (index)
     Locking app v0.1.0
     Locking glm v1.0.3
```

Only the name and the version are written into `Cuno.toml`. As in Cargo, the version means "this version or any later compatible one" ([dependencies.md](../specs/dependencies.md#versions)).

```toml
[dependencies]
glm = "1.0.3"
```

- Recipes exist today for box2d, EnTT, GLFW, GLM, SDL3, stb and Vulkan. Recipes ship with cuno and are not fetched. New libraries arrive with cuno updates ([dependencies.md](../specs/dependencies.md#the-index-and-recipes)).
- To add a specific version, use `cuno add sdl3@3.4`.
- cuno pins the versions of the CMake and Ninja used to build recipes, and fetches them the first time they are needed. A CMake installed on your machine is not used. Libraries are built with the same compiler and the same C runtime as the package ([dependencies.md](../specs/dependencies.md#building)).

### Choosing features

Some recipes let you choose which features to build ([dependencies.md](../specs/dependencies.md#features-conditional-features)).

```toml
[dependencies]
sdl3 = { version = "3.4", features = ["vulkan"] }
```

A feature the recipe does not have is an error that lists the available features. None of the recipes shipped today has features yet.

### Using an installed library (Vulkan SDK and the like)

By default, libraries are built from source. To use an installed SDK, write `system = true`. Its location is found from the environment variable the recipe names (`VULKAN_SDK` for Vulkan) ([dependencies.md](../specs/dependencies.md#system-libraries-vulkan-sdk-etc)).

```toml
[dependencies]
vulkan = { version = "1.4", system = true }
```

## Using cuno packages

A cuno package with a `Cuno.toml` and a `[lib]` can be used from Git, a URL or a local path ([dependencies.md](../specs/dependencies.md#writing-dependencies)).

```sh
cuno add --git https://github.com/example/geom.git --tag v0.3.0
cuno add --url https://example.com/mylib-1.0.zip
cuno add --path ../local
```

```toml
[dependencies]
geom = { git = "https://github.com/example/geom.git", tag = "v0.3.0" }   # one of tag / rev / branch
mylib = { url = "https://example.com/mylib-1.0.zip" }                     # .zip / .tar.gz
local = { path = "../local" }
```

- The key must be the same as the package's `[package] name`. `cuno add` fetches the package first, then decides the name and writes it.
- A dependency package must have a `[lib]`. How to build a library will be covered by the page #736 writes.
- `url` accepts only `https://` and `file://`. Writing credentials, as in `https://user:token@...`, is an error, because the source is displayed and kept in `Cuno.lock` (same section).
- Adding `version = "0.3"` checks that the fetched package's version meets that requirement.

## `Cuno.lock`

The versions and commits of fetched dependencies (for a URL, a hash of the content) are recorded in `Cuno.lock`, next to `Cuno.toml`. Commit `Cuno.lock` to Git, so that everyone on the team and CI build with the same things ([dependencies.md](../specs/dependencies.md#cunolock)).

- As long as how a dependency is written in `Cuno.toml` does not change, cuno uses what is recorded. It does not follow a tag or branch that moves. To move to something newer, use `cuno update` ([dependencies.md](../specs/dependencies.md#when-sources-are-fetched-and-what-is-used)).
- `Cuno.lock` is written by cuno. Do not edit it by hand.

## Viewing, updating and removing dependencies

```sh
cuno tree           # how dependencies connect, and their licenses
cuno update         # fetch every dependency again and rewrite Cuno.lock
cuno update glm     # only glm and what it depends on
cuno remove glm     # remove it from Cuno.toml and Cuno.lock
```

```text
app v0.1.0
└── glm v1.0.3 (index) MIT
```

The end of each line of `cuno tree` is the dependency's license ([commands.md](../specs/commands.md#cuno-tree)).

## CI and working offline

```sh
cuno build --locked   # error if Cuno.lock would need rewriting (for CI)
cuno fetch            # only fetch dependencies; run before working offline
cuno build --offline  # do not use the network; error if something is not in the cache
```

`--locked` and `--offline` can be used with `build`, `run`, `check`, `test` and `lint`, and with `fetch` and `tree` ([commands.md](../specs/commands.md#available-for-build-commands-and-lint-build--run--check--test--lint)). To keep dependency sources in the repository, use `cuno vendor`. How to use it will be covered by the page #738 writes.

## License warnings

During a build, cuno warns when an LGPL library is linked statically, and when a GPL or AGPL library is linked. The build does not stop. When you distribute, check what the license requires ([dependencies.md](../specs/dependencies.md#linking)).

## Planned

- Per-dependency linking (`link = "dynamic"`), and `default-features`, `optional` and `package`: Planned (no date set, [dependencies.md](../specs/dependencies.md#linking)). For now, writing them is an error.
- More recipes (Dear ImGui, SDL extensions such as SDL_image, fmt, zlib and others): Planned (from M9 on, about five per milestone; [roadmap.md](../roadmap.md#recipe-candidates)).
- A binary cache that reuses built libraries across machines, and a public package service: Planned (no date set, [dependencies.md](../specs/dependencies.md#binary-cache)).

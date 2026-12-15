# Dependencies and recipes

Classic libraries like SDL3 and GLM, cuno packages from Git, a URL or your own disk: each one is a single line in `Cuno.toml`. This page shows how to add them, and how to keep them in check once they're in.

## Two kinds of dependency

| Dependency | In `Cuno.toml` | What builds it |
|---|---|---|
| An existing library with a recipe (SDL3, GLFW and the like) | `sdl3 = "3.4"` (just a name and a version) | cuno, which calls CMake the way the recipe says |
| A cuno package (one with a `Cuno.toml`) | `mylib = { git = "...", tag = "v1.0" }` and the like | cuno itself |

Either way, you never write CMake and you never install it ([Dependencies specification](../specs/dependencies.md#policy-hybrid)).

## Using an existing library through a recipe

Want GLM? In CMake, you probably reached for FetchContent and wrote something like this:

```cmake
include(FetchContent)
FetchContent_Declare(glm
  GIT_REPOSITORY https://github.com/g-truc/glm.git
  GIT_TAG 1.0.3)
FetchContent_MakeAvailable(glm)
target_link_libraries(app PRIVATE glm::glm)
```

In cuno, you just name it ([Commands specification](../specs/commands.md#cuno-add)):

```sh
cuno add glm
```

```text
    Fetching glm (https://github.com/g-truc/glm/archive/refs/tags/1.0.3.tar.gz)
      Adding glm v1.0.3 (index)
     Locking app v0.1.0
     Locking glm v1.0.3
```

That's it. Include paths and linking are cuno's problem now, not yours. The `Fetching` line shows up only the first time a source is fetched; after that it comes from the cache in the cuno home directory ([Dependencies specification](../specs/dependencies.md#fetching-and-the-cache)).

All that lands in `Cuno.toml` is a name and a version. Just like Cargo, the version means "this version or any later compatible one" ([Dependencies specification](../specs/dependencies.md#versions)).

```toml
[dependencies]
glm = "1.0.3"
```

- Recipes ship today for box2d, Catch2, Dear ImGui, EnTT, GLFW, GLM, GoogleTest, nlohmann/json, SDL3, spdlog, stb, tinygltf and Vulkan. They come bundled with cuno, so nothing is fetched to read them, and new libraries arrive with cuno updates ([Dependencies specification](../specs/dependencies.md#the-index-and-recipes)).
- Need a specific version? `cuno add sdl3@3.4`.
- Some recipes have features. For Dear ImGui, pick your backends with features (`glfw`, `sdl3`, `vulkan`), and the libraries those backends need are pulled in automatically. `vulkan` uses the installed Vulkan SDK ([Dependencies specification](../specs/dependencies.md#features-conditional-features)).

  ```toml
  [dependencies]
  imgui = { version = "1", features = ["glfw", "vulkan"] }
  ```
- cuno pins the CMake and Ninja it builds recipes with, and fetches them the first time they're needed. Whatever CMake is on your machine stays out of it, so "works with my CMake version" stops being a thing. Libraries are built with the same compiler and the same C runtime as your package (`/MD`, `/MT` and so on, on Windows), so no more hand-matching runtimes between your code and its dependencies ([Dependencies specification](../specs/dependencies.md#building)).
- Once a recipe library is built, it lives in the cuno home directory and is reused by your other projects and even after `cuno clean` (same section).

### Using an installed library (Vulkan SDK and the like)

By default, recipe dependencies are built from source. Want the installed one instead? Write `system = true`. cuno finds it through the environment variable the recipe names (`VULKAN_SDK` for Vulkan) ([Dependencies specification](../specs/dependencies.md#system-libraries-vulkan-sdk-etc)).

The Vulkan recipe only uses the SDK's headers and libraries; it never builds from source. Forget `system = true` and you get an error that shows you exactly what to write.

```toml
[dependencies]
vulkan = { version = "1.4", system = true }
```

## Using cuno packages

Any cuno package with a `Cuno.toml` and a `[lib]` works as a dependency, whether it lives in Git, behind a URL or on a local path ([Dependencies specification](../specs/dependencies.md#writing-dependencies)).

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

- The key must match the package's `[package] name`. `cuno add` fetches the package first and writes the right name for you, so let the command do it.
- A dependency package must have a `[lib]`. How to make one: [Building a library](libraries.md).
- `url` accepts only `https://` and `file://`. Credentials, as in `https://user:token@...`, are an error, because the source is displayed and kept in `Cuno.lock` (same section).
- Add `version = "0.3"` and cuno checks that the fetched package's version meets it.

## `Cuno.lock`

"It built fine on my machine, but CI fetched a different version." `Cuno.lock` is what kills that bug. The versions and commits of fetched dependencies (for a URL, a hash of the content) are recorded in `Cuno.lock`, next to `Cuno.toml`. Commit `Cuno.lock` to Git, and everyone on the team and CI build with exactly the same things ([Dependencies specification](../specs/dependencies.md#cunolock)).

- As long as a dependency's entry in `Cuno.toml` doesn't change, cuno uses what is recorded. A tag or branch that moves is not followed. Ready for something newer? `cuno update` ([Dependencies specification](../specs/dependencies.md#when-sources-are-fetched-and-what-is-used)).
- cuno writes `Cuno.lock`. You never need to edit it by hand.

## Viewing, updating and removing dependencies

Inspect, update, remove: one command each.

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

Each line of `cuno tree` ends with the dependency's license, so you see what you're shipping at a glance ([Commands specification](../specs/commands.md#cuno-tree)).

## CI and working offline

`--locked` for CI, `--offline` for the train. One flag each.

```sh
cuno build --locked   # error if Cuno.lock would need rewriting (for CI)
cuno fetch            # only fetch dependencies; run before working offline
cuno build --offline  # do not use the network; error if something is not in the cache
```

`--locked` and `--offline` work with `build`, `run`, `check`, `test` and `lint`, and with `fetch` and `tree` ([Commands specification](../specs/commands.md#available-for-build-commands-and-lint-build--run--check--test--lint)). Want the dependency sources in your repository? That's `cuno vendor`, covered in [vendor](vendoring.md).

## License warnings

Finding out the night before release that you've been linking a GPL library is no fun, so cuno tells you on every build. It warns when an LGPL library is linked statically, and when a GPL or AGPL library is linked. The build keeps going. Before you distribute, check what the license asks of you ([Dependencies specification](../specs/dependencies.md#linking)).

## Planned

- Per-dependency linking (`link = "dynamic"`), and `default-features`, `optional` and `package`: Planned (no date set, [Dependencies specification](../specs/dependencies.md#linking), [Configuration files specification](../specs/manifest.md#items-not-implemented)). For now, writing them is an error.
- More recipes (SDL extensions such as SDL_image, fmt, zlib and others): Planned (about five per milestone; [roadmap](../roadmap.md#recipe-candidates)).
- A binary cache that reuses built libraries across machines, and a public package service: Planned (no date set, [Dependencies specification](../specs/dependencies.md#binary-cache)).

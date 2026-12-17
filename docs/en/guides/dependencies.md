# Dependencies and recipes

This page covers how to add existing libraries such as SDL3 and GLM, and cuno packages from Git, a URL or a local path, as dependencies, and how to manage them once added. Either kind is one line in `[dependencies]` in `Cuno.toml`.

## Two kinds of dependency

| Dependency | In `Cuno.toml` | What builds it |
|---|---|---|
| An existing library with a recipe (SDL3, GLFW and the like) | `sdl3 = "3.4"` (just a name and a version) | cuno, which calls CMake the way the recipe says |
| A cuno package (one with a `Cuno.toml`) | `mylib = { git = "...", tag = "v1.0" }` and the like | cuno itself |

Either way, there is no need to write CMake or install it ([Dependencies specification](../specs/dependencies.md#policy-hybrid)).

## Using an existing library through a recipe

To use GLM in CMake, you write something like this with FetchContent, for example.

```cmake
include(FetchContent)
FetchContent_Declare(glm
  GIT_REPOSITORY https://github.com/g-truc/glm.git
  GIT_TAG 1.0.3)
FetchContent_MakeAvailable(glm)
target_link_libraries(app PRIVATE glm::glm)
```

In cuno, you pass the name to `cuno add` ([Commands specification](../specs/commands.md#cuno-add)).

```sh
cuno add glm
```

```text
    Fetching glm (https://github.com/g-truc/glm/archive/refs/tags/1.0.3.tar.gz)
      Adding glm v1.0.3 (index)
     Locking app v0.1.0
     Locking glm v1.0.3
```

cuno sets up the include paths and linking. The `Fetching` line is printed only the first time a source is fetched. What is fetched is cached in the cuno home directory ([Dependencies specification](../specs/dependencies.md#fetching-and-the-cache)).

Only a name and a version are written in `Cuno.toml`. As in Cargo, the version means "this version or any later compatible one" ([Dependencies specification](../specs/dependencies.md#versions)).

```toml
[dependencies]
glm = "1.0.3"
```

- Recipes ship today for box2d, Catch2, Dear ImGui, EnTT, GLFW, GLM, GoogleTest, nlohmann/json, SDL3, spdlog, stb, tinygltf and Vulkan. They come bundled with cuno, so nothing is fetched to read them, and new libraries arrive with cuno updates ([Dependencies specification](../specs/dependencies.md#the-index-and-recipes)).
- To add a specific version, write `cuno add sdl3@3.4`, for example.
- Some recipes have features. For Dear ImGui, choose the backends to use with features (`glfw`, `sdl3`, `vulkan`). The libraries the chosen backends use are added as dependencies automatically. `vulkan` uses the installed Vulkan SDK ([Dependencies specification](../specs/dependencies.md#features-conditional-features)).

  ```toml
  [dependencies]
  imgui = { version = "1", features = ["glfw", "vulkan"] }
  ```
- cuno pins the CMake and Ninja it builds recipes with, and fetches them the first time they're needed. A CMake installed on your machine is not used, so a different CMake version on each machine does not change the build. Libraries are built with the same compiler and the same C runtime as the package (`/MD`, `/MT` and so on, on Windows), so there is no need to match runtimes yourself ([Dependencies specification](../specs/dependencies.md#building)).
- Once a recipe library is built, it lives in the cuno home directory and is reused by other projects and after `cuno clean` (same section).

### Using an installed library (Vulkan SDK and the like)

By default, recipe dependencies are built from source. To use the installed one, write `system = true`. cuno finds it through the environment variable the recipe names (`VULKAN_SDK` for Vulkan) ([Dependencies specification](../specs/dependencies.md#system-libraries-vulkan-sdk-etc)).

The Vulkan recipe only uses the SDK's headers and libraries; it never builds from source. Leaving out `system = true` is an error, which shows what to write.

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

- The key must match the package's `[package] name`. `cuno add` fetches the package before deciding the name it writes, so using the command avoids mistakes.
- A dependency package must have a `[lib]`. How to make one: [Building a library](libraries.md).
- `url` accepts only `https://` and `file://`. Credentials, as in `https://user:token@...`, are an error, because the source is displayed and kept in `Cuno.lock` (same section).
- Add `version = "0.3"` and cuno checks that the fetched package's version meets it.

## `Cuno.lock`

`Cuno.lock` keeps machines and CI from fetching different versions of a dependency. The versions and commits of fetched dependencies (for a URL, a hash of the content) are recorded in `Cuno.lock`, next to `Cuno.toml`. Commit `Cuno.lock` to Git, and everyone on the team and CI build with the same things ([Dependencies specification](../specs/dependencies.md#cunolock)).

- As long as a dependency's entry in `Cuno.toml` doesn't change, cuno uses what is recorded. A tag or branch that moves is not followed. To move to something newer, run `cuno update` ([Dependencies specification](../specs/dependencies.md#when-sources-are-fetched-and-what-is-used)).
- cuno writes `Cuno.lock`. You never need to edit it by hand.

## Viewing, updating and removing dependencies

Use these commands to view, update and remove dependencies.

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

Each line of `cuno tree` ends with the dependency's license, so you can check what you are including before distributing ([Commands specification](../specs/commands.md#cuno-tree)).

## CI and working offline

Add `--locked` in CI, and `--offline` when working without a network connection.

```sh
cuno build --locked   # error if Cuno.lock would need rewriting (for CI)
cuno fetch            # only fetch dependencies; run before working offline
cuno build --offline  # do not use the network; error if something is not in the cache
```

`--locked` and `--offline` work with `build`, `run`, `check`, `test` and `lint`, and with `fetch` and `tree` ([Commands specification](../specs/commands.md#available-for-build-commands-and-lint-build--run--check--test--lint)). To keep the dependency sources in your repository, use `cuno vendor`. How to use it is covered in [vendor](vendoring.md).

## License warnings

When a dependency's license puts conditions on distribution, cuno warns on every build. It warns when an LGPL library is linked statically, and when a GPL or AGPL library is linked. The build keeps going. When you distribute, check what the license requires ([Dependencies specification](../specs/dependencies.md#linking)).

## Planned

- Per-dependency linking (`link = "dynamic"`), and `default-features`, `optional` and `package`: Planned (no date set, [Dependencies specification](../specs/dependencies.md#linking), [Configuration files specification](../specs/manifest.md#items-not-implemented)). For now, writing them is an error.
- More recipes (SDL extensions such as SDL_image, fmt, zlib and others): Planned (about five per milestone; [roadmap](../roadmap.md#recipe-candidates)).
- A binary cache that reuses built libraries across machines, and a public package service: Planned (no date set, [Dependencies specification](../specs/dependencies.md#binary-cache)).

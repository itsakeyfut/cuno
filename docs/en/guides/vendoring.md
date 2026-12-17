# vendor

This page covers how to use `cuno vendor` to keep dependency sources in the repository (vendor them) and build with no fetching and no network, and how to handle vendored sources.

## Copying dependencies into the repository

With CMake, you might, for example, put libraries in `third_party/` as Git submodules and load them from CMake:

```sh
git submodule add https://github.com/g-truc/glm.git third_party/glm
```

```cmake
add_subdirectory(third_party/glm)
target_link_libraries(app PRIVATE glm::glm)
```

In cuno, `cuno vendor` copies the dependencies written in `Cuno.toml` as they are:

```sh
cuno vendor
```

```text
   Vendoring glm v1.0.3 (index)
warning: .cuno/config.toml is ignored by Git, so a clone will fetch its dependencies rather than use vendor/
help: commit it with git add -f .cuno/config.toml
```

`cuno vendor` fetches the dependencies, copies their sources into `vendor/<name>-<version>/`, and writes these lines to `.cuno/config.toml` ([Commands specification](../specs/commands.md#cuno-vendor), [Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)):

```toml
[vendor]
dir = "vendor"
```

With this in place, the build fetches nothing and uses the versions recorded in `Cuno.lock` from `vendor/`. Neither how `Cuno.toml` is written nor the build commands change.

## What to commit

To build on other machines without fetching too, commit these three ([Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)):

- `vendor/`
- `Cuno.lock`
- `.cuno/config.toml`

The `.gitignore` that `cuno new` writes ignores `.cuno/`, so `.cuno/config.toml` is not committed as it is. The warning above is there to keep it from being left out. Add it with `git add -f .cuno/config.toml`.

```sh
git add vendor Cuno.lock
git add -f .cuno/config.toml
```

## What is copied and what is not

| Dependency | Copied |
|---|---|
| cuno packages from Git and URL | Copied |
| Libraries built from recipes | Their sources are copied |
| `path` dependencies | Not copied (they are already in the repository or on the machine) |
| Installed ones (`system = true`) | Not copied |
| CMake and Ninja used to build recipes | Not copied. Kept per machine in the cuno home directory |

([Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository))

- `.git`, `.gitignore` and `.gitattributes` inside the copied sources are not copied. `* -text` is written to `vendor/.gitattributes` so that Git does not rewrite line endings.
- CMake and Ninja can be fetched ahead of time with `cuno fetch` while a network is available ([Commands specification](../specs/commands.md#cuno-fetch)).

## Modifying vendored sources

To make a fix in a library, you can edit the sources inside `vendor/` directly. The build uses the edited sources, and rebuilds only what reads the edited files ([Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)).

cuno does not silently overwrite an edited copy. Running `cuno vendor` again while an edited copy exists is an error instead of an overwrite (exit code 3).

```text
error: vendor/glm-1.0.3 has changes cuno vendor would overwrite
help: move the changes elsewhere, or remove vendor/glm-1.0.3
```

cuno finds edits by comparing against the file contents it recorded when it made the copy. Added and deleted files count as edits too.

## When dependencies change

`cuno add`, `cuno remove` and `cuno update` still fetch and rewrite `Cuno.toml` and `Cuno.lock` when dependencies are vendored. Until `cuno vendor` is run again, the build fails with this error, so a stale copy is never built ([Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)):

```text
error: `glm` v1.0.2 is not in vendor/
 --> Cuno.toml:7:1
help: run cuno vendor to copy it
```

`cuno vendor` recopies what `Cuno.lock` says and removes copies nothing uses anymore. An unused copy that has been edited is not removed; instead, it is the "would overwrite" error above. Move the changes you want to keep, or delete that copy yourself, then run it again. If `vendor/` holds a directory that `cuno vendor` did not copy, cuno leaves it untouched and reports an error.

## Working offline without vendoring

To work offline only on your own machine, without dependencies in the repository, vendor is not needed. These two commands are enough ([Dependencies and recipes](dependencies.md)):

```sh
cuno fetch            # fetch dependencies while a network is available
cuno build --offline  # build without using the network
```

## Planned

- A cache that shares built dependencies across a team or CI: Planned (no date set, [Dependencies specification](../specs/dependencies.md#binary-cache)).

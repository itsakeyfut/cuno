# vendor

Want your dependency sources in the repository (vendored), so builds need no fetching and no network? Run `cuno vendor` once. This page shows how, and how to live with vendored sources afterwards.

## Copying dependencies into the repository

Until now, you may have parked libraries in `third_party/` as Git submodules and wired them into CMake by hand:

```sh
git submodule add https://github.com/g-truc/glm.git third_party/glm
```

```cmake
add_subdirectory(third_party/glm)
target_link_libraries(app PRIVATE glm::glm)
```

With cuno, the dependencies already in your `Cuno.toml` get copied as they are:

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

From then on, the build fetches nothing and takes the versions recorded in `Cuno.lock` straight from `vendor/`. Your `Cuno.toml` stays the same, and so do your build commands.

## What to commit

To build on other machines without fetching too, commit these three ([Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)):

- `vendor/`
- `Cuno.lock`
- `.cuno/config.toml`

The `.gitignore` that `cuno new` writes ignores `.cuno/`, so `.cuno/config.toml` won't be committed on its own. That's exactly what the warning above is there to catch. Add it with `git add -f .cuno/config.toml`.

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

- `.git`, `.gitignore` and `.gitattributes` inside the copied sources are left behind. `* -text` goes into `vendor/.gitattributes`, so Git never rewrites line endings.
- Grab CMake and Ninja ahead of time with `cuno fetch` while you still have a network ([Commands specification](../specs/commands.md#cuno-fetch)).

## Modifying vendored sources

Need to patch a library? Go ahead and edit the sources inside `vendor/`. The build uses your edits, and rebuilds only what reads the files you touched ([Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)).

With a hand-copied `third_party/`, it's easy to lose track of what you changed. cuno never silently overwrites an edited copy: run `cuno vendor` again while one exists, and it stops with an error instead (exit code 3).

```text
error: vendor/glm-1.0.3 has changes cuno vendor would overwrite
help: move the changes elsewhere, or remove vendor/glm-1.0.3
```

cuno spots edits by comparing against the file contents it recorded when it made the copy. Added and deleted files count as edits too.

## When dependencies change

`cuno add`, `cuno remove` and `cuno update` still fetch and rewrite `Cuno.toml` and `Cuno.lock` when dependencies are vendored. Until you run `cuno vendor` again, the build fails with this error, so you never build against a stale copy without knowing it ([Dependencies specification](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)):

```text
error: `glm` v1.0.2 is not in vendor/
 --> Cuno.toml:7:1
help: run cuno vendor to copy it
```

`cuno vendor` recopies what `Cuno.lock` says and removes copies nothing uses anymore. An unused copy that you edited isn't removed either: you get the "would overwrite" error above. Move the changes you want to keep, or delete that copy yourself, then run it again. And if `vendor/` holds a directory that `cuno vendor` didn't create, cuno leaves it alone and stops with an error.

## Working offline without vendoring

Just want to work offline on your own machine, without dependencies in the repository? You don't need vendor. Two commands do it ([Dependencies and recipes](dependencies.md)):

```sh
cuno fetch            # fetch dependencies while a network is available
cuno build --offline  # build without using the network
```

## Planned

- A cache that shares built dependencies across a team or CI: Planned (no date set, [Dependencies specification](../specs/dependencies.md#binary-cache)).

# vendor

This page shows how to keep dependency sources in the repository (vendor them) and build without fetching and without a network.

## Copying dependencies into the repository

```sh
cuno vendor
```

```text
   Vendoring glm v1.0.3 (index)
warning: .cuno/config.toml is ignored by Git, so a clone will fetch its dependencies rather than use vendor/
help: commit it with git add -f .cuno/config.toml
```

`cuno vendor` fetches the dependencies, copies their sources into `vendor/<name>-<version>/`, and writes the following lines to `.cuno/config.toml` ([commands.md](../specs/commands.md#cuno-vendor), [dependencies.md](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)).

```toml
[vendor]
dir = "vendor"
```

With this in place, the build fetches no dependencies and uses the versions recorded in `Cuno.lock` from `vendor/`.

## What to commit

To build on other machines without fetching as well, commit the following three ([dependencies.md](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)).

- `vendor/`
- `Cuno.lock`
- `.cuno/config.toml`

The `.gitignore` that `cuno new` writes ignores `.cuno/`, so `.cuno/config.toml` is not committed as things stand. That is what the warning above is for. Add it with `git add -f .cuno/config.toml`.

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

([dependencies.md](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository))

- `.git`, `.gitignore` and `.gitattributes` inside the copied sources are not copied. `* -text` is written to `vendor/.gitattributes` so that Git does not rewrite line endings.
- CMake and Ninja can be fetched beforehand with `cuno fetch` while a network is available ([commands.md](../specs/commands.md#cuno-fetch)).

## Modifying vendored sources

You may edit the sources inside `vendor/`. The build uses the edited sources, and rebuilds only what reads the edited files ([dependencies.md](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)).

Running `cuno vendor` again while an edited copy exists fails with an error instead of overwriting it (exit code 3).

```text
error: vendor/glm-1.0.3 has changes cuno vendor would overwrite
help: move the changes elsewhere, or remove vendor/glm-1.0.3
```

cuno finds edits by comparing against the file contents recorded when it copied them. Added and deleted files also count as edits.

## When dependencies change

`cuno add`, `cuno remove` and `cuno update` fetch and rewrite `Cuno.toml` and `Cuno.lock` even when dependencies are vendored. Until `cuno vendor` is run again after that, the build fails with the following error ([dependencies.md](../specs/dependencies.md#vendor-dependencies-kept-in-the-repository)).

```text
error: `glm` v1.0.2 is not in vendor/
 --> Cuno.toml:7:1
help: run cuno vendor to copy it
```

`cuno vendor` copies again as `Cuno.lock` says and removes copies no longer used. A copy no longer used that has been edited is not removed either: it gives the "would overwrite" error above. Move the changes you want to keep, or remove that copy yourself, and run it again. If `vendor/` contains a directory that `cuno vendor` did not copy, it leaves it untouched and fails with an error.

## Working offline without vendoring

To work offline only on your own machine, without keeping dependencies in the repository, you do not need vendor ([Dependencies and recipes](dependencies.md)).

```sh
cuno fetch            # fetch dependencies while a network is available
cuno build --offline  # build without using the network
```

## Planned

- A cache that shares built dependencies across a team or CI: Planned (no date set, [dependencies.md](../specs/dependencies.md#binary-cache)).

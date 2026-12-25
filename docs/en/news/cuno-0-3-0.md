# cuno 0.3.0

*2026-12-01* `Release`

![cuno 0.3.0](../../../assets/news/thumbnail.svg)

Would you like to reuse a library you wrote in your other projects too, without any fuss? With 0.3.0, you can!

With 0.2.0 I said "libraries are next", and this is that release. A cuno package can now be a **library**, and it can **depend on other packages**. A dependency can live in a local directory, in Git, or at a URL.

When you build something in C/C++, I think the most tedious part is adding a library. You fetch the source, find out how to build it, set up the include path and the library path, line up the versions... 0.3.0 is the foundation for turning all of that into a single line: `cuno add`.

## Building a library

`cuno new --lib` creates a library package. For an existing directory, use `cuno init --lib`.

```sh
cuno new --lib mathlib
```

<video src="../../../assets/news/cuno-0-3-0/new-lib.webm" autoplay loop muted playsinline></video>

It creates the following files. It does not create a `main`.

| File | Contents |
|---|---|
| `Cuno.toml` | `[package]`, and `[lib]` with `kind = "static"` |
| `include/mathlib/mathlib.h` | Declarations of the public functions (with `<NAME>_API`) |
| `src/mathlib.cpp` (`.c` for C) | Their implementation, and in-source tests |
| `tests/mathlib.cpp` (`.c` for C) | A test that reads only the public header, with `#include <mathlib/mathlib.h>`, and calls it |
| `.gitignore` | Same as `cuno new` |

Right after it is created, `cuno build`, `cuno fmt --check`, `cuno lint` and `cuno test` pass without warnings on every compiler. A name that would break the generated code, such as a C or C++ keyword (`int`, `class`), `std`, `main`, or a name starting with `cuno`, is an error, and nothing is created.

### `[lib]`

```toml
[package]
name = "mathlib"
version = "0.1.0"
lang = "c++"
edition = "c++20"

[lib]
kind = "static"
```

| Key | Default | Accepted values |
|---|---|---|
| `kind` | `"static"` | `"static"`, `"shared"`, `"header-only"` |
| `public-headers` | `["include"]` | An array of public header directories (paths relative to the package root) |

- `static`: a static library. It is built into the executables that use it.
- `shared`: a shared library (on Windows, a `.dll` and the import library used for linking). It is loaded at run time.
- `header-only`: a library made of headers only. Compiling it produces nothing. If `src/` contains package body sources, it is an error.

If you write only `[lib]`, everything takes its default value. `public-headers` takes directories under the package. The root itself and anything outside it cannot be written. `sources` is reserved as a name only, and cannot be written yet in 0.3.0.

The library's contents are the package body (the sources in `src/` other than the entry files). The executables and tests of the same package link the body's objects directly, as before. The library is built for other packages that depend on it.

### Output files, and the tools that make them

| | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| Tool that makes `static` | `lib.exe` | `llvm-lib` | `llvm-lib` | `ar` |
| `static` file | `<name>.lib` | `<name>.lib` | `<name>.lib` | `lib<name>.a` |
| `shared` files | `<name>.dll` and import `<name>.lib` | Same | Same | `<name>.dll` and import `lib<name>.dll.a` |

The tool is taken from the same directory as the selected compiler. Static libraries and import libraries go in `target/<profile>/lib/`, and DLLs go in `target/<profile>/`, next to the executables. Because the DLL sits next to the executable, `cuno run` works as it is.

### Public functions: `<NAME>_API`

Mark the functions and variables you expose with the `<NAME>_API` macro that cuno provides. `<NAME>` is the package name in upper case, with `-` replaced by `_` (`MY_LIB_API` for `my-lib`).

```cpp
#pragma once

namespace mathlib {

MATHLIB_API int add(int a, int b);

} // namespace mathlib
```

cuno switches what this macro expands to depending on the situation. There is no need to write `__declspec(dllexport)` and `__declspec(dllimport)` yourself and switch them with `#ifdef`.

| Situation | What `<NAME>_API` expands to |
|---|---|
| Compiling a `shared` library itself | `__declspec(dllexport)` |
| Compiling a package that uses a `shared` library | `__declspec(dllimport)` |
| `static` and `header-only` | Empty |

You only change `kind`, and the source stays the same. If you write `<NAME>_API` in `defines` yourself, it collides with the one cuno defines, so it is an error.

If a `shared` library exposes nothing (no declaration is marked with `<NAME>_API`), MSVC does not create an import library. cuno reports this as a link failure that says nothing is exposed and tells you to add `<NAME>_API`.

## Using a library

On the side that uses the library, add the dependency with `cuno add`.

```sh
cuno add --path ../mathlib
```

<video src="../../../assets/news/cuno-0-3-0/add-path.webm" autoplay loop muted playsinline></video>

`[dependencies]` is written to `Cuno.toml`, and what is used is recorded in `Cuno.lock`. After that, just write `#include <mathlib/mathlib.h>` as usual and `cuno run`.

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-3-0/run.webm" autoplay loop muted playsinline></video>

`cuno tree` shows how your dependencies fit together.

```sh
cuno tree
```

<video src="../../../assets/news/cuno-0-3-0/tree.webm" autoplay loop muted playsinline></video>

## Writing `[dependencies]`

A dependency can come from a local directory, Git, or a URL.

```toml
[dependencies]
local = { path = "../local" }                                            # local package
fmt = { git = "https://github.com/example/fmt.git", tag = "v1.2.0" }    # Git
mylib = { url = "https://example.com/mylib-1.0.zip" }                   # archive
geom = { git = "https://github.com/example/geom.git", version = "0.3" } # with a version requirement
```

| Key | Accepted values |
|---|---|
| `path` | The path of a local package. Relative to the directory of this `Cuno.toml`, or absolute |
| `git` | The URL of a Git repository |
| `tag` / `rev` / `branch` | What to check out for `git`. Only one of them (`rev` is a commit). Without any, the remote's default branch |
| `url` | The URL of a `.zip` or `.tar.gz`. Only `https://` or `file://` |
| `version` | A requirement the fetched package's version must meet (`"0.3"` means at least 0.3 and below 0.4) |

- Write only one source (`git`, `url` or `path`).
- The key's name must be the same as the fetched package's `[package] name`. If it differs, it is an error.
- A dependency package must have `[lib]`. A dependency's executables and tests are not built.
- `version` is written the same way as in Cargo, and it is checked for `path` dependencies too.
- The keys `link`, `features` and `system`, and a dependency written with only `version` and no source, are for the next version (the recipe index), and cannot be written yet in 0.3.0.

### How dependencies are built

Dependency packages are built in the same build as the package that uses them, inside the same output directory. Dependencies of dependencies are built first.

| Setting | Where it comes from |
|---|---|
| `lang`, `edition`, `defines`, `include-dirs`, `warnings`, `warnings-as-errors`, `flags`, `links`, `lib-dirs`, `link-flags`, `[lib]` | The dependency's own `Cuno.toml` |
| The compiler, the profile (`opt-level`, `debug-info`, `debug-assertions`, `lto`), `runtime`, `exceptions`, `rtti` | The package that uses it (the root) |

- The root's `defines` and `include-dirs` are not passed to dependencies.
- If a dependency writes a `runtime`, `exceptions` or `rtti` that differs from the root's, cuno warns that the root's value overrides it.
- The dependency's public header directories are added to the include path of the package that uses it (the dependency's `src/` is not).
- When you use a static library dependency that contains C++ code, cuno links the C++ runtime too, even for a C-only package.
- `compile_commands.json`, `cuno lint` and `cuno doctor` also use the same dependency include paths and defines as the build. Dependency sources are not covered by `cuno fmt` and `cuno lint`.

Library versions are unified to **one version per library across the whole dependency graph**. In C/C++, linking two versions of the same library together makes their symbols collide. If dependencies with the same name point at different sources or different commits, cuno reports an error that shows which package asks for what.

### `Cuno.lock`

`Cuno.lock` is a file cuno writes next to `Cuno.toml`. **Commit it to Git.** The same things are then used on every machine, whenever you build.

```toml
# This file is generated by cuno. Do not edit it by hand.
version = 1

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["fmt", "mylib"]

[[package]]
name = "fmt"
version = "1.2.0"
git = "https://github.com/example/fmt.git"
tag = "v1.2.0"
commit = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"

[[package]]
name = "mylib"
version = "1.0.0"
dependencies = ["fmt"]
url = "https://example.com/mylib-1.0.zip"
sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
```

- A Git dependency records the fetched commit. Even if the tag or branch moves, the recorded commit keeps being used until `Cuno.lock` is rewritten.
- A URL dependency records the SHA-256 of the fetched archive, and from then on checks against that value. If the contents have changed, it is an error that tells you to run `cuno update <name>`. **You no longer need to look up hashes and write them yourself.**
- A `path` dependency records only the path (changes to its contents are tracked by the build, as sources).

If a dependency is written in `Cuno.toml` the same way as it is recorded in `Cuno.lock`, the recorded one is used. Only dependencies whose entry changed, and newly added ones, are fetched, and `Cuno.lock` is rewritten. cuno then prints `Locking` (`Removing` for removed ones).

### Where sources are fetched to

Fetched sources are placed in `sources/` in the cuno home directory and shared by all projects.

- Git dependencies are fetched with the `git` on your machine. Authentication, proxies and certificates follow your git configuration. cuno never stops to wait for credentials; when input would be needed, the fetch fails.
- URL dependencies are fetched with `curl` and extracted with Windows' `tar`. The extracted files get the time of extraction as their timestamps.
- Fetched sources are never modified. Git files are checked out exactly as committed, regardless of your line-ending settings.

## Commands for dependencies

| Command | What it does |
|---|---|
| `cuno add` | Adds a dependency, fetches it, and records it in `Cuno.lock` |
| `cuno remove <name>...` | Removes dependencies, and brings `Cuno.lock` in line |
| `cuno update [name]` | Fetches again without using the records, and refreshes `Cuno.lock` |
| `cuno tree` | Shows the dependency graph |
| `cuno fetch` | Fetches dependencies and writes `Cuno.lock` (does not build) |

### `cuno add`

| Option | Meaning |
|---|---|
| `--path <path>` | From a local package |
| `--git <URL>` | From a Git repository |
| `--tag <tag>` / `--rev <commit>` / `--branch <branch>` | What to check out for `--git` (only one of them) |
| `--url <URL>` | From an archive |
| `--version <condition>` | Adds a version requirement |
| `--offline` | Does not use the network |

- One of `--path`, `--git` or `--url` is required.
- The dependency's name is taken from the fetched package's name.
- If a dependency with the same name already exists, only its source keys are replaced (cuno prints `Replacing`).
- The other lines, comments, ordering and line endings of `Cuno.toml` are kept as they are.
- If fetching or resolution fails, neither `Cuno.toml` nor `Cuno.lock` is rewritten.

### `cuno update`

Without a name, it fetches all dependencies again; with a name, that dependency and the dependencies reachable from it. It records the current commit of a tag or branch and the current contents of a URL, and prints what changed as `Updating <name> <previous> -> <new record>`.

### `cuno tree`

```
app v0.1.0
├── fmt v1.2.0 (git https://github.com/example/fmt.git#4b825dc642cb)
└── mylib v1.0.0 (url https://example.com/mylib-1.0.zip)
    └── fmt v1.2.0 (*)
```

A package that appears a second time is marked `(*)`, and what lies below it is left out.

### Options for CI and offline use

The build commands (`build`, `run`, `check`, `test`), and `lint`, `fetch` and `tree`, gain the following options.

- `--locked`: an error if `Cuno.lock` would need to be rewritten. Use it on CI so that nothing different from the records is used silently.
- `--offline`: does not use the network. If something not in the cuno home directory is needed, it is an error.

## For safety

Fetching dependencies means handling, on your machine, things other people wrote. In this release I also strengthened the safeguards for that.

- Control characters in the output of compilers, linkers and clang-tidy, and in values in `Cuno.toml`, are shown escaped (like `\x1b`). A project cannot rewrite what your terminal displays. Colour is passed through only from compilers that cuno asked for colour.
- `compile_commands.json`, the build records, and what build steps print are written to a new file and then renamed. A project cannot make cuno write somewhere else through a link it placed in the output directory.
- The `Cuno.toml` of a fetched package cannot contain `file://` URLs or Git dependencies that point at local paths. A fetched package cannot make cuno read files on your machine.
- The curl used for downloads does not read `.curlrc`, and `install.ps1` gives up on a download that has stalled.

## Other changes

- `cuno init` reads `src/` the same way as the build. If `src/` is another package, or contains a directory it cannot read, it stops.
- Writing a path (anything containing `/` or `\`) in `links` is an error. Write the directory that holds the library in `lib-dirs`.

## What's next

In the next version, you will be able to use existing, well-known libraries that are not in cuno's format with just `cuno add`.

- **Recipe index**: I will collect how to build libraries such as SDL3 and FFmpeg (recipes), so that you can add one with a single line: `cuno add sdl3`.
- **Calling existing build systems behind the scenes**: following the recipe, cuno will run CMake and the like behind the scenes.
- **`cuno vendor`**: places the dependencies' source inside your project, so you can build even offline.
- **Custom rules**: lets you write in `Cuno.toml` the steps that make something from a source, such as compiling shaders.

The goal is to get a project that uses SDL3 running with nothing more than `cuno add sdl3` and `cuno run`.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.2.0...v0.3.0) lets you follow every commit and the PRs linked to it.

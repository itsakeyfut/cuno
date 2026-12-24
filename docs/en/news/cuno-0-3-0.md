# cuno 0.3.0

*2026-12-01 · Release*

![cuno 0.3.0](../../../assets/news/thumbnail.svg)

Would you like to reuse a library you wrote in your other projects too, without any fuss? With 0.3.0, you can!

With 0.2.0 I said "libraries are next", and this is that release. A cuno package can now be a **library**, and it can **depend on other packages**. A dependency can live in a local directory, in Git, or at a URL.

When you build something in C/C++, I think the most tedious part is adding a library. You fetch the source, find out how to build it, set up the include path and the library path, line up the versions... 0.3.0 is the foundation for turning all of that into a single line: `cuno add`.

## Building a library

`cuno new --lib` creates a library package.

```sh
cuno new --lib mathlib
```

<video src="../../../assets/news/cuno-0-3-0/new-lib.webm" autoplay loop muted playsinline></video>

The new package contains a public header (`include/mathlib/mathlib.h`), its implementation, and a test. `Cuno.toml` gains a `[lib]` table.

```toml
[package]
name = "mathlib"
version = "0.1.0"
lang = "c++"
edition = "c++20"

[lib]
kind = "static"
```

Set `kind` to `"shared"` and you get a shared library (a DLL on Windows). Mark the functions you expose with the `<NAME>_API` macro that cuno provides.

```cpp
#pragma once

namespace mathlib {

MATHLIB_API int add(int a, int b);

} // namespace mathlib
```

There is no need to write `__declspec(dllexport)` yourself or to switch it with `#ifdef`. For `shared`, cuno defines the macro as `__declspec(dllexport)`; for `static`, it defines it as empty. You only change `kind`, and the source stays the same. To turn an existing directory into a library, you can also use `cuno init --lib`.

## Using a library

On the side that uses the library, add the dependency with `cuno add`.

```sh
cuno add --path ../mathlib
```

<video src="../../../assets/news/cuno-0-3-0/add-path.webm" autoplay loop muted playsinline></video>

`[dependencies]` is written to `Cuno.toml`, and the version in use is recorded in `Cuno.lock`. After that, just write `#include <mathlib/mathlib.h>` as usual and `cuno run`. The dependency packages are built together with the package that uses them.

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-3-0/run.webm" autoplay loop muted playsinline></video>

`cuno tree` shows how your dependencies fit together.

```sh
cuno tree
```

<video src="../../../assets/news/cuno-0-3-0/tree.webm" autoplay loop muted playsinline></video>

## From Git and URLs

Dependencies are not limited to local directories.

```toml
[dependencies]
mathlib = { path = "../mathlib" }                                       # local directory
fmt = { git = "https://github.com/example/fmt.git", tag = "v1.2.0" }    # Git
mylib = { url = "https://example.com/mylib-1.0.zip" }                   # archive
```

For a Git dependency, the fetched commit is recorded in `Cuno.lock`. For a URL dependency, the SHA-256 of the fetched file is recorded, and from then on the file is checked against that hash. **You no longer need to look up hashes and write them yourself.** Commit `Cuno.lock`, and the same things are used on every machine, whenever you build.

I also put together a full set of commands for working with dependencies.

- `cuno add`: add a dependency
- `cuno remove`: remove a dependency
- `cuno update`: refresh `Cuno.lock`
- `cuno tree`: show how the dependencies fit together
- `cuno fetch`: fetch dependencies ahead of time (before building without the network with `--offline`)

## For safety

Fetching dependencies means handling, on your machine, things other people wrote. In this release I also strengthened the safeguards for that.

- Control characters in the output of compilers, linkers and clang-tidy, and in values in `Cuno.toml`, are shown escaped (like `\x1b`). A project cannot rewrite what your terminal displays.
- `compile_commands.json` and the build records are written to a new file and then renamed. A project cannot make cuno write somewhere else through a link it placed at the output path.
- The curl used for downloads does not read `.curlrc`, and `install.ps1` gives up on a download that has stalled.

## What's next

In the next version, you will be able to use existing, well-known libraries that are not in cuno's format with just `cuno add`.

- **Recipe index**: I will collect how to build libraries such as SDL3 and FFmpeg (recipes), so that you can add one with a single line: `cuno add sdl3`.
- **Calling existing build systems behind the scenes**: following the recipe, cuno will run CMake and the like behind the scenes.
- **`cuno vendor`**: places the dependencies' source inside your project, so you can build even offline.
- **Custom rules**: lets you write in `Cuno.toml` the steps that make something from a source, such as compiling shaders.

The goal is to get a project that uses SDL3 running with nothing more than `cuno add sdl3` and `cuno run`.

Please give cuno a try. If something does not work, or you would like it to work differently, I would love to hear about it in an [Issue](https://github.com/itsakeyfut/cuno/issues).

For those who want to see every change, the [commit history](https://github.com/itsakeyfut/cuno/compare/v0.2.0...v0.3.0) lets you follow every commit and the PRs linked to it.

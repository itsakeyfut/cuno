# Building a library

This page shows how to create a library package with cuno and use it from other packages as a static library, a shared library or a header-only library.

## Creating a library package

```sh
cuno new geom --lib
```

```text
geom/
├── Cuno.toml
├── include/geom/geom.h   # public headers
├── src/geom.cpp          # implementation and in-source tests
└── tests/geom.cpp        # integration tests that use only the public headers
```

When `Cuno.toml` has `[lib]`, the package builds one library. Its name is the package name, and its contents are the sources in `src/` ([commands.md](../specs/commands.md#files-generated-with---lib), [project-layout.md](../specs/project-layout.md#libraries)).

```toml
[package]
name = "geom"
version = "0.1.0"
cxx-std = "c++20"

[lib]
kind = "static"
```

```sh
cuno build   # build the library
cuno test    # run the in-source tests and the tests in tests/
```

- `cuno build` puts the library in `target/debug/lib/` (`geom.lib` or `libgeom.a`). Only the shared library itself (the DLL on Windows, the `.so` on Linux) goes in `target/debug/`, next to the executables, so that an executable finds it in its own directory ([project-layout.md](../specs/project-layout.md#libraries), [build.md](../specs/build.md#output-directory)).
- In a library package without an executable, `cuno run` is an error. Adding `src/main.cpp` (`src/main.c` in C) lets the same package build an executable as well.
- To turn an existing directory into a library, use `cuno init --lib` ([commands.md](../specs/commands.md#cuno-init-path)).

## Public headers and `GEOM_API`

A dependent sees only the public header directory (`include/` by default), not `src/`. The form `cuno new --lib` sets up is to include a public header through a directory named after the package, as in `#include <geom/geom.h>` ([project-layout.md](../specs/project-layout.md#libraries)).

```cpp
#pragma once

namespace geom {

GEOM_API int add(int a, int b);

} // namespace geom
```

Mark exported functions and variables with `<package name in upper case>_API` (`MY_LIB_API` for `my-lib`). cuno defines this macro, so do not define it yourself ([project-layout.md](../specs/project-layout.md#libraries)).

- In a shared library, it becomes `__declspec(dllexport)` / `__declspec(dllimport)` on Windows and `visibility("default")` on Linux and macOS. You do not need to remember how each compiler and OS spells it.
- In a static library and a header-only library, it is empty. If you later switch to a shared library, the headers need no rewriting.
- On Linux too, only what is marked `_API` is exported. A missing mark shows up the same way on every OS, instead of first surfacing as a link error on Windows.

The public header directory can be changed with `[lib] public-headers`. To put them in `Public/`, as Unreal Engine does, write:

```toml
[lib]
public-headers = ["Public"]
```

## Choosing a kind

| `kind` | Produces | How it is used |
|---|---|---|
| `static` (default) | `.lib` / `.a` | Built into the dependent's executable |
| `shared` | `.dll` plus an import library `.lib` on Windows, `.so` on Linux, `.dylib` on macOS | Loaded at run time |
| `header-only` | Nothing | Public headers only |

([manifest.md](../specs/manifest.md#lib), [build.md](../specs/build.md#building-a-library))

- With `static` or `shared`, having no source at all in `src/` is an error that suggests `header-only`. A library without sources is either not produced or empty depending on the compiler, and only breaks once a dependent uses it.
- Conversely, with `header-only`, having sources in `src/` is an error, because the sources never reach a dependent.
- With `shared`, if nothing is marked `_API`, MSVC does not produce the import library `.lib`. cuno fails that link and says why ([project-layout.md](../specs/project-layout.md#libraries)).

## Using it from other packages

In the dependent's `Cuno.toml`, write the library package as a dependency. Use `cuno add --path` for a local one and `cuno add --git` for one in Git (how to write them: [Dependencies and recipes](dependencies.md)).

```sh
cd app
cuno add --path ../geom
```

```cpp
#include <iostream>

#include <geom/geom.h>

int main() {
    std::cout << "2 + 3 = " << geom::add(2, 3) << '\n';
    return 0;
}
```

```text
   Compiling geom v0.1.0 (path ../geom)
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.39s
     Running `target\debug\app.exe`
2 + 3 = 5
```

- cuno builds the dependency's library with the same compiler and the same settings, adds its public header directory to the include path, and links the library ([dependencies.md](../specs/dependencies.md#building-together-with-dependencies)).
- How a dependency is linked is decided by that package's `[lib] kind`. For a shared library, the DLL is placed next to the dependent's executable, so `cuno run` starts it as is.
- When a license puts conditions on distribution, such as when linking an LGPL library statically, the build warns ([dependencies.md](../specs/dependencies.md#linking)).

## Planned

- Changing the source directory with `[lib] sources`: Planned (no date set, [manifest.md](../specs/manifest.md#implemented-in-mvp)). For now, writing it is an error.
- Choosing static or shared again from the dependent (the dependency's `link`): Planned (no date set, [dependencies.md](../specs/dependencies.md#linking)).
- Workspaces that handle several packages together: Planned (M9, #516).

# Building a library

This page covers how to create a library package, choose its kind from static, shared and header-only, and use it from other packages. The kind is switched with one line in `Cuno.toml`.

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

When `Cuno.toml` has `[lib]`, the package builds one library. It is named after the package, and it is made of the sources in `src/` ([Commands specification](../specs/commands.md#files-generated-with---lib), [Project layout specification](../specs/project-layout.md#libraries)).

```toml
[package]
name = "geom"
version = "0.1.0"
cxx-std = "c++20"

[lib]
kind = "static"
```

Building and testing use the same commands as for an executable package.

```sh
cuno build   # build the library
cuno test    # run the in-source tests and the tests in tests/
```

- `cuno build` puts the library in `target/debug/lib/` (`geom.lib` or `libgeom.a`). Only the shared library itself (the DLL on Windows, the `.so` on Linux) goes in `target/debug/`, right next to the executables, so an executable finds it in its own directory ([Project layout specification](../specs/project-layout.md#libraries), [Build specification](../specs/build.md#output-directory)).
- In a library package with no executable, `cuno run` is an error. Adding `src/main.cpp` (`src/main.c` in C) lets the same package build an executable too.
- To turn an existing directory into a library, use `cuno init --lib` ([Commands specification](../specs/commands.md#cuno-init-path)).

## Public headers and `GEOM_API`

A dependent sees only the public header directory (`include/` by default), never `src/`. The layout `cuno new --lib` sets up has you include a public header through a directory named after the package, as in `#include <geom/geom.h>` ([Project layout specification](../specs/project-layout.md#libraries)).

Building a shared library for both Windows and Linux usually means writing a macro like this:

```cpp
#if defined(_WIN32)
#  if defined(GEOM_BUILDING)
#    define GEOM_API __declspec(dllexport)
#  else
#    define GEOM_API __declspec(dllimport)
#  endif
#else
#  define GEOM_API __attribute__((visibility("default")))
#endif
```

The CMake side also needs a definition for that macro and a setting that hides what is not exported:

```cmake
add_library(geom SHARED src/geom.cpp)
target_include_directories(geom PUBLIC include)
target_compile_definitions(geom PRIVATE GEOM_BUILDING)
set_target_properties(geom PROPERTIES CXX_VISIBILITY_PRESET hidden)
```

In cuno, you mark the declarations to export with `GEOM_API`. The macro is not defined anywhere.

```cpp
#pragma once

namespace geom {

GEOM_API int add(int a, int b);

} // namespace geom
```

Mark exported functions and variables with `<package name in upper case>_API` (`MY_LIB_API` for `my-lib`). cuno defines the macro, so don't define it yourself ([Project layout specification](../specs/project-layout.md#libraries)).

- In a shared library, it becomes `__declspec(dllexport)` / `__declspec(dllimport)` on Windows and `visibility("default")` on Linux and macOS. There is no need to memorize how each compiler and OS spells it.
- In a static or header-only library, it is empty. Switching to shared later does not require rewriting the headers.
- Only what is marked `_API` is exported, on Linux too. A missing mark shows up the same way on every OS, instead of first appearing as a link error on Windows.

The public header directory can be changed with `[lib] public-headers`. To put headers in `Public/`, Unreal Engine style, write:

```toml
[lib]
public-headers = ["Public"]
```

## Choosing a kind

The kind of library is chosen with `[lib] kind`. For a shared library, set it to `shared`.

| `kind` | Produces | How it is used |
|---|---|---|
| `static` (default) | `.lib` / `.a` | Built into the dependent's executable |
| `shared` | `.dll` plus an import library `.lib` on Windows, `.so` on Linux, `.dylib` on macOS | Loaded at run time |
| `header-only` | Nothing | Public headers only |

([Configuration files specification](../specs/manifest.md#lib), [Build specification](../specs/build.md#building-a-library))

- On Linux, cuno compiles the sources of `static` and `shared` libraries with `-fPIC`. A static library pulled into a shared library later does not fail to link ([Build specification](../specs/build.md#compiling)).
- With `static` or `shared`, an empty `src/` is an error that points to `header-only`. Depending on the compiler, a library with no sources is either not produced or empty, and it only breaks once a dependent uses it.
- The other way round, `header-only` with sources in `src/` is an error, because those sources would never reach a dependent.
- With `shared`, if nothing is marked `_API`, MSVC does not produce the import library `.lib`. cuno fails that link and shows the reason ([Project layout specification](../specs/project-layout.md#libraries)).

## Using it from other packages

In the dependent's `Cuno.toml`, add the library package as a dependency: `cuno add --path` for a local one, `cuno add --git` for one in Git (all the forms: [Dependencies and recipes](dependencies.md)).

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

The dependent writes no include paths and no link settings.

- cuno builds the dependency's library with the same compiler and the same settings, adds its public header directory to the include path, and links the library ([Dependencies specification](../specs/dependencies.md#building-together-with-dependencies)).
- How a dependency is linked is decided by that package's `[lib] kind`. For a shared library, the DLL is placed next to the dependent's executable, so `cuno run` starts it as is. There is no need to copy DLLs by hand.
- When a license puts conditions on distribution, such as linking an LGPL library statically, the build warns ([Dependencies specification](../specs/dependencies.md#linking)).

## Planned

- Changing the source directory with `[lib] sources`: Planned (no date set, [Configuration files specification](../specs/manifest.md#items-not-implemented)). For now, writing it is an error.
- Choosing static or shared again from the dependent (the dependency's `link`): Planned (no date set, [Dependencies specification](../specs/dependencies.md#linking)).

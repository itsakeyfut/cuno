# Building a library

With cuno, a library package is one command away. Static, shared or header-only is a one-line switch in `Cuno.toml`, and other packages can use it straight away.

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

When `Cuno.toml` has `[lib]`, the package builds one library. It's named after the package, and it's made of the sources in `src/` ([Commands specification](../specs/commands.md#files-generated-with---lib), [Project layout specification](../specs/project-layout.md#libraries)).

```toml
[package]
name = "geom"
version = "0.1.0"
cxx-std = "c++20"

[lib]
kind = "static"
```

Building and testing? Same commands as always.

```sh
cuno build   # build the library
cuno test    # run the in-source tests and the tests in tests/
```

- `cuno build` puts the library in `target/debug/lib/` (`geom.lib` or `libgeom.a`). Only the shared library itself (the DLL on Windows, the `.so` on Linux) goes in `target/debug/`, right next to the executables, so an executable finds it in its own directory ([Project layout specification](../specs/project-layout.md#libraries), [Build specification](../specs/build.md#output-directory)).
- In a library package with no executable, `cuno run` is an error. Drop in `src/main.cpp` (`src/main.c` in C) and the same package builds an executable too.
- Got an existing directory you want to turn into a library? `cuno init --lib` ([Commands specification](../specs/commands.md#cuno-init-path)).

## Public headers and `GEOM_API`

A dependent sees only the public header directory (`include/` by default), never `src/`. The layout `cuno new --lib` sets up has you include a public header through a directory named after the package, as in `#include <geom/geom.h>` ([Project layout specification](../specs/project-layout.md#libraries)).

Building a shared library for both Windows and Linux? You've probably written this macro more times than you'd like:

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

And on the CMake side, a definition to drive that macro and a setting to hide everything else:

```cmake
add_library(geom SHARED src/geom.cpp)
target_include_directories(geom PUBLIC include)
target_compile_definitions(geom PRIVATE GEOM_BUILDING)
set_target_properties(geom PROPERTIES CXX_VISIBILITY_PRESET hidden)
```

In cuno, you mark what you export with `GEOM_API`. That's it. The macro isn't defined anywhere in your code.

```cpp
#pragma once

namespace geom {

GEOM_API int add(int a, int b);

} // namespace geom
```

Mark exported functions and variables with `<package name in upper case>_API` (`MY_LIB_API` for `my-lib`). cuno defines the macro, so don't define it yourself ([Project layout specification](../specs/project-layout.md#libraries)).

- In a shared library, it becomes `__declspec(dllexport)` / `__declspec(dllimport)` on Windows and `visibility("default")` on Linux and macOS. No more memorizing how each compiler and OS spells it.
- In a static or header-only library, it's empty. Switch to shared later and your headers don't change.
- Only what's marked `_API` is exported, on Linux too. A missing mark shows up the same way on every OS, instead of ambushing you as a link error the first time someone builds on Windows.

Change the public header directory with `[lib] public-headers`. Prefer Unreal Engine's `Public/`? Write:

```toml
[lib]
public-headers = ["Public"]
```

## Choosing a kind

Want a shared library? Change `kind` to `shared`. Done.

| `kind` | Produces | How it is used |
|---|---|---|
| `static` (default) | `.lib` / `.a` | Built into the dependent's executable |
| `shared` | `.dll` plus an import library `.lib` on Windows, `.so` on Linux, `.dylib` on macOS | Loaded at run time |
| `header-only` | Nothing | Public headers only |

([Configuration files specification](../specs/manifest.md#lib), [Build specification](../specs/build.md#building-a-library))

- On Linux, cuno compiles the sources of `static` and `shared` libraries with `-fPIC`. Pull a static library into a shared one later, and the link just works ([Build specification](../specs/build.md#compiling)).
- With `static` or `shared`, an empty `src/` is an error that points you to `header-only`. Depending on the compiler, a library with no sources is either not produced or empty, and it only blows up once a dependent uses it.
- The other way round, `header-only` with sources in `src/` is an error, because those sources would never reach a dependent.
- With `shared`, if nothing is marked `_API`, MSVC doesn't produce the import library `.lib`. cuno fails that link and tells you why ([Project layout specification](../specs/project-layout.md#libraries)).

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

No include paths. No link flags. It just runs.

- cuno builds the dependency's library with the same compiler and the same settings, adds its public header directory to the include path, and links the library ([Dependencies specification](../specs/dependencies.md#building-together-with-dependencies)).
- How a dependency is linked is decided by that package's `[lib] kind`. For a shared library, the DLL lands next to the dependent's executable, so `cuno run` starts it as is. No copying DLLs around by hand.
- When a license puts conditions on distribution, such as linking an LGPL library statically, the build warns you ([Dependencies specification](../specs/dependencies.md#linking)).

## Planned

- Changing the source directory with `[lib] sources`: Planned (no date set, [Configuration files specification](../specs/manifest.md#items-not-implemented)). For now, writing it is an error.
- Choosing static or shared again from the dependent (the dependency's `link`): Planned (no date set, [Dependencies specification](../specs/dependencies.md#linking)).

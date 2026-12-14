# Settings for game development

cuno's defaults are picked so that any C/C++ project just works. Games, though, often want something else: exceptions and RTTI off, the C runtime baked into the executable, and so on. In cuno, each of those is one line in `Cuno.toml`. No more juggling flags per compiler.

This page shows how to write those settings in `Cuno.toml`, and what stops working once you turn them on.

## Summary

Doing this in CMake means branching per compiler. Something like:

```cmake
if(MSVC)
  string(REPLACE "/EHsc" "" CMAKE_CXX_FLAGS "${CMAKE_CXX_FLAGS}")
  target_compile_options(game PRIVATE /GR- /D_HAS_EXCEPTIONS=0
    $<$<CONFIG:Release>:/WX>)
  set_property(TARGET game PROPERTY MSVC_RUNTIME_LIBRARY "MultiThreaded")
else()
  target_compile_options(game PRIVATE -fno-exceptions -fno-rtti
    $<$<CONFIG:Release>:-Werror>)
endif()
set_property(TARGET game PROPERTY INTERPROCEDURAL_OPTIMIZATION_RELEASE ON)
```

In cuno, the settings games usually pick look like this, all together:

```toml
[build]
exceptions = false    # no C++ exceptions
rtti = false          # no dynamic_cast / typeid
runtime = "static"    # build the C runtime into the executable

[profile.release]
lto = true            # link-time optimisation for release

[profile.release.build]
warnings-as-errors = true   # warnings are errors in release builds
```

No `if(MSVC)` anywhere. Whether you build with MSVC, clang-cl, clang or GCC, cuno turns each setting into that compiler's flags ([Build specification](../specs/build.md#settings-and-flags)).

A package made by `cuno new` builds, runs and tests with these settings as they are, with MSVC, clang-cl and clang. cuno's test header (`cuno/test.h`) works with exceptions and RTTI turned off, too.

## Turning off exceptions (`exceptions = false`)

Shipping a game without exceptions? This is all you write:

```toml
[build]
exceptions = false
```

- **What changes**: each compiler gets the flags that turn exceptions off (`/D_HAS_EXCEPTIONS=0` for MSVC, `-fno-exceptions` for GCC and Clang, and so on; the mapping is in [Build specification](../specs/build.md#settings-and-flags)).
- **What stops working**:
  - Code with `try` / `catch` / `throw` fails to compile. cl would normally just warn, but cuno promotes that warning to an error, so the build stops right there (the one thing cl can't catch is a `throw` with no `try`).
  - Standard library features that report failure by throwing (a failed allocation, `std::vector::at` out of range, and so on) stop the program instead.
  - A library whose sources use exceptions won't build as it is.
- **Handling errors instead**: return the failure. `std::optional` (C++17) says there is no value; `std::expected` (C++23) says why, too.

## Turning off RTTI (`rtti = false`)

RTTI goes away with one line, too:

```toml
[build]
rtti = false
```

- **What changes**: each compiler gets the flags that turn RTTI off (`/GR-` for MSVC, `-fno-rtti` for GCC and Clang; the mapping is in [Build specification](../specs/build.md#settings-and-flags)).
- **What stops working**: code with `dynamic_cast` or `typeid` fails to compile (for cl and clang-cl, cuno promotes their warning to an error). For per-type behaviour, use virtual functions, or keep your own value that says the type.

## Building in the C runtime (`runtime = "static"`)

Don't want to ship runtime DLLs next to your game? Here you go:

```toml
[build]
runtime = "static"
```

- **What changes**: with MSVC, clang-cl and clang, the C runtime (MSVC's CRT) is built into the executable. No runtime DLLs or redistributable package to ship alongside it.
- **No change with GCC**: MinGW's GCC always builds its own runtime (libgcc, libstdc++) into the executable whatever this setting says, and uses Windows' C runtime (UCRT). `static` and `dynamic` are the same ([Build specification](../specs/build.md#settings-and-flags)).
- **What to watch**:
  - The executable gets bigger.
  - Code that assumes one shared runtime, such as allocating memory in one DLL and freeing it in another, needs care, since each DLL now carries a runtime of its own.

How it differs from the default `dynamic` is in [Configuration files specification](../specs/manifest.md#build).

## Link-time optimisation for release (`lto = true`)

Want link-time optimisation in release builds only? Put it under `[profile.release]`:

```toml
[profile.release]
lto = true
```

- **What changes**: release builds (`cuno build --release`) optimise across translation units at link time.
- **What to watch**: linking takes longer. The usual move is release only, keeping it out of the `dev` builds you run all day.

## Warnings as errors (`warnings-as-errors = true`)

Don't want to ship with warnings? Add this:

```toml
[profile.release.build]
warnings-as-errors = true
```

- **What changes**: a single warning fails the build (`/WX` for MSVC, `-Werror` for GCC and Clang).
- **Where to write it**: on every build, it stops half-written code from building too. Set it for release only, as above, and your everyday work stays unblocked ([Configuration files specification](../specs/manifest.md#profilenamebuild)).

## When that is not enough (`[build.<compiler>]`)

Need a flag that has no setting of its own? Write it raw, per compiler:

```toml
[build.msvc]
flags = ["/GS-"]
```

cuno passes these flags along without understanding them, so anything that has a setting above, such as exceptions or RTTI, belongs in that setting ([Configuration files specification](../specs/manifest.md#buildcompiler)).

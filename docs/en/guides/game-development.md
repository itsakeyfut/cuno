# Settings for game development

This page covers how to write in `Cuno.toml` the settings games often choose, such as turning off exceptions and RTTI or building the C runtime into the executable, and what stops working once you choose them. cuno's defaults are chosen so that any C/C++ project works as it is, and games often choose different settings. Each setting is one line in `Cuno.toml`, with nothing written per compiler.

## Summary

The settings games often choose, written together, look like this. How they map to CMake is in [Migrating from other tools](migration.md).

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

Whether you build with MSVC, clang-cl, clang or GCC, cuno turns each setting into that compiler's flags ([Build specification](../specs/build.md#settings-and-flags)).

A package made by `cuno new` builds, runs and tests with these settings as they are, with MSVC, clang-cl and clang. cuno's test header (`cuno/test.h`) works with exceptions and RTTI turned off, too.

## Turning off exceptions (`exceptions = false`)

To not use exceptions, write the following.

```toml
[build]
exceptions = false
```

- **What changes**: each compiler gets the flags that turn exceptions off (`/D_HAS_EXCEPTIONS=0` for MSVC, `-fno-exceptions` for GCC and Clang, and so on; the mapping is in [Build specification](../specs/build.md#settings-and-flags)).
- **What stops working**:
  - Code with `try` / `catch` / `throw` fails to compile. cl would normally only warn, but cuno promotes that warning to an error, so the build stops at that point (only a `throw` with no `try` cannot be detected with cl).
  - Standard library features that report failure by throwing (a failed allocation, `std::vector::at` out of range, and so on) stop the program instead.
  - A library whose sources use exceptions does not build as it is.
- **Handling errors instead**: return the failure as a value. To return only that there is no value, use `std::optional` (C++17); to return the reason for the failure as well, use `std::expected` (C++23).

## Turning off RTTI (`rtti = false`)

To turn off RTTI, write the following.

```toml
[build]
rtti = false
```

- **What changes**: each compiler gets the flags that turn RTTI off (`/GR-` for MSVC, `-fno-rtti` for GCC and Clang; the mapping is in [Build specification](../specs/build.md#settings-and-flags)).
- **What stops working**: code with `dynamic_cast` or `typeid` fails to compile (for cl and clang-cl, cuno promotes their warning to an error). For per-type behaviour, use virtual functions, or keep your own value that says the type.

## Building in the C runtime (`runtime = "static"`)

To avoid shipping runtime DLLs when you distribute, write the following.

```toml
[build]
runtime = "static"
```

- **What changes**: with MSVC, clang-cl and clang, the C runtime (MSVC's CRT) is built into the executable. There is no need to ship runtime DLLs or a redistributable package with it.
- **No change with GCC**: MinGW's GCC always builds its own runtime (libgcc, libstdc++) into the executable whatever this setting says, and uses Windows' C runtime (UCRT). `static` and `dynamic` are the same ([Build specification](../specs/build.md#settings-and-flags)).
- **What to watch**:
  - The executable gets bigger.
  - Code that assumes one shared runtime, such as allocating memory in one DLL and freeing it in another, needs care, since each DLL carries a runtime of its own.

How it differs from the default `dynamic` is in [Configuration files specification](../specs/manifest.md#build).

## Link-time optimisation for release (`lto = true`)

To use link-time optimisation in release builds only, write it in `[profile.release]`.

```toml
[profile.release]
lto = true
```

- **What changes**: release builds (`cuno build --release`) optimise across translation units at link time.
- **What to watch**: linking takes longer. It is usually written for release only, not for development builds (`dev`).

## Warnings as errors (`warnings-as-errors = true`)

To avoid shipping with warnings left in, write the following.

```toml
[profile.release.build]
warnings-as-errors = true
```

- **What changes**: a single warning fails the build (`/WX` for MSVC, `-Werror` for GCC and Clang).
- **Where to write it**: on every build, it stops half-written code from building too. Setting it for release only, as above, keeps local work from being blocked ([Configuration files specification](../specs/manifest.md#profilenamebuild)).

## When that is not enough (`[build.<compiler>]`)

Flags that have no abstracted setting can be used too. Write them as raw flags, per compiler.

```toml
[build.msvc]
flags = ["/GS-"]
```

cuno passes these flags along without understanding them, so anything that has a setting above, such as exceptions or RTTI, belongs in that setting ([Configuration files specification](../specs/manifest.md#buildcompiler)).

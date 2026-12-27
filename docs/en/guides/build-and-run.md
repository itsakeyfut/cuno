# Building and running

This page covers when to use `cuno build`, `cuno run`, `cuno check` and `cuno clean`, and how to handle optimized builds and multiple executables.

## Building

With CMake, you configure first and then build. When a setting changes, you configure again, and you may keep a separate directory for each build type.

```sh
cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Debug
cmake --build build
```

cuno has no configure step; `cuno build` builds.

```sh
cuno build
```

```text
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.06s
```

- The `Compiling` line shows the package's name and version, and the compiler used and its version. If there are dependencies, one line is printed for each dependency as well ([Commands specification](../specs/commands.md#cuno-build--cuno-check)).
- To see the exact command lines the compiler is called with, add `-v`: each compile and link shows the command line it runs on a `Running` line. With `-q`, only errors, warnings and compiler output are printed.
- On failure, `error: could not compile` (`could not link` for linking) follows the compiler output, and the exit code is `1`.
- To use another compiler, choose it with `cuno build --compiler clang`, for example. `Cuno.toml` stays as it is, and flags with the same meaning are generated for Clang ([Commands specification](../specs/commands.md#available-for-build-commands-and-lint-build--run--check--test--lint), [Build specification](../specs/build.md#settings-and-flags)).

## Rebuilding only what changed

Without any extra step, from the second build on only the sources that changed are compiled, and sources are compiled in parallel. If nothing changed, only the `Finished` line is printed ([Build specification](../specs/build.md#incremental-and-parallel-builds)).

```text
    Finished `dev` profile [unoptimized + debuginfo] in 0.22s
```

- Changes to the headers a source reads are also detected, from the dependencies the compiler itself reports. A source is also recompiled when its command line changes because the settings in `Cuno.toml` or the compiler changed ([Build specification](../specs/build.md#deciding-what-changed)).
- Contents are compared as well as modification times, so restoring an older file from a backup is not missed either.
- A file saved while it is being compiled is compiled again on the next build. The timestamps cannot tell whether the compiler read the contents from before or after the save. For a file on a file system with coarse timestamps (such as FAT), or when cuno cannot measure when the compile started with the file system's clock, a file saved from 2 seconds before the start onwards is treated the same way (same section).
- To change the number of parallel jobs, use `-j`. The default is the number of CPU cores ([Commands specification](../specs/commands.md#available-for-build-commands-and-lint-build--run--check--test--lint)).

## Running

`cuno run` builds the same way as `cuno build` and then runs the program. There is no need to build and then type the executable's path ([Commands specification](../specs/commands.md#cuno-run)).

```sh
cuno run
cuno run -- --width 1280   # arguments after -- go to the program
```

```text
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.03s
     Running `target\debug\app.exe`
```

- The program runs with the project root (where `Cuno.toml` is) as its working directory. This is what relative paths are resolved against when a game loads its assets.
- The exit code of `cuno run` is the program's exit code.
- When the program crashes, the exit code is shown with a name (the signal's name on Linux and macOS). There is no need to look up what `0xC0000005` means.

  ```text
  error: `target\debug\app.exe` ended with exit code 0xC0000005, access violation
  ```

## Building optimized

In CMake, this means reconfiguring with `CMAKE_BUILD_TYPE=Release`, or passing `--config Release` to a multi-config generator. In cuno, adding `--release` builds with the `release` profile. Without it, the profile is `dev` ([Build specification](../specs/build.md#profiles)).

```sh
cuno build --release
cuno run --release
```

```text
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `release` profile [optimized] in 1.03s
```

| | `dev` | `release` |
|---|---|---|
| Optimization (`opt-level`) | `0` | `3` |
| Debug information (`debug-info`) | Yes | No |
| `assert` (`debug-assertions`) | Enabled | Disabled (`NDEBUG` is defined) |
| Link-time optimization (`lto`) | No | No |

Changes such as keeping release builds traceable in a debugger, or turning on link-time optimization, go in `[profile.dev]` and `[profile.release]` in `Cuno.toml` ([Configuration files specification](../specs/manifest.md#profilename)).

```toml
[profile.release]
debug-info = true   # keep release builds traceable in a debugger
lto = true
```

`--release` also works with `cuno test` and `cuno check`.

For a profiling build, you can define your own profile that inherits from an existing one. Use it with `--profile <name>`; its output goes in `target/<name>/` ([Build specification](../specs/build.md#profiles)).

```toml
[profile.profiling]
inherits = "release"   # inherit the release settings
debug-info = true
```

## Where the output goes

What is built is placed in `target/` ([Build specification](../specs/build.md#output-directory)).

```text
target/
├── debug/            # dev profile
│   ├── app.exe
│   ├── obj/app/      # object files
│   └── test/app/     # cuno test builds
└── release/          # release profile
```

- To put it somewhere else, set it in any of these; earlier ones win: `--target-dir`, the `CUNO_TARGET_DIR` environment variable, `.cuno/config.toml`, `[build] target-dir` in `Cuno.toml`, the per-user `config.toml`, and the default `target/` (same section).
- `cuno new` writes `target/` into `.gitignore` ([Commands specification](../specs/commands.md#generated-files)).

## Checking types and syntax only

To find out only whether your code compiles, use `cuno check`. It checks for compile errors only, without linking. With the Clang family it does not even produce objects, so it finishes faster than `cuno build` ([Commands specification](../specs/commands.md#cuno-build--cuno-check)).

```sh
cuno check               # the program's sources
cuno check --tests       # the test build
cuno check --all-targets # both
```

```text
    Checking app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 0.28s
```

With MSVC and GCC, `cuno check` compiles exactly as a build does and only skips linking. Their syntax-only checks (`/Zs`, `-fsyntax-only`) miss some diagnostics, so a build could fail even after `check` passes. The `cuno build` that follows only links (same section).

## Cleaning

To remove the output, use `cuno clean` instead of deleting it by hand with something like `rm -rf build`.

```sh
cuno clean            # remove all of target/
cuno clean --release  # remove only target/release/
```

```text
     Removed 28 files
```

cuno puts a marker (`.cuno-target`) only in output directories it created itself or started using while they were empty, and does not remove a directory without the marker. A mistyped `target-dir` does not remove any other directory ([Commands specification](../specs/commands.md#cuno-clean)).

## Multiple executables

One package sometimes produces several executables, such as a game and a tool that converts its assets. In CMake, you pull the shared code into a library, write an `add_executable` per executable and link each one.

```cmake
add_library(app_core STATIC src/calc.cpp)
add_executable(app src/main.cpp)
add_executable(tool src/bin/tool.cpp)
target_link_libraries(app PRIVATE app_core)
target_link_libraries(tool PRIVATE app_core)
```

In cuno, each source placed directly in `src/bin/` becomes a separate executable, named after the file ([Configuration files specification](../specs/manifest.md#bin)).

```text
src/
├── main.cpp       # executable app (the package name)
├── calc.cpp       # package body; linked into every executable
└── bin/
    └── tool.cpp   # executable tool
```

- Sources other than `src/main.cpp` and those in `src/bin/` are the package body, and are linked into every executable and test ([Project layout specification](../specs/project-layout.md#entry-files-and-package-body)).
- With several executables, choose the one `cuno run` starts with `--bin`. Without a choice, it fails with an error that lists the candidates (exit code 2).

  ```text
  error: several executables can be run; choose one with --bin
  help: available: app, tool
  ```

- To choose names and locations yourself (for example, to launch a game on Windows without a console window), write `[[bin]]` in `Cuno.toml`. Once there is even one `[[bin]]`, automatic detection in `src/bin/` stops, and only what is written becomes an executable ([Configuration files specification](../specs/manifest.md#bin)).

  ```toml
  [[bin]]
  name = "game"
  path = "src/main.cpp"
  subsystem = "windows"   # no console window on Windows
  ```

## Planned

- Build cache (sccache / ccache): Not used. No date set ([roadmap](../roadmap.md#future-considerations)). Precompiled headers and unity builds are available ([Build specification](../specs/build.md#build-settings)).
- Cross-compiling with `--target`: Planned (no date set, #619). For now, specifying it is an error.

# Building and running

This page shows you when to use `cuno build`, `cuno run`, `cuno check` and `cuno clean`, and how to work with optimized builds and multiple executables.

Everything written here is in the specification ([commands.md](../specs/commands.md#cuno-build--cuno-check), [build.md](../specs/build.md), [project-layout.md](../specs/project-layout.md#entry-files-and-package-body)). This page decides nothing new. Where they disagree, the specification is right. The output examples are from Windows with MSVC.

## Building

```sh
cuno build
```

```text
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.06s
```

- The `Compiling` line shows the package's name and version, and the compiler used and its version. If there are dependencies, one line is printed for each dependency as well ([commands.md](../specs/commands.md#cuno-build--cuno-check)).
- With `-v`, each compile and link shows the command line it runs on a `Running` line. With `-q`, only errors, warnings and compiler output are printed.
- On failure, `error: could not compile` (`could not link` for linking) follows the compiler output, and the exit code is `1`.

## Rebuilding only what changed

From the second build on, only the sources that changed are compiled, and sources are compiled in parallel. If nothing changed, only the `Finished` line is printed ([build.md](../specs/build.md#incremental-and-parallel-builds)).

```text
    Finished `dev` profile [unoptimized + debuginfo] in 0.22s
```

- Changes to the headers a source reads are also detected, from the dependencies the compiler itself reports. A source is also recompiled when its command line changes because the settings in `Cuno.toml` or the compiler changed ([build.md](../specs/build.md#deciding-what-changed)).
- Contents are compared as well as modification times, so restoring an older file from a backup is not missed either.
- A file saved just before a build starts (within 2 seconds) is compiled again on the next build. The timestamps cannot tell whether the compiler read the contents from before or after the save (same section).
- The number of parallel jobs is set with `-j`. The default is the number of CPU cores ([commands.md](../specs/commands.md#available-for-build-commands-and-lint-build--run--check--test--lint)).

## Running

`cuno run` builds the same way as `cuno build` and then runs the program ([commands.md](../specs/commands.md#cuno-run)).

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
- When the program crashes, the exit code is shown with a name (the signal's name on Linux and macOS).

  ```text
  error: `target\debug\app.exe` ended with exit code 0xC0000005, access violation
  ```

## Building optimized

With `--release`, cuno builds with the `release` profile. Without it, the profile is `dev` ([build.md](../specs/build.md#profiles)).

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

Each value can be changed in `[profile.dev]` and `[profile.release]` in `Cuno.toml` ([manifest.md](../specs/manifest.md#profilename)).

```toml
[profile.release]
debug-info = true   # keep release builds traceable in a debugger
lto = true
```

`--release` also works with `cuno test` and `cuno check`.

## Where the output goes

What is built is placed in `target/` ([build.md](../specs/build.md#output-directory)).

```text
target/
├── debug/            # dev profile
│   ├── app.exe
│   ├── obj/app/      # object files
│   └── test/app/     # cuno test builds
└── release/          # release profile
```

- The location can be changed. Earlier ones in this order take precedence: `--target-dir`, the `CUNO_TARGET_DIR` environment variable, `.cuno/config.toml`, `[build] target-dir` in `Cuno.toml`, the per-user `config.toml`, and the default `target/` (same section).
- `cuno new` writes `target/` into `.gitignore` ([commands.md](../specs/commands.md#generated-files)).

## Checking types and syntax only

`cuno check` checks only for compile errors, without producing objects or linking. It finishes faster than `cuno build` ([commands.md](../specs/commands.md#cuno-build--cuno-check)).

```sh
cuno check               # the program's sources
cuno check --tests       # the test build
cuno check --all-targets # both
```

```text
    Checking app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 0.28s
```

With MSVC, `cuno check` compiles exactly as a build does and only skips linking. MSVC's syntax-only check (`/Zs`) misses some diagnostics, so a build could fail even after `check` passes. The `cuno build` that follows only links (same section).

## Cleaning

```sh
cuno clean            # remove all of target/
cuno clean --release  # remove only target/release/
```

```text
     Removed 28 files
```

cuno puts a marker (`.cuno-target`) only in output directories it created itself, and does not remove a directory without the marker. Even if `target-dir` is mistyped, no other directory is removed ([commands.md](../specs/commands.md#cuno-clean)).

## Multiple executables

Each source placed directly in `src/bin/` becomes a separate executable, named after the file ([manifest.md](../specs/manifest.md#bin)).

```text
src/
├── main.cpp       # executable app (the package name)
├── calc.cpp       # package body; linked into every executable
└── bin/
    └── tool.cpp   # executable tool
```

- Sources other than `src/main.cpp` and those in `src/bin/` are the package body, and are linked into every executable and test ([project-layout.md](../specs/project-layout.md#entry-files-and-package-body)).
- When there are several executables, choose one for `cuno run` with `--bin`. Without a choice, it fails with an error that lists the candidates (exit code 2).

  ```text
  error: several executables can be run; choose one with --bin
  help: available: app, tool
  ```

- To choose names and locations yourself, write `[[bin]]` in `Cuno.toml`. Once there is even one `[[bin]]`, automatic detection in `src/bin/` stops, and only what is written becomes an executable ([manifest.md](../specs/manifest.md#bin)).

  ```toml
  [[bin]]
  name = "game"
  path = "src/main.cpp"
  subsystem = "windows"   # no console window on Windows
  ```

## Planned

- Custom profiles (`inherits` in `[profile.<name>]` and `--profile <name>`): Planned (M9, [roadmap.md](../roadmap.md#m9-ide-integration-and-build-efficiency)). For now, `--profile` accepts only `dev` and `release`.
- Faster builds (build cache, precompiled headers, unity builds): Planned (M9, [roadmap.md](../roadmap.md#m9-ide-integration-and-build-efficiency)).
- Cross-compiling with `--target`: Planned (no date set, #619). For now, specifying it is an error.

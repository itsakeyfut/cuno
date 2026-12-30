# Internal Structure of cuno Itself

This page sets out how cuno itself (its Rust code) is split into crates, which crate may depend on which, and where rules used by several commands live. It also covers the repository layout, the main external libraries, the tests of cuno itself, and the Rust version.

## Crate layout

A Rust workspace, with crates split by role.

| Crate | Role |
|---|---|
| `cuno` | The main body of the single binary. Collects input from the process, calls `cuno-cli`, and exits with the exit code it returns (`src/main.rs` only) |
| `cuno-cli` | The CLI. Interprets command-line arguments, resolves settings, dispatches to each command, displays errors and decides the exit code. A module per command combines the crates ([What goes in `src/` and `cuno-cli`](#what-goes-in-src-and-cuno-cli)) |
| `cuno-core` | Only the fourteen things several crates share: classifying errors and exit codes, output (cargo-style display, color, verbosity), resolving the cuno home, the list of environment variables, the environment of a child program, path identity, starting a built program, the host OS, the scratch directory, holding a file, rewriting a file, file times and sizes, the priority of a child program, and quoting in response files |
| `cuno-manifest` | Loading and validating `Cuno.toml` / `config.toml` ([Configuration files specification](manifest.md)) |
| `cuno-toolchain` | Compiler abstraction (interface), detection, per-compiler implementations, flag translation ([Toolchain specification](toolchain.md)) |
| `cuno-build` | Building the build graph (making the graph from the settings, the sources and the toolchain), outputting compile_commands.json. Executing the graph is left to `cuno-engine` ([Build specification](build.md)) |
| `cuno-engine` | The types of the build graph and its execution: running steps in parallel, recording what change detection needs, and reading the header dependencies the compiler reports. It knows neither `Cuno.toml` nor the kinds of compiler ([Build specification](build.md#incremental-and-parallel-builds)) |
| `cuno-test` | Test discovery, execution, and result output ([Testing specification](testing.md)) |
| `cuno-tools` | fmt / lint (invoking clang-format / clang-tidy) ([Development tools specification](dev-tools.md)) |
| `cuno-fetch` | Fetching from the network and computing the SHA-256: downloading with `curl` (with a time limit), computing the SHA-256, and where the `tar` that extracts what is fetched is (Windows' `tar.exe`, or the `tar` on `PATH` on Linux) ([Distribution specification](distribution.md#downloads)) |
| `cuno-self` | Updating and uninstalling cuno itself: telling how it was installed, the release's version and names, replacing the executable. Downloading and computing the SHA-256 use `cuno-fetch` ([Distribution specification](distribution.md#self-update)) |
| `cuno-script` | Embedding Lua build scripts (not implemented) |
| `cuno-deps` | Dependency resolution, fetching, and the lock file ([Dependencies specification](dependencies.md)) |

"Building the build graph" belongs to `cuno-build` and "executing the graph" to `cuno-engine`. The graph is executed on standard library threads, running at most `-j` steps at once.

- A node of the graph (one step, such as a compilation) is data holding the program to run, its arguments, inputs and outputs, plus the kind of step (a compilation with its source, a link, a custom step) and how its header dependencies are discovered (none, a depfile, MSVC's JSON, `/showIncludes`). The kind and the discovery method are held as values decided by `cuno-toolchain`, not guessed by reading the arguments again.
  - Environment variables and the working directory are not held per step, because they are the same for almost every step (the compiler's environment and the project root). Two differ, each decided by the kind of step.
    - A custom rule's step runs in its package's root (the step holds that directory).
    - A recipe's CMake step runs in an environment without the variables that change CMake's settings ([Dependencies specification](dependencies.md#building)).
  - When something needs an arbitrary environment per step, the step will hold it then.
  - Every place that behaves differently by kind of step is written as a `match` covering every kind.
    - Reason: so that adding a new kind (archives in M6, custom steps in M7) makes every place that has not decided how to handle it a compile error.
  - Reason: so that compile_commands.json and a future Ninja backend can be produced from the graph without executing it. Both need to know which step compiles which source, and how header dependencies are discovered.

### What goes in `cuno-core`

Only the following fourteen. To add anything else, change this specification first.

| Item | Modules | Contents |
|---|---|---|
| Error classification | `error` | The classification of exit codes (1: a problem with the user's code or build artifacts, 2: incorrect usage, 3: a configuration or environment problem, 101: an internal cuno error; [Commands specification](commands.md#exit-codes)), and a common trait that every crate's error type implements (returning the classification and an optional `help:`). Displaying the error is done in one place, in `cuno-cli`, and exiting the process in one place, in the cuno binary |
| Output | `shell`, `progress` | Cargo-style progress lines (`Compiling` / `Finished` / `Running`), warnings and errors, color and verbosity (`[term]`, `NO_COLOR`). Crates do not print directly; they write through this |
| cuno home | `home` | Deciding where the cuno home is (as in [Distribution specification](distribution.md#cuno-home-directory)) |
| List of environment variables | `env` | The type through which the environment variables the cuno binary collected are passed to libraries as a value. On Windows, names are looked up without distinguishing upper and lower case. It also returns the directories programs are looked up in from `PATH` (only the absolute ones). Reason: compiler detection, cuno home resolution and reading the configuration all need environment variables, and libraries receive them as values ([Dependencies between crates](#dependencies-between-crates)). It keeps the case-insensitive lookup on Windows from being written again in each crate |
| Environment of a child program | `child` | The one function that decides, for each kind of program cuno runs (compilers and linkers, CMake, git, tar, unzip), what is left out of the environment variables it received (and which of those it warns about). Its `match` on the kind is exhaustive, so a kind added without deciding how to handle it does not compile. Detecting a compiler and the build use the same result. Reason: it was split over seven lists in four crates, and each place that started a program forgot to apply its list in turn, a mistake that reports success with a result other than `Cuno.toml` asked for, fixed separately by review again and again |
| Path identity | `paths` | The one way of judging whether two paths are the same place, or whether one is inside the other ([Project layout specification](project-layout.md#source-collection-and-linking)). Classifying sources, checking the output directory, and matching Visual Studio locations use it. Reason: the same question was decided in several ways that compared spellings differently, and each new place that used it had the same kind of mistake fixed separately |
| Starting a built program | `program` | How cuno decides, when it starts an executable it built, the environment variables (only those cuno received; the compiler environment is not passed on), the working directory (the project root), the path it displays (relative to the current directory) and the names of exit codes (crashes and the like) ([Commands specification](commands.md#cuno-run), [Testing specification](testing.md#execution)). `cuno run` and test execution use it. How standard input and output are handled (`cuno run` leaves them connected, tests capture them) is decided by the caller. Build steps and tools (such as detection's queries and clang-tidy) are started by one function here. That function decides together the priority, the environment variables passed (only those given), that standard input is closed, that cuno receives standard output and standard error, and that the child ends with cuno. Reason: it was written in two places, and the display of one was later brought back in line with the other. Starting build steps and tools was also written in two places, and one of them left out the priority |
| Host OS | `host` | The type representing the OS cuno runs on (Windows, Linux, or another). The cuno binary decides it and passes it to libraries as a value. Where the `curl` and `tar` used for downloads are, how the cuno home is decided, and the steps of self-update and uninstall differ by OS. Reason: three crates represented the OS with separate types, and their handling of an OS not yet decided on (macOS) disagreed. With one type, adding an OS makes every place that has not decided how to handle it a compile error |
| Scratch directory | `scratch` | How to create a directory used by a single run only and shared with nothing else, and remove it when done (its name, and the error when it cannot be created, are below the table). The build, `cuno fmt`, `cuno lint`, `cuno doctor` and test execution use it. Reason: it was written in four places, the same bug (reusing a name) was fixed twice separately, and the error and `help:` when `TEMP` was unusable also differed from command to command |
| Holding a file | `held` | A file only one process can open, which the operating system lets go of however the process ends. `cuno-deps` and `cuno-build` use it so that two cunos do not use one cache directory (a Git fetch, a recipe build) at the same time ([Dependencies specification](dependencies.md#fetching-and-the-cache), [Dependencies specification](dependencies.md#building)) |
| Rewriting a file | `rewrite` | How cuno rewrites a file (`Cuno.toml` for `cuno add`, the configuration for `cuno toolchain default`): written beside it and then put in its place, so a failed write leaves the old one; refused without writing when it is read-only; keeping its permissions when replaced ([Commands specification](commands.md#cuno-add)). `cuno-cli` and `cuno-manifest` use it |
| File times and sizes | `stat` | How the modification time and size of a file, which the build records compare, are read, and how it is checked that an output exists as a file. On Windows, cuno looks up `GetFileInformationByName` at run time and uses it to read them without opening the file; on a Windows without it, and for directories, symbolic links and junctions, it falls back to reading by opening the file. `cuno-engine` uses it. Reason: even a build that does nothing reads them thousands of times, so the cost of opening and closing files took a large part of the build time ([Build specification](build.md#deciding-what-changed)). Only `cuno-engine` uses it for now, but it is placed here because the workspace's calls to the Windows API (the places that allow `unsafe`) are kept in this crate |
| Priority of a child program | `priority` | How the priority a build step runs at (below normal or normal) is set on its command before it starts: the priority class on Windows, the nice value on Linux and macOS. Used by the function of `program` that starts build steps and tools ([Build specification](build.md#parallelism-and-priority)). It is placed here because the workspace's calls to the OS's APIs are kept in this crate |
| Quoting in response files | `quoting` | How arguments are quoted when a long command line is passed in a file (the Windows rules or the GNU rules). `cuno-toolchain` decides which rules each compiler uses, and `cuno-engine` writes the file ([Build specification](build.md)) |

- Reason: library crates cannot depend on the cuno binary. Without a shared place, either each crate decides exit codes and display on its own, or `cuno-cli` must know every crate's errors and map them to exit codes. In the latter case, an error whose mapping was forgotten silently becomes exit code 1.

A scratch directory is named `cuno-<command>-<process id>-<n>`. An existing one is never used, whoever created it, and the next number is tried instead.

When a scratch directory cannot be created in the temporary directory (on Windows, the one the environment variable `TMP`, or else `TEMP`, names; on Linux, `TMPDIR`, or else `/tmp`), every command reports the following error (exit code 3). `<purpose>` is `check clang`, `format`, `analyse` and so on.

```text
error: cannot create <directory> to <purpose>: <reason>
help: set TMP and TEMP to a directory that exists and can be written
```

On Linux, the `help:` points to `TMPDIR`.

```text
help: set TMPDIR to a directory that exists and can be written
```

Work such as checking the standard library creates it only once that work is known to be needed.

A build checks that one can be created before compiling, even with a compiler that has no standard library check (MSVC) (`<purpose>` is `compile`).

- Reason: the compiler itself uses the temporary directory (cl stops with D8050 when it cannot), and its message makes the cause hard to read.

### What goes in `src/` and `cuno-cli`

`src/` holds only `main.rs`. `main.rs` collects what only the process can provide (the command-line arguments, the environment variables, the current directory, the host, the location of the temporary directory, the number of CPU cores, standard output and standard error and whether each is a terminal), passes them to `cuno-cli`, and ends the process with the exit code it returns. Only `main.rs` ends the process.

`cuno-cli` holds only the following.

- `lib.rs`: interpreting command-line arguments (the values it receives are parsed with clap, and help and errors are written to the output it receives), resolving settings, dispatching to each command, displaying errors and deciding the exit code.
- Command modules, limited to those in the table below.
  - A command module only combines and calls the crates (including choosing the real implementations and passing them in) and displays the result. It holds no rule that a crate could decide if given the values (naming rules, diagnostic judgements, how paths are decided, and so on).
  - Data used only by that command (the templates of `cuno new`) may be embedded.

Anything several commands use is not put in `cuno-cli`, but in the crate listed in [Owners of shared rules](#owners-of-shared-rules).

The command modules are limited to those in the following table. `tests/architecture.rs` reads this table and fails if the modules of `cuno-cli` do not match it. To add a command, add a row to this table (`fmt` and `lint` are modules that call `cuno-tools`).

| Module | Commands |
|---|---|
| `build` | `build`, `check`, `run`, `test`, `bench` |
| `clean` | `clean` |
| `deps` | `add`, `remove`, `update`, `tree`, `fetch` |
| `doctor` | `doctor` |
| `fmt` | `fmt` |
| `ide` | `ide vs`, `ide vscode` |
| `lint` | `lint` |
| `metadata` | `metadata` |
| `new` | `new`, `init` |
| `toolchain` | `toolchain list`, `toolchain default` |
| `self_cmd` | `self update`, `self uninstall` |

- `build` holds five commands because they share one build flow, as in [Commands specification](commands.md#available-for-build-commands-build--run--check--test--bench).
- Reason: when there is a place to put processing that several commands share, processing accumulates there without anyone asking which crate should decide it, and rules get duplicated (the toolchain preparation shared by the build and doctor, and doctor holding a copy of the compiler selection order). Removing the shared place forces the decision of where something belongs at the time it is written. Also, because only `main.rs` reads the process, commands can be called with values alone.

## Dependencies between crates

The allowed directions of dependency are limited to the following.

`tests/architecture.rs` reads this table, compares it with each crate's dependencies as Cargo resolves them (normal dependencies and build-script dependencies, including target-specific ones), and fails on a dependency not in the table, or on a crate not in the table. Test-only dependencies (`[dev-dependencies]`) are out of scope, since they do not shape what is built.

The "(later)" rows are provisional, to be revisited when the milestone that creates the crate designs it.

| Crate | May depend on |
|---|---|
| `cuno-core` | none |
| `cuno-toolchain` | `cuno-core` |
| `cuno-manifest` | `cuno-core`, `cuno-toolchain` |
| `cuno-build` | `cuno-core`, `cuno-manifest`, `cuno-toolchain`, `cuno-engine` |
| `cuno-engine` | `cuno-core` |
| `cuno-test` | `cuno-core` |
| `cuno-tools` | `cuno-core`, `cuno-manifest`, `cuno-toolchain` |
| `cuno-fetch` | `cuno-core` |
| `cuno-self` | `cuno-core`, `cuno-fetch` |
| `cuno-deps` | `cuno-core`, `cuno-manifest`, `cuno-toolchain`, `cuno-fetch` |
| `cuno-script` (later) | `cuno-core`, `cuno-build` |
| `cuno-cli` | all |
| `cuno` (the binary) | `cuno-cli`, `cuno-core` |

- **`cuno-manifest` depends on `cuno-toolchain`, not the reverse.** `cuno-toolchain` defines the kinds of compiler and the types of the settings that flag translation receives, and `cuno-manifest` reads TOML into those types (`[build.<compiler>]` is also looked up by the kind of compiler).
  - Every decision that branches on the kind of compiler (how its command line is written, whether it is of the MSVC or the LLVM family, which LLVM tool it is) is decided in one place in `cuno-toolchain`, covering every kind. Other code does not compare kinds but uses its results. A new compiler does not compile while any decision is left undecided for it.
  - The names `Cuno.toml` can be written with (the keys of `[build.<compiler>]` and `[toolchain.version]`) belong to `cuno-manifest`. The mapping from a kind of compiler to its name is made in one place in `cuno-manifest`.
  - Reason: to keep the structure of TOML out of the compiler abstraction. Adding a compiler then takes a change to `cuno-toolchain` alone (design principle 5 in [concept](../concept.md)).
- `cuno-engine` depends only on `cuno-core`. Each step of the graph carries everything needed to run it as values (the command, its inputs and outputs, the quoting rules, the name to display), and the engine reads neither `Cuno.toml` nor the kind of compiler.
  - Reason: so that the same commands can be compared between cuno's engine and Ninja (M11 in the [roadmap](../roadmap.md)). The crate dependencies guarantee that the engine cannot branch on settings or the kind of compiler.
- `cuno-test` holds only running tests and displaying their results. Building tests is one mode of `cuno-build`.
  - Reason: it only runs the executables it is given and collects the results, so it needs no knowledge of settings or compilers.
- `cuno-cli` gives `cuno-tools` the list of target files in "the places where the package's code lives" ([Project layout specification](project-layout.md#where-the-packages-code-lives)), and the path of compile_commands.json. `cuno-build` builds the list with the same walk as classifying sources (the output directory, links to directories, how upper and lower case are treated). What lint acts on is decided by the list; compile_commands.json only supplies each source's command. `cuno-tools` does not depend on `cuno-build`.
  - Reason: with two walks, the handling of the output directory and of other spellings of the same name would diverge (the same kind of mistake has been fixed several times in classifying sources). The command module (`cuno-cli`) holds no rules, so the walk is placed where classifying sources is.
- `cuno-build` does not depend on `cuno-deps` / `cuno-script`. Resolved dependencies and script results are passed by `cuno-cli` as data.
- Downloading and computing the SHA-256 live in one place, `cuno-fetch` (the caller compares the computed value with the one it expects), which returns a failure as a `cuno-fetch` error carrying the URL and curl's explanation, used by cuno's self-update (`cuno-self`) and by fetching dependencies (`cuno-deps`).
  - Reason: with the time limits and the reading of errors written in two places, only one of them would get fixed (a bug where curl kept waiting on a stalled connection has already been fixed once, in self-update). `cuno-core` is decided to be "only fourteen things several crates use in common", so the network and `sha2` do not go into it.
- **Library crates do not read the process's environment variables, command-line arguments, current directory, the location of the temporary directory or the number of CPU cores directly.** The cuno binary (`main.rs`) collects them and passes them as values (for example, passing the list of environment variables to cuno home resolution and to compiler detection).
  - Likewise, the OS cuno runs on (the host) is received as a value rather than decided directly with `cfg!` and the like. The target OS is distinguished from the host, as in [Configuration files specification](manifest.md). Today the target is always the host, and the binary passes the host as the target.
  - Reason: so that tests can construct any environment, and the behavior of a library does not depend on the environment of whatever process it happens to run in. Making the host a value lets branches for other OSes be tested on Windows CI as well.

## Owners of shared rules

A rule used by several commands is held in one place, by the crate below. Each command calls it rather than writing the same rule again.

| Rule | Owner |
|---|---|
| Interpreting command-line arguments, resolving settings, dispatching to each command, displaying errors and deciding the exit code | `cuno-cli` (using `cuno-core`'s classification) |
| Collecting input from the process, and ending the process | `cuno` |
| Error classification, output, cuno home, list of environment variables and how programs are looked up on `PATH`, environment of a child program, path identity, starting a built program, host OS, scratch directory, holding a file, rewriting a file, file times and sizes, the priority of a child program, quoting in response files | `cuno-core` |
| Finding the project, resolving paths the user wrote (in configuration files and command-line arguments), reading and validating `Cuno.toml` and the configuration files, the precedence of each value, layering the settings for the selected compiler, target and profile | `cuno-manifest` |
| Kinds of compiler, detection, selection precedence, environment resolution on Windows, version conditions, flag translation, how the target is represented | `cuno-toolchain` |
| Classifying sources (entry files, package body, tests), the output paths cuno decides, building the build graph, building tests, compile_commands.json, bundled headers, preparing the compiler used for the build (connecting `cuno-toolchain`'s detection, selection and environment resolution with the check of the standard library against the build settings) | `cuno-build` |
| Executing the build graph, recording what change detection needs, reading the header dependencies the compiler reports | `cuno-engine` |
| Running tests and displaying results | `cuno-test` |
| fmt / lint, generating `.clang-format` / `.clang-tidy` | `cuno-tools` |

- Settings are decided in this order: `cuno-manifest` reads each layer and decides the precedence of each value, `cuno-toolchain` selects the compiler from the result, and `cuno-manifest` layers `[platform.*]` / `[build.<compiler>]` / `[profile.*]` for the selected compiler, target and profile.
- Paths have two owners. Where a path the user wrote (in configuration files or command-line arguments) is resolved from belongs to `cuno-manifest`; where cuno puts its outputs (the layout inside `target/`) belongs to `cuno-build`.
  - Reason: the former is a question of what the configuration means and the latter a question of how the build works, and they change for different reasons.

## Repository layout

```text
cuno/
├── Cargo.toml        # the workspace, and also the cuno package (binary)
├── src/main.rs       # the cuno binary (the only file in src/)
├── crates/           # the crates above other than cuno (libraries, including cuno-cli)
├── tests/            # integration tests for cuno itself (actually invoke compilers)
├── docs/             # documentation (ja/ is the source of truth, en/ its translation)
└── site/             # the public site built from docs/ (VitePress)
```

- Everything the public site needs (the Node packages, the VitePress configuration, the sidebar's table of contents `toc.json`) is in `site/`. Only `site/` and the workflow that builds the site use Node.
  - Reason: splitting the site into its own repository is then a move of `site/`. Building and testing cuno itself does not need Node.
- As an exception, the logo and the terminal recording (`assets/`) are shared with the README, so they stay in `assets/` and the site serves them from there. Splitting the site copies them too.

- The bundled headers and sources (`test.h` / `test_main.c` / `test_registry.c` / `doctest_impl.cpp` / `doctest_main.cpp`) live in `crates/cuno-build/headers/cuno/` and the samples generated by `cuno new` live in `crates/cuno-cli/templates/`; each is embedded into the binary at build time.
  - Reason: a package published to crates.io contains only the files inside that crate's directory. A file that is embedded must live inside the crate that embeds it.
- The root is both the workspace and the `cuno` package.
  - Reason: unless the root is a package, the root `tests/` belongs to no package and is never built. Making the root the `cuno` package lets `tests/` run as integration tests of the cuno binary.
  - It also lets `cargo run` / `cargo install --path .` work at the root without `-p cuno`.

## Main external libraries

| Library | Purpose |
|---|---|
| clap | Command-line argument parsing |
| serde + toml | Loading configuration files |
| toml_edit | Rewriting configuration files (`cuno add`, `cuno remove`, `cuno toolchain default`, keeping comments and other keys) |
| serde_json | Reading and writing JSON (vswhere's output, MSVC's header dependencies, compile_commands.json, `cuno metadata`, `cuno ide vscode`, GoogleTest's and Catch2's test lists and results) |
| xxhash-rust (XXH3) | Hashing input contents for the change-detection record (`cuno-engine`), to read large files such as the objects a link reads quickly (#869). Separate from the hash used for names on disk (FNV-1a) |
| roxmltree | Reading XML (doctest's test lists and results; doctest does not write JSON) |
| yaml-rust2 | Reading a hand-written `.clang-format` / `.clang-tidy` (when `cuno init` takes them in) |
| semver | Comparing package versions |
| sha2 | Computing the SHA-256 of what is downloaded (`cuno-fetch`, used by `cuno self update` and by fetching dependencies) |
| winreg | Reading where the Windows SDK is installed (Windows only) |
| signal-hook | Receiving signals such as Ctrl+C and ending the tests that are running (Linux and macOS only; [Testing specification](testing.md#execution)) |

Embedding Lua (`cuno-script`) is not implemented, and no library for it has been added yet.

## Testing cuno itself

- Unit tests per crate.
- Integration tests that actually invoke the compilers (MSVC, Clang, GCC) (`tests/`).
- CI: GitHub Actions. Pull requests and main are both tested on Windows and Linux runners. macOS runners test pushes to main, release branches and manual runs, and never a pull request. macOS runs its tests as one job, on a runner of a fixed version. A job cancelled because no macOS runner was given (no step ran) is not a failure and is run again. When a CI run ends in failure and the only jobs that did not succeed (skipped jobs aside) are such jobs and the `ci` job, and no newer run exists for the branch, a separate workflow reruns that run's failed jobs automatically: at most twice per run (three attempts with the first), and not when any other job failed. The release workflow is not covered; it is rerun by hand. The tests of `install.sh` run as a step of the Linux and macOS test jobs: on pull requests and main only when `install.sh`, its test or the CI definition changed, and every time on release branches and manual runs (on macOS only where its job runs, so on Linux alone for a pull request).
  - Reason: `install.sh` rarely changes, so testing it when it changes and before a release is enough (#1134).
  - Reason (a step): a job of its own waited for a second macOS runner, which was often not given, and the job was cancelled (#1141).
  - Reason (rerun automatically): until somebody reran it by hand, main stayed red with nothing failed (#1146). When another job failed, it is fixed and pushed again, and the macOS job runs again then. A release is run and watched by the owner, so no mechanism is added that runs a publishing workflow without a person.
  - Reason (a cancelled job is rerun, and one job): a cancelled runner costs a rerun, but it never counts tests that did not run as passed. macOS runners are scarce, so fewer are asked for: one job. Split into three jobs, two of the three waited 15 minutes for a runner and were cancelled (#1009).
  - Reason (not on a pull request): a macOS runner was often not given, and a pull request waited longer than the change took. Of the last seven CI runs that ended in failure or cancellation, six were a macOS runner never given (#1160). In exchange, a change that breaks only on macOS (#970) is found once it is on main, which stays red until it is fixed, while other failures are harder to see. It is fixed in a pull request of its own. A change about macOS alone is checked on macOS before merging, by running CI by hand on a throwaway branch (`gh workflow run ci.yml --ref <branch>`).

## Rust

- edition 2024.
- **The MSRV (minimum supported Rust version) is 1.89.**
  - Reason: the file locking added to the standard library in 1.89 (`File::try_lock`) gives exclusion between processes on Linux too. The OS releases a lock when its process stops, so a cuno that has stopped never keeps others waiting ([Dependencies specification](dependencies.md#fetching-and-the-cache)).
  - Reason: it is the first version where `let` chains (`if let Some(x) = a && b`) are available in edition 2024. cuno has many places where conditions stack up, such as settings resolution, and these can be written without nesting.
  - cuno is distributed as prebuilt binaries, so the MSRV only affects users who build from source. We therefore think choosing a version newer than the edition 2024 minimum (1.85) costs little.
  - Raising the MSRV is a deliberate change, and this specification is updated when it happens.
- The toolchain is not pinned (no `rust-toolchain.toml`). CI checks both the MSRV and stable.


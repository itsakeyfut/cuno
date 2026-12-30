# Changelog

What each release of cuno changed. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and cuno follows
[semantic versioning](https://semver.org/). A release's section becomes its
release notes on GitHub.

## [Unreleased]

## [0.9.0-rc.1] - 2026-12-30

The checks the toolchains already have can be set from `Cuno.toml` and
fail CI when they fail: run-time hardening, ThreadSanitizer next to the
address and undefined-behaviour sanitizers, and lint rules named for
what they forbid. The [safety guide](https://itsakeyfut.github.io/cuno/guides/safety.html)
says what each check catches and what it does not; cuno promises no
more than the tools verify.

### Added

- `[build] hardening = "standard"` turns on the checks at run time
  that each compiler and standard library offer: the MSVC STL's,
  libstdc++'s and libc++'s hardened modes, `_FORTIFY_SOURCE=3` on an
  optimized build, and stack protection on the GNU-style drivers. An
  MSVC STL too old to have them is an error rather than a build
  without them.
- `sanitize = ["thread"]` builds with ThreadSanitizer on clang and
  GCC on Linux and macOS.
- `[lint] rules`: coding rules by name (`no-unsafe-functions`,
  `no-c-casts`, `no-unsafe-buffers` and others) that make `cuno lint`
  fail, beside the `recommended` and `strict` presets.
- With `-v`, each step that runs is preceded by why it runs: no record
  of an earlier build, the command changed, a file missing, an input
  changed or unreadable, or a same-named file appearing where the
  search looks.
- A failed compile or link is followed by the command of each step
  that failed, so it is read without a second run under `-v`; a
  response file is named by its path, and only the command of a rule
  that failed is shown.
- `examples/` has an index linking each example to its guide, and an
  example of a custom build rule.

### Changed

- UndefinedBehaviorSanitizer stops the program at its first report, so
  a test with undefined behaviour fails.
- A C++20 module interface among a package's sources is refused, in the
  build and in what editors and `cuno lint` read, rather than skipped.
- `cuno lint` writes the editors' files and runs the custom rules for
  every chosen package, checks or not, as the build does.
- On macOS, `cuno lint` analyses with `_FORTIFY_SOURCE` off, where it
  hid calls such as `strcpy` from the checks.

### Fixed

- A build ended by closing its window or by Task Manager on Windows
  left its compiles running; they now end with cuno. On Linux and
  macOS, `SIGTERM` and `SIGHUP` sent to cuno reach its steps.
- A misspelt key in a workspace member's `Cuno.toml` stopped the build
  but not `cuno fmt` or `cuno clean --profile` run from the root.
- `cuno lint --fix` reported success when clang-tidy could not write a
  fix (a read-only source on Windows).
- A step's inputs are read again when it is recorded, so an edit made
  while it ran is not recorded as built.
- A record's same-named files are compared as places in the search, so
  a library or header spelled two ways is one, and a junction made
  ahead on the include path is a new place.
- `cuno test --junit` joined a path that depends on the current
  drive's directory (`C:report.xml`) to the current directory; it is
  now refused, as every other path argument is.
- `cuno metadata`, `cuno ide vs` and `cuno ide vscode` read a package
  through the same checks as the build, and trust the same tool paths
  as `cuno fmt`.

## [0.8.0] - 2026-12-27

Builds are as fast as Ninja running the same commands. A build that
changes nothing takes 0.12 s on a generated 1,000-source C++ project
with MSVC, and a build after one source changes takes 6.3 s on 5,000
sources. Measured on 2026-12-14, before this release's work began, the
same builds took 2.35 s and 24.5 s. The toolchain's detection is remembered between builds,
files are stat'ed without being opened on Windows, and every step's
check is answered from one records file per profile. With MSVC's
incremental link, a build after one source changes now takes 2.4 s on
the same 5,000 sources.

### cuno's engine and Ninja

Measured with the same compiler commands run by both, on a generated
project of 1,000 and of 5,000 sources and on Godot 4.8's 2,927
compiles, on MSVC, clang and GCC:

| Case | Compiler | Clean build | A widely included header changed | Nothing changed |
|---|---|---|---|---|
| 1,000 sources | MSVC | +2.7% | +1.0% | 0.12 s (Ninja 0.05 s) |
| 1,000 sources | clang | +1.2% | +1.4% | 0.18 s (Ninja 0.05 s) |
| 1,000 sources | GCC | −2.5% | −9.0% | 0.16 s (Ninja 0.03 s) |
| 5,000 sources | MSVC | −0.4% | +1.4% | 0.99 s (Ninja 0.08 s) |
| 5,000 sources | clang | +3.0% | +2.0% | 1.10 s (Ninja 0.10 s) |
| 5,000 sources | GCC | +0.4% | −10.8% | 0.85 s (Ninja 0.12 s) |
| Godot | MSVC | +2.4% | +1.4% | 1.16 s (Ninja 0.11 s) |
| Godot | clang | −1.5% | +3.0% | 0.74 s (Ninja 0.13 s) |
| Godot | GCC | −0.7% | −0.3% | 1.13 s (Ninja 0.10 s) |

Percentages are cuno's time against Ninja's; below zero, cuno is
faster.

The two engines decide what to rebuild differently. Ninja is given a
build file by a generator and rebuilds a step when an input is newer
than its output. cuno reads `Cuno.toml` itself and keeps a record of
each step: its command, the compiler's identity, and the time, size and
content hash of everything the step read. A step runs again when any of
these differs, so a file restored with an older time is rebuilt, and a
header that appears earlier in the search path is noticed. When an
input's time changed but its content did not, the step is not run: on
GCC, an edit that leaves an object byte for byte the same skips the
link, which is why cuno is faster there. Checking all of this costs a
build that changes nothing about a second at 5,000 sources, against
Ninja's tenth of a second. The [build engine guide](https://itsakeyfut.github.io/cuno/guides/build-engine.html)
runs both cases against Ninja 1.13.2 and lists the cases cuno misses.

cuno keeps its own engine because it knows the project and Ninja does
not, and because a build tool that reports success with stale code is
worse than a slow one. Being level with Ninja on the same commands is
where this release stops. Past that, the time is the compilers' own:
starting the longest chain of steps first can gain under 2%, a cache
keyed on cuno's records could serve an object older than a header that
appeared since, and C++20 modules are a way to build projects that use
them, not a way to build the same sources faster.

### Added

- `cuno new` and `cuno init` take a C and a C++ standard together,
  `--std c17,c++20`, and write both keys; the sample is C++ calling C.
- On a terminal, a build shows a progress line: a bar, the count of
  steps done out of those it runs, and the packages running.
- `cuno --version` names the commit cuno was built from, its date and
  the target.
- `[build] linker` chooses the linker on Linux: `"default"`, `"mold"`
  or `"lld"`. `cuno doctor` shows the choice.
- `--priority` and `[build] priority` choose whether build steps run
  at low priority (the default) or normal.

### Changed

- On MSVC, an unoptimized executable with debug information and no
  `link-flags` links incrementally (`/INCREMENTAL`), and links in full
  when a library it reads changed since the last link.
- Build steps run below normal priority by default, so the machine
  stays usable during a build.
- A build keeps the records of its steps in one file per profile,
  `target/<profile>/.cuno-records`, beside each step's own record.
- What cuno learns from `cl.exe` is remembered in the output directory
  between builds, keyed on the compiler's file; Visual Studio's
  installations are still asked every build.
- On Windows, a file's time and size are read without opening it where
  Windows has `GetFileInformationByName` (Windows 11 24H2 and Windows
  Server 2025).
- compile_commands.json is written while the build runs.

### Fixed

- A recipe's CMake build ignored `-j` and ran Ninja's default
  parallelism; it now takes every job slot while nothing else runs.
- A generated header rewritten with the same time and size under
  another spelling of its path (MSVC lowercases paths, clang keeps the
  `#include` case, and an 8.3 short name is a third) left its object
  stale.
- A file written under another spelling of its path was judged by its
  old record.
- `cuno doctor` and `cuno toolchain list` at a workspace's root choose
  each member's compiler as the build does.
- The editors' files plan a project's rules without looking for their
  programs, and IntelliSense's options are quoted.
- `bench` and `coverage` are refused as profile names, from one list.

## [0.7.0] - 2026-12-18

`cuno test` runs GoogleTest, Catch2 and doctest suites as well as cuno's
own tests, each test in its own process under a time limit. Sanitizers
and coverage are one line in a profile, for the package, its
dependencies and recipes alike, and `cuno bench` measures benchmarks
written like tests. Results can be written as a JUnit report for CI.
GoogleTest and Catch2 join the recipe index.

### Added

- `[test] framework = "googletest"`, `"catch2"` or `"doctest"`: cuno
  fetches and builds the framework and runs its tests one process per
  test, beside cuno's own tests in the same files.
- A time limit per test, `[test] timeout` (60 seconds by default) and
  `cuno test --timeout`; a test that runs over is stopped with the
  processes it started and reported as failed.
- `cuno test --fail-fast` stops starting tests after the first failure.
- `[test] isolation = "batch"` runs several tests in one process, and
  runs a failed group again one test per process.
- `cuno test --junit <path>` writes the results as JUnit XML.
- `cuno_expect_crash` declares that a cuno test passes when the code
  stops with the given text on standard error.
- `cuno_check_eq` and the other comparisons compare strings by their
  characters, wide and Unicode strings in C++ included, and other C++
  types by their own operators.
- Sanitizers from a profile's `sanitize = ["address", "undefined"]`,
  applied to path dependencies, workspace members and recipes. On Linux,
  clang links the shared sanitizer runtime where it honours a program's
  options.
- Coverage from a profile's `coverage = true`, on MSVC, clang, clang-cl
  and GCC, reported per file and written to `lcov.info`.
- `cuno bench` builds the benchmarks in `benches/`, written with
  `cuno/bench.h`, and measures them one at a time.
- Custom build rules can run several commands in order, may match no
  input with `allow-empty`, and can copy their outputs beside the
  executables.
- `[workspace.profile.<name>]`: custom profiles every member takes.
- Recipes for GoogleTest and Catch2.

### Changed

- The C++20 lambda API of cuno's tests is gone; tests are written with
  the `cuno_test` macros in C and C++ alike.
- cuno's check macros used outside a cuno test stop the program with
  an error, instead of being ignored or stopping without a message.
- An unknown key close to a known one (a misspelling such as
  `[depedencies]`) is an error that names the key meant, in the user's
  own `Cuno.toml` files and `config.toml`. A key close to none stays a
  warning.
- The testing guide opens with what cuno's tests do that GoogleTest and
  Catch2 do not, and covers the time limit, coverage, benchmarks and the
  other frameworks.

### Fixed

- A rule's program is found on the user's `PATH` before the toolchain's
  directories.
- A source a rule had just generated is no longer compiled again, and
  its program relinked, by a build started within two seconds of it.
- A member's or path dependency's `Cuno.toml` warnings are shown; a
  member's misspelt table was ignored without a word.
- A C program that links a shared C++ library is linked with the C++
  driver.
- cuno's test runtime allocates nothing that a debug runtime's leak
  check reports as the program's.

## [0.6.0] - 2026-12-15

Several packages build together as a workspace, from one root, with one
lock and shared settings. Visual Studio and VS Code open a cuno project
and debug it, and `cuno metadata` describes it for other tools. Large
builds can take precompiled headers and unity builds. Custom profiles,
command aliases and a shared base of settings join `Cuno.toml`, and four
more libraries are in the recipe index: Dear ImGui, nlohmann/json,
spdlog and tinygltf. The documentation is published as a site.

### Added

- Workspaces: `[workspace]` members build, run and test together from
  the root, resolve into one `Cuno.lock`, write one
  `compile_commands.json`, and are formatted and linted together. Members
  inherit the workspace's build, toolchain, fmt and lint settings, take
  `[workspace.package]` values and `[workspace.dependencies]` by name, and
  a command run inside a member uses the workspace's lock.
- `cuno ide vs` writes a Visual Studio solution whose projects build with
  cuno and debug its programs; `cuno ide vscode` writes VS Code tasks and
  launch settings.
- `cuno metadata` prints the project, its targets, outputs and compiler
  as JSON for editors and other tools.
- Precompiled headers (`[build] precompiled-header`) and unity builds
  (`[build] unity`, `unity-exclude`), both opt-in.
- Custom profiles that inherit from another (`[profile.<name>]
  inherits`).
- `[alias]` for commands, in `Cuno.toml` or the user's config.
- A shared base of settings named by `[base]`, from a path or from Git,
  pinned in `Cuno.lock`.
- `cuno init` takes a hand-written `.clang-format` and `.clang-tidy` into
  `Cuno.toml`.
- Recipes that cuno builds from a list of sources, with definitions they
  give their own compiles, and recipes for Dear ImGui, nlohmann/json,
  spdlog and tinygltf.
- The documentation site: a home page, user guides and the
  specifications, in English and Japanese.

### Changed

- `[build] cache` is not used: any value but `none` is warned about and
  ignored. A build cache is not part of this release.
- `safec` is no longer accepted as a compiler name; it is an unknown name
  like any other.

### Fixed

- On Windows, links and archives pass their arguments in a response file,
  so a large program is no longer refused for its command line's length.
- clang and clang-cl build a project under a directory whose name holds
  `%`; an output directory holding `%`, which LLVM's linker cannot write
  into, is refused with what to do.
- Programs on `PATH` are found one way for every tool, and one that
  cannot run is skipped rather than chosen.
- An archive holding a symbolic link extracts on Windows, and names tar
  would change are refused.
- Text from outside cuno that cuno prints as data is escaped by its type.

## [0.5.0] - 2026-12-09

cuno runs on Linux and macOS as it does on Windows: build, run, test, fmt
and lint with GCC and Clang on Linux, and Apple Clang and LLVM's Clang on
macOS, with dependencies and recipes. Five more libraries are in the
recipe index: GLFW, Box2D, glm, stb and EnTT.

### Added

- Linux x64: GCC and Clang are found and chosen, and every command works,
  dependencies and recipes included. cuno for Linux is a static binary,
  installed with `install.sh` and updated with `cuno self update`.
- macOS arm64: Apple Clang and LLVM's Clang, with dependencies, recipes
  and installed libraries. cuno for macOS is installed with `install.sh`
  and updated with `cuno self update`.
- Header-only libraries in the recipe index, and recipes for GLFW, Box2D,
  glm, stb and EnTT.
- A recipe finds its releases from upstream's tags: `cuno add <name>`
  takes the newest release within the major version cuno verified, and a
  version you choose is checked upstream when you choose it.
- Fetching and building recipes show their progress on one line.
- The README gives the install command for Windows, Linux and macOS, and
  `INSTALL.md` says where each installer puts cuno, the `PATH` and
  `CUNO_HOME` settings, and how to uninstall.

### Changed

- `links` refuses a library's file name (`ssl.lib`, `libssl.so`) for
  every compiler, with the name to write instead.
- The dependency keys not available yet are the spec's list, each
  refused by name.

### Fixed

- `cuno new`, `cuno init` and `cuno vendor` run git without the
  variables a git hook sets (`GIT_DIR`), so a package gets its own
  repository.
- cl's version is read in the environment the build gives it, and a
  self update's `tar` gets none of the options `TAR_OPTIONS` would add.
- A lock another cuno holds on cuno home is said while waiting, and an
  error names it when it is held too long.
- A drive-relative path in an installed library's variable is refused.
- A MinGW recipe's import library is taken as `ld` would find it.
- The test headers build without warnings under GCC's and Clang's
  stricter warnings, and the C++23 sample builds where there is no
  `std::println`.
- A read-only `Cuno.toml` is refused on every system.

## [0.4.0] - 2026-12-06

Existing C/C++ libraries are used with `cuno add <name>`: cuno builds them
from a recipe with CMake. The bundled recipes are SDL3 and the Vulkan SDK.

### Added

- `cuno add <name>` adds a library from the recipe index bundled in cuno,
  built with CMake from its upstream release checked against its SHA-256,
  and shared across projects in cuno home. `[index] path` in the user's
  `config.toml` reads a local index instead, for writing recipes.
- `features` on a dependency from the index, and `system = true` to use
  an installed library (the Vulkan SDK) rather than build it.
- `cuno tree` shows each dependency's license; cuno warns of an LGPL
  library linked statically, of GPL, and of a license it cannot read.
- `cuno vendor` keeps the dependencies' sources in the repository, and
  builds use them without fetching.
- Custom rules (`[[build.rule]]`) make files during the build, re-run
  only when what they read changes; C/C++ sources they make are compiled
  with the package, and a dependency's rules run when the project allows
  them.
- `c-std` and `cxx-std` name each language's standard; `cuno new --std`
  chooses it, and `cuno new --compiler` records the compiler.
- `[lint.check-options]` passes a check's options to clang-tidy.
- A compiled dependency gets its own `Compiling` line; a crash exit code
  is named by `cuno run` and `cuno test`; test verdicts are colored, and a
  macro test is named by a string.

### Changed

- A recipe library's headers are system headers: their warnings do not
  stop the project's build.

### Removed

- `lang` and `edition`, from `Cuno.toml` and `cuno new`: write `c-std`
  and `cxx-std` instead.

### Fixed

- A dependency's standards, and each C++ compile's standard library, are
  checked against the compiler with that compile's own settings, and
  `cuno check` asks nothing of dependencies it does not build.
- clang's `CCC_OVERRIDE_OPTIONS` is left out of the compiler's
  environment, and LLVM is detected without it; a recipe's CMake gets no
  package roots or assembler flags from the user's environment.
- Bidirectional controls, line separators and other invisible characters
  in cuno's messages are shown escaped, and a message is one line, so a
  value cannot forge another.
- A dependency URL that holds credentials is refused, and `cuno add`
  never shows them.
- A file under `tests/` that registers no test fails the run.

## [0.3.0] - 2026-12-01

Packages can be libraries, and can depend on other packages: from a
directory, from Git, or from a URL.

### Added

- Library packages: a `[lib]` package builds a static library, or a
  shared library whose exports are marked with its `<NAME>_API` macro.
  `cuno new --lib` and `cuno init --lib` make one.
- Dependencies, built together with the package that depends on them: a
  path dependency from a directory, a Git dependency pinned to its commit
  in `Cuno.lock`, and a URL dependency checked against its SHA-256.
- `cuno add`, `cuno remove`, `cuno update`, `cuno tree` and `cuno fetch`.

### Changed

- `cuno init` reads `src/` as the build does, and stops when `src/` is
  another package or holds a directory it cannot read.

### Fixed

- Control characters in a compiler's, linker's or clang-tidy's output, and
  in a `Cuno.toml` value cuno names in an error, are shown escaped
  (`\x1b`), so a project cannot rewrite the terminal. Color passes only
  from a compiler cuno asked for it, and only color that shows text.
- `compile_commands.json`, a step's record and what a step printed are
  written to a new file and renamed, never through a link a project put
  in its output directory.
- curl reads no `.curlrc`, and `install.ps1` gives up on a download that
  stalls.
- `links` refuses a path, which is not a library name.

## [0.2.1] - 2026-11-29

### Fixed

- `cuno new` and `cuno init` refuse a path that depends on the current
  drive on Windows (`/x`, `C:x`), as every other path cuno takes does,
  instead of creating the package in that drive's current directory and
  reporting success.

## [0.2.0] - 2026-11-29

GCC joins MSVC, clang and clang-cl, and cuno installs, updates and removes
itself from its own releases.

### Added

- GCC (MinGW UCRT64 on Windows): detected, selected with `--compiler gcc`,
  and used by `cuno build`, `run`, `test`, `lint` and `doctor`, including
  projects whose paths are not ASCII.
- `cuno init`: makes the current directory a package.
- `cuno toolchain list` and `cuno toolchain default`: the compilers cuno
  finds, and the one to use by default on this machine.
- A PowerShell one-liner that installs cuno from its GitHub release, checked
  against the release's SHA-256.
- `cuno self update` and `cuno self uninstall`.
- Release candidates before each release, published as GitHub
  pre-releases; the installer's `-Version` takes one (`x.y.z-rc.n`) to try
  it, and neither the one-liner nor `cuno self update` installs one
  otherwise.
- `cuno new` writes a sample that prints as its C or C++ edition would.
- Guides: one per supported compiler, a migration guide from the tools cuno
  replaces, and the settings game projects choose; more examples, now split
  into C and C++.

### Changed

- The manifest is named `Cuno.toml`. On Windows a `cuno.toml` still opens as
  it; elsewhere a manifest named in another case is an error that says to
  rename it.
- `cuno fmt` no longer runs a tool that a project's `.cuno/config.toml`
  names in `[toolchain.paths]`; it takes tool paths from the user-level
  config and detection, and warns when the project names another
  clang-format.
- `cuno lint` takes `--target`, `--target-dir` and `-j`, as the build
  commands do.
- The install instructions say `cargo install --locked cuno`, so the
  dependency versions cuno was tested with are the ones installed.

### Fixed

- A build whose paths Windows cannot hold is refused before anything
  compiles, the same way for every compiler, instead of failing partway.
- An output directory given as a `\\?\` path is used in its plain form.
- A nested package is another package for `build`, `fmt` and `lint` alike.
- The output directory is marked on the path it is filled at, so
  `cuno clean` removes what the build wrote.
- A test registered twice from one place in one translation unit is refused.
- A tool's output quoted in an error is cut to a few lines by one rule.

## [0.1.0] - 2026-11-26

The first release: the whole C/C++ workflow, `cuno new` → `cuno fmt` →
`cuno lint` → `cuno test` → `cuno run`, from one `cuno.toml`, on Windows
x64 with MSVC, clang and clang-cl.

### Added

- `cuno new`: a C or C++ package with a sample, its tests, and a
  `.gitignore`.
- `cuno build`, `cuno run`, `cuno check` (`--tests`, `--all-targets`) and
  `cuno clean`: a built-in build engine with incremental, parallel builds,
  header dependency tracking, the `dev` and `release` profiles, and
  `compile_commands.json` for editors.
- `cuno test`: tests written beside the code or in `tests/`, with the bundled
  `cuno/test.hpp` and `cuno/test.h`; one process per test, run in parallel,
  output captured.
- `cuno fmt` and `cuno fmt --check`, with clang-format: the cuno style or a
  named one, `[fmt]` settings, and an `exclude` list.
- `cuno lint` and `cuno lint --fix`, with clang-tidy: the `recommended`,
  `strict` and `none` presets, `allow` / `warn` / `deny`, and an `exclude`
  list.
- `.clang-format` and `.clang-tidy` written from `cuno.toml` for editors.
- `cuno doctor`: what cuno finds on the machine, and a fix for each problem.
- Compiler detection and selection (Visual Studio and Build Tools, LLVM),
  the Windows build environment set up without a Developer Command Prompt,
  and a check that the compiler and clang-tidy pair with the MSVC standard
  library in use.
- `cuno.toml` and `.cuno/config.toml`, checked on reading: errors at their
  line, warnings for unknown keys.

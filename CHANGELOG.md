# Changelog

What each release of cuno changed. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and cuno follows
[semantic versioning](https://semver.org/). A release's section becomes its
release notes on GitHub.

## [Unreleased]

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

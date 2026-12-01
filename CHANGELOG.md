# Changelog

What each release of cuno changed. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and cuno follows
[semantic versioning](https://semver.org/). A release's section becomes its
release notes on GitHub.

## [Unreleased]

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

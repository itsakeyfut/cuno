//! Locating the C/C++ compilers that integration tests build with.
//!
//! This deliberately shares no code with cuno's own compiler detection: the
//! tests that use it are what that detection is checked against.
//!
//! # Where each compiler is looked for
//!
//! - **MSVC** (Windows only): the Visual Studio installation in
//!   `CUNO_TEST_VS_INSTALL` if set, otherwise the latest one with the C++ x64
//!   tools, as reported by `vswhere.exe`. Its environment is taken from
//!   `VC\Auxiliary\Build\vcvars64.bat`, once per test binary.
//! - **clang / clang-cl**: the directory in `CUNO_TEST_LLVM_BIN` if set,
//!   otherwise `PATH`. They run without the MSVC environment: on Windows clang
//!   finds the MSVC libraries and the Windows SDK itself. clang-cl is Windows
//!   only.
//! - **Apple Clang** (macOS only): `/usr/bin/clang` and `clang++`, Xcode's.
//!   On macOS, **clang** is LLVM's only: `CUNO_TEST_LLVM_BIN` must name it,
//!   the `clang` on `PATH` being Apple's.
//! - **gcc / g++** (MinGW-w64): the directory in `CUNO_TEST_GCC_BIN` if set,
//!   otherwise MSYS2's UCRT64 (`C:\msys64\ucrt64\bin`) on Windows and `PATH`
//!   elsewhere. They run with that directory first on `PATH`, where their
//!   compiler proper finds its DLLs.
//!
//! # When a compiler is missing
//!
//! A test that needs a missing compiler fails, naming the compiler and how to
//! install it or point the tests at it. Outside CI, setting
//! `CUNO_TEST_ALLOW_MISSING=1` turns that into a skip, reported on stderr in a
//! normal `cargo test` run. On CI (`CI=true`) a missing compiler always fails,
//! whatever else is set. See [`require`] and [`on_missing`].
//!
//! The `CUNO_TEST_*` variables are read by the test process only; like every
//! `CUNO_*` variable, they are removed from the programs a test runs.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// A compiler the tests can build with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compiler {
    /// Microsoft's `cl.exe`, with the environment from `vcvars64.bat`.
    Msvc,
    /// The GCC-style `clang` / `clang++` drivers.
    Clang,
    /// The MSVC-style `clang-cl` driver.
    ClangCl,
    /// MinGW-w64's `gcc` / `g++`.
    Gcc,
    /// Apple Clang, macOS's `/usr/bin/clang` / `clang++`.
    AppleClang,
}

/// The source language of a program to compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// C.
    C,
    /// C++.
    Cxx,
}

/// Why a compiler could not be used.
#[derive(Debug, Clone)]
pub struct Missing {
    /// The compiler's name, as in [`Compiler::name`].
    pub compiler: &'static str,
    /// What was looked for and where.
    pub detail: String,
}

/// What a test does about a [`Missing`] compiler.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Fail the test with this message.
    Fail(String),
    /// Skip the test, reporting this message.
    Skip(String),
}

impl Compiler {
    /// The name used in messages.
    pub fn name(self) -> &'static str {
        match self {
            Compiler::Msvc => "MSVC (cl.exe)",
            Compiler::Clang => "clang",
            Compiler::ClangCl => "clang-cl",
            Compiler::Gcc => "gcc",
            Compiler::AppleClang => "Apple Clang",
        }
    }

    /// A command that compiles `source` (in the current directory) to the
    /// executable `exe`, with the environment the compiler needs, or why the
    /// compiler is unavailable.
    pub fn compile(self, language: Language, source: &str, exe: &str) -> Result<Command, Missing> {
        let mut cmd = self.driver(language)?;
        match self {
            Compiler::Msvc | Compiler::ClangCl => {
                cmd.arg("/nologo");
                if language == Language::Cxx {
                    // Standard C++ exception handling; without it cl warns
                    // (C4530) on any use of <iostream>.
                    cmd.arg("/EHsc");
                }
                cmd.arg(source).arg(format!("/Fe:{exe}"));
            }
            Compiler::Clang | Compiler::Gcc | Compiler::AppleClang => {
                cmd.arg(source).arg("-o").arg(exe);
            }
        }
        Ok(cmd)
    }

    /// The compiler driver for `language` with the environment it needs and
    /// no arguments, for a test that writes its own command line.
    pub fn driver(self, language: Language) -> Result<Command, Missing> {
        Ok(match self {
            Compiler::Msvc => msvc_command()?,
            Compiler::Clang => Command::new(llvm_tool(
                self,
                match language {
                    Language::C => "clang",
                    Language::Cxx => "clang++",
                },
            )?),
            Compiler::ClangCl => Command::new(llvm_tool(self, "clang-cl")?),
            Compiler::Gcc => gcc_command(match language {
                Language::C => "gcc",
                Language::Cxx => "g++",
            })?,
            Compiler::AppleClang => apple_clang(match language {
                Language::C => "clang",
                Language::Cxx => "clang++",
            })?,
        })
    }
}

/// [`Compiler::driver`] under the missing-compiler policy of [`require`].
#[track_caller]
pub fn require_driver(compiler: Compiler, language: Language) -> Option<Command> {
    match compiler.driver(language) {
        Ok(cmd) => Some(cmd),
        Err(missing) => skip_or_fail(&missing),
    }
}

/// Returns a compile command for `compiler`, applying the missing-compiler
/// policy (see the module documentation) to the real environment: panics if
/// the compiler is missing and the test must fail, returns `None` (after
/// reporting it) if the test is to be skipped.
#[track_caller]
pub fn require(compiler: Compiler, language: Language, source: &str, exe: &str) -> Option<Command> {
    let missing = match compiler.compile(language, source, exe) {
        Ok(cmd) => return Some(cmd),
        Err(missing) => missing,
    };
    skip_or_fail(&missing)
}

/// The LLVM tool `name` (such as `clang-tidy`) beside the clang the tests
/// use, under the same missing-compiler policy as [`require`].
#[track_caller]
pub fn require_llvm_tool(name: &str) -> Option<PathBuf> {
    match llvm_tool(Compiler::Clang, name) {
        Ok(path) => Some(path),
        Err(missing) => skip_or_fail(&missing),
    }
}

/// `name` (`cmake`, `ninja`) as found on `PATH`, under the missing-compiler
/// policy: a recipe's tests need CMake and Ninja as a compiler's need it.
#[track_caller]
#[allow(dead_code)] // Only the recipe tests use it.
pub fn require_on_path(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let found = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(&file))
            .find(|candidate| candidate.is_file())
    });
    match found {
        Some(path) => Some(path),
        None => skip_or_fail(&Missing {
            compiler: "cmake/ninja",
            detail: format!("{file} is not on PATH"),
        }),
    }
}

/// Applies the missing-compiler policy to the real environment: panics when
/// the test must fail, and reports and returns `None` when it is skipped.
#[track_caller]
fn skip_or_fail<T>(missing: &Missing) -> Option<T> {
    let ci = std::env::var_os("CI").is_some_and(|v| v == "true");
    let allow = std::env::var_os("CUNO_TEST_ALLOW_MISSING").is_some_and(|v| v == "1");
    match on_missing(missing, ci, allow) {
        Outcome::Fail(message) => panic!("{message}"),
        Outcome::Skip(message) => {
            // Written to stderr directly rather than with `eprintln!`, which
            // the test harness captures and only shows for failing tests.
            let _ = writeln!(std::io::stderr(), "{message}");
            None
        }
    }
}

/// The missing-compiler policy: on CI always fail; elsewhere fail unless
/// skipping was allowed. The flags are parameters so that the policy can be
/// tested without changing the test process's environment.
pub fn on_missing(missing: &Missing, ci: bool, allow_missing: bool) -> Outcome {
    if allow_missing && !ci {
        return Outcome::Skip(format!(
            "skipped: {} not found: {}",
            missing.compiler, missing.detail
        ));
    }
    Outcome::Fail(format!(
        "{} not found: {}\n\
         Install it, or point the tests at an installation with \
         CUNO_TEST_VS_INSTALL (Visual Studio), CUNO_TEST_LLVM_BIN (LLVM) \
         or CUNO_TEST_GCC_BIN (GCC).\n\
         Outside CI, CUNO_TEST_ALLOW_MISSING=1 skips tests that need it.",
        missing.compiler, missing.detail
    ))
}

/// `name` (`clang`, `clang++`, `clang-cl`) from `CUNO_TEST_LLVM_BIN` or `PATH`.
fn llvm_tool(compiler: Compiler, name: &str) -> Result<PathBuf, Missing> {
    if compiler == Compiler::ClangCl && !cfg!(windows) {
        return Err(Missing {
            compiler: compiler.name(),
            detail: "clang-cl is only used on Windows".into(),
        });
    }
    let file = executable(name);
    let llvm_bin = std::env::var_os("CUNO_TEST_LLVM_BIN");
    if cfg!(target_os = "macos") && llvm_bin.is_none() {
        return Err(Missing {
            compiler: compiler.name(),
            detail:
                "on macOS CUNO_TEST_LLVM_BIN must name LLVM's bin; the clang on PATH is Apple's"
                    .into(),
        });
    }
    if let Some(dir) = llvm_bin {
        let path = Path::new(&dir).join(&file);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(Missing {
                compiler: compiler.name(),
                detail: format!(
                    "{} does not exist (from CUNO_TEST_LLVM_BIN)",
                    path.display()
                ),
            })
        };
    }
    find_in(std::env::var_os("PATH").unwrap_or_default(), &file).ok_or_else(|| Missing {
        compiler: compiler.name(),
        detail: format!("{file} is not on PATH"),
    })
}

/// `name` (`clang`, `clang++`) of Apple Clang, Xcode's in `/usr/bin`, on
/// macOS only.
fn apple_clang(name: &str) -> Result<Command, Missing> {
    let path = Path::new("/usr/bin").join(name);
    if !cfg!(target_os = "macos") || !path.is_file() {
        return Err(Missing {
            compiler: Compiler::AppleClang.name(),
            detail: "Apple Clang is macOS's /usr/bin/clang".into(),
        });
    }
    Ok(Command::new(path))
}

/// The directory the tests take GCC from: `CUNO_TEST_GCC_BIN`, else
/// MSYS2's UCRT64 on Windows, else the first on `PATH` holding `gcc`.
pub fn gcc_dir() -> Result<PathBuf, Missing> {
    let missing = |detail: String| Missing {
        compiler: Compiler::Gcc.name(),
        detail,
    };
    let gcc = executable("gcc");
    let dir = match std::env::var_os("CUNO_TEST_GCC_BIN") {
        Some(dir) => PathBuf::from(dir),
        None if cfg!(windows) => PathBuf::from(r"C:\msys64\ucrt64\bin"),
        None => find_in(std::env::var_os("PATH").unwrap_or_default(), &gcc)
            .and_then(|p| p.parent().map(Path::to_owned))
            .ok_or_else(|| missing(format!("{gcc} is not on PATH")))?,
    };
    if dir.join(&gcc).is_file() {
        Ok(dir)
    } else {
        Err(missing(format!(
            "{} does not exist",
            dir.join(&gcc).display()
        )))
    }
}

/// `name` (`gcc`, `g++`) from [`gcc_dir`], with that directory first on
/// `PATH`.
fn gcc_command(name: &str) -> Result<Command, Missing> {
    let dir = gcc_dir()?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(dir.clone()).chain(std::env::split_paths(&path)))
            .expect("a directory found on disk joins a PATH");
    let mut cmd = Command::new(dir.join(executable(name)));
    cmd.env("PATH", path);
    Ok(cmd)
}

/// `name` with the platform's executable suffix.
fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The first directory in the `PATH`-style list `dirs` that holds `file`.
fn find_in(dirs: impl AsRef<std::ffi::OsStr>, file: &str) -> Option<PathBuf> {
    std::env::split_paths(&dirs)
        .map(|dir| dir.join(file))
        .find(|path| path.is_file())
}

/// `cl.exe` with the environment of a developer prompt.
fn msvc_command() -> Result<Command, Missing> {
    let env = msvc_environment().clone()?;
    let get = |name: &str| {
        env.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let path = get("PATH").unwrap_or_default();
    let cl = find_in(path, "cl.exe").ok_or_else(|| Missing {
        compiler: Compiler::Msvc.name(),
        detail: "cl.exe is not on the PATH set by vcvars64.bat".into(),
    })?;
    let mut cmd = Command::new(cl);
    for name in ["INCLUDE", "LIB", "LIBPATH", "PATH"] {
        if let Some(value) = get(name) {
            cmd.env(name, value);
        }
    }
    Ok(cmd)
}

/// The environment `vcvars64.bat` sets up, resolved once per test binary
/// because it takes seconds.
fn msvc_environment() -> &'static Result<HashMap<String, String>, Missing> {
    static ENV: OnceLock<Result<HashMap<String, String>, Missing>> = OnceLock::new();
    ENV.get_or_init(resolve_msvc_environment)
}

#[cfg(not(windows))]
fn resolve_msvc_environment() -> Result<HashMap<String, String>, Missing> {
    Err(Missing {
        compiler: Compiler::Msvc.name(),
        detail: "MSVC is only available on Windows".into(),
    })
}

#[cfg(windows)]
fn resolve_msvc_environment() -> Result<HashMap<String, String>, Missing> {
    let install = match std::env::var_os("CUNO_TEST_VS_INSTALL") {
        Some(dir) => PathBuf::from(dir),
        None => vswhere_installation().map_err(|detail| Missing {
            compiler: Compiler::Msvc.name(),
            detail,
        })?,
    };
    vcvars_environment(&install)
}

/// The environment `vcvars64.bat` of the Visual Studio installation at
/// `install` sets up, or why it could not be obtained (including what
/// `vcvars64.bat` printed when it failed).
#[cfg(windows)]
pub fn vcvars_environment(install: &Path) -> Result<HashMap<String, String>, Missing> {
    use std::os::windows::process::CommandExt;

    let missing = |detail: String| Missing {
        compiler: Compiler::Msvc.name(),
        detail,
    };
    let vcvars = install.join(r"VC\Auxiliary\Build\vcvars64.bat");
    if !vcvars.is_file() {
        return Err(missing(format!("{} does not exist", vcvars.display())));
    }
    // `cmd /s /c "..."` strips only the outer quotes, so the quoted path
    // inside survives; Rust's own argument quoting does not suit cmd, hence
    // `raw_arg`.
    let output = Command::new("cmd")
        .raw_arg(format!(
            "/d /s /c \"call \"{}\" && echo {ENV_MARKER} && set\"",
            vcvars.display()
        ))
        .output()
        .map_err(|e| missing(format!("cmd could not run vcvars64.bat: {e}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    // vcvars64.bat reports its errors on stdout, so its output is kept rather
    // than discarded, and the environment is only what `set` printed after
    // the marker.
    let Some((_, env)) = stdout.split_once(ENV_MARKER) else {
        return Err(missing(format!(
            "{} failed:\n{}\n{}",
            vcvars.display(),
            stdout.trim_end(),
            String::from_utf8_lossy(&output.stderr).trim_end()
        )));
    };
    Ok(env
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect())
}

/// Printed between vcvars64.bat's own output and `set`'s; only reached when
/// vcvars64.bat succeeded.
#[cfg(windows)]
const ENV_MARKER: &str = "--- cuno-test: environment follows ---";

/// The installation path of the latest Visual Studio with the C++ x64 tools.
#[cfg(windows)]
fn vswhere_installation() -> Result<PathBuf, String> {
    let base = std::env::var_os("ProgramFiles(x86)").ok_or("ProgramFiles(x86) is not set")?;
    let vswhere = Path::new(&base).join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let output = Command::new(&vswhere)
        .args(["-latest", "-products", "*", "-requires"])
        .arg("Microsoft.VisualStudio.Component.VC.Tools.x86.x64")
        .args(["-property", "installationPath"])
        .output()
        .map_err(|e| format!("{} could not run: {e}", vswhere.display()))?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() {
        return Err("vswhere found no Visual Studio with the C++ x64 tools".into());
    }
    Ok(PathBuf::from(path))
}

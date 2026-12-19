//! Shared support for cuno's integration tests.
//!
//! Include it from a test file with `mod support;`. A typical test creates a
//! [`Project`], writes the files it needs, runs `cuno` in it and asserts the
//! exact result:
//!
//! ```ignore
//! let project = Project::new().file("Cuno.toml", "[package]\nname = \"demo\"\n");
//! project.cuno(&["--version"]).assert(0, "cuno 0.1.0\n", "");
//! ```
//!
//! Every program runs with a hermetic environment (see [`hermetic`]) and a
//! cuno home of its own (see [`Project::home`]), so neither the developer's or
//! the CI runner's environment nor their real cuno home can change a result.

// Each test file compiles its own copy of this module and uses only part of
// it; without this, `clippy -D warnings` fails on the helpers a given file
// does not call.
#![allow(dead_code)]

pub mod archive;
pub mod compilers;
#[cfg(target_os = "linux")]
pub mod here;
pub mod pe;
pub mod tool;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A fresh directory for one test, under the system temp directory, removed
/// when the `Project` is dropped (also when the test panics). It holds the
/// project itself and, beside it, the cuno home the test's programs use.
pub struct Project {
    root: tempfile::TempDir,
    project: PathBuf,
    home: PathBuf,
}

impl Project {
    /// An empty project, with an empty cuno home, in a new, uniquely named
    /// directory.
    pub fn new() -> Project {
        let root = tempfile::Builder::new()
            .prefix("cuno-test-")
            .tempdir()
            .expect("a temporary directory should be created");
        // On macOS the temporary directory is reached through a link
        // (`/var` is `/private/var`), and cuno names what it holds by
        // where it is: the tests do too.
        let base = if cfg!(target_os = "macos") {
            std::fs::canonicalize(root.path()).expect("the temporary directory exists")
        } else {
            root.path().to_owned()
        };
        let project = base.join("project");
        let home = base.join("home");
        for dir in [&project, &home] {
            std::fs::create_dir(dir).expect("the test's directories should be created");
        }
        Project {
            root,
            project,
            home,
        }
    }

    /// Writes `contents` to `path` inside the project, creating any parent
    /// directories. `path` is relative and `/`-separated. Returns `self` so
    /// that files can be chained.
    ///
    /// The file is dated an hour back, as a project's files are when a
    /// build starts: a build does not record a step whose input changed
    /// within two seconds of its start (`docs/en/specs/build.md`, "Deciding
    /// what changed"), so a file written just now would leave a test's
    /// first build unrecorded and its second running everything again.
    pub fn file(self, path: &str, contents: &str) -> Project {
        let full = self.project.join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).expect("parent directories should be created");
        }
        std::fs::write(&full, contents).expect("the file should be written");
        let an_hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&full)
            .and_then(|file| file.set_modified(an_hour_ago))
            .expect("the file's time should be set");
        self
    }

    /// The project's directory.
    pub fn path(&self) -> &Path {
        &self.project
    }

    /// The cuno home every program run from this project sees as `CUNO_HOME`.
    /// It sits beside the project directory rather than inside it, so nothing
    /// that walks or scans the project can come across it, and it is empty
    /// unless a test writes into it. Without it, cuno would fall back to the
    /// developer's real `%USERPROFILE%\.cuno`.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Runs the built `cuno` binary with `args`, in the project directory.
    pub fn cuno(&self, args: &[&str]) -> Run {
        self.run(env!("CARGO_BIN_EXE_cuno"), args)
    }

    /// Runs `program` with `args` in the project directory, with the same
    /// hermetic environment as [`Project::cuno`]. Used to run programs other
    /// than cuno, such as what cuno builds.
    pub fn run(&self, program: impl AsRef<OsStr>, args: &[&str]) -> Run {
        let mut cmd = Command::new(program);
        cmd.args(args);
        self.run_command(cmd)
    }

    /// Runs a prepared `cmd` in the project directory, with the same hermetic
    /// environment as [`Project::run`]. Variables `cmd` sets itself are kept
    /// unless [`hermetic`] removes them; used for compilers, which need an
    /// environment of their own (see [`compilers`]). `CUNO_HOME` is always
    /// [`Project::home`].
    pub fn run_command(&self, cmd: Command) -> Run {
        self.run_command_with(cmd, &[])
    }

    /// [`Project::run_command`] with `vars` set after the environment is
    /// made hermetic, so that a `CUNO_*` variable a test sets survives.
    pub fn run_command_with(&self, mut cmd: Command, vars: &[(&str, &str)]) -> Run {
        // The project, unless the test chose a directory in it.
        if cmd.get_current_dir().is_none() {
            cmd.current_dir(self.path());
        }
        hermetic(&mut cmd, std::env::vars_os().map(|(name, _)| name));
        // After `hermetic`, which removes every inherited `CUNO_*` variable.
        cmd.env("CUNO_HOME", &self.home);
        cmd.envs(vars.iter().copied());
        let output = cmd.output().expect("the program should start");
        // Decoded leniently: cuno passes a compiler's output through as the
        // compiler wrote it, which on a Japanese Visual Studio is CP932, not
        // UTF-8. cuno's own lines are ASCII and compare exactly either way.
        Run {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

/// The compilers cuno can select on this machine, in the order `cuno
/// toolchain list` gives them. A test that needs two places to select
/// different compilers takes two of them, and returns early where there
/// are fewer.
pub fn selectable_compilers() -> Vec<String> {
    let outside = Project::new();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["toolchain", "list"]);
    let run = outside.run_command(cmd);
    (run.stdout.lines())
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (name, version) = (words.next()?, words.next()?);
            let compiler = !name.starts_with("clang-format") && !name.starts_with("clang-tidy");
            // A line whose second word is not a version says `not found`
            // or `not usable`.
            let found = version.starts_with(|c: char| c.is_ascii_digit());
            (compiler && found).then(|| name.to_owned())
        })
        .collect()
}

/// A workspace whose members are each a C++ program, `members` giving each
/// one's name and the text after its `[package]` table, under a root whose
/// `Cuno.toml` ends with `root`. The root has no `[package]`, so it is not
/// a project itself.
pub fn workspace_of(members: &[(&str, &str)], root: &str) -> Project {
    let names: Vec<String> = members.iter().map(|(n, _)| format!("\"{n}\"")).collect();
    let mut p = Project::new().file(
        "Cuno.toml",
        &format!("[workspace]\nmembers = [{}]\n\n{root}", names.join(", ")),
    );
    for (name, rest) in members {
        p = p
            .file(
                &format!("{name}/Cuno.toml"),
                &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n{rest}"),
            )
            .file(&format!("{name}/src/main.cpp"), "int main() {}\n");
    }
    p
}

/// Removes from `cmd` every variable that could change cuno's output: the
/// colour variables clap reads (`CLICOLOR_FORCE`, `CLICOLOR`, `NO_COLOR`), and
/// every variable among `inherited` whose name starts with `CUNO_` (in any
/// case).
///
/// `inherited` is the names of the variables the child would inherit. It is a
/// parameter so that tests can pass synthetic names instead of modifying the
/// test process's own environment, which needs `unsafe` in edition 2024.
pub fn hermetic(cmd: &mut Command, inherited: impl Iterator<Item = OsString>) {
    for name in ["CLICOLOR_FORCE", "CLICOLOR", "NO_COLOR"] {
        cmd.env_remove(name);
    }
    for name in inherited {
        // Upper-cased because Windows variable names are case-insensitive.
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("CUNO_")
        {
            cmd.env_remove(name);
        }
    }
}

/// `path` as a `file://` URL: `file:///C:/x/y` on Windows, `file:///x/y`
/// elsewhere.
pub fn file_url(path: &Path) -> String {
    let path = path.display().to_string().replace('\\', "/");
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{path}")
}

/// What a finished process returned and printed.
#[derive(Debug)]
pub struct Run {
    /// The exit code, or `None` if the process was terminated by a signal.
    pub code: Option<i32>,
    /// Everything written to stdout.
    pub stdout: String,
    /// Everything written to stderr.
    pub stderr: String,
}

impl Run {
    /// Asserts the exit code, stdout and stderr exactly. On failure the
    /// message shows all three, expected and actual, so a failing test
    /// explains itself.
    #[track_caller]
    pub fn assert(&self, code: i32, stdout: &str, stderr: &str) {
        if self.code == Some(code) && self.stdout == stdout && self.stderr == stderr {
            return;
        }
        panic!(
            "process result differs\n\
             --- exit code\nexpected: {code}\nactual:   {:?}\n\
             --- stdout\nexpected:\n{stdout}\nactual:\n{}\n\
             --- stderr\nexpected:\n{stderr}\nactual:\n{}",
            self.code, self.stdout, self.stderr,
        );
    }
}

/// `bytes` placed at `path` as a program a test then runs, directly or
/// through cuno. Every program an integration test writes is placed
/// through this or [`copy_executable`] (#671); a crate's unit tests, which
/// cannot reach this module, do the same or retry on `ETXTBSY`.
///
/// Off Windows a descriptor this process opens to write the file can be
/// inherited by a program another test thread starts at that moment, and
/// until that program has replaced itself (`exec`), running the file fails
/// with `ETXTBSY` ("Text file busy"). So the bytes go to a file beside it,
/// and `cp` makes the program: the only descriptor that writes it is
/// `cp`'s own. Windows has no such race.
pub fn put_executable(path: &Path, bytes: &[u8]) {
    if cfg!(windows) {
        std::fs::write(path, bytes).unwrap();
        return;
    }
    let mut staged = path.as_os_str().to_owned();
    staged.push(".staged");
    let staged = PathBuf::from(staged);
    std::fs::write(&staged, bytes).unwrap();
    copy_executable(&staged, path);
    std::fs::remove_file(&staged).unwrap();
}

/// The program at `from` copied to `to`, to be run: by `cp` off Windows,
/// for the reason [`put_executable`] gives.
pub fn copy_executable(from: &Path, to: &Path) {
    #[cfg(windows)]
    std::fs::copy(from, to).unwrap();
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let copied = Command::new("cp").arg(from).arg(to).status().unwrap();
        assert!(copied.success(), "cp {} {}", from.display(), to.display());
        // By path, not by a descriptor of this process.
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Asserts that the last build in the project at `root` compiled with
/// `compiler`: the program `compile_commands.json` names. A test written
/// once and called for each compiler (see [`per_compiler`]) could otherwise
/// build every time with one compiler and pass, the others never run.
#[track_caller]
pub fn assert_compiled_with(root: &Path, compiler: compilers::Compiler, at: &str) {
    use compilers::Compiler;
    let path = root.join("compile_commands.json");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{at}: {}: {e}", path.display()));
    let entries: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{at}: {}: {e}", path.display()));
    let program = entries[0]["arguments"][0]
        .as_str()
        .unwrap_or_else(|| panic!("{at}: no compiler in {}", path.display()));
    let stem = Path::new(program)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    // The C and C++ drivers of each compiler; a match, so a new compiler
    // has to say what it is run as.
    let expected: &[&str] = match compiler {
        Compiler::Msvc => &["cl"],
        Compiler::Clang | Compiler::AppleClang => &["clang", "clang++"],
        Compiler::ClangCl => &["clang-cl"],
        Compiler::Gcc => &["gcc", "g++"],
    };
    assert!(
        expected.contains(&stem.as_str()),
        "{at}: compiled with {program}, not {compiler:?}"
    );
}

/// One test per compiler, in a module named after the test the loop was,
/// so the compilers run in parallel rather than one after another:
///
/// ```ignore
/// support::per_compiler! {
///     /// (the test's doc comment)
///     the_test = check,
///     [msvc = Msvc, clang = Clang, clang_cl = ClangCl]
/// }
/// ```
///
/// writes `the_test::msvc`, `the_test::clang` and `the_test::clang_cl`, each
/// calling `check(name, compiler)` with the compiler's entry in the file's
/// `COMPILERS`. `check` is any expression callable that way, and sees the
/// file's items.
///
/// Each test first asserts that its function name is that entry with `-`
/// read as `_`: a test named for one compiler and handed another would
/// pass, the other compiler building just as well, and only this assertion
/// would catch it. That holds the macro to what it hands `check`; whether
/// `check` then builds with it is held by [`assert_compiled_with`], which
/// every `check` calls. The module also gets `every_compiler_is_split`,
/// which fails when the file's `COMPILERS` and the list given here differ.
///
/// An entry may carry attributes of its own, `[#[cfg(windows)] msvc =
/// Msvc, clang = Clang]`, which go on its test and on its place in the
/// split: a compiler only some systems have, listed under the same
/// `#[cfg]` in `COMPILERS`.
///
/// The doc comment goes inside the invocation: above it, rustc warns that it
/// documents nothing.
// Defined in `support`, which every test binary includes, and used by only
// some of them.
#[allow(unused_macros)]
macro_rules! per_compiler {
    ($(#[$doc:meta])* $test:ident = $check:expr,
     [$($(#[$only:meta])* $fn_name:ident = $compiler:ident),+ $(,)?]) => {
        $crate::support::per_compiler! {
            $(#[$doc])* $test = $check, attrs = {},
            [$($(#[$only])* $fn_name = $compiler),+]
        }
    };
    // `attrs` go on every compiler's test: `{ #[ignore = "why"] }`.
    ($(#[$doc:meta])* $test:ident = $check:expr, attrs = $attrs:tt,
     [$($(#[$only:meta])* $fn_name:ident = $compiler:ident),+ $(,)?]) => {
        $(#[$doc])*
        mod $test {
            // The file's items, `COMPILERS` and the check among them; a check
            // written inline may use nothing else from the file.
            #[allow(unused_imports)]
            use super::*;

            /// The compilers this test is split over, in order.
            const SPLIT: &[$crate::support::compilers::Compiler] =
                &[$($(#[$only])* $crate::support::compilers::Compiler::$compiler),+];

            /// The compiler's name in the file's `COMPILERS`.
            fn name(compiler: $crate::support::compilers::Compiler) -> &'static str {
                COMPILERS
                    .iter()
                    .find(|(_, c)| *c == compiler)
                    .map(|(name, _)| *name)
                    .unwrap_or_else(|| panic!("{compiler:?} is not in COMPILERS"))
            }

            $(
                $crate::support::with_attrs! { $attrs
                $(#[$only])*
                #[test]
                fn $fn_name() {
                    let compiler = $crate::support::compilers::Compiler::$compiler;
                    let name = name(compiler);
                    assert_eq!(
                        stringify!($fn_name),
                        name.replace('-', "_"),
                        "the test is named for another compiler than it runs"
                    );
                    ($check)(name, compiler);
                }
                }
            )+

            /// Every compiler in `COMPILERS` has a test here, and no other.
            #[test]
            fn every_compiler_is_split() {
                let listed: Vec<_> = COMPILERS.iter().map(|(_, c)| *c).collect();
                assert_eq!(SPLIT, listed.as_slice(), "COMPILERS and the split differ");
            }
        }
    };
}
/// `item` with the attributes in braces before it: what lets
/// [`per_compiler!`] put one set of attributes on each test it repeats.
#[allow(unused_macros)]
macro_rules! with_attrs {
    ({ $(#[$attr:meta])* } $($item:tt)*) => {
        $(#[$attr])* $($item)*
    };
}
#[allow(unused_imports)]
pub(crate) use with_attrs;

// The path `support::per_compiler!` the test files call it by; unused, as
// the macro is, in the binaries that split nothing.
#[allow(unused_imports)]
pub(crate) use per_compiler;

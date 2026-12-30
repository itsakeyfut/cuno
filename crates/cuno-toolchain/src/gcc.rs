//! MinGW GCC: finding `gcc` (and the `g++` beside it). See
//! `docs/en/specs/toolchain.md`, "MinGW (GCC)".
//!
//! Nothing here runs unless GCC is wanted: the detection of every build
//! (`prepare::detect`) calls it only when GCC is needed, so an MSVC or
//! Clang build, `cuno fmt` and `cuno lint` never start a GCC.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use cuno_core::Env;

use crate::{HostOs, Runner, ToolchainError, Version};
use cuno_core::child::{Child, child_env};

/// The MSYS2 directories searched on Windows after `PATH`, in order: the
/// UCRT64 environment, then MINGW64 (whose GCC is found, and refused for
/// its C runtime, so the error can report why).
const MSYS2_DIRS: [&str; 2] = [r"C:\msys64\ucrt64\bin", r"C:\msys64\mingw64\bin"];

/// Where a copy of GCC was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The path written in `[toolchain.paths] gcc`.
    Configured,
    /// A directory on `PATH`.
    Path,
    /// One of MSYS2's standard directories.
    Msys2,
}

/// One copy of GCC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gcc {
    /// `gcc`; its `g++` is the one in the same directory.
    pub path: PathBuf,
    /// What running it reported.
    pub probe: Probe,
    /// Where it was found.
    pub origin: Origin,
}

impl Gcc {
    /// The version, when it gave one.
    pub fn version(&self) -> Option<Version> {
        match &self.probe {
            Probe::Ran { version, .. } => Some(*version),
            _ => None,
        }
    }

    /// The `g++` beside it (`docs/en/specs/toolchain.md`, "MinGW (GCC)").
    pub fn cxx(&self, host: HostOs) -> PathBuf {
        self.path.with_file_name(host.executable("g++"))
    }
}

/// What running a copy of GCC reported, each part read from output that
/// no locale changes
/// (`docs/en/specs/toolchain.md`, "MinGW (GCC)").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    /// It ran and gave its version.
    Ran {
        /// What `-dumpfullversion` printed (`14.2.0`).
        version: Version,
        /// Whether `--version`'s first line marks a snapshot
        /// (`experimental`, `prerelease`).
        prerelease: bool,
        /// What `-dumpmachine` printed (`x86_64-w64-mingw32`), if anything.
        target: Option<String>,
        /// Whether its C runtime is UCRT: its `_mingw.h` defines `_UCRT`.
        /// Asked on Windows only, and `false` elsewhere.
        ucrt: bool,
    },
    /// It ran but gave no version that could be read.
    NoVersion,
    /// It is Clang under GCC's name (a `gcc -> clang` link): `--version`'s
    /// first line names `clang version`.
    Clang,
    /// It could not be started, or exited with an error.
    Failed,
}

/// Every copy of GCC, in the spec's search order: the configured path,
/// `PATH` (absolute entries only), then MSYS2's standard directories (on
/// Windows). The same file found twice is listed once. Not finding GCC is
/// not an error; a configured path with no file is.
pub fn find_gcc(
    env: &Env,
    host: HostOs,
    explicit: Option<&Path>,
    run: &dyn Runner,
) -> Result<Vec<Gcc>, ToolchainError> {
    let msys2: Vec<PathBuf> = MSYS2_DIRS.iter().map(PathBuf::from).collect();
    find_in(env, host, explicit, &msys2, run)
}

/// [`find_gcc`] with MSYS2's directories given, so a test can substitute
/// its own.
fn find_in(
    env: &Env,
    host: HostOs,
    explicit: Option<&Path>,
    msys2: &[PathBuf],
    run: &dyn Runner,
) -> Result<Vec<Gcc>, ToolchainError> {
    let mut candidates: Vec<(PathBuf, Origin)> = Vec::new();
    if let Some(path) = explicit {
        // A path the user wrote is not passed over when it cannot run: it
        // is used, and fails loudly, rather than silently replaced.
        if !path.is_file() {
            return Err(ToolchainError::ConfiguredToolMissing {
                setting: "[toolchain.paths] gcc".to_owned(),
                path: path.to_owned(),
            });
        }
        candidates.push((path.to_owned(), Origin::Configured));
    }
    let file = host.executable("gcc");
    let mut dirs: Vec<(PathBuf, Origin)> = env
        .search_dirs()
        .into_iter()
        .map(|dir| (dir, Origin::Path))
        .collect();
    if host == HostOs::Windows {
        dirs.extend(msys2.iter().map(|d| (d.clone(), Origin::Msys2)));
    }
    let looked: Vec<(PathBuf, Origin)> = (dirs.into_iter())
        .map(|(dir, origin)| (dir.join(&file), origin))
        .collect();
    // As every program on `PATH` is found: off Windows, a file that cannot
    // run is passed over (`toolchain.md`, "Detection").
    let paths: Vec<PathBuf> = looked.iter().map(|(path, _)| path.clone()).collect();
    candidates.extend(
        (looked.into_iter().zip(host.runnable(&paths)))
            .filter(|(_, can)| *can)
            .map(|(candidate, _)| candidate),
    );
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut found = Vec::new();
    for (path, origin) in candidates {
        let identity = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if seen.contains(&identity) {
            continue;
        }
        seen.push(identity);
        let probe = probe(&path, host, run, env);
        found.push(Gcc {
            path,
            probe,
            origin,
        });
    }
    Ok(found)
}

/// What `gcc` prints for `args`, when it ran and succeeded.
/// It runs in its own directory, which holds no headers: `-include` looks
/// in the working directory first, and cuno's is the project's.
fn ask(path: &Path, args: &[&str], run: &dyn Runner, env: &Env) -> Option<String> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let cwd = path.parent().unwrap_or(Path::new("."));
    run.run_in(path, &args, env, cwd)
        .ok()
        .filter(|o| o.success)
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The environment `gcc` runs in, for detection and the build alike: `env`
/// without the variables compilers read flags and paths from
/// ([`Child::Compiler`]), so detection judges the GCC the build
/// runs, and with the directory holding `gcc` first on `PATH`, since its
/// compiler proper loads DLLs from there and fails silently when it is not
/// on `PATH` (`docs/en/specs/toolchain.md`, "MinGW (GCC)").
pub fn env_for(gcc: &Path, env: &Env) -> Env {
    let env = &child_env(env, Child::Compiler).env;
    let Some(dir) = gcc.parent() else {
        return env.clone();
    };
    let rest = env
        .get("PATH")
        .map(|p| std::env::split_paths(p).collect::<Vec<_>>())
        .unwrap_or_default();
    match std::env::join_paths(std::iter::once(dir.to_owned()).chain(rest)) {
        Ok(path) => env.with("PATH", path),
        Err(_) => env.clone(),
    }
}

/// Runs `gcc` for its version, whether it is a snapshot, its target and
/// its C runtime, or finds it is Clang, with its own directory first on
/// `PATH`.
fn probe(path: &Path, host: HostOs, run: &dyn Runner, env: &Env) -> Probe {
    let env = &env_for(path, env);
    let full = ask(path, &["-dumpfullversion"], run, env);
    let banner = ask(path, &["--version"], run, env).unwrap_or_default();
    let first = banner.lines().next().unwrap_or_default();
    // Clang named `gcc` prints nothing for `-dumpfullversion`, which
    // would read as a GCC that printed no version, and a Clang that
    // did print one would give Clang's version. Its banner shows what
    // it is either way (`docs/en/specs/toolchain.md`, "MinGW (GCC)").
    if first.contains("clang version") {
        return Probe::Clang;
    }
    let Some(full) = full else {
        return Probe::Failed;
    };
    let Some(version) = Version::find_in(full.trim()) else {
        return Probe::NoVersion;
    };
    let prerelease = first.contains("experimental") || first.contains("prerelease");
    let target = ask(path, &["-dumpmachine"], run, env)
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    // Whether the C runtime is UCRT matters only for MinGW, so it is
    // checked on Windows only. A Linux GCC has no `_mingw.h`; told to
    // include it, it would fail to preprocess and be judged unable to run.
    // Selection there reads the target and the version alone
    // (`docs/en/specs/toolchain.md`, "Linux").
    let (empty_input, mingw): (&str, &[&str]) = match host {
        HostOs::Windows => ("NUL", &["-include", "_mingw.h"]),
        HostOs::Linux | HostOs::Macos | HostOs::Other(_) => ("/dev/null", &[]),
    };
    let args: Vec<&str> = ["-dM", "-E", "-x", "c"]
        .into_iter()
        .chain(mingw.iter().copied())
        .chain([empty_input])
        .collect();
    // A GCC that cannot preprocess cannot build either; calling it MSVCRT
    // would send its user to install the GCC they already have.
    let Some(macros) = ask(path, &args, run, env) else {
        return Probe::Failed;
    };
    let ucrt = macros.lines().any(|l| {
        let mut words = l.split_whitespace();
        words.next() == Some("#define") && words.next() == Some("_UCRT")
    });
    Probe::Ran {
        version,
        prerelease,
        target,
        ucrt,
    }
}

/// What a GCC builds with besides its command line, which the build records
/// so that a change to it is not missed (`docs/en/specs/build.md`,
/// "Deciding what changed").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Install {
    /// The directories it searches for `#include <...>`, in its order: they
    /// play the part `INCLUDE` plays for MSVC, so a header a project puts in
    /// front of one of them is looked for by its name inside them
    /// (`sys/stat.h`, not `stat.h`).
    pub include: Vec<PathBuf>,
    /// Each runtime file it links into every program, with its size and
    /// time: MSYS2 updates these (crt, winpthreads) without changing GCC's
    /// version.
    pub runtime: Vec<String>,
}

/// The files GCC links into every program, statically: its start-up code,
/// MinGW's runtime, its own and the C++ runtime, and winpthread.
pub const RUNTIME_FILES: [&str; 9] = [
    "crt2.o",
    "libmingw32.a",
    "libmingwex.a",
    "libgcc.a",
    "libgcc_eh.a",
    "libstdc++.a",
    "libstdc++exp.a",
    "libwinpthread.a",
    "libucrt.a",
];

/// Asks the GCC at `path` where its headers and libraries are, in `env`
/// (the build's, with GCC's directory on `PATH`) and in its own directory,
/// with its messages untranslated so they can be read.
pub fn install(
    path: &Path,
    host: HostOs,
    env: &Env,
    run: &dyn Runner,
) -> Result<Install, ToolchainError> {
    let env = env.with("LC_ALL", "C".into()).without(&["LANGUAGE"]);
    let cwd = path.parent().unwrap_or(Path::new("."));
    let empty_input = match host {
        HostOs::Windows => "NUL",
        HostOs::Linux | HostOs::Macos | HostOs::Other(_) => "/dev/null",
    };
    let ask = |asked: &'static str, args: &[&str], stderr: bool| {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let unreadable = move |output: String| ToolchainError::DriverUnreadable {
            compiler: "gcc",
            path: path.to_owned(),
            asked,
            output,
            host,
        };
        let output = run
            .run_in(path, &args, &env, cwd)
            .map_err(|e| unreadable(e.to_string()))?;
        let text = String::from_utf8_lossy(if stderr {
            &output.stderr
        } else {
            &output.stdout
        })
        .into_owned();
        if !output.success {
            return Err(unreadable(
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ));
        }
        Ok((text, unreadable))
    };
    // C++'s list holds C's, and its own headers before them.
    let (verbose, unreadable) = ask(
        "where its headers are",
        &["-E", "-v", "-x", "c++", empty_input],
        true,
    )?;
    let include = search_list(&verbose).ok_or_else(|| unreadable(verbose.clone()))?;
    let (dirs, unreadable) = ask("where its libraries are", &["-print-search-dirs"], false)?;
    let libraries = dirs
        .lines()
        .find_map(|l| l.strip_prefix("libraries: ="))
        .ok_or_else(|| unreadable(dirs.clone()))?;
    let libraries: Vec<PathBuf> = std::env::split_paths(libraries)
        .map(|d| normal(&d))
        .collect();
    let runtime = RUNTIME_FILES
        .iter()
        .filter_map(|name| libraries.iter().map(|d| d.join(name)).find(|p| p.is_file()))
        .map(|file| stamp(&file))
        .collect();
    Ok(Install { include, runtime })
}

/// The directories between `#include <...> search starts here:` and `End
/// of search list.` in `gcc -E -v`'s stderr (or Clang's, which prints the
/// list the same way, marking a macOS SDK's frameworks directory with ` (framework
/// directory)` after it), or `None` without both.
pub(crate) fn search_list(stderr: &str) -> Option<Vec<PathBuf>> {
    let mut lines = stderr.lines();
    lines.find(|l| l.trim() == "#include <...> search starts here:")?;
    let mut dirs = Vec::new();
    for line in lines {
        if line.trim() == "End of search list." {
            return Some(dirs);
        }
        let dir = line.trim();
        let dir = dir.strip_suffix(" (framework directory)").unwrap_or(dir);
        dirs.push(normal(Path::new(dir)));
    }
    None
}

/// `path` with its `.` and `..` resolved by name, as GCC prints them
/// (`.../lib/gcc/x86_64-w64-mingw32/16.2.0/../../../../include`); not
/// canonicalised, which on Windows gives a `\\?\` path.
fn normal(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// `file` with its size and modification time, to tell an update.
fn stamp(file: &Path) -> String {
    let meta = std::fs::metadata(file).ok();
    let len = meta.as_ref().map_or(0, std::fs::Metadata::len);
    let time = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{} {len} {time}", file.display())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Output;
    use cuno_core::NameCase;

    /// Responds as the GCC in each directory would, by the directory's name:
    /// - `v<major>` is `<major>.2.0`, UCRT, MinGW.
    /// - `msvcrt` lacks `_UCRT`.
    /// - Like a real GCC, any of them defines `_UCRT` only with `-include
    ///   _mingw.h`, run with its own directory first on `PATH`.
    /// - `exp` and `pre` are snapshots.
    /// - `linux` targets Linux.
    /// - `nover` gives no version.
    /// - `nomachine` fails `-dumpmachine`.
    /// - `blank` prints an empty target.
    /// - `nocc1` cannot preprocess.
    /// - `broken` fails everything.
    struct ByDir;

    impl Runner for ByDir {
        /// As if in a project whose root holds a `_mingw.h` of its own.
        fn run(&self, program: &Path, args: &[&OsStr], env: &Env) -> std::io::Result<Output> {
            self.run_in(program, args, env, Path::new("project"))
        }

        fn run_in(
            &self,
            program: &Path,
            args: &[&OsStr],
            env: &Env,
            cwd: &Path,
        ) -> std::io::Result<Output> {
            let dir = program
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let arg = args[0].to_string_lossy().into_owned();
            let ok = |text: &str| Output {
                success: true,
                stdout: text.as_bytes().to_vec(),
                stderr: Vec::new(),
            };
            let failed = Output {
                success: false,
                stdout: Vec::new(),
                stderr: b"boom".to_vec(),
            };
            if dir == "broken" {
                return Ok(failed);
            }
            Ok(match arg.as_str() {
                "-dumpfullversion" => match dir.as_str() {
                    "nover" => ok("unknown\n"),
                    "exp" | "pre" => ok("15.0.1\n"),
                    "linux" | "msvcrt" | "nomachine" | "blank" | "nocc1" => ok("13.2.0\n"),
                    _ => ok(&format!("{}.2.0\n", dir.trim_start_matches('v'))),
                },
                "--version" => match dir.as_str() {
                    "exp" => ok("gcc.exe (GCC) 15.0.1 20260101 (experimental)\n"),
                    "pre" => ok("gcc.exe (GCC) 15.0.1 20260101 (prerelease)\n"),
                    // A vendor name with a number of its own, which is not
                    // the version.
                    _ => ok("gcc.exe (Buildroot 2023.02.1) 99.9.9\nCopyright 3.1.4\n"),
                },
                "-dumpmachine" => match dir.as_str() {
                    "linux" => ok("x86_64-linux-gnu\n"),
                    "nomachine" => failed,
                    "blank" => ok("\n"),
                    _ => ok("x86_64-w64-mingw32\n"),
                },
                "-dM" => {
                    let first_on_path = env
                        .get("PATH")
                        .and_then(|p| std::env::split_paths(p).next());
                    let header = args.windows(2).any(|w| w == ["-include", "_mingw.h"]);
                    if dir == "nocc1" || first_on_path.as_deref() != program.parent() {
                        // Its compiler proper finds no DLLs: exit 1, silent.
                        Output {
                            success: false,
                            stdout: Vec::new(),
                            stderr: Vec::new(),
                        }
                    } else if cwd != program.parent().unwrap() {
                        // The project's `_mingw.h` was read instead.
                        ok("#define __MINGW64__ 1\n")
                    } else if !header || matches!(dir.as_str(), "msvcrt" | "linux") {
                        ok("#define __MINGW64__ 1\n#define _UCRTX 1\n")
                    } else {
                        // No trailing space, which the real one prints.
                        ok("#define __MINGW64__ 1\n#define _UCRT\n")
                    }
                }
                _ => failed,
            })
        }
    }

    fn gcc_in(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("gcc.exe");
        std::fs::write(&path, "").unwrap();
        path
    }

    fn env_with_path(dirs: &[&Path]) -> Env {
        let path = std::env::join_paths(dirs).unwrap();
        Env::from_pairs([("PATH".into(), path)], NameCase::Insensitive)
    }

    fn find(env: &Env, explicit: Option<&Path>) -> Vec<Gcc> {
        find_in(env, HostOs::Windows, explicit, &[], &ByDir).unwrap()
    }

    /// The configured path comes first, then `PATH` in order; a file
    /// reached twice, even by another spelling, is listed once; the version
    /// is `-dumpfullversion`'s, never a number in the banner; a UCRT GCC
    /// whose directory is not first on `PATH` is still found to be UCRT.
    ///
    /// Mutations:
    /// - search `PATH` before the configured path
    /// - compare paths as written
    /// - read the version from the banner
    /// - check `_UCRT` without `-include _mingw.h`
    /// - run GCC with the caller's `PATH`
    /// - run it in the project (whose `_mingw.h` shadows GCC's)
    ///
    /// Each makes this test fail.
    #[test]
    fn copies_are_found_in_order_once_each() {
        let root = tempfile::tempdir().unwrap();
        let configured = gcc_in(&root.path().join("v13"));
        let on_path = gcc_in(&root.path().join("v14"));
        let respelled = root.path().join("v14").join("..").join("v14");
        let env = env_with_path(&[
            on_path.parent().unwrap(),
            &respelled,
            configured.parent().unwrap(),
        ]);
        let found = find(&env, Some(&configured));
        let listed: Vec<(&Path, &Origin, Option<Version>)> = found
            .iter()
            .map(|g| (g.path.as_path(), &g.origin, g.version()))
            .collect();
        assert_eq!(
            listed,
            [
                (
                    configured.as_path(),
                    &Origin::Configured,
                    Version::find_in("13.2.0")
                ),
                (on_path.as_path(), &Origin::Path, Version::find_in("14.2.0")),
            ]
        );
        assert_eq!(
            found[0].probe,
            Probe::Ran {
                version: Version::find_in("13.2.0").unwrap(),
                prerelease: false,
                target: Some("x86_64-w64-mingw32".to_owned()),
                ucrt: true,
            }
        );
    }

    /// Snapshots by either word, another target, no version, a run that
    /// fails, a failed or empty `-dumpmachine`, a C runtime other than UCRT,
    /// and a GCC that cannot preprocess (failed, not MSVCRT) are each
    /// recorded as such, not dropped.
    ///
    /// Mutations:
    /// - miss `experimental` or `prerelease`
    /// - keep an empty target
    /// - ignore `-dumpmachine` failing
    /// - record no version as failed
    /// - take `_UCRTX` for `_UCRT`
    /// - require a space after `_UCRT`
    /// - record a GCC that cannot preprocess as MSVCRT
    /// - leave a copy out
    ///
    /// Each makes this test fail.
    #[test]
    fn what_each_copy_is_is_recorded() {
        let root = tempfile::tempdir().unwrap();
        let names = [
            "exp",
            "pre",
            "linux",
            "nover",
            "broken",
            "nomachine",
            "blank",
            "msvcrt",
            "nocc1",
            "v15",
        ];
        let dirs: Vec<PathBuf> = names
            .iter()
            .map(|n| gcc_in(&root.path().join(n)).parent().unwrap().to_owned())
            .collect();
        let env = env_with_path(&dirs.iter().map(PathBuf::as_path).collect::<Vec<_>>());
        let found = find(&env, None);
        assert_eq!(found.len(), names.len());
        let ran = |i: usize| match &found[i].probe {
            Probe::Ran {
                prerelease,
                target,
                ucrt,
                ..
            } => (*prerelease, target.clone(), *ucrt),
            other => panic!("{}: {other:?}", names[i]),
        };
        assert!(ran(0).0, "experimental");
        assert!(ran(1).0, "prerelease");
        assert_eq!(ran(2).1.as_deref(), Some("x86_64-linux-gnu"));
        assert_eq!(found[3].probe, Probe::NoVersion);
        assert_eq!(found[4].probe, Probe::Failed);
        assert_eq!(ran(5).1, None, "a failed -dumpmachine");
        assert_eq!(ran(6).1, None, "an empty -dumpmachine");
        assert!(!ran(7).2, "MSVCRT");
        assert_eq!(found[8].probe, Probe::Failed, "cannot preprocess");
        assert!(ran(9).2, "`#define _UCRT` with nothing after it");
    }

    /// GCC's directory goes in front of `PATH`, and the rest stays, in order.
    ///
    /// Mutation: drop the rest of `PATH`, or put the directory last; this
    /// test fails.
    #[test]
    fn gcc_s_directory_goes_in_front_of_path() {
        let root = tempfile::tempdir().unwrap();
        let (a, b) = (root.path().join("a"), root.path().join("b"));
        let gcc = root.path().join("gcc").join("gcc.exe");
        let env = env_for(&gcc, &env_with_path(&[&a, &b]));
        let path: Vec<PathBuf> = std::env::split_paths(env.get("PATH").unwrap()).collect();
        assert_eq!(path, [root.path().join("gcc"), a, b]);
    }

    /// A `CPATH` holding another `_mingw.h` would make the UCRT check read
    /// it; detection runs GCC without the variables the build leaves out,
    /// so it judges the GCC the build runs. The runner records every
    /// command GCC ran while one of those variables reached it.
    ///
    /// Mutation: keep the variables in `env_for`, or run any one command
    /// (`--version`, `-dumpmachine`, ...) in the environment detection was
    /// given; this test fails.
    #[test]
    fn detection_runs_gcc_without_the_variables_the_build_leaves_out() {
        struct Recording {
            told: std::cell::RefCell<Vec<String>>,
        }

        impl Runner for Recording {
            fn run(&self, _: &Path, args: &[&OsStr], env: &Env) -> std::io::Result<Output> {
                let asked = args[0].to_string_lossy().into_owned();
                if Child::Compiler
                    .warned()
                    .iter()
                    .any(|v| env.get(v).is_some())
                {
                    self.told.borrow_mut().push(asked.clone());
                }
                let text = match asked.as_str() {
                    "-dumpfullversion" => "15.2.0",
                    "-dumpmachine" => "x86_64-w64-mingw32",
                    "-dM" => "#define _UCRT 1",
                    _ => "",
                };
                Ok(Output {
                    success: true,
                    stdout: text.as_bytes().to_vec(),
                    stderr: Vec::new(),
                })
            }
        }

        let root = tempfile::tempdir().unwrap();
        let gcc = root.path().join("gcc.exe");
        std::fs::write(&gcc, "").unwrap();
        for name in Child::Compiler.warned() {
            let env = env_with_path(&[]).with(name, "C:/elsewhere".into());
            let runner = Recording {
                told: Default::default(),
            };
            let found = find_in(&env, HostOs::Windows, Some(&gcc), &[], &runner).unwrap();
            assert!(matches!(found[0].probe, Probe::Ran { ucrt: true, .. }));
            assert!(
                runner.told.borrow().is_empty(),
                "{name} reached GCC when asked {:?}",
                runner.told.borrow()
            );
        }
    }

    /// Detection and the queries about the install give GCC an empty
    /// input: `NUL` on Windows, `/dev/null` on any other host.
    ///
    /// Mutation: give `probe` or `install` `/dev/null` on Windows or `NUL`
    /// elsewhere; this test fails.
    #[test]
    fn gcc_reads_the_host_s_empty_input() {
        /// Records the last argument of each command that reads an input.
        struct Inputs(std::cell::RefCell<Vec<String>>);

        impl Runner for Inputs {
            fn run(&self, _: &Path, args: &[&OsStr], _: &Env) -> std::io::Result<Output> {
                let (stdout, stderr) = match args[0].to_str().unwrap() {
                    "-dumpfullversion" => ("15.2.0", ""),
                    "-print-search-dirs" => ("libraries: =", ""),
                    "-E" => (
                        "",
                        "#include <...> search starts here:\nEnd of search list.\n",
                    ),
                    _ => ("", ""),
                };
                if matches!(args[0].to_str(), Some("-dM" | "-E")) {
                    let last = args.last().unwrap().to_string_lossy().into_owned();
                    self.0.borrow_mut().push(last);
                }
                Ok(Output {
                    success: true,
                    stdout: stdout.into(),
                    stderr: stderr.into(),
                })
            }
        }

        let gcc = Path::new("C:/mingw/bin/gcc.exe");
        for (host, want) in [
            (HostOs::Windows, "NUL"),
            (HostOs::Linux, "/dev/null"),
            (HostOs::Other("macos"), "/dev/null"),
        ] {
            let runner = Inputs(Default::default());
            let env = env_with_path(&[]);
            assert!(matches!(probe(gcc, host, &runner, &env), Probe::Ran { .. }));
            install(gcc, host, &env, &runner).unwrap();
            assert_eq!(*runner.0.borrow(), [want, want], "{host:?}");
        }
    }

    /// A GCC on Linux is not told to include `_mingw.h`, which it does not
    /// have (told to, it fails to preprocess, as Ubuntu's GCC 13 does). It
    /// is still run to preprocess, so one that cannot is not taken as one
    /// that runs.
    ///
    /// Mutation: make a Linux GCC include `_mingw.h`, or stop running it to
    /// preprocess; this test fails.
    #[test]
    fn a_linux_gcc_is_not_asked_for_mingw_h() {
        /// Responds as Ubuntu 24.04's GCC 13: no `_mingw.h`; `cc1` missing
        /// in a directory named `nocc1`.
        struct Ubuntu;

        impl Runner for Ubuntu {
            fn run(&self, program: &Path, args: &[&OsStr], _: &Env) -> std::io::Result<Output> {
                let output = |success: bool, stdout: &str| Output {
                    success,
                    stdout: stdout.as_bytes().to_vec(),
                    stderr: Vec::new(),
                };
                let no_cc1 = program.parent().unwrap().ends_with("nocc1");
                Ok(match args[0].to_str().unwrap() {
                    "-dumpfullversion" => output(true, "13.3.0\n"),
                    "--version" => output(true, "gcc (Ubuntu 13.3.0-6ubuntu2~24.04) 13.3.0\n"),
                    "-dumpmachine" => output(true, "x86_64-linux-gnu\n"),
                    "-dM" if no_cc1 || args.contains(&OsStr::new("_mingw.h")) => output(false, ""),
                    "-dM" => output(true, "#define __linux__ 1\n"),
                    _ => output(false, ""),
                })
            }
        }

        let root = tempfile::tempdir().unwrap();
        let usr = root.path().join("usr").join("bin");
        let broken = root.path().join("nocc1");
        for dir in [&usr, &broken] {
            std::fs::create_dir_all(dir).unwrap();
            crate::test_files::runnable_file(&dir.join("gcc"));
        }
        let env = env_with_path(&[&usr, &broken]);
        let found = find_in(&env, HostOs::Linux, None, &[], &Ubuntu).unwrap();
        let probes: Vec<&Probe> = found.iter().map(|g| &g.probe).collect();
        assert_eq!(
            probes,
            [
                &Probe::Ran {
                    version: Version::find_in("13.3.0").unwrap(),
                    prerelease: false,
                    target: Some("x86_64-linux-gnu".to_owned()),
                    ucrt: false,
                },
                &Probe::Failed,
            ]
        );
    }

    /// A `gcc` that is Clang (a `gcc -> clang` link) is found to be Clang,
    /// whether it prints nothing for `-dumpfullversion`, as Ubuntu's
    /// Clang 18 does, or a version of its own.
    ///
    /// Mutation: stop reading `--version` for `clang version`, or read it
    /// only once `-dumpfullversion` gave a version; this test fails.
    #[test]
    fn a_gcc_that_is_clang_is_found_to_be_clang() {
        /// Responds as Ubuntu 24.04's Clang 18 named `gcc`; in a directory
        /// named `answers`, one that prints a version for
        /// `-dumpfullversion`.
        struct ClangAsGcc;

        impl Runner for ClangAsGcc {
            fn run(&self, program: &Path, args: &[&OsStr], _: &Env) -> std::io::Result<Output> {
                let answers = program.parent().unwrap().ends_with("answers");
                let output = |stdout: &str, stderr: &str| Output {
                    success: true,
                    stdout: stdout.as_bytes().to_vec(),
                    stderr: stderr.as_bytes().to_vec(),
                };
                Ok(match args[0].to_str().unwrap() {
                    "-dumpfullversion" if answers => output("18.1.3\n", ""),
                    "-dumpfullversion" => output("", "clang: error: no input files\n"),
                    "--version" => output(
                        "Ubuntu clang version 18.1.3 (1ubuntu1)\nTarget: x86_64-pc-linux-gnu\n",
                        "",
                    ),
                    "-dumpmachine" => output("x86_64-pc-linux-gnu\n", ""),
                    _ => output("#define __clang__ 1\n", ""),
                })
            }
        }

        let root = tempfile::tempdir().unwrap();
        let silent = root.path().join("silent");
        let answers = root.path().join("answers");
        for dir in [&silent, &answers] {
            std::fs::create_dir_all(dir).unwrap();
            crate::test_files::runnable_file(&dir.join("gcc"));
        }
        let env = env_with_path(&[&silent, &answers]);
        let found = find_in(&env, HostOs::Linux, None, &[], &ClangAsGcc).unwrap();
        let probes: Vec<&Probe> = found.iter().map(|g| &g.probe).collect();
        assert_eq!(probes, [&Probe::Clang, &Probe::Clang]);
    }

    /// Off Windows a `gcc` that cannot run is not a candidate: the one
    /// after it on `PATH` is found, as a shell would run it
    /// (`docs/en/specs/toolchain.md`, "Detection").
    ///
    /// Mutation: keep every candidate that is a file instead of filtering
    /// with `HostOs::runnable`; this test fails.
    #[cfg(unix)]
    #[test]
    fn a_gcc_that_cannot_run_is_passed_over() {
        struct Answers;

        impl Runner for Answers {
            fn run(&self, _: &Path, args: &[&OsStr], _: &Env) -> std::io::Result<Output> {
                let stdout = match args[0].to_str().unwrap() {
                    "-dumpfullversion" => "13.3.0\n",
                    "-dumpmachine" => "x86_64-linux-gnu\n",
                    _ => "",
                };
                Ok(Output {
                    success: true,
                    stdout: stdout.as_bytes().to_vec(),
                    stderr: Vec::new(),
                })
            }
        }

        let root = tempfile::tempdir().unwrap();
        let plain = root.path().join("plain");
        let real = root.path().join("real");
        for dir in [&plain, &real] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(plain.join("gcc"), "").unwrap();
        crate::test_files::runnable_file(&real.join("gcc"));
        let env = env_with_path(&[&plain, &real]);
        let found = find_in(&env, HostOs::Linux, None, &[], &Answers).unwrap();
        let paths: Vec<&Path> = found.iter().map(|g| g.path.as_path()).collect();
        assert_eq!(paths, [real.join("gcc").as_path()]);
    }

    /// A configured path with no file is an error naming the setting.
    ///
    /// Mutation: skip a missing configured file; this test fails.
    #[test]
    fn a_configured_path_with_no_file_is_an_error() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("nowhere").join("gcc.exe");
        let err = find_in(
            &env_with_path(&[]),
            HostOs::Windows,
            Some(&missing),
            &[],
            &ByDir,
        )
        .unwrap_err();
        assert!(
            matches!(&err, ToolchainError::ConfiguredToolMissing { setting, .. } if setting == "[toolchain.paths] gcc"),
            "{err:?}"
        );
    }

    /// Only absolute `PATH` entries are searched.
    ///
    /// Mutation: keep a relative entry; this test fails.
    #[test]
    fn only_absolute_path_entries_are_searched() {
        let root = tempfile::tempdir().unwrap();
        let env = env_with_path(&[Path::new("relative"), root.path()]);
        assert_eq!(env.search_dirs(), [root.path().to_owned()]);
    }

    /// On Windows MSYS2's directories come after `PATH`, in the order
    /// given, UCRT64 first; elsewhere they are not searched. `g++` is the
    /// one beside the `gcc`.
    ///
    /// Mutations:
    /// - search MSYS2 before `PATH`
    /// - swap the two MSYS2 directories
    /// - search them off Windows
    /// - look for `g++` elsewhere
    ///
    /// Each makes this test fail.
    #[test]
    fn msys2_comes_after_path_and_g_plus_plus_is_beside_gcc() {
        assert_eq!(
            MSYS2_DIRS,
            [r"C:\msys64\ucrt64\bin", r"C:\msys64\mingw64\bin"]
        );
        let root = tempfile::tempdir().unwrap();
        let ucrt = gcc_in(&root.path().join("v14"));
        let mingw = gcc_in(&root.path().join("v12"));
        let on_path = gcc_in(&root.path().join("v13"));
        let env = env_with_path(&[on_path.parent().unwrap()]);
        let msys2 = [
            ucrt.parent().unwrap().to_owned(),
            mingw.parent().unwrap().to_owned(),
        ];
        let found = find_in(&env, HostOs::Windows, None, &msys2, &ByDir).unwrap();
        let order: Vec<(&Path, &Origin)> = found
            .iter()
            .map(|g| (g.path.as_path(), &g.origin))
            .collect();
        assert_eq!(
            order,
            [
                (on_path.as_path(), &Origin::Path),
                (ucrt.as_path(), &Origin::Msys2),
                (mingw.as_path(), &Origin::Msys2),
            ]
        );
        // Off Windows the file is `gcc`, and MSYS2 is not searched, though
        // its directories hold one.
        for gcc in [&on_path, &ucrt, &mingw] {
            crate::test_files::runnable_file(&gcc.with_file_name("gcc"));
        }
        let elsewhere = find_in(&env, HostOs::Linux, None, &msys2, &ByDir).unwrap();
        assert_eq!(elsewhere.len(), 1);
        assert_eq!(
            found[1].cxx(HostOs::Windows),
            ucrt.with_file_name("g++.exe")
        );
    }

    /// The search list is read from what Ubuntu 24.04's GCC 13 and Clang
    /// 18 write for `-E -v -x c++ /dev/null`, in their order with `..`
    /// resolved, the lines around it (`ignoring ...`, the `"..."` list)
    /// left out; output without the end of the list reads as none.
    ///
    /// Mutations:
    /// - take the `#include "..."` list
    /// - stop before the last directory
    /// - keep a `..`
    /// - read a list that has no end marker
    ///
    /// Each makes this test fail.
    #[test]
    fn the_search_list_is_read_from_gcc_and_clang_on_linux() {
        let gcc_13 = r#"Using built-in specs.
COLLECT_GCC=gcc
OFFLOAD_TARGET_NAMES=nvptx-none:amdgcn-amdhsa
Target: x86_64-linux-gnu
Thread model: posix
Supported LTO compression algorithms: zlib zstd
gcc version 13.3.0 (Ubuntu 13.3.0-6ubuntu2~24.04)
COLLECT_GCC_OPTIONS='-E' '-v' '-mtune=generic' '-march=x86-64'
 /usr/libexec/gcc/x86_64-linux-gnu/13/cc1plus -E -quiet -v -imultiarch x86_64-linux-gnu -D_GNU_SOURCE /dev/null -mtune=generic -march=x86-64 -fasynchronous-unwind-tables -fstack-protector-strong -Wformat -Wformat-security -fstack-clash-protection -fcf-protection -dumpbase null
ignoring duplicate directory "/usr/include/x86_64-linux-gnu/c++/13"
ignoring nonexistent directory "/usr/local/include/x86_64-linux-gnu"
ignoring nonexistent directory "/usr/lib/gcc/x86_64-linux-gnu/13/include-fixed/x86_64-linux-gnu"
ignoring nonexistent directory "/usr/lib/gcc/x86_64-linux-gnu/13/include-fixed"
ignoring nonexistent directory "/usr/lib/gcc/x86_64-linux-gnu/13/../../../../x86_64-linux-gnu/include"
#include "..." search starts here:
#include <...> search starts here:
 /usr/include/c++/13
 /usr/include/x86_64-linux-gnu/c++/13
 /usr/include/c++/13/backward
 /usr/lib/gcc/x86_64-linux-gnu/13/include
 /usr/local/include
 /usr/include/x86_64-linux-gnu
 /usr/include
End of search list.
COMPILER_PATH=/usr/libexec/gcc/x86_64-linux-gnu/13/:/usr/libexec/gcc/x86_64-linux-gnu/13/:/usr/libexec/gcc/x86_64-linux-gnu/:/usr/lib/gcc/x86_64-linux-gnu/13/:/usr/lib/gcc/x86_64-linux-gnu/
LIBRARY_PATH=/usr/lib/gcc/x86_64-linux-gnu/13/:/usr/lib/gcc/x86_64-linux-gnu/13/../../../x86_64-linux-gnu/:/usr/lib/gcc/x86_64-linux-gnu/13/../../../../lib/:/lib/x86_64-linux-gnu/:/lib/../lib/:/usr/lib/x86_64-linux-gnu/:/usr/lib/../lib/:/usr/lib/gcc/x86_64-linux-gnu/13/../../../:/lib/:/usr/lib/
COLLECT_GCC_OPTIONS='-E' '-v' '-mtune=generic' '-march=x86-64'
"#;
        let clang_18 = r#"Ubuntu clang version 18.1.3 (1ubuntu1)
Target: x86_64-pc-linux-gnu
Thread model: posix
InstalledDir: /usr/bin
Found candidate GCC installation: /usr/bin/../lib/gcc/x86_64-linux-gnu/13
Selected GCC installation: /usr/bin/../lib/gcc/x86_64-linux-gnu/13
Candidate multilib: .;@m64
Selected multilib: .;@m64
 (in-process)
 "/usr/lib/llvm-18/bin/clang" -cc1 -triple x86_64-pc-linux-gnu -E -v -resource-dir /usr/lib/llvm-18/lib/clang/18 -x c++ /dev/null
clang -cc1 version 18.1.3 based upon LLVM 18.1.3 default target x86_64-pc-linux-gnu
ignoring nonexistent directory "/usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../x86_64-linux-gnu/include"
ignoring nonexistent directory "/include"
#include "..." search starts here:
#include <...> search starts here:
 /usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../include/c++/13
 /usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../include/x86_64-linux-gnu/c++/13
 /usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../include/c++/13/backward
 /usr/lib/llvm-18/lib/clang/18/include
 /usr/local/include
 /usr/include/x86_64-linux-gnu
 /usr/include
End of search list.
"#;
        let paths = |dirs: &[&str]| dirs.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            search_list(gcc_13),
            Some(paths(&[
                "/usr/include/c++/13",
                "/usr/include/x86_64-linux-gnu/c++/13",
                "/usr/include/c++/13/backward",
                "/usr/lib/gcc/x86_64-linux-gnu/13/include",
                "/usr/local/include",
                "/usr/include/x86_64-linux-gnu",
                "/usr/include",
            ]))
        );
        assert_eq!(
            search_list(clang_18),
            Some(paths(&[
                "/usr/include/c++/13",
                "/usr/include/x86_64-linux-gnu/c++/13",
                "/usr/include/c++/13/backward",
                "/usr/lib/llvm-18/lib/clang/18/include",
                "/usr/local/include",
                "/usr/include/x86_64-linux-gnu",
                "/usr/include",
            ]))
        );
        let unended = &clang_18[..clang_18.find("End of search list.").unwrap()];
        assert_eq!(search_list(unended), None);
    }

    /// A macOS Clang marks the SDK's frameworks directory with
    /// ` (framework directory)` after it: the directory is read without
    /// the mark.
    ///
    /// Mutation: keep the mark in the path; this test fails.
    #[test]
    fn a_framework_directory_is_read_without_its_mark() {
        let apple = "#include <...> search starts here:\n \
                     /sdk/usr/include\n \
                     /sdk/System/Library/Frameworks (framework directory)\n\
                     End of search list.\n";
        assert_eq!(
            search_list(apple),
            Some(vec![
                normal(Path::new("/sdk/usr/include")),
                normal(Path::new("/sdk/System/Library/Frameworks")),
            ])
        );
    }
}

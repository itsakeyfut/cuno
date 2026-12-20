//! What a build remembers of cl.exe's runs, so that a build with nothing
//! to do does not run every toolset's cl.exe again. See
//! `docs/en/specs/toolchain.md`, "Visual Studio / Build Tools".
//!
//! cl.exe's version goes into every step's identity, so output reused
//! after an update would leave objects made by the old compiler counted as
//! up to date. Output is therefore reused only while the cl.exe that
//! printed it has the same path, size and modification time. The version
//! is taken from cl.exe's own banner, so the files beside it (`c1xx.dll`
//! and the like) are deliberately not compared, as detection never read
//! them either. vswhere is not remembered: its answer depends on state
//! cuno cannot see, which the spec lists.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use cuno_core::Env;

use crate::{Output, Runner};

/// A file as it was when an output was remembered: its path, and its size
/// and modification time (nanoseconds since the epoch), or `None` when it
/// was not a file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    path: String,
    file: Option<(u64, u64)>,
}

/// One remembered run of a cl.exe.
#[derive(Clone, Debug)]
struct Run {
    /// The cl.exe as it was when it printed this output.
    stamp: Stamp,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// What a build remembers of cl.exe's runs: one per cl.exe path.
#[derive(Clone, Debug, Default)]
pub struct Remembered {
    runs: Vec<Run>,
}

impl Remembered {
    /// What `path` holds, or nothing when it is missing, unreadable, not in
    /// this format, or written by a cuno other than `cuno_version`: any doubt
    /// only costs running cl.exe again.
    pub fn load(path: &Path, cuno_version: &str) -> Remembered {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| parse(&bytes, cuno_version))
            .unwrap_or_default()
    }

    /// Writes `self` to `path` through a file beside it that is renamed over
    /// it, so a build running at the same time reads the old file or the new
    /// one, never part of one.
    pub fn save(&self, path: &Path, cuno_version: &str) -> std::io::Result<()> {
        let text = serde_json::to_vec(&self.to_json(cuno_version))?;
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{}.tmp", std::process::id()));
        let temporary = path.with_file_name(name);
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
    }

    fn to_json(&self, cuno_version: &str) -> serde_json::Value {
        let runs: Vec<serde_json::Value> = (self.runs.iter())
            .map(|run| {
                let mut stamp = serde_json::json!({ "path": run.stamp.path });
                if let Some((len, modified)) = run.stamp.file {
                    stamp["len"] = len.into();
                    stamp["modified"] = modified.into();
                }
                serde_json::json!({
                    "cl": stamp,
                    "stdout": hex(&run.stdout),
                    "stderr": hex(&run.stderr),
                })
            })
            .collect();
        serde_json::json!({ "cuno": cuno_version, "runs": runs })
    }
}

/// The runs in `bytes`, or `None` when any part of it is not what
/// [`Remembered::save`] writes for `cuno_version`.
fn parse(bytes: &[u8], cuno_version: &str) -> Option<Remembered> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    if value.get("cuno")?.as_str()? != cuno_version {
        return None;
    }
    let runs = (value.get("runs")?.as_array()?.iter())
        .map(|run| {
            let stamp = run.get("cl")?;
            let file = match (stamp.get("len"), stamp.get("modified")) {
                (Some(len), Some(modified)) => Some((len.as_u64()?, modified.as_u64()?)),
                (None, None) => None,
                _ => return None,
            };
            Some(Run {
                stamp: Stamp {
                    path: stamp.get("path")?.as_str()?.to_owned(),
                    file,
                },
                stdout: unhex(run.get("stdout")?.as_str()?)?,
                stderr: unhex(run.get("stderr")?.as_str()?)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Remembered { runs })
}

/// `bytes` as lowercase hexadecimal: cl.exe prints in the console code page
/// (CP932 on Japanese Windows), so its output is kept byte for byte rather
/// than as text.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The bytes [`hex`] wrote, or `None` for anything else. Every character is
/// checked to be a hexadecimal digit first, because `u8::from_str_radix`
/// also accepts a sign (`"+f"`), which would read damaged text as bytes.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

/// What [`Remembering`] holds behind its lock.
#[derive(Default)]
struct State {
    memory: Remembered,
    /// Whether a run was remembered that the starting memory did not hold.
    learned: bool,
}

/// A [`Runner`] that answers a run of cl.exe with no arguments from what
/// it remembers, while that cl.exe has the same path, size and
/// modification time, and passes every other run to the runner it wraps.
pub struct Remembering<'a> {
    inner: &'a dyn Runner,
    state: Mutex<State>,
}

impl<'a> Remembering<'a> {
    /// Runs through `inner`, answering from `memory` where it can.
    pub fn new(inner: &'a dyn Runner, memory: Remembered) -> Remembering<'a> {
        Remembering {
            inner,
            state: Mutex::new(State {
                memory,
                learned: false,
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a run was remembered that the memory given to
    /// [`Remembering::new`] did not hold, so that it is worth saving.
    pub fn learned(&self) -> bool {
        self.state().learned
    }

    /// What it remembers now.
    pub fn memory(&self) -> Remembered {
        self.state().memory.clone()
    }
}

impl Runner for Remembering<'_> {
    fn run(&self, program: &Path, args: &[&OsStr], env: &Env) -> std::io::Result<Output> {
        let Some(stamp) = key(program, args) else {
            return self.inner.run(program, args, env);
        };
        if let Some(run) = (self.state().memory.runs.iter()).find(|r| r.stamp == stamp) {
            return Ok(Output {
                success: true,
                stdout: run.stdout.clone(),
                stderr: run.stderr.clone(),
            });
        }
        let output = self.inner.run(program, args, env)?;
        // A failure is not remembered, so its error is reported on every
        // build until it goes away.
        if output.success {
            let mut state = self.state();
            state.memory.runs.retain(|r| r.stamp.path != stamp.path);
            state.memory.runs.push(Run {
                stamp,
                stdout: output.stdout.clone(),
                stderr: output.stderr.clone(),
            });
            state.learned = true;
        }
        Ok(output)
    }

    /// Every run in a working directory goes through: cl.exe's version is
    /// read without one, and the standard library check, which needs one,
    /// is not remembered.
    fn run_in(
        &self,
        program: &Path,
        args: &[&OsStr],
        env: &Env,
        cwd: &Path,
    ) -> std::io::Result<Output> {
        self.inner.run_in(program, args, env, cwd)
    }
}

/// The stamp a run of `program` with `args` is remembered under: only a
/// cl.exe that is a file, run with no arguments as detection reads its
/// version. `None` for every other run.
fn key(program: &Path, args: &[&OsStr]) -> Option<Stamp> {
    let is_cl = program
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("cl.exe"));
    if !is_cl || !args.is_empty() {
        return None;
    }
    let stamp = stamp(program);
    stamp.file.is_some().then_some(stamp)
}

/// `path` as it is now.
fn stamp(path: &Path) -> Stamp {
    let file = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .and_then(|meta| {
            let since = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some((meta.len(), u64::try_from(since.as_nanos()).ok()?))
        });
    Stamp {
        path: path.to_string_lossy().into_owned(),
        file,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    /// Stands in for every program: counts its runs and answers each with
    /// `stdout` and a banner on stderr, succeeding as `success` says.
    struct Counting {
        runs: Cell<usize>,
        success: bool,
        stdout: Vec<u8>,
    }

    impl Counting {
        fn new(success: bool, stdout: &[u8]) -> Counting {
            Counting {
                runs: Cell::new(0),
                success,
                stdout: stdout.to_vec(),
            }
        }
    }

    impl Runner for Counting {
        fn run(&self, _: &Path, _: &[&OsStr], _: &Env) -> std::io::Result<Output> {
            self.runs.set(self.runs.get() + 1);
            Ok(Output {
                success: self.success,
                stdout: self.stdout.clone(),
                stderr: b"banner 19.52.37032".to_vec(),
            })
        }
    }

    /// A cl.exe at `name` under a new temporary directory.
    fn cl_at(name: &str) -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let cl = root.path().join("14.52/bin/Hostx64/x64").join(name);
        std::fs::create_dir_all(cl.parent().unwrap()).unwrap();
        std::fs::write(&cl, "x").unwrap();
        (root, cl)
    }

    /// Runs `cl` as detection does, with no arguments.
    fn run_cl(runner: &dyn Runner, cl: &Path) -> Output {
        runner.run(cl, &[], &Env::default()).unwrap()
    }

    /// Moves a file's modification time an hour back, keeping its size.
    fn touch_back(path: &Path) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
    }

    /// A cl.exe run once is answered from memory while it is unchanged,
    /// with what it printed, and a build that only hit the memory has
    /// nothing to save. `CL.EXE` in capitals is the same program on Windows.
    ///
    /// Mutations:
    /// - run every program through, remembered or not
    /// - count a hit as something learned
    /// - match the name `cl.exe` in lowercase only
    ///
    /// Each makes this test fail.
    #[test]
    fn a_matching_run_is_answered_without_running() {
        for name in ["cl.exe", "CL.EXE"] {
            let (_root, cl) = cl_at(name);
            let inner = Counting::new(true, b"out");
            let runner = Remembering::new(&inner, Remembered::default());
            run_cl(&runner, &cl);
            let memory = runner.memory();
            let again = Remembering::new(&inner, memory);
            let answered = run_cl(&again, &cl);
            assert_eq!((answered.success, answered.stdout), (true, b"out".to_vec()));
            assert_eq!(inner.runs.get(), 1, "{name}");
            assert!(!again.learned(), "{name}");
        }
    }

    /// A cl.exe that changed, by size or by modification time alone, runs
    /// again, and its new output replaces the old rather than joining it.
    ///
    /// Mutations:
    /// - compare a stamp without its modification time
    /// - compare a stamp without its size
    /// - keep the old run of a cl.exe beside its new one
    ///
    /// Each makes this test fail.
    #[test]
    fn a_changed_cl_runs_again() {
        type Change = fn(&Path);
        let changes: [(&str, Change); 2] = [
            ("replaced", touch_back),
            ("resized at the same time", |cl| {
                let modified = std::fs::metadata(cl).unwrap().modified().unwrap();
                std::fs::write(cl, "xy").unwrap();
                let file = std::fs::File::options().write(true).open(cl).unwrap();
                file.set_modified(modified).unwrap();
            }),
        ];
        for (what, change) in changes {
            let (_root, cl) = cl_at("cl.exe");
            let inner = Counting::new(true, b"");
            let runner = Remembering::new(&inner, Remembered::default());
            run_cl(&runner, &cl);
            change(&cl);
            run_cl(&runner, &cl);
            assert_eq!(inner.runs.get(), 2, "{what}");
            assert_eq!(runner.memory().runs.len(), 1, "{what}");
        }
    }

    /// A run that failed is not remembered, so its error comes again on the
    /// next build.
    ///
    /// Mutation: remember a run whatever its result; this test fails.
    #[test]
    fn a_failed_run_is_not_remembered() {
        let (_root, cl) = cl_at("cl.exe");
        let inner = Counting::new(false, b"");
        let runner = Remembering::new(&inner, Remembered::default());
        assert!(!run_cl(&runner, &cl).success);
        assert!(!run_cl(&runner, &cl).success);
        assert_eq!(inner.runs.get(), 2);
        assert!(!runner.learned());
    }

    /// Only cl.exe with no arguments, and only one that is a file, is
    /// remembered: cl.exe with arguments, vswhere, clang's `--version` and
    /// a directory named `cl.exe` run every time.
    ///
    /// Mutations:
    /// - remember any run of a program that is a file
    /// - remember cl.exe whether or not it is a file
    ///
    /// Each makes this test fail.
    #[test]
    fn only_a_bare_cl_is_remembered() {
        let (root, cl) = cl_at("cl.exe");
        let other = |name: &str| {
            let path = root.path().join(name);
            std::fs::write(&path, "x").unwrap();
            path
        };
        let (clang, vswhere) = (other("clang.exe"), other("vswhere.exe"));
        let directory = root.path().join("dir").join("cl.exe");
        std::fs::create_dir_all(&directory).unwrap();
        let inner = Counting::new(true, b"");
        let runner = Remembering::new(&inner, Remembered::default());
        let env = Env::default();
        for _ in 0..2 {
            runner
                .run(&clang, &[OsStr::new("--version")], &env)
                .unwrap();
            runner.run(&cl, &[OsStr::new("/?")], &env).unwrap();
            runner.run(&vswhere, &[], &env).unwrap();
            runner.run(&directory, &[], &env).unwrap();
        }
        assert_eq!(inner.runs.get(), 8);
        assert!(!runner.learned());
    }

    /// A run in a working directory reaches the runner underneath with that
    /// directory, as the standard library check needs.
    ///
    /// Mutation: leave `run_in` to the trait's default, which drops the
    /// directory; this test fails.
    #[test]
    fn a_run_in_a_directory_keeps_the_directory() {
        struct Where(std::cell::RefCell<Option<PathBuf>>);
        impl Runner for Where {
            fn run(&self, _: &Path, _: &[&OsStr], _: &Env) -> std::io::Result<Output> {
                Ok(Output::default())
            }
            fn run_in(
                &self,
                _: &Path,
                _: &[&OsStr],
                _: &Env,
                cwd: &Path,
            ) -> std::io::Result<Output> {
                *self.0.borrow_mut() = Some(cwd.to_owned());
                Ok(Output::default())
            }
        }
        let inner = Where(std::cell::RefCell::new(None));
        let runner = Remembering::new(&inner, Remembered::default());
        let cwd = Path::new("C:/project");
        runner
            .run_in(Path::new("clang.exe"), &[], &Env::default(), cwd)
            .unwrap();
        assert_eq!(inner.0.borrow().as_deref(), Some(cwd));
    }

    /// What is saved comes back byte for byte, stdout and stderr alike and
    /// a banner that is not UTF-8 included, and answers the next build's
    /// runs. Saving replaces an older file and leaves nothing beside it.
    ///
    /// Mutations:
    /// - keep the output as text, losing bytes that are not UTF-8
    /// - save stdout in place of stderr
    /// - write the file in place instead of renaming a finished one over it
    ///
    /// Each makes this test fail.
    #[test]
    fn saved_output_comes_back_byte_for_byte() {
        let (root, cl) = cl_at("cl.exe");
        // "コンパイラ" in CP932, as cl.exe prints on Japanese Windows.
        let banner = [0x83, 0x52, 0x83, 0x93, 0x83, 0x70, 0x83, 0x43, 0x83, 0x89];
        let inner = Counting::new(true, &banner);
        let runner = Remembering::new(&inner, Remembered::default());
        run_cl(&runner, &cl);
        let file = root.path().join(".cuno-msvc");
        std::fs::write(&file, "older").unwrap();
        runner.memory().save(&file, "1.0.0").unwrap();
        let mut beside: Vec<_> = std::fs::read_dir(root.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        beside.sort();
        assert_eq!(beside, [".cuno-msvc", "14.52"]);

        let next = Counting::new(true, b"other");
        let loaded = Remembering::new(&next, Remembered::load(&file, "1.0.0"));
        let answered = run_cl(&loaded, &cl);
        assert_eq!(answered.stdout, banner);
        assert_eq!(answered.stderr, b"banner 19.52.37032");
        assert_eq!(next.runs.get(), 0);
    }

    /// A file written by another cuno version, missing, or damaged in any
    /// part holds nothing, so the programs run again.
    ///
    /// Mutations:
    /// - load a file whatever cuno version wrote it
    /// - accept a stamp with its size but not its time
    /// - read hexadecimal with a sign in it
    ///
    /// Each makes this test fail.
    #[test]
    fn a_file_from_another_version_or_damaged_holds_nothing() {
        let (root, cl) = cl_at("cl.exe");
        let inner = Counting::new(true, b"");
        let runner = Remembering::new(&inner, Remembered::default());
        run_cl(&runner, &cl);
        let file = root.path().join(".cuno-msvc");
        runner.memory().save(&file, "1.0.0").unwrap();
        assert_eq!(Remembered::load(&file, "1.0.0").runs.len(), 1);
        assert!(Remembered::load(&file, "1.0.1").runs.is_empty());
        assert!(
            Remembered::load(&root.path().join("none"), "1.0.0")
                .runs
                .is_empty()
        );
        let saved = std::fs::read_to_string(&file).unwrap();
        let damaged = [
            saved.replace("\"modified\"", "\"other\""),
            saved.replace("\"stderr\":\"", "\"stderr\":\"+f"),
            saved.replace("\"runs\":[", "\"runs\":[{},"),
            saved[..saved.len() / 2].to_owned(),
        ];
        for text in damaged {
            std::fs::write(&file, &text).unwrap();
            assert!(Remembered::load(&file, "1.0.0").runs.is_empty(), "{text}");
        }
        for text in ["+f", "-1", " f", "0g", "f"] {
            assert_eq!(unhex(text), None, "{text}");
        }
        assert_eq!(unhex("0aFf"), Some(vec![0x0a, 0xff]));
    }
}

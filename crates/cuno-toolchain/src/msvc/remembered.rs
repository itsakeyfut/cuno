//! What a build remembers of vswhere's and cl.exe's runs, so that a build
//! with nothing to do runs neither. See `docs/en/specs/toolchain.md`,
//! "Visual Studio / Build Tools".
//!
//! Only a program's output is reused, never what detection made of it, and
//! each output is reused only while the files that produce it are
//! unchanged. cl.exe's version goes into every step's identity, so an
//! output reused after an update would leave objects made by the old
//! compiler counted as up to date.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use cuno_core::Env;

use super::detect::{VSWHERE_ARGS, vswhere_path};
use crate::{Output, Runner};

/// A file as it was when an output was remembered: its path, and its size
/// and modification time (nanoseconds since the epoch), or `None` when it
/// was not a file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    path: String,
    file: Option<(u64, u64)>,
}

/// One remembered run.
#[derive(Clone, Debug)]
struct Run {
    program: String,
    args: Vec<String>,
    /// The stamps the run's output depends on, compared whole.
    key: Vec<Stamp>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// What a build remembers of vswhere's and cl.exe's runs.
#[derive(Clone, Debug, Default)]
pub struct Remembered {
    runs: Vec<Run>,
}

impl Remembered {
    /// What `path` holds, or nothing when it is missing, unreadable, not in
    /// this format, or written by a cuno other than `cuno_version`: any doubt
    /// only costs running the programs again.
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
                let key: Vec<serde_json::Value> = (run.key.iter())
                    .map(|stamp| match stamp.file {
                        Some((len, modified)) => serde_json::json!({
                            "path": stamp.path, "len": len, "modified": modified,
                        }),
                        None => serde_json::json!({ "path": stamp.path }),
                    })
                    .collect();
                serde_json::json!({
                    "program": run.program,
                    "args": run.args,
                    "key": key,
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
    let text = |v: &serde_json::Value| v.as_str().map(str::to_owned);
    let runs = (value.get("runs")?.as_array()?.iter())
        .map(|run| {
            let key = (run.get("key")?.as_array()?.iter())
                .map(|stamp| {
                    let file = match (stamp.get("len"), stamp.get("modified")) {
                        (Some(len), Some(modified)) => Some((len.as_u64()?, modified.as_u64()?)),
                        (None, None) => None,
                        _ => return None,
                    };
                    Some(Stamp {
                        path: text(stamp.get("path")?)?,
                        file,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(Run {
                program: text(run.get("program")?)?,
                args: (run.get("args")?.as_array()?.iter())
                    .map(text)
                    .collect::<Option<_>>()?,
                key,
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

/// The bytes [`hex`] wrote, or `None` for text it did not write.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Answers vswhere and cl.exe without arguments from what it remembers
/// while their key still matches, and runs everything else, and every run
/// it cannot answer, through the runner it wraps.
pub struct Remembering<'a> {
    inner: &'a dyn Runner,
    memory: Mutex<Remembered>,
    learned: AtomicBool,
}

impl<'a> Remembering<'a> {
    /// Runs through `inner`, answering from `memory` where it can.
    pub fn new(inner: &'a dyn Runner, memory: Remembered) -> Remembering<'a> {
        Remembering {
            inner,
            memory: Mutex::new(memory),
            learned: AtomicBool::new(false),
        }
    }

    /// Whether a run was remembered that the memory given to
    /// [`Remembering::new`] did not hold, so it is worth saving.
    pub fn learned(&self) -> bool {
        self.learned.load(Ordering::Relaxed)
    }

    /// What it remembers now.
    pub fn memory(&self) -> Remembered {
        self.memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Runner for Remembering<'_> {
    fn run(&self, program: &Path, args: &[&OsStr], env: &Env) -> std::io::Result<Output> {
        let Some(key) = key(program, args, env) else {
            return self.inner.run(program, args, env);
        };
        let program_text = program.to_string_lossy().into_owned();
        let args_text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let same = |run: &Run| run.program == program_text && run.args == args_text;
        {
            let memory = self.memory.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(run) = memory.runs.iter().find(|r| same(r) && r.key == key) {
                return Ok(Output {
                    success: true,
                    stdout: run.stdout.clone(),
                    stderr: run.stderr.clone(),
                });
            }
        }
        let output = self.inner.run(program, args, env)?;
        // A failure is not remembered, so it is reported as it is today on
        // every build until it goes away.
        if output.success {
            let mut memory = self.memory.lock().unwrap_or_else(|e| e.into_inner());
            memory.runs.retain(|r| !same(r));
            memory.runs.push(Run {
                program: program_text,
                args: args_text,
                key,
                stdout: output.stdout.clone(),
                stderr: output.stderr.clone(),
            });
            self.learned.store(true, Ordering::Relaxed);
        }
        Ok(output)
    }

    /// Every run in a working directory goes through: vswhere and cl.exe
    /// are run without one, and the standard library check, which needs
    /// one, is not remembered.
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

/// The key a run of `program` with `args` is remembered under, or `None`
/// for a run that is not remembered: anything but vswhere with the
/// arguments detection gives it and cl.exe with none, a program that is not
/// a file, and vswhere when the installer's instance records cannot be read.
fn key(program: &Path, args: &[&OsStr], env: &Env) -> Option<Vec<Stamp>> {
    let own = stamp(program);
    own.file?;
    if program == vswhere_path(env) && args.iter().copied().eq(VSWHERE_ARGS.iter().map(OsStr::new))
    {
        let mut key = vec![own];
        key.extend(instance_records(env)?);
        return Some(key);
    }
    let is_cl = program
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("cl.exe"));
    (is_cl && args.is_empty()).then(|| vec![own])
}

/// The Visual Studio installer's record of each installation: one stamp of
/// `state.json` per directory under `%ProgramData%\Microsoft\VisualStudio\
/// Packages\_Instances`, in name order, so an installation added, removed
/// or modified changes the list. `None` when the directory cannot be read:
/// it is not documented, so its absence means vswhere is not remembered.
fn instance_records(env: &Env) -> Option<Vec<Stamp>> {
    let data = Path::new(env.get("ProgramData")?);
    // Only an absolute path is taken from the environment: a relative one
    // would be read against cuno's working directory.
    if !data.is_absolute() {
        return None;
    }
    let dir: PathBuf = ["Microsoft", "VisualStudio", "Packages", "_Instances"]
        .iter()
        .fold(data.to_owned(), |dir, part| dir.join(part));
    let mut names = std::fs::read_dir(&dir)
        .ok()?
        .map(|entry| entry.map(|e| e.file_name()))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    names.sort();
    Some(
        names
            .iter()
            .map(|name| stamp(&dir.join(name).join("state.json")))
            .collect(),
    )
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
    use cuno_core::NameCase;
    use std::cell::Cell;
    use std::time::{Duration, SystemTime};

    /// Stands in for every program: counts its runs and answers each with
    /// `stdout`, succeeding as `success` says.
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
                stderr: b"banner".to_vec(),
            })
        }
    }

    /// A machine with vswhere.exe, one installer instance record and one
    /// cl.exe, all under a temporary directory.
    struct Machine {
        root: tempfile::TempDir,
        env: Env,
    }

    impl Machine {
        fn new() -> Machine {
            let root = tempfile::tempdir().unwrap();
            let env = Env::from_pairs(
                [
                    (
                        "ProgramFiles(x86)".into(),
                        root.path().join("x86").into_os_string(),
                    ),
                    (
                        "ProgramData".into(),
                        root.path().join("data").into_os_string(),
                    ),
                ],
                NameCase::Insensitive,
            );
            let machine = Machine { root, env };
            for file in [machine.vswhere(), machine.state("one"), machine.cl()] {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, "x").unwrap();
            }
            machine
        }

        fn vswhere(&self) -> PathBuf {
            vswhere_path(&self.env)
        }

        fn instances(&self) -> PathBuf {
            self.root
                .path()
                .join("data/Microsoft/VisualStudio/Packages/_Instances")
        }

        fn state(&self, instance: &str) -> PathBuf {
            self.instances().join(instance).join("state.json")
        }

        fn cl(&self) -> PathBuf {
            self.root
                .path()
                .join("vs/VC/Tools/MSVC/14.52/bin/Hostx64/x64/cl.exe")
        }

        /// Runs vswhere as detection does.
        fn vswhere_run(&self, runner: &dyn Runner) -> Output {
            let args: Vec<&OsStr> = VSWHERE_ARGS.iter().map(OsStr::new).collect();
            runner.run(&self.vswhere(), &args, &self.env).unwrap()
        }

        /// Runs cl.exe as detection does.
        fn cl_run(&self, runner: &dyn Runner) -> Output {
            runner.run(&self.cl(), &[], &self.env).unwrap()
        }
    }

    /// A change made to the machine between two builds.
    type Change = fn(&Machine);

    /// Moves a file's modification time an hour back, keeping its size.
    fn touch_back(path: &Path) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
    }

    /// A run remembered once is answered from memory while nothing changed,
    /// with what the program printed.
    ///
    /// Mutation: run every program through, remembered or not; this test
    /// fails.
    #[test]
    fn a_matching_run_is_answered_without_running() {
        let machine = Machine::new();
        let inner = Counting::new(true, b"[]");
        let runner = Remembering::new(&inner, Remembered::default());
        machine.vswhere_run(&runner);
        machine.cl_run(&runner);
        assert!(runner.learned());
        let again = machine.vswhere_run(&runner);
        assert_eq!(again.stdout, b"[]");
        assert!(again.success);
        assert_eq!(machine.cl_run(&runner).stderr, b"banner");
        assert_eq!(inner.runs.get(), 2);
    }

    /// Each file an output depends on, when it changes, makes its program
    /// run again: vswhere.exe, an installer instance added or removed, an
    /// instance's `state.json`, and cl.exe, by size or by modification time
    /// alone.
    ///
    /// Mutations:
    /// - leave vswhere.exe out of vswhere's key
    /// - leave the instance records out of vswhere's key
    /// - compare a stamp without its modification time
    /// - compare a stamp without its size
    ///
    /// Each makes this test fail.
    #[test]
    fn each_part_of_the_key_runs_the_program_again() {
        let changes: [(&str, Change); 6] = [
            ("vswhere.exe resized", |m| {
                std::fs::write(m.vswhere(), "xy").unwrap()
            }),
            ("an instance added", |m| {
                std::fs::create_dir_all(m.state("two").parent().unwrap()).unwrap();
            }),
            ("an instance removed", |m| {
                std::fs::remove_dir_all(m.state("one").parent().unwrap()).unwrap();
            }),
            ("state.json rewritten", |m| touch_back(&m.state("one"))),
            ("cl.exe replaced", |m| touch_back(&m.cl())),
            ("cl.exe resized at the same time", |m| {
                let modified = std::fs::metadata(m.cl()).unwrap().modified().unwrap();
                std::fs::write(m.cl(), "xy").unwrap();
                let file = std::fs::File::options().write(true).open(m.cl()).unwrap();
                file.set_modified(modified).unwrap();
            }),
        ];
        for (what, change) in changes {
            let machine = Machine::new();
            let inner = Counting::new(true, b"[]");
            let runner = Remembering::new(&inner, Remembered::default());
            machine.vswhere_run(&runner);
            machine.cl_run(&runner);
            change(&machine);
            machine.vswhere_run(&runner);
            machine.cl_run(&runner);
            // Two first runs, and one again for the program whose file
            // changed.
            assert_eq!(inner.runs.get(), 3, "{what}");
        }
    }

    /// Without the installer's instance records, vswhere is run every time
    /// and nothing about it is remembered.
    ///
    /// Mutation: key vswhere on vswhere.exe alone when the records cannot
    /// be read; this test fails.
    #[test]
    fn without_the_instance_records_vswhere_is_not_remembered() {
        let machine = Machine::new();
        std::fs::remove_dir_all(machine.instances()).unwrap();
        let inner = Counting::new(true, b"[]");
        let runner = Remembering::new(&inner, Remembered::default());
        machine.vswhere_run(&runner);
        machine.vswhere_run(&runner);
        assert_eq!(inner.runs.get(), 2);
        assert!(!runner.learned());
    }

    /// A run that failed is not remembered, so its error comes again on the
    /// next build.
    ///
    /// Mutation: remember a run whatever its result; this test fails.
    #[test]
    fn a_failed_run_is_not_remembered() {
        let machine = Machine::new();
        let inner = Counting::new(false, b"");
        let runner = Remembering::new(&inner, Remembered::default());
        assert!(!machine.cl_run(&runner).success);
        assert!(!machine.cl_run(&runner).success);
        assert_eq!(inner.runs.get(), 2);
        assert!(!runner.learned());
    }

    /// Only vswhere with detection's arguments and cl.exe with none are
    /// remembered: cl.exe with arguments, vswhere asked something else, and
    /// clang's `--version` run every time.
    ///
    /// Mutation: remember any run of a program that is a file; this test
    /// fails.
    #[test]
    fn only_vswhere_and_bare_cl_are_remembered() {
        let machine = Machine::new();
        let clang = machine.root.path().join("llvm/bin/clang.exe");
        std::fs::create_dir_all(clang.parent().unwrap()).unwrap();
        std::fs::write(&clang, "x").unwrap();
        let inner = Counting::new(true, b"");
        let runner = Remembering::new(&inner, Remembered::default());
        for _ in 0..2 {
            runner
                .run(&clang, &[OsStr::new("--version")], &machine.env)
                .unwrap();
            runner
                .run(&machine.cl(), &[OsStr::new("/?")], &machine.env)
                .unwrap();
            runner
                .run(&machine.vswhere(), &[OsStr::new("-all")], &machine.env)
                .unwrap();
        }
        assert_eq!(inner.runs.get(), 6);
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

    /// What is saved comes back byte for byte, a banner that is not UTF-8
    /// included, and answers the next build's runs; a file written by
    /// another cuno version, or damaged, holds nothing.
    ///
    /// Mutations:
    /// - load a file whatever cuno version wrote it
    /// - keep the output as text, losing bytes that are not UTF-8
    ///
    /// Each makes this test fail.
    #[test]
    fn saved_output_comes_back_byte_for_byte() {
        let machine = Machine::new();
        // "コンパイラ" in CP932, as cl.exe prints on Japanese Windows.
        let banner = [0x83, 0x52, 0x83, 0x93, 0x83, 0x70, 0x83, 0x43, 0x83, 0x89];
        let inner = Counting::new(true, &banner);
        let runner = Remembering::new(&inner, Remembered::default());
        machine.cl_run(&runner);
        let file = machine.root.path().join(".cuno-msvc");
        runner.memory().save(&file, "1.0.0").unwrap();

        let next = Counting::new(true, b"other");
        let loaded = Remembering::new(&next, Remembered::load(&file, "1.0.0"));
        assert_eq!(machine.cl_run(&loaded).stdout, banner);
        assert_eq!(next.runs.get(), 0);

        let upgraded = Remembering::new(&next, Remembered::load(&file, "1.0.1"));
        assert_eq!(machine.cl_run(&upgraded).stdout, b"other");
        std::fs::write(&file, "{\"cuno\":\"1.0.0\",\"runs\":[{}]}").unwrap();
        assert!(Remembered::load(&file, "1.0.0").runs.is_empty());
        assert!(
            Remembered::load(&machine.root.path().join("none"), "1.0.0")
                .runs
                .is_empty()
        );
    }
}

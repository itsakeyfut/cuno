//! Running tests with coverage counting, and reporting the counts. This
//! removes the earlier run's counts, tells each test where to write its
//! counts, sets up MSVC's collector and instrumented copies, and runs the
//! tools that read the counts. The result is limited to the tested
//! packages' `src/`, written as LCOV and summarized
//! (`docs/en/specs/testing.md`, "Coverage"). The caller decides which tools
//! to use, and whether the compiler can count at all.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cuno_core::paths::Place;
use cuno_core::{Env, NameCase, Shell};

use super::Lines;

/// Where the counts are kept, below the profile's directory.
pub const COVERAGE_DIR: &str = "coverage";

/// The tools that read one compiler's counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tools {
    /// clang, clang-cl and Apple Clang: `llvm-profdata` merges the
    /// processes' files, `llvm-cov` reads them against the executables.
    Llvm {
        /// `llvm-profdata`.
        profdata: PathBuf,
        /// `llvm-cov`.
        cov: PathBuf,
    },
    /// GCC: `gcov` reads the `.gcda` files beside the objects.
    Gcov {
        /// `gcov`.
        gcov: PathBuf,
        /// `gcov-tool`, given on Windows, where each worker's tests write
        /// their counts to a directory of their own that it merges
        /// (`docs/en/specs/testing.md`, "Coverage").
        gcov_tool: Option<PathBuf>,
    },
    /// MSVC: Microsoft.CodeCoverage.Console instruments the executables and
    /// collects their counts.
    Microsoft {
        /// `Microsoft.CodeCoverage.Console.exe`.
        console: PathBuf,
    },
}

/// The coverage directory holds `%`, which LLVM reads as a pattern in the
/// name of the file its counts are written to.
#[derive(Debug, PartialEq, Eq)]
pub struct PercentInPath(pub PathBuf);

/// The file MSVC's collector writes, in the coverage directory.
const COBERTURA: &str = "msvc.cobertura.xml";

/// The most characters of `.gcda` paths one `gcov` is given: Windows'
/// command line holds 32,767, and gcov reads no response file.
const MOST_GCOV_ARGUMENTS: usize = 24_000;

/// The coverage of one `cuno test` run.
pub struct Coverage {
    /// The tools that read the counts.
    tools: Tools,
    /// `<profile dir>/coverage`.
    dir: PathBuf,
    /// Each package counted: its `src/`, and the test build's directory
    /// of it, where GCC's counts are kept beside the objects.
    packages: Vec<(Place, PathBuf)>,
    /// The project's root, which the report's paths are relative to, and
    /// where the steps ran.
    root: PathBuf,
    /// How the file system compares names.
    case: NameCase,
    /// MSVC's collecting session, once started.
    session: Option<String>,
    /// The directory every package's test-build directory is in, which
    /// GCC's per-worker count paths leave out (`GCOV_PREFIX_STRIP`), so a
    /// count file's path does not hold the project's path twice.
    common: PathBuf,
    /// What reading the counts found worth a warning without failing,
    /// shown when the run finishes.
    notes: Vec<String>,
}

impl Coverage {
    /// The coverage of a run that counts with `tools` into `dir` (`<profile
    /// dir>/coverage`), for `packages`, each given as its `src/` and its
    /// directory in the test build. `root` is the project's root, or the
    /// workspace's, where the steps ran.
    pub fn new(
        tools: Tools,
        dir: PathBuf,
        packages: &[(PathBuf, PathBuf)],
        root: &Path,
        case: NameCase,
    ) -> Result<Coverage, PercentInPath> {
        if matches!(tools, Tools::Llvm { .. }) && dir.to_string_lossy().contains('%') {
            return Err(PercentInPath(dir));
        }
        let common = common_directory(packages.iter().map(|(_, test)| test.as_path()));
        Ok(Coverage {
            tools,
            dir,
            packages: (packages.iter())
                .map(|(src, test)| (Place::of(src, case), test.clone()))
                .collect(),
            root: root.to_owned(),
            case,
            session: None,
            common,
            notes: Vec::new(),
        })
    }
}

impl Coverage {
    /// Removes the earlier run's counts and report, so neither is mistaken
    /// for this run's. Whatever cannot be removed is left, and the run's
    /// own writes fail on it.
    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        if matches!(self.tools, Tools::Gcov { .. }) {
            for (_, dir) in &self.packages {
                for gcda in files_named(dir, "gcda") {
                    let _ = std::fs::remove_file(gcda);
                }
            }
        }
    }

    /// The environment the tests run with: LLVM's counts written to a file
    /// per process in the coverage directory, and GCC's left beside the
    /// objects, where the user's `GCOV_PREFIX` would move them.
    pub fn env(&self, env: &Env) -> Env {
        match &self.tools {
            Tools::Llvm { .. } => {
                let file = self.dir.join("raw").join("%p-%m.profraw");
                env.with("LLVM_PROFILE_FILE", file.into_os_string())
            }
            Tools::Gcov { .. } => env.without(&["GCOV_PREFIX", "GCOV_PREFIX_STRIP"]),
            Tools::Microsoft { .. } => env.clone(),
        }
    }

    /// What worker `worker` adds to its tests' environment: on Windows,
    /// GCC's counts go to a directory of the worker's own, as MinGW's
    /// libgcov retries a lock on a shared `.gcda` once a second, and tests
    /// ending together miss their time limit (`docs/en/specs/testing.md`,
    /// "Coverage"). A worker runs its tests one after another.
    pub fn worker_env(&self, worker: usize) -> Vec<(String, OsString)> {
        match &self.tools {
            // libgcov puts a count file at the prefix followed by the
            // object's path, which the strip shortens to its part below
            // `common`. It counts the drive as a part.
            Tools::Gcov {
                gcov_tool: Some(_), ..
            } => vec![
                (
                    "GCOV_PREFIX".to_owned(),
                    self.workers_dir().join(worker.to_string()).into_os_string(),
                ),
                (
                    "GCOV_PREFIX_STRIP".to_owned(),
                    strip_count(&self.common).to_string().into(),
                ),
            ],
            Tools::Gcov { .. } | Tools::Llvm { .. } | Tools::Microsoft { .. } => Vec::new(),
        }
    }

    /// Where the workers' GCC counts are kept.
    fn workers_dir(&self) -> PathBuf {
        self.dir.join("gcov")
    }

    /// Merges the workers' GCC counts with `tool` and puts the result
    /// beside the objects, where `gcov` reads it. With the strip,
    /// libgcov writes the count file of `<common>/x/y.gcda` at
    /// `<prefix>/x/y.gcda`. What the tool warns of, though it succeeds, is
    /// kept for a warning: a count file it could not read is skipped.
    fn merge_workers(&mut self, tool: &Path, env: &Env) -> Result<(), String> {
        let mut workers: Vec<PathBuf> = std::fs::read_dir(self.workers_dir())
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        workers.sort();
        let Some(mut merged) = workers.first().cloned() else {
            return Ok(());
        };
        // `gcov-tool` makes the output directory but not its parent.
        let outputs = self.dir.join("gcov-merged");
        std::fs::create_dir_all(&outputs).map_err(|e| format!("{}: {e}", outputs.display()))?;
        for (i, next) in workers.iter().enumerate().skip(1) {
            let out = outputs.join(i.to_string());
            let args: Vec<OsString> = vec![
                "merge".into(),
                merged.clone().into_os_string(),
                next.clone().into_os_string(),
                "-o".into(),
                out.clone().into_os_string(),
            ];
            let (_, warned) = run_warning(tool, &args, env, &self.root)?;
            if !warned.is_empty() {
                self.notes
                    .push(format!("{} warned: {warned}", tool.display()));
            }
            merged = out;
        }
        for (_, dir) in &self.packages {
            let tail = dir.strip_prefix(&self.common).unwrap_or(dir);
            let from = merged.join(tail);
            for gcda in files_named(&from, "gcda") {
                let Ok(rest) = gcda.strip_prefix(&from) else {
                    continue;
                };
                let to = dir.join(rest);
                std::fs::copy(&gcda, &to).map_err(|e| format!("{}: {e}", to.display()))?;
            }
        }
        Ok(())
    }

    /// Starts MSVC's collecting session, which the instrumented copies
    /// report to; the other compilers' executables count by themselves.
    pub fn start(&mut self, env: &Env, shell: &mut Shell) {
        let Tools::Microsoft { console } = &self.tools else {
            return;
        };
        let _ = std::fs::create_dir_all(&self.dir);
        let session = format!("cuno-{}", std::process::id());
        let args: Vec<OsString> = vec![
            "collect".into(),
            "--server-mode".into(),
            "--background".into(),
            "--session-id".into(),
            session.as_str().into(),
            "--output-format".into(),
            "cobertura".into(),
            // Run in the directory the tool writes to, with the file name
            // relative to it: the tool starts its background process
            // without quoting the path, so a path holding a space would
            // never start (testing.md, "Coverage").
            "--output".into(),
            COBERTURA.into(),
            "--nologo".into(),
        ];
        // The collector keeps running in the background and holds open
        // whatever streams it was given. So it is given none, and only its
        // exit is waited for; otherwise cuno would wait for the collector
        // to end.
        let started = cuno_core::program::command(console, &args, env, &self.dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match started {
            Ok(status) if status.success() => self.session = Some(session),
            Ok(status) => shell.warning(format!(
                "cannot start collecting coverage: {} ended with {status}",
                console.display()
            )),
            Err(e) => shell.warning(format!(
                "cannot start collecting coverage: {}: {e}",
                console.display()
            )),
        }
    }

    /// The executable to run for `exe`: `exe` itself, or for MSVC an
    /// instrumented copy of it in the coverage directory. A copy that
    /// cannot be made is warned about, and `exe` runs without counting.
    pub fn executable(&self, exe: PathBuf, package: &str, env: &Env, shell: &mut Shell) -> PathBuf {
        let (Tools::Microsoft { console }, Some(session)) = (&self.tools, &self.session) else {
            return exe;
        };
        let Some(name) = exe.file_name() else {
            return exe;
        };
        let copy = self.dir.join("bin").join(package).join(name);
        let _ = std::fs::create_dir_all(copy.parent().unwrap_or(&self.dir));
        let args: Vec<OsString> = vec![
            "instrument".into(),
            exe.as_os_str().into(),
            "--session-id".into(),
            session.as_str().into(),
            "--output".into(),
            copy.as_os_str().into(),
            "--nologo".into(),
        ];
        // The tool can fail and still exit 0: whether the copy exists shows
        // whether it worked (testing.md, "Coverage").
        let _ = std::fs::remove_file(&copy);
        match run(console, &args, env, &self.root) {
            Ok(_) if copy.is_file() => copy,
            Ok(output) | Err(output) => {
                shell.warning(format!(
                    "cannot count the lines {} runs; it runs uncounted: {}",
                    exe.display(),
                    output.trim()
                ));
                exe
            }
        }
    }

    /// Reads what the run counted, keeps the tested packages' `src/`,
    /// writes `lcov.info` and prints the summary. A count that cannot be
    /// read or a file that cannot be written is warned about, and the exit
    /// code is left to the tests (`testing.md`, "Coverage"). `executables`
    /// are the test executables as built.
    pub fn finish(&mut self, executables: &[PathBuf], env: &Env, cwd: &Path, shell: &mut Shell) {
        let read = self.read(executables, env);
        for note in std::mem::take(&mut self.notes) {
            shell.warning(note);
        }
        let read = match read {
            Ok(Some(read)) => read,
            // Nothing to report from, which a share of `0/0` would hide
            // (testing.md, "Coverage").
            Ok(None) => {
                shell.warning(
                    "the tests wrote no coverage counts, so no report was made".to_owned(),
                );
                return;
            }
            Err(reason) => {
                shell.warning(format!("cannot read the coverage counts: {reason}"));
                return;
            }
        };
        let root = Place::of(&self.root, self.case);
        let named = read.named(&|raw: &str| {
            let place = Place::of(Path::new(raw), self.case);
            self.packages
                .iter()
                .any(|(src, _)| place.within(src))
                .then(|| place.relative(&root))
                .flatten()
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        });
        let quiet = shell.verbosity() == cuno_core::Verbosity::Quiet;
        let lcov = self.dir.join("lcov.info");
        let written = std::fs::create_dir_all(&self.dir)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                cuno_core::rewrite::rewrite(&lcov, named.lcov().as_bytes()).map_err(|e| match e {
                    cuno_core::rewrite::RewriteError::ReadOnly => "it is read-only".to_owned(),
                    cuno_core::rewrite::RewriteError::Io(e) => e.to_string(),
                })
            });
        shell.detail("");
        for line in named.summary(quiet) {
            shell.detail(line);
        }
        if written.is_ok() {
            shell.detail(format!(
                "wrote {}",
                cuno_core::program::shown(&lcov, cwd).display()
            ));
        }
        if let Err(e) = written {
            shell.warning(format!("cannot write {}: {e}", lcov.display()));
        }
    }

    /// The counts, by each source's path as the tool wrote it; `None` when
    /// the tests wrote none to read.
    fn read(&mut self, executables: &[PathBuf], env: &Env) -> Result<Option<Lines>, String> {
        match &self.tools {
            Tools::Llvm { profdata, cov } => {
                let raw = files_named(&self.dir.join("raw"), "profraw");
                if raw.is_empty() || executables.is_empty() {
                    return Ok(None);
                }
                let list = self.dir.join("profraw.list");
                let listed: String = raw.iter().map(|p| format!("{}\n", p.display())).collect();
                std::fs::write(&list, listed).map_err(|e| e.to_string())?;
                let merged = self.dir.join("merged.profdata");
                let args: Vec<OsString> = vec![
                    "merge".into(),
                    "-sparse".into(),
                    "-f".into(),
                    list.into(),
                    "-o".into(),
                    merged.as_os_str().into(),
                ];
                run(profdata, &args, env, &self.root)?;
                // The executables go in a response file, as a workspace's
                // executables can outgrow Windows' command line.
                let mut objects = String::new();
                for (i, exe) in executables.iter().enumerate() {
                    if i > 0 {
                        objects.push_str("-object\n");
                    }
                    objects.push_str(&quoted(exe));
                    objects.push('\n');
                }
                let response = self.dir.join("objects.rsp");
                std::fs::write(&response, objects).map_err(|e| e.to_string())?;
                let mut response_arg = OsString::from("@");
                response_arg.push(&response);
                let args: Vec<OsString> = vec![
                    "export".into(),
                    "-format=lcov".into(),
                    format!("-instr-profile={}", merged.display()).into(),
                    response_arg,
                ];
                let text = run(cov, &args, env, &self.root)?;
                Ok(Some(super::read_lcov(&text)))
            }
            Tools::Gcov { gcov, gcov_tool } => {
                let gcov = gcov.clone();
                if let Some(tool) = gcov_tool.clone() {
                    self.merge_workers(&tool, env)?;
                }
                let gcov = &gcov;
                let gcda: Vec<PathBuf> = (self.packages.iter())
                    .flat_map(|(_, dir)| files_named(dir, "gcda"))
                    .collect();
                if gcda.is_empty() {
                    return Ok(None);
                }
                let mut out = Lines::default();
                // In as many runs as Windows' command line needs: each
                // object's counts are separate, so the runs' results add
                // up.
                for batch in batches(&gcda, MOST_GCOV_ARGUMENTS) {
                    let mut args: Vec<OsString> = vec!["--json-format".into(), "--stdout".into()];
                    args.extend(batch.iter().map(OsString::from));
                    // Where the compiles ran, since their sources' paths
                    // are relative to it.
                    let text = run(gcov, &args, env, &self.root)?;
                    out.add(super::read_gcov_json(&text)?);
                }
                Ok(Some(out))
            }
            Tools::Microsoft { console } => {
                let Some(session) = self.session.take() else {
                    return Ok(None);
                };
                let args: Vec<OsString> =
                    vec!["shutdown".into(), session.into(), "--nologo".into()];
                run(console, &args, env, &self.root)?;
                let text = std::fs::read_to_string(self.cobertura())
                    .map_err(|e| format!("{}: {e}", self.cobertura().display()))?;
                super::read_cobertura(&text).map(Some)
            }
        }
    }

    /// The file MSVC's collector writes.
    fn cobertura(&self) -> PathBuf {
        self.dir.join(COBERTURA)
    }
}

/// `path` as one argument of an LLVM response file: quoted, and on hosts
/// other than Windows, where a backslash escapes, with its backslashes and
/// quotes escaped.
fn quoted(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        format!("\"{text}\"")
    } else {
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// Splits `paths` into runs whose lengths, counting a space after each
/// path, stay under `most` characters; a path longer than that is a run of
/// its own.
fn batches(paths: &[PathBuf], most: usize) -> Vec<&[PathBuf]> {
    let mut out = Vec::new();
    let (mut start, mut length) = (0, 0);
    for (i, path) in paths.iter().enumerate() {
        let size = path.as_os_str().len() + 1;
        if i > start && length + size > most {
            out.push(&paths[start..i]);
            (start, length) = (i, 0);
        }
        length += size;
    }
    if start < paths.len() {
        out.push(&paths[start..]);
    }
    out
}

/// Runs `tool` and returns its standard output, or why it failed.
/// [`run`], also returning the first line of what the tool wrote to
/// stderr when it succeeded anyway.
fn run_warning(
    tool: &Path,
    args: &[OsString],
    env: &Env,
    cwd: &Path,
) -> Result<(String, String), String> {
    let output = cuno_core::program::command(tool, args, env, cwd)
        .output()
        .map_err(|e| format!("{}: {e}", tool.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        let first = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        Ok((stdout, first.trim().to_owned()))
    } else {
        Err(format!(
            "{} failed: {}",
            tool.display(),
            stderr.lines().next().unwrap_or(stdout.trim())
        ))
    }
}

/// The deepest directory that holds every one of `dirs`: their common
/// leading components.
fn common_directory<'a>(dirs: impl Iterator<Item = &'a Path>) -> PathBuf {
    let mut common: Option<Vec<std::path::Component<'a>>> = None;
    for dir in dirs {
        let parts: Vec<_> = dir.components().collect();
        common = Some(match common {
            None => parts,
            Some(c) => c
                .into_iter()
                .zip(parts)
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a)
                .collect(),
        });
    }
    common.unwrap_or_default().into_iter().collect()
}

/// How many leading parts of a path in `dir` `GCOV_PREFIX_STRIP` removes
/// to leave the part below `dir`: libgcov counts a drive (`D:`) as a part,
/// and each directory below the root.
fn strip_count(dir: &Path) -> usize {
    dir.components()
        .filter(|c| {
            matches!(
                c,
                std::path::Component::Prefix(_) | std::path::Component::Normal(_)
            )
        })
        .count()
}

fn run(tool: &Path, args: &[OsString], env: &Env, cwd: &Path) -> Result<String, String> {
    let output = cuno_core::program::command(tool, args, env, cwd)
        .output()
        .map_err(|e| format!("{}: {e}", tool.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "{} failed: {}",
            tool.display(),
            stderr.lines().next().unwrap_or(stdout.trim())
        ))
    }
}

/// The files under `dir`, at any depth, whose extension is `extension`.
fn files_named(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => dirs.push(path),
                Ok(_) if path.extension().is_some_and(|e| e == extension) => out.push(path),
                _ => {}
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With `gcov-tool`, each worker's GCC counts go to a directory of its
    /// own under the coverage directory, with the packages' common
    /// directory stripped from their paths; without it, and for the other
    /// compilers, a worker adds nothing (`docs/en/specs/testing.md`,
    /// "Coverage").
    ///
    /// Mutations:
    /// - give every worker the same directory, or none;
    /// - strip nothing, or leave the drive uncounted.
    ///
    /// Each makes this test fail.
    #[test]
    fn each_worker_gets_its_own_gcc_counts_directory() {
        let coverage = |tools: Tools| {
            Coverage::new(
                tools,
                PathBuf::from("C:/p/target/cov/coverage"),
                &[
                    (
                        PathBuf::from("C:/p/a/src"),
                        PathBuf::from("C:/p/target/cov/test/a"),
                    ),
                    (
                        PathBuf::from("C:/p/b/src"),
                        PathBuf::from("C:/p/target/cov/test/b"),
                    ),
                ],
                Path::new("C:/p"),
                NameCase::Insensitive,
            )
            .unwrap()
        };
        let gcc = coverage(Tools::Gcov {
            gcov: PathBuf::from("gcov"),
            gcov_tool: Some(PathBuf::from("gcov-tool")),
        });
        let prefix = |worker: usize| gcc.worker_env(worker);
        // The strip leaves out `C:`, `p`, `target`, `cov` and `test`, the
        // packages' common directory, so a count file's path keeps only
        // `a/...` or `b/...` below the prefix.
        assert_eq!(
            prefix(3),
            [
                (
                    "GCOV_PREFIX".to_owned(),
                    PathBuf::from("C:/p/target/cov/coverage")
                        .join("gcov")
                        .join("3")
                        .into_os_string()
                ),
                ("GCOV_PREFIX_STRIP".to_owned(), "5".into()),
            ]
        );
        assert_ne!(prefix(0), prefix(1));
        for tools in [
            Tools::Gcov {
                gcov: PathBuf::from("gcov"),
                gcov_tool: None,
            },
            Tools::Llvm {
                profdata: PathBuf::from("p"),
                cov: PathBuf::from("c"),
            },
            Tools::Microsoft {
                console: PathBuf::from("m"),
            },
        ] {
            assert!(coverage(tools).worker_env(0).is_empty());
        }
    }

    /// `.gcda` paths are split into runs that stay under the limit, each
    /// path in exactly one run, in order; a path longer than the limit is a
    /// run of its own.
    ///
    /// Mutation: give every path to one run; drop the last run; this test
    /// fails.
    #[test]
    fn gcov_runs_stay_under_the_command_line_limit() {
        let paths: Vec<PathBuf> = (0..10)
            .map(|i| PathBuf::from(format!("p{i}.gcda")))
            .collect();
        let runs = batches(&paths, 20);
        assert!(
            runs.iter()
                .all(|run| run.iter().map(|p| p.as_os_str().len() + 1).sum::<usize>() <= 20)
        );
        assert_eq!(runs.concat(), paths);
        assert_eq!(runs.len(), 5);
        let long = vec![PathBuf::from("a".repeat(30)), PathBuf::from("b")];
        assert_eq!(batches(&long, 20), [&long[..1], &long[1..]]);
        assert!(batches(&[], 20).is_empty());
    }

    /// A path in an LLVM response file is one argument: quoted, with what
    /// would end the quote escaped where a backslash escapes.
    ///
    /// Mutation: leave the path unquoted; escape backslashes on Windows;
    /// this test fails.
    #[test]
    fn a_response_file_path_is_one_argument() {
        if cfg!(windows) {
            assert_eq!(quoted(Path::new(r"C:\a b\t.exe")), r#""C:\a b\t.exe""#);
        } else {
            assert_eq!(quoted(Path::new(r#"/a b/"q"\t"#)), r#""/a b/\"q\"\\t""#);
        }
    }
}

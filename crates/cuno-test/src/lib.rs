//! Running test executables and reporting their results: each test runs in
//! its own process, up to `jobs` at once, with its output captured and
//! shown for failures (or always, with `--nocapture`), and the report is
//! printed as the tests finish. See `docs/en/specs/testing.md`, "Execution"
//! and "Output". Building them is done by `cuno-build`
//! (`docs/en/specs/architecture.md`).

pub mod bench;
pub mod coverage;
pub mod framework;
pub mod junit;
pub mod record;
pub mod select;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use cuno_core::scratch::Scratch;
use cuno_core::{Env, NameCase, Shell, Style};

pub use crate::framework::Framework;
use crate::framework::Invocation;
use crate::record::{Ending, Report};

/// What a process printed and how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessOutput {
    /// Its exit code, or `None` when it was ended by a signal.
    pub code: Option<i32>,
    /// The signal that killed it, when one did (Unix only); `Some` only
    /// when `code` is `None`.
    pub signal: Option<i32>,
    /// What it wrote to stdout.
    pub stdout: Vec<u8>,
    /// What it wrote to stderr.
    pub stderr: Vec<u8>,
    /// Whether it ran past its time limit and was stopped.
    pub timed_out: bool,
}

/// Starts a test executable and waits for it, its output captured.
pub trait Launcher: Sync {
    /// Runs `exe` with `args` in `cwd`, with exactly the variables of `env`,
    /// stopping it and what it started once `limit` has passed.
    fn launch(
        &self,
        exe: &Path,
        args: &[OsString],
        env: &Env,
        cwd: &Path,
        limit: Option<Duration>,
    ) -> io::Result<ProcessOutput>;
}

/// The [`Launcher`] that starts real processes, with no standard input.
pub struct SystemLauncher;

impl Launcher for SystemLauncher {
    fn launch(
        &self,
        exe: &Path,
        args: &[OsString],
        env: &Env,
        cwd: &Path,
        limit: Option<Duration>,
    ) -> io::Result<ProcessOutput> {
        let output = cuno_core::program::output_within(
            &mut cuno_core::program::command(exe, args, env, cwd),
            limit,
        )?;
        let (code, signal) = match cuno_core::program::Termination::of(output.status) {
            cuno_core::program::Termination::Exited(code) => (Some(code), None),
            cuno_core::program::Termination::Signaled(n) => (None, Some(n)),
        };
        Ok(ProcessOutput {
            code,
            signal,
            stdout: output.stdout,
            stderr: output.stderr,
            timed_out: output.timed_out,
        })
    }
}

/// A test executable to run.
#[derive(Clone, Debug)]
pub struct TestExecutable {
    /// Where it is.
    pub path: PathBuf,
    /// The integration test (a file under `tests/`) it is built from, if it
    /// is one: it runs only the tests placed there, and must place at least
    /// one (`testing.md`, "Execution", "Output"). `None` for the sources'
    /// tests.
    pub tests_file: Option<PathBuf>,
    /// The framework its tests are written with: always cuno's own for the
    /// sources' tests, whatever `[test] framework` names for `tests/`
    /// (`testing.md`, "Policy: A + B").
    pub framework: Framework,
    /// Whether it is one of the two executables of a `tests/` file under
    /// another framework: the framework's, or cuno's beside it. Either may
    /// have no test of the file, but not both (`testing.md`, "Requirements
    /// for B").
    pub beside: bool,
}

/// The variables one worker adds to the environment of every test it
/// runs, given the worker's number.
pub type WorkerEnv<'a> = &'a (dyn Fn(usize) -> Vec<(String, std::ffi::OsString)> + Sync);

/// One run of a package's tests.
#[derive(Clone, Copy)]
pub struct TestRun<'a> {
    /// The executables, in the order to run them.
    pub executables: &'a [TestExecutable],
    /// Run only the tests whose names contain this.
    pub filter: Option<&'a str>,
    /// Show every test's output, not only a failed one's.
    pub nocapture: bool,
    /// How many tests run at once; zero is treated as one.
    pub jobs: usize,
    /// How long one test may run before it is stopped and fails, `None`
    /// for no limit (`testing.md`, "Execution").
    pub timeout: Option<Duration>,
    /// `--fail-fast`: start no test after one has failed.
    pub fail_fast: bool,
    /// `[test] isolation = "batch"`: run several tests in one process.
    pub batch: bool,
    /// The project's root: where tests run, what paths in failures are
    /// shown relative to, and where `tests/` is.
    pub root: &'a Path,
    /// The package whose tests these are, used as each test's `classname`
    /// in the JUnit report.
    pub package: &'a str,
    /// The current directory, which executables' paths are shown relative to,
    /// as `cuno run` shows its executable (`commands.md`, "`cuno test
    /// [filter]`").
    pub cwd: &'a Path,
    /// The environment the tests get, as cuno was given it.
    pub env: &'a Env,
    /// What each worker adds to that environment, when anything: GCC's
    /// counts on Windows go to a directory per worker (`testing.md`,
    /// "Coverage"). Workers are numbered per executable, and executables
    /// run one after another, so two workers of one number never overlap.
    pub worker_env: Option<WorkerEnv<'a>>,
    /// A cuno directory in which the run creates its own directory for the
    /// result files, removed when the run ends, so two runs sharing it
    /// never read each other's results.
    pub scratch: &'a Path,
    /// How the host compares names.
    pub case: NameCase,
    /// What starts the executables.
    pub launcher: &'a dyn Launcher,
    /// The name of the directory under `root` that holds the integration
    /// tests, given by the build, which owns the layout.
    pub tests_dir: &'a str,
    /// The command the run's own directory in `scratch` is named after
    /// (`cuno_core::scratch::Scratch::new`), given by the build, which
    /// measured its length.
    pub scratch_command: &'a str,
    /// The name of the file the `position`th test of the `index`th
    /// executable writes its result to, given by the build, which measured
    /// its length.
    pub result_file: fn(usize, usize) -> String,
}

/// How a run went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// Tests that passed.
    pub passed: usize,
    /// Tests that failed, crashes included.
    pub failed: usize,
    /// Tests skipped.
    pub skipped: usize,
    /// Executables whose tests could not be listed, and so did not run.
    pub unlisted: usize,
    /// Tests not started, as `--fail-fast` stopped the run.
    pub not_run: usize,
    /// Whether `--fail-fast` stopped the run: nothing after this point is
    /// to run.
    pub stopped: bool,
    /// Whether the stop left any tests or executables of this run unrun;
    /// the `--fail-fast` note is printed only then (`testing.md`,
    /// "Execution").
    pub left: bool,
    /// Each executable's tests as the JUnit report records them
    /// (`testing.md`, "JUnit report").
    pub suites: Vec<junit::Suite>,
}

impl Summary {
    /// Whether everything that was meant to run ran and passed: `cuno test`
    /// turns this into exit code 0 (`commands.md`, "`cuno test [filter]`").
    pub fn succeeded(&self) -> bool {
        self.failed == 0 && self.unlisted == 0
    }
}

/// The verdict on one test.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    /// It ran to its end with no failed check, and its process succeeded.
    Passed,
    /// It expected a crash and got it, ending this way (`testing.md`,
    /// "Tests that expect a crash").
    Crashed(String),
    /// It skipped itself, with no failed check before, for this reason.
    Skipped(String),
    /// Anything else: a failed check, a crash or an early exit, a result
    /// cuno cannot read, or a process that failed after reporting success.
    Failed,
}

/// What became of one test.
struct Outcome {
    /// The test's name.
    name: String,
    /// What its process printed and how it ended.
    output: ProcessOutput,
    /// What its result file reported.
    report: Report,
    /// The verdict on it.
    verdict: Verdict,
    /// Why it failed, when its report does not explain it: it did not
    /// finish, or its file could not be read.
    note: Option<String>,
    /// How it ended, when it ended without reporting a result: a crash, as
    /// the JUnit report's `error` records it.
    unfinished: Option<String>,
    /// How long it took, in seconds.
    seconds: f64,
}

/// Why an executable's tests could not be listed.
struct ListFailure {
    /// The `error:` line.
    message: String,
    /// The `help:` line, when there is one.
    help: Option<&'static str>,
    /// What the executable printed, when it ran.
    output: Option<ProcessOutput>,
}

impl ListFailure {
    fn new(message: String) -> ListFailure {
        ListFailure {
            message,
            help: None,
            output: None,
        }
    }
}

/// Runs every executable's tests, printing the output described in
/// `testing.md`, "Output", and returns how the run went.
pub fn run(r: &TestRun<'_>, shell: &mut Shell) -> Summary {
    let mut summary = Summary::default();
    let results = match own_directory(r.scratch, r.scratch_command) {
        Ok(scratch) => scratch,
        Err(e) => {
            let message = format!(
                "cannot make a directory for the test results in {}: {e}",
                r.scratch.display()
            );
            shell.error(&message);
            summary.unlisted = r.executables.len();
            // None of them ran: each is reported as such in the JUnit
            // report.
            summary.suites = (r.executables.iter())
                .map(|exe| junit::Suite {
                    name: suite_name(exe),
                    cases: Vec::new(),
                    error: Some(message.clone()),
                })
                .collect();
            return summary;
        }
    };
    // For each `tests/` file of two executables, whether either listed a
    // test of it.
    let mut covered: Vec<(&Path, bool)> = Vec::new();
    for (index, exe) in r.executables.iter().enumerate() {
        if summary.stopped {
            summary.left = true;
            break;
        }
        shell.status(
            "Running",
            format!(
                "`{}`",
                cuno_core::program::shown(&exe.path, r.cwd).display()
            ),
        );
        match list(r, results.path(), index, exe) {
            Ok((names, registered)) => {
                if let (true, Some(file)) = (exe.beside, exe.tests_file.as_deref()) {
                    match covered.iter_mut().find(|(f, _)| *f == file) {
                        Some((_, any)) => *any |= registered,
                        None => covered.push((file, registered)),
                    }
                }
                run_executable(r, results.path(), index, &names, shell, &mut summary);
            }
            Err(failure) => {
                // Its error is reported as the file's error, without a
                // second one for having no test listed.
                if let (true, Some(file)) = (exe.beside, exe.tests_file.as_deref()) {
                    match covered.iter_mut().find(|(f, _)| *f == file) {
                        Some((_, any)) => *any = true,
                        None => covered.push((file, true)),
                    }
                }
                summary.unlisted += 1;
                summary.suites.push(junit::Suite {
                    name: suite_name(exe),
                    cases: Vec::new(),
                    error: Some(failure.message.clone()),
                });
                if let Some(output) = &failure.output {
                    raw_lines(shell, &output.stdout);
                    raw_lines(shell, &output.stderr);
                }
                shell.error(failure.message);
                if let Some(help) = failure.help {
                    shell.help(help);
                }
            }
        }
    }
    if summary.left {
        // Executables were left unrun, so whether a file has a test of its
        // own cannot be determined from those that ran.
        covered.clear();
    }
    // A file for which neither executable has a test: none of its tests
    // could have run (`testing.md`, "Output").
    for (file, _) in covered.into_iter().filter(|(_, any)| !any) {
        let error = select::ListError::NoTest {
            file: select::shown(&file.to_string_lossy(), r.root, r.case),
        };
        summary.unlisted += 1;
        // Its executables listed none of its tests and ran nothing for it:
        // also an error in the JUnit report, under the file's first
        // executable.
        if let Some(exe) = (r.executables.iter()).find(|e| e.tests_file.as_deref() == Some(file)) {
            let name = suite_name(exe);
            match summary.suites.iter_mut().find(|s| s.name == name) {
                Some(suite) => suite.error = Some(error.to_string()),
                None => summary.suites.push(junit::Suite {
                    name,
                    cases: Vec::new(),
                    error: Some(error.to_string()),
                }),
            }
        }
        shell.error(error.to_string());
        shell.help(error.help());
    }
    drop(results);
    summary
}

/// A new directory in `scratch` (the output directory's area for them) that
/// no other run uses, removed when dropped.
pub(crate) fn own_directory(scratch: &Path, command: &str) -> io::Result<Scratch> {
    std::fs::create_dir_all(scratch)?;
    Scratch::new(scratch, command).map_err(|(_, e)| e)
}

/// How to give a test more time (`testing.md`, "Execution").
pub(crate) const TIMEOUT_HELP: &str =
    "raise `timeout` in [test] of Cuno.toml, or pass --timeout <seconds>";

/// A time limit as written in a sentence: `60 seconds`, `1 second`.
pub(crate) fn seconds(limit: Option<Duration>) -> String {
    let n = limit.map_or(0, |l| l.as_secs());
    if n == 1 {
        "1 second".to_owned()
    } else {
        format!("{n} seconds")
    }
}

/// A time limit as written in JUnit's error type: `60s`.
fn short_seconds(limit: Option<Duration>) -> String {
    format!("{}s", limit.map_or(0, |l| l.as_secs()))
}

/// How a process ended, in a readable form. A Windows crash code, which
/// comes out negative, is shown in hexadecimal (`0xC0000005`), as it is
/// documented and searched for, then its name when cuno knows it. A signal
/// is shown by its number, then its name when cuno knows it (`testing.md`,
/// "Output").
pub(crate) fn how_ended(code: Option<i32>, signal: Option<i32>) -> String {
    match (code, signal) {
        (None, Some(n)) => match cuno_core::program::signal_name(n) {
            Some(name) => format!("killed by signal {n}, {name}"),
            None => format!("killed by signal {n}"),
        },
        (None, None) => "no exit code".to_owned(),
        (Some(c), _) if c < 0 => match cuno_core::program::exit_code_name(c) {
            Some(name) => format!("exit code 0x{:08X}, {name}", c as u32),
            None => format!("exit code 0x{:08X}", c as u32),
        },
        (Some(c), _) => format!("exit code {c}"),
    }
}

/// How `output`'s process ended, as the end of a sentence about it: "ended
/// with exit code 3", or "was killed by signal 6, SIGABRT", with the verb
/// chosen to fit the wording [`how_ended`] gives each case.
pub(crate) fn ended_with(output: &ProcessOutput) -> String {
    let how = how_ended(output.code, output.signal);
    match output.code {
        None if output.signal.is_some() => format!("was {how}"),
        _ => format!("ended with {how}"),
    }
}

/// A process's output, with a line break appended if it did not end with
/// one, so the report's next line starts on a line of its own.
pub(crate) fn raw_lines(shell: &mut Shell, bytes: &[u8]) {
    shell.raw(bytes);
    if bytes.last().is_some_and(|&b| b != b'\n') {
        shell.raw(b"\n");
    }
}

/// The names of `exe`'s tests to run.
fn list(
    r: &TestRun<'_>,
    results: &Path,
    index: usize,
    exe: &TestExecutable,
) -> Result<(Vec<ToRun>, bool), ListFailure> {
    let file = results.join(format!("list-{index}.txt"));
    let Invocation { args, vars } = exe.framework.listing(&file);
    // Worker 0's: the listing runs before any worker starts, and its
    // counts belong with the tests' (`testing.md`, "Coverage").
    let env = with_vars(&worker_environment(r, 0), vars);
    let path = cuno_core::program::shown(&exe.path, r.cwd).display();
    let output = r
        .launcher
        .launch(&exe.path, &args, &env, r.root, r.timeout)
        .map_err(|e| ListFailure::new(format!("cannot run {path}: {e}")))?;
    if output.timed_out {
        return Err(ListFailure {
            message: format!(
                "{path} did not list its tests within {} and was stopped",
                seconds(r.timeout)
            ),
            help: Some(TIMEOUT_HELP),
            output: Some(output),
        });
    }
    if output.code != Some(0) {
        return Err(ListFailure {
            message: format!("{path} {} listing its tests", ended_with(&output)),
            help: None,
            output: Some(output),
        });
    }
    // A missing list is not an empty list: treating it as one would report
    // success for tests that never ran.
    let text = read_text(&file).map_err(|e| ListFailure {
        message: format!("{path} wrote no list of its tests that cuno can read: {e}"),
        help: None,
        output: Some(output.clone()),
    })?;
    let registrations = (exe.framework.parse_registrations(&text))
        .map_err(|e| ListFailure::new(format!("{path}: {e}")))?;
    let registered = (exe.tests_file.as_deref())
        .is_none_or(|file| select::registers(&registrations, file, r.case));
    select::tests_to_run(
        &registrations,
        exe.tests_file.as_deref(),
        exe.beside,
        r.filter,
        r.root,
        r.tests_dir,
        r.case,
    )
    .map(|names| {
        let tests = names.into_iter().map(|name| ToRun { name }).collect();
        (tests, registered)
    })
    .map_err(|e| ListFailure {
        message: e.to_string(),
        help: Some(e.help()),
        output: None,
    })
}

/// Runs `names` from executable `index`, up to `r.jobs` at once, printing
/// each test's line as it finishes, then the failures and the result line.
fn run_executable(
    r: &TestRun<'_>,
    results: &Path,
    index: usize,
    names: &[ToRun],
    shell: &mut Shell,
    summary: &mut Summary,
) {
    let exe = &r.executables[index];
    let started = Instant::now();
    // Singular for one, plural for any other count (`testing.md`, "Output").
    let plural = if names.len() == 1 { "" } else { "s" };
    shell.raw(format!("\nrunning {} test{plural}\n", names.len()).as_bytes());
    let queue: Mutex<VecDeque<Vec<(usize, &ToRun)>>> =
        Mutex::new(groups(names, r.jobs, r.batch, exe.framework).into());
    let (sender, receiver) = mpsc::channel::<Outcome>();
    let mut failures: Vec<Outcome> = Vec::new();
    let mut cases: Vec<junit::Case> = Vec::new();
    let (mut passed, mut failed, mut skipped) = (0, 0, 0);
    // At least one worker, and no more workers than tests.
    let workers = r.jobs.max(1).min(names.len().max(1));
    // Set once a test has failed under `--fail-fast`: no worker takes
    // another test, and those running finish (`testing.md`, "Execution").
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let sender = sender.clone();
            let queue = &queue;
            let stop = &stop;
            scope.spawn(move || {
                let env = worker_environment(r, worker);
                let own = TestRun { env: &env, ..*r };
                let r = &own;
                loop {
                    if stop.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    let next = queue.lock().unwrap().pop_front();
                    let Some(group) = next else { break };
                    let outcomes = match group.as_slice() {
                        [(position, name)] => {
                            let file = results.join((r.result_file)(index, *position));
                            vec![run_test(r, exe, &file, name)]
                        }
                        _ => run_group(r, exe, results, index, &group, stop),
                    };
                    // Set by the worker that saw the failure, before it
                    // could take another test.
                    if r.fail_fast && outcomes.iter().any(|o| o.verdict == Verdict::Failed) {
                        stop.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    for outcome in outcomes {
                        let _ = sender.send(outcome);
                    }
                }
            });
        }
        drop(sender);
        // Printed only here, one test at a time, so outputs never mix.
        for outcome in receiver {
            // Only the verdict word is colored (`testing.md`, "Output").
            let status = match &outcome.verdict {
                Verdict::Passed => shell.styled(Style::Good, "ok"),
                Verdict::Crashed(how) => format!("{} ({how})", shell.styled(Style::Good, "ok")),
                Verdict::Skipped(reason) if reason.is_empty() => {
                    shell.styled(Style::Note, "skipped")
                }
                Verdict::Skipped(reason) => {
                    format!("{} ({reason})", shell.styled(Style::Note, "skipped"))
                }
                Verdict::Failed => shell.styled(Style::Bad, "FAILED"),
            };
            shell.raw(format!("test {} ... {status}\n", outcome.name).as_bytes());
            if r.nocapture {
                raw_lines(shell, &outcome.output.stdout);
                raw_lines(shell, &outcome.output.stderr);
            }
            cases.push(junit_case(r, &outcome));
            match outcome.verdict {
                Verdict::Passed | Verdict::Crashed(_) => passed += 1,
                Verdict::Skipped(_) => skipped += 1,
                Verdict::Failed => {
                    failed += 1;
                    failures.push(outcome);
                }
            }
        }
    });
    if !failures.is_empty() {
        shell.raw(b"\nfailures:\n");
        for outcome in &failures {
            shell.raw(format!("---- {} ----\n", outcome.name).as_bytes());
            for f in &outcome.report.failures {
                let place = select::shown(&f.file, r.root, r.case);
                shell.raw(format!("{place}:{}: {}\n", f.line, f.message).as_bytes());
            }
            for info in &outcome.report.infos {
                shell.raw(format!("info: {info}\n").as_bytes());
            }
            if let Some(note) = &outcome.note {
                // cuno's own message, holding the executable's path and an
                // OS error: escaped as a message is (`commands.md`,
                // "Format"), one line at a time (a time limit's note has a
                // help line).
                for line in note.lines() {
                    shell.text(line);
                    shell.raw(b"\n");
                }
            }
            // Already shown after the test's line under `--nocapture`.
            if !r.nocapture {
                raw_lines(shell, &outcome.output.stdout);
                raw_lines(shell, &outcome.output.stderr);
            }
        }
    }
    let verdict = if failed == 0 {
        shell.styled(Style::Good, "ok")
    } else {
        shell.styled(Style::Bad, "FAILED")
    };
    // Tests `--fail-fast` left unstarted: reported, and counted as neither
    // passed nor failed.
    let not_run = names.len() - (passed + failed + skipped);
    let not_run_part = if not_run > 0 {
        format!(" {not_run} not run;")
    } else {
        String::new()
    };
    shell.raw(
        format!(
            "\ntest result: {verdict}. {passed} passed; {failed} failed; {skipped} skipped;{not_run_part} finished in {:.2}s\n",
            started.elapsed().as_secs_f64()
        )
        .as_bytes(),
    );
    summary.passed += passed;
    summary.failed += failed;
    summary.skipped += skipped;
    summary.not_run += not_run;
    summary.left |= not_run > 0;
    summary.stopped |= stop.load(std::sync::atomic::Ordering::SeqCst);
    summary.suites.push(junit::Suite {
        name: suite_name(exe),
        cases,
        error: None,
    });
}

/// The JUnit name of `exe`'s suite: its file's name without its extension.
fn suite_name(exe: &TestExecutable) -> String {
    (exe.path.file_stem()).map_or_else(
        || exe.path.display().to_string(),
        |s| s.to_string_lossy().into_owned(),
    )
}

/// `outcome` as the JUnit report records it (`testing.md`, "JUnit report"):
/// a failure's details as the terminal shows them below its name, with the
/// output kept separately and only for a failure.
fn junit_case(r: &TestRun<'_>, outcome: &Outcome) -> junit::Case {
    let lossy = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let (result, keep_output) = match (&outcome.verdict, &outcome.unfinished) {
        (Verdict::Passed | Verdict::Crashed(_), _) => (junit::CaseResult::Passed, false),
        (Verdict::Skipped(reason), _) => (junit::CaseResult::Skipped(reason.clone()), false),
        (Verdict::Failed, Some(how)) => (
            junit::CaseResult::Errored {
                kind: how.clone(),
                message: if outcome.output.timed_out {
                    // The note's first line only: the help is for the
                    // terminal.
                    (outcome.note.as_deref().and_then(|n| n.lines().next()))
                        .unwrap_or_default()
                        .to_owned()
                } else {
                    format!("the test ended without reporting a result ({how})")
                },
            },
            true,
        ),
        (Verdict::Failed, None) => {
            let mut lines: Vec<String> = (outcome.report.failures.iter())
                .map(|f| {
                    let place = select::shown(&f.file, r.root, r.case);
                    format!("{place}:{}: {}", f.line, f.message)
                })
                .collect();
            lines.extend(outcome.report.infos.iter().map(|i| format!("info: {i}")));
            lines.extend(outcome.note.iter().cloned());
            let details = lines.join("\n");
            let message = details.lines().next().unwrap_or_default().to_owned();
            (junit::CaseResult::Failed { message, details }, true)
        }
    };
    junit::Case {
        name: outcome.name.clone(),
        class: r.package.to_owned(),
        seconds: outcome.seconds,
        result,
        stdout: if keep_output {
            lossy(&outcome.output.stdout)
        } else {
            String::new()
        },
        stderr: if keep_output {
            lossy(&outcome.output.stderr)
        } else {
            String::new()
        },
    }
}

/// A test to run.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ToRun {
    name: String,
}

/// The most tests run together in one process (`testing.md`, "Execution
/// model: running tests together").
const MOST_TOGETHER: usize = 64;

/// The most characters a group's names may take together: a command line on
/// Windows holds 32,767, and a group's names are on it.
const MOST_NAME_LENGTH: usize = 8_000;

/// Splits `names` into the processes to run them in, ordered by their first
/// test's place. Without `batch`, each test runs alone. Under `batch`,
/// there are at least as many groups as `jobs` (as many as there are tests,
/// when fewer), with the tests shared out as evenly as possible, at most
/// [`MOST_TOGETHER`] tests and [`MOST_NAME_LENGTH`] characters of names to
/// a group. A test whose name the framework cannot list with others runs
/// alone (`testing.md`, "Execution model: running tests together").
fn groups(
    names: &[ToRun],
    jobs: usize,
    batch: bool,
    framework: Framework,
) -> Vec<Vec<(usize, &ToRun)>> {
    if !batch {
        return names.iter().enumerate().map(|test| vec![test]).collect();
    }
    let mut groups: Vec<Vec<(usize, &ToRun)>> = Vec::new();
    let mut together: Vec<(usize, &ToRun)> = Vec::new();
    for (position, test) in names.iter().enumerate() {
        if framework.can_run_together(&test.name) {
            together.push((position, test));
        } else {
            groups.push(vec![(position, test)]);
        }
    }
    let n = together.len();
    if n > 0 {
        let count = jobs.max(1).max(n.div_ceil(MOST_TOGETHER)).min(n);
        let (base, extra) = (n / count, n % count);
        let mut rest = together.into_iter();
        for k in 0..count {
            let size = base + usize::from(k < extra);
            let mut group: Vec<(usize, &ToRun)> = Vec::new();
            let mut length = 0;
            for test in rest.by_ref().take(size) {
                if !group.is_empty() && length + test.1.name.len() > MOST_NAME_LENGTH {
                    groups.push(std::mem::take(&mut group));
                    length = 0;
                }
                length += test.1.name.len() + 1;
                group.push(test);
            }
            if !group.is_empty() {
                groups.push(group);
            }
        }
    }
    groups.sort_by_key(|group| group[0].0);
    groups
}

/// Runs `group` of `exe` in one process, with its results in the file of
/// its first test, and judges each test by its part of that file. When the
/// process ends with anything but 0 (a failure, a crash, or running past a
/// limit of the per-test limit times the group's size), every test of the
/// group runs again alone, so its verdict and output are its own. A test
/// the file does not report (one after a `cuno_skip`, which ends the
/// process) also runs again alone (`testing.md`, "Execution model: running
/// tests together").
fn run_group(
    r: &TestRun<'_>,
    exe: &TestExecutable,
    results: &Path,
    index: usize,
    group: &[(usize, &ToRun)],
    stop: &std::sync::atomic::AtomicBool,
) -> Vec<Outcome> {
    let started = Instant::now();
    let file = results.join((r.result_file)(index, group[0].0));
    let names: Vec<&str> = group.iter().map(|(_, test)| test.name.as_str()).collect();
    let Invocation { args, vars } = exe.framework.running_together(&names, &file);
    let env = with_vars(r.env, vars);
    let limit = r
        .timeout
        .map(|limit| limit.saturating_mul(u32::try_from(group.len()).unwrap_or(u32::MAX)));
    let ran = r.launcher.launch(&exe.path, &args, &env, r.root, limit);
    let text = result_text(&file);
    // The file is also the one the first test would use if it ran alone.
    let _ = std::fs::remove_file(&file);
    // Each test runs again alone, unless `--fail-fast` has stopped the run:
    // a test the stop leaves out counts as not run (`testing.md`,
    // "Execution").
    let alone = |position: usize, test: &ToRun| {
        if r.fail_fast && stop.load(std::sync::atomic::Ordering::SeqCst) {
            return None;
        }
        let outcome = run_test(
            r,
            exe,
            &results.join((r.result_file)(index, position)),
            test,
        );
        if r.fail_fast && outcome.verdict == Verdict::Failed {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        Some(outcome)
    };
    let output = match ran {
        Ok(output) if !output.timed_out && output.code == Some(0) => output,
        _ => {
            return group
                .iter()
                .filter_map(|(p, test)| alone(*p, test))
                .collect();
        }
    };
    let seconds = started.elapsed().as_secs_f64() / group.len() as f64;
    let mut outcomes = Vec::with_capacity(group.len());
    for (i, (position, test)) in group.iter().enumerate() {
        // The group's output is attached to its last test, so under
        // `--nocapture` it is shown after the group's tests.
        let shown = if i + 1 == group.len() {
            output.clone()
        } else {
            ProcessOutput {
                code: output.code,
                ..ProcessOutput::default()
            }
        };
        let outcome = judge(exe, &test.name, shown, text.clone(), true);
        if outcome.report.ending == Ending::Unfinished {
            outcomes.extend(alone(*position, test));
        } else {
            outcomes.push(Outcome { seconds, ..outcome });
        }
    }
    outcomes
}

/// Runs `test` of `exe` alone, with its result in `file`, judges it by that
/// file (`testing.md`, "Contract between cuno and test executables"), and
/// times it.
fn run_test(r: &TestRun<'_>, exe: &TestExecutable, file: &Path, test: &ToRun) -> Outcome {
    let started = Instant::now();
    let mut outcome = judge_test(r, exe, file, test);
    outcome.seconds = started.elapsed().as_secs_f64();
    outcome
}

fn judge_test(r: &TestRun<'_>, exe: &TestExecutable, file: &Path, test: &ToRun) -> Outcome {
    let name = test.name.as_str();
    let Invocation { args, vars } = exe.framework.running(name, file);
    let env = with_vars(r.env, vars);
    let output = match r.launcher.launch(&exe.path, &args, &env, r.root, r.timeout) {
        Ok(output) => output,
        Err(e) => {
            return Outcome {
                name: name.to_owned(),
                output: ProcessOutput::default(),
                report: no_report(),
                verdict: Verdict::Failed,
                note: Some(format!(
                    "cannot run {}: {e}",
                    cuno_core::program::shown(&exe.path, r.cwd).display()
                )),
                unfinished: None,
                seconds: 0.0,
            };
        }
    };
    // Stopped by its time limit, whatever it reported or declared: a stop
    // by cuno is not the crash it expected (`testing.md`, "Execution").
    if output.timed_out {
        return Outcome {
            name: name.to_owned(),
            output,
            report: no_report(),
            verdict: Verdict::Failed,
            note: Some(format!(
                "the test did not finish within {} and was stopped\nhelp: {TIMEOUT_HELP}",
                seconds(r.timeout)
            )),
            unfinished: Some(format!("timed out after {}", short_seconds(r.timeout))),
            seconds: 0.0,
        };
    }
    judge(exe, name, output, result_text(file), false)
}

/// What a result file holds: `None` when there is none, meaning the test
/// did not finish; an `Err` note when it cannot be read.
fn result_text(file: &Path) -> Result<Option<String>, String> {
    match read_text(file) {
        Ok(text) => Ok(Some(text)),
        // No file means the test did not finish, which the report states.
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read the test's result: {e}")),
    }
}

/// The verdict on test `name`, from how its process ended (`output`) and
/// what its result file holds (`text`); with `together`, the file is shared
/// with the other tests that ran with it.
fn judge(
    exe: &TestExecutable,
    name: &str,
    output: ProcessOutput,
    text: Result<Option<String>, String>,
    together: bool,
) -> Outcome {
    let (report, note) = match text {
        Ok(text) => match exe
            .framework
            .parse_report_of(name, text.as_deref(), together)
        {
            Ok(report) => (report, None),
            Err(e) => (no_report(), Some(e.to_string())),
        },
        Err(note) => (no_report(), Some(note)),
    };
    let ending = how_ended(output.code, output.signal);
    // A test that declared it expects to crash is judged on that basis
    // (`testing.md`, "Tests that expect a crash").
    if let Some(text) = report.crash.clone() {
        // Only a result that was read holds a declaration, so there is no
        // note here.
        let (verdict, note) = crash_verdict(&report, &output, &text, ending);
        return Outcome {
            name: name.to_owned(),
            output,
            report,
            verdict,
            note,
            unfinished: None,
            seconds: 0.0,
        };
    }
    let unfinished =
        (report.ending == Ending::Unfinished && note.is_none()).then(|| ending.clone());
    let (verdict, note) = match (&report.ending, report.failures.is_empty(), note) {
        (_, _, Some(note)) => (Verdict::Failed, Some(note)),
        (Ending::Unfinished, _, None) => (
            Verdict::Failed,
            Some(format!(
                "the test ended without reporting a result ({ending})"
            )),
        ),
        // A skip after a failed check fails (testing.md, "Contract between
        // cuno and test executables").
        (_, false, None) => (Verdict::Failed, None),
        // Reported as finished, but its process failed afterwards: a crash
        // on the way out is a failure too.
        (_, true, None) if !exe.framework.ended_cleanly(&report, output.code) => (
            Verdict::Failed,
            Some(format!(
                "the test reported no failure, yet {}",
                ended_with(&output)
            )),
        ),
        (Ending::Skipped(reason), true, None) => (Verdict::Skipped(reason.clone()), None),
        (Ending::Done, true, None) => (Verdict::Passed, None),
    };
    Outcome {
        name: name.to_owned(),
        output,
        report,
        verdict,
        note,
        unfinished,
        seconds: 0.0,
    }
}

/// The verdict on a test that declared it expects a crash with `text` in
/// its standard error (`testing.md`, "Tests that expect a crash"). It
/// passes when its process then ended abnormally (without reporting a
/// result and with an exit code other than 0), with no failed check, and
/// `text` (empty or not) appears in what it wrote to standard error, with
/// CRLF read as LF. Since it declared the crash, the test had started.
/// `ending` is how it ended.
fn crash_verdict(
    report: &Report,
    output: &ProcessOutput,
    text: &str,
    ending: String,
) -> (Verdict, Option<String>) {
    // A failed check is the test's own failure, whatever came after.
    if !report.failures.is_empty() {
        return (Verdict::Failed, None);
    }
    match &report.ending {
        Ending::Skipped(reason) => return (Verdict::Skipped(reason.clone()), None),
        Ending::Done => {
            return (
                Verdict::Failed,
                Some(String::from(
                    "the test was expected to crash, but ran to its end",
                )),
            );
        }
        Ending::Unfinished if output.code == Some(0) => {
            return (
                Verdict::Failed,
                Some(String::from(
                    "the test was expected to crash, but ended with exit code 0",
                )),
            );
        }
        Ending::Unfinished => {}
    }
    // Windows' C runtimes write a line break to standard error as CRLF.
    let stderr = crlf_as_lf(&output.stderr);
    let found = text.is_empty() || (stderr.windows(text.len())).any(|w| w == text.as_bytes());
    if found {
        (Verdict::Crashed(ending), None)
    } else {
        (
            Verdict::Failed,
            Some(format!(
                "the test ended abnormally ({ending}), but its standard error does not contain `{text}`"
            )),
        )
    }
}

/// `bytes` with each CRLF as LF.
fn crlf_as_lf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for (i, &b) in bytes.iter().enumerate() {
        if !(b == b'\r' && bytes.get(i + 1) == Some(&b'\n')) {
            out.push(b);
        }
    }
    out
}

/// The text of a file a test executable wrote, read leniently: on Windows a
/// framework may write a test's name in the ANSI code page, and that should
/// not change the test's verdict.
pub(crate) fn read_text(file: &Path) -> io::Result<String> {
    std::fs::read(file).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// `env` with `vars` set over it.
/// The environment the tests of worker `worker` run with: the run's,
/// with what the worker adds.
fn worker_environment(r: &TestRun<'_>, worker: usize) -> Env {
    match r.worker_env {
        Some(vars) => vars(worker)
            .into_iter()
            .fold(r.env.clone(), |env, (name, value)| env.with(&name, value)),
        None => r.env.clone(),
    }
}

fn with_vars(env: &Env, vars: Vec<(&'static str, OsString)>) -> Env {
    vars.into_iter()
        .fold(env.clone(), |env, (name, value)| env.with(name, value))
}

/// The report of a test whose result file held nothing usable: no failed
/// check, and not finished.
fn no_report() -> Report {
    Report {
        failures: Vec::new(),
        infos: Vec::new(),
        ending: Ending::Unfinished,
        crash: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// How a fake test behaves: what it writes to its result file, its exit
    /// code and its output.
    #[derive(Clone, Default)]
    struct Script {
        records: Option<&'static str>,
        code: Option<i32>,
        signal: Option<i32>,
        stdout: &'static str,
        stderr: &'static str,
        /// Whether `--exact` cannot start the process.
        cannot_start: bool,
        /// Whether the process ran past its limit and was stopped.
        timed_out: bool,
    }

    /// A launcher that plays scripts instead of starting processes.
    #[derive(Default)]
    struct Fake {
        /// Per executable path: its `--list` records, or `Err` with the
        /// exit code the listing ends with.
        lists: HashMap<PathBuf, Result<String, i32>>,
        /// Executables that list with exit code 0 and write no file.
        no_list_file: Vec<PathBuf>,
        /// Executables that cannot be started.
        unstartable: Vec<PathBuf>,
        /// Per test name.
        tests: HashMap<String, Script>,
        running: AtomicUsize,
        most: AtomicUsize,
        hold: Duration,
        /// The result file each test was given, in the order they ran.
        results: Mutex<Vec<PathBuf>>,
        /// The limit each launch was given.
        limits: Mutex<Vec<Option<Duration>>>,
        /// Whether each worker adds `CUNO_WORKER=<its number>` to its
        /// tests' environment.
        workers: bool,
        /// Each launch: whether it listed, and its `CUNO_WORKER`.
        seen: Mutex<Vec<(bool, Option<String>)>>,
        /// Executables whose listing runs past its limit.
        slow_lists: Vec<PathBuf>,
        /// The run's limit, when not 60 seconds.
        timeout: Option<Duration>,
        /// `--fail-fast`.
        fail_fast: bool,
        /// `[test] isolation = "batch"`.
        batch: bool,
    }

    impl Launcher for Fake {
        fn launch(
            &self,
            exe: &Path,
            args: &[OsString],
            env: &Env,
            _cwd: &Path,
            limit: Option<Duration>,
        ) -> io::Result<ProcessOutput> {
            self.limits.lock().unwrap().push(limit);
            self.seen.lock().unwrap().push((
                args[0] == "--list",
                env.get("CUNO_WORKER")
                    .map(|w| w.to_string_lossy().into_owned()),
            ));
            let result = PathBuf::from(env.get("CUNO_TEST_RESULT").unwrap());
            if self.unstartable.iter().any(|u| u == exe) {
                return Err(io::Error::new(io::ErrorKind::NotFound, "not there"));
            }
            if args[0] == "--list" && self.slow_lists.iter().any(|u| u == exe) {
                return Ok(ProcessOutput {
                    code: Some(1),
                    timed_out: true,
                    ..ProcessOutput::default()
                });
            }
            if args[0] == "--list" && self.no_list_file.iter().any(|u| u == exe) {
                return Ok(ProcessOutput {
                    code: Some(0),
                    ..ProcessOutput::default()
                });
            }
            if args[0] == "--list" {
                return match &self.lists[exe] {
                    Ok(records) => {
                        std::fs::write(result, records)?;
                        Ok(ProcessOutput {
                            code: Some(0),
                            ..ProcessOutput::default()
                        })
                    }
                    Err(code) => Ok(ProcessOutput {
                        code: Some(*code),
                        stderr: b"static init failed\n".to_vec(),
                        ..ProcessOutput::default()
                    }),
                };
            }
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(self.hold);
            self.running.fetch_sub(1, Ordering::SeqCst);
            self.results.lock().unwrap().push(result.clone());
            // Several `--exact`: run together, as cuno's runtime does, with
            // each test's records after its `start`. A script that ends
            // early (a skip) leaves the rest unreported, and the process
            // fails when any test did.
            if args.len() > 2 {
                let mut text = String::new();
                let mut code = Some(0);
                for name in args.iter().skip(1).step_by(2) {
                    let name = name.to_str().unwrap();
                    let script = &self.tests[name];
                    text.push_str(&format!("start\t{name}\n"));
                    text.push_str(script.records.unwrap_or(""));
                    if script.code != Some(0) {
                        code = script.code;
                        break;
                    }
                    if script.records.is_some_and(|r| r.starts_with("skip")) {
                        break;
                    }
                }
                std::fs::write(result, text)?;
                return Ok(ProcessOutput {
                    code,
                    stdout: b"together\n".to_vec(),
                    ..ProcessOutput::default()
                });
            }
            let script = self.tests[args[1].to_str().unwrap()].clone();
            if script.cannot_start {
                return Err(io::Error::new(io::ErrorKind::NotFound, "gone"));
            }
            if let Some(records) = script.records {
                std::fs::write(result, records)?;
            }
            Ok(ProcessOutput {
                code: script.code,
                signal: script.signal,
                stdout: script.stdout.as_bytes().to_vec(),
                stderr: script.stderr.as_bytes().to_vec(),
                timed_out: script.timed_out,
            })
        }
    }

    /// What a shell has written.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    const ROOT: &str = "C:/p";

    fn listing(names: &[&str]) -> String {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| format!("test\t{n}\tC:/p/src/a.cpp\t{}\tmodern\t1\n", i + 1))
            .collect()
    }

    fn passing() -> Script {
        Script {
            records: Some("done\n"),
            code: Some(0),
            ..Script::default()
        }
    }

    /// Runs `exes` with `fake` and returns the summary and what was
    /// printed, with the timing replaced by `T`.
    fn run_with(
        fake: &Fake,
        exes: &[TestExecutable],
        jobs: usize,
        nocapture: bool,
        filter: Option<&str>,
    ) -> (Summary, String) {
        let scratch = tempfile::tempdir().unwrap();
        run_in(fake, exes, jobs, nocapture, filter, scratch.path(), None)
    }

    /// [`run_with`] in the scratch directory `scratch`.
    fn run_in(
        fake: &Fake,
        exes: &[TestExecutable],
        jobs: usize,
        nocapture: bool,
        filter: Option<&str>,
        scratch: &Path,
        color: Option<cuno_core::ColorChoice>,
    ) -> (Summary, String) {
        let env = Env::from_pairs([], NameCase::Insensitive);
        let out = Captured::default();
        let mut shell = Shell::new(Box::new(out.clone()), color, &env, false);
        let numbered =
            |worker: usize| vec![("CUNO_WORKER".to_owned(), OsString::from(worker.to_string()))];
        let summary = run(
            &TestRun {
                package: "app",
                executables: exes,
                filter,
                nocapture,
                jobs,
                timeout: fake.timeout.or(Some(Duration::from_secs(60))),
                fail_fast: fake.fail_fast,
                batch: fake.batch,
                root: Path::new(ROOT),
                cwd: Path::new(ROOT),
                env: &env,
                worker_env: fake.workers.then_some(&numbered as WorkerEnv<'_>),
                scratch,
                case: NameCase::Insensitive,
                // Stand-ins: `cuno test` passes the build's own values.
                tests_dir: "tests",
                scratch_command: "test",
                result_file: |index, position| format!("result-{index}-{position}.txt"),
                launcher: fake,
            },
            &mut shell,
        );
        let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        let timed = text
            .lines()
            .map(|line| match line.find("finished in ") {
                Some(at) => format!("{}finished in T", &line[..at]),
                None => line.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        (summary, timed)
    }

    fn exe(path: &str) -> TestExecutable {
        TestExecutable {
            path: PathBuf::from(path),
            tests_file: None,
            framework: Framework::Cuno,
            beside: false,
        }
    }

    /// Under `--fail-fast`, no test starts after one has failed. The rest
    /// are counted as not run, neither passed nor failed, and kept out of
    /// the JUnit report, and the executables after it do not run; the run
    /// ends with a note. A test running beside the failing one still
    /// finishes and is reported (`testing.md`, "Execution").
    ///
    /// Mutations:
    /// - keep starting tests after a failure
    /// - count tests not run as passed
    /// - run the later executables
    /// - leave out the note or the count
    ///
    /// Each makes this test fail.
    #[test]
    fn fail_fast_starts_nothing_after_a_failure() {
        let failing = Script {
            records: Some("fail\tC:/p/src/a.cpp\t3\tno\ndone\n"),
            code: Some(1),
            ..Script::default()
        };
        let mut fake = Fake {
            fail_fast: true,
            ..Fake::default()
        };
        fake.lists.insert(
            PathBuf::from("C:/p/a.exe"),
            Ok(listing(&["one", "two", "three", "four", "five"])),
        );
        fake.lists
            .insert(PathBuf::from("C:/p/b.exe"), Ok(listing(&["later"])));
        for name in ["one", "three", "four", "five", "later"] {
            fake.tests.insert(name.into(), passing());
        }
        fake.tests.insert("two".into(), failing.clone());
        let (summary, out) = run_with(
            &fake,
            &[exe("C:/p/a.exe"), exe("C:/p/b.exe")],
            1,
            false,
            None,
        );
        assert!(
            out.contains("1 passed; 1 failed; 0 skipped; 3 not run; finished in"),
            "{out}"
        );
        assert!(!out.contains("b.exe"), "{out}");
        assert_eq!(
            (
                summary.passed,
                summary.failed,
                summary.not_run,
                summary.stopped,
                summary.left
            ),
            (1, 1, 3, true, true)
        );
        assert!(!summary.succeeded());
        assert_eq!(summary.suites.len(), 1);
        assert_eq!(summary.suites[0].cases.len(), 2);
        // Two at once: the test beside the failing one is reported.
        let mut fake = Fake {
            fail_fast: true,
            hold: Duration::from_millis(50),
            ..Fake::default()
        };
        fake.lists.insert(
            PathBuf::from("C:/p/a.exe"),
            Ok(listing(&["fails", "beside", "after", "last"])),
        );
        fake.tests.insert("fails".into(), failing);
        for name in ["beside", "after", "last"] {
            fake.tests.insert(name.into(), passing());
        }
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 2, false, None);
        assert!(out.contains("test beside ... ok"), "{out}");
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.passed + summary.failed + summary.not_run, 4);
        // The last test of an executable fails: what follows still does not
        // run, and the stop left something unrun.
        let mut fake = Fake {
            fail_fast: true,
            ..Fake::default()
        };
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&["first", "last"])));
        fake.lists
            .insert(PathBuf::from("C:/p/b.exe"), Ok(listing(&["later"])));
        fake.tests.insert("first".into(), passing());
        fake.tests.insert("later".into(), passing());
        fake.tests.insert(
            "last".into(),
            Script {
                records: Some("fail\tC:/p/src/a.cpp\t3\tno\ndone\n"),
                code: Some(1),
                ..Script::default()
            },
        );
        let (summary, out) = run_with(
            &fake,
            &[exe("C:/p/a.exe"), exe("C:/p/b.exe")],
            1,
            false,
            None,
        );
        assert!(!out.contains("b.exe") && !out.contains("not run"), "{out}");
        assert_eq!(
            (summary.stopped, summary.left, summary.not_run),
            (true, true, 0)
        );
        // Nothing after the failure: stopped, with nothing left.
        let (summary, _) = run_with(&fake, &[exe("C:/p/a.exe")], 1, false, None);
        assert_eq!((summary.stopped, summary.left), (true, false));
        // A `tests/` file whose second executable the stop left unrun is
        // not reported as having no test: that executable may hold them.
        let beside = |path: &str| TestExecutable {
            path: PathBuf::from(path),
            tests_file: Some(PathBuf::from("C:/p/tests/x.cpp")),
            framework: Framework::Cuno,
            beside: true,
        };
        let mut fake = Fake {
            fail_fast: true,
            ..Fake::default()
        };
        fake.lists.insert(
            PathBuf::from("C:/p/tests-x.exe"),
            Ok(listing(&["elsewhere"])),
        );
        fake.lists
            .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&["boom"])));
        fake.tests.insert(
            "boom".into(),
            Script {
                records: Some("fail\tC:/p/src/a.cpp\t3\tno\ndone\n"),
                code: Some(1),
                ..Script::default()
            },
        );
        let exes = [
            beside("C:/p/tests-x.exe"),
            exe("C:/p/app.exe"),
            beside("C:/p/tests-x-cuno.exe"),
        ];
        let (summary, out) = run_with(&fake, &exes, 1, false, None);
        assert!(!out.contains("registers no test"), "{out}");
        assert_eq!((summary.unlisted, summary.left), (0, true));
        // Without it, everything runs.
        let mut fake = Fake::default();
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&["a", "b"])));
        fake.tests.insert(
            "a".into(),
            Script {
                records: Some("fail\tC:/p/src/a.cpp\t3\tno\ndone\n"),
                code: Some(1),
                ..Script::default()
            },
        );
        fake.tests.insert("b".into(), passing());
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 1, false, None);
        assert_eq!((summary.passed, summary.failed, summary.not_run), (1, 1, 0));
        assert!(!out.contains("not run") && !out.contains("note:"), "{out}");
    }

    /// Under `batch`, tests run in groups sized by dividing the tests by
    /// the jobs, one process per group, and each test is judged by its part
    /// of the group's file. In a group that fails, every test runs again
    /// alone, so a failure's verdict and output are its own. A test a group
    /// left unreported (after a skip ended the process) runs again alone
    /// (`testing.md`, "Execution model: running tests together").
    ///
    /// Mutations:
    /// - run each test alone
    /// - take a failing group's verdicts
    /// - drop the rerun of an unreported test
    /// - size groups differently
    ///
    /// Each makes this test fail.
    #[test]
    fn batch_runs_tests_together_and_alone_only_when_needed() {
        let launches = |fake: &Fake| fake.results.lock().unwrap().len();
        // Six passing tests, two jobs: two groups of three.
        let mut fake = Fake {
            batch: true,
            ..Fake::default()
        };
        let six = ["a", "b", "c", "d", "e", "f"];
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&six)));
        for name in six {
            fake.tests.insert(name.into(), passing());
        }
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 2, false, None);
        assert_eq!((summary.passed, summary.failed), (6, 0), "{out}");
        assert_eq!(launches(&fake), 2, "{out}");
        // A failure in a group: its tests run again alone, so the failure's
        // output is its own.
        fake.tests.insert(
            "b".into(),
            Script {
                records: Some("fail\tC:/p/src/a.cpp\t3\tno\ndone\n"),
                code: Some(1),
                stdout: "b's own\n",
                ..Script::default()
            },
        );
        fake.results.lock().unwrap().clear();
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 2, false, None);
        assert_eq!((summary.passed, summary.failed), (5, 1), "{out}");
        assert_eq!(launches(&fake), 2 + 3, "{out}");
        assert!(
            out.contains("---- b ----\nsrc/a.cpp:3: no\nb's own\n"),
            "{out}"
        );
        // A skip ends a group's process: those after it run alone.
        fake.tests.insert(
            "b".into(),
            Script {
                records: Some("skip\tlater\n"),
                code: Some(0),
                ..Script::default()
            },
        );
        fake.results.lock().unwrap().clear();
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 2, false, None);
        assert_eq!((summary.passed, summary.skipped), (5, 1), "{out}");
        // The group of a, b, c, then c alone; the group of d, e, f.
        assert_eq!(launches(&fake), 3, "{out}");
    }

    /// Groups: at least as many as the jobs (as many as the tests, when
    /// fewer), shared out evenly, with at most 64 tests and 8,000
    /// characters of names to a group. A name the framework cannot list
    /// with others runs alone, and without `batch` each test runs alone.
    ///
    /// Mutations:
    /// - size groups by the tests divided by the jobs, rounded up
    /// - change the cap
    /// - drop the length cap
    /// - put a GoogleTest name with `:` in a group
    ///
    /// Each makes this test fail.
    #[test]
    fn groups_share_tests_out_over_the_jobs() {
        let tests = |names: Vec<String>| -> Vec<ToRun> {
            names.into_iter().map(|name| ToRun { name }).collect()
        };
        let numbered = |n: usize| tests((0..n).map(|i| format!("t{i}")).collect());
        let sizes = |names: &[ToRun], jobs: usize, framework: Framework| -> Vec<usize> {
            groups(names, jobs, true, framework)
                .iter()
                .map(Vec::len)
                .collect()
        };
        assert_eq!(
            sizes(&numbered(10), 8, Framework::Cuno),
            [2, 2, 1, 1, 1, 1, 1, 1]
        );
        assert_eq!(sizes(&numbered(3), 8, Framework::Cuno), [1, 1, 1]);
        assert_eq!(sizes(&numbered(64), 1, Framework::Cuno), [64]);
        assert_eq!(sizes(&numbered(65), 1, Framework::Cuno), [33, 32]);
        let long = tests((0..3).map(|i| format!("{i}{}", "x".repeat(5000))).collect());
        assert_eq!(sizes(&long, 1, Framework::Cuno), [1, 1, 1]);
        let gtest = tests(vec!["S.a".into(), "S.b:c".into(), "S.d".into()]);
        let made = groups(&gtest, 1, true, Framework::GoogleTest);
        let names: Vec<Vec<&str>> = (made.iter())
            .map(|g| g.iter().map(|(_, t)| t.name.as_str()).collect())
            .collect();
        assert_eq!(names, [vec!["S.a", "S.d"], vec!["S.b:c"]]);
        assert_eq!(groups(&numbered(4), 1, false, Framework::Cuno).len(), 4);
    }

    /// Under `batch`: the group's limit is the per-test limit times its
    /// size; a passing group's output is shown once, under `--nocapture`;
    /// each test's time is its share of the group's; the group's results go
    /// to its first test's file, which is removed before that test runs
    /// again alone, so a test that then writes nothing counts as not
    /// finished; and `--fail-fast` also stops the runs of tests alone.
    ///
    /// Mutations:
    /// - give a group the per-test limit
    /// - show its output with every test
    /// - give each test the group's whole time
    /// - leave the group's file in place
    /// - keep running a failed group's tests alone after a failure under
    ///   `--fail-fast`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_group_s_limit_output_time_and_file() {
        let mut fake = Fake {
            batch: true,
            hold: Duration::from_millis(90),
            ..Fake::default()
        };
        let six = ["a", "b", "c", "d", "e", "f"];
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&six)));
        for name in six {
            fake.tests.insert(name.into(), passing());
        }
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 2, true, None);
        assert_eq!(out.matches("together\n").count(), 2, "{out}");
        assert!(
            (fake.limits.lock().unwrap().iter()).any(|l| *l == Some(Duration::from_secs(180))),
            "{:?}",
            fake.limits.lock().unwrap()
        );
        assert_eq!(summary.passed, 6);
        // Each test of a group gets the group's time divided by its size:
        // one group of six that sleeps 0.3 s gives each about 0.05 s plus a
        // sixth of what the runner adds, and the group's whole time would
        // give at least 0.3 s. The threshold holds while a runner adds less
        // than 0.6 s to the group.
        let mut fake = Fake {
            batch: true,
            hold: Duration::from_millis(300),
            ..Fake::default()
        };
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&six)));
        for name in six {
            fake.tests.insert(name.into(), passing());
        }
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 1, true, None);
        assert_eq!(out.matches("together\n").count(), 1, "{out}");
        let case = &summary.suites[0].cases[0];
        assert!(case.seconds < 0.15, "{}", case.seconds);
        // The group's file belongs to its first test; when that test
        // crashes alone, it reads as one that did not finish, not as the
        // group's records.
        let mut fake = Fake {
            batch: true,
            ..Fake::default()
        };
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&["a", "b"])));
        fake.tests.insert(
            "a".into(),
            Script {
                code: Some(3),
                ..Script::default()
            },
        );
        fake.tests.insert("b".into(), passing());
        let (_, out) = run_with(&fake, &[exe("C:/p/a.exe")], 1, false, None);
        assert!(
            out.contains("---- a ----\nthe test ended without reporting a result (exit code 3)"),
            "{out}"
        );
        let files = fake.results.lock().unwrap().clone();
        assert_eq!(files[0], files[1], "{files:?}");
        // `--fail-fast`: the failing group's tests run alone until one fails.
        let mut fake = Fake {
            batch: true,
            fail_fast: true,
            ..Fake::default()
        };
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&six)));
        for name in six {
            fake.tests.insert(name.into(), passing());
        }
        fake.tests.insert(
            "a".into(),
            Script {
                records: Some("fail\tC:/p/src/a.cpp\t3\tno\ndone\n"),
                code: Some(1),
                ..Script::default()
            },
        );
        let (summary, _) = run_with(&fake, &[exe("C:/p/a.exe")], 1, false, None);
        assert_eq!((summary.failed, summary.not_run), (1, 5));
        assert_eq!(fake.results.lock().unwrap().len(), 2);
    }

    /// A listing that runs past the limit is refused with the limit and how
    /// to raise it, and its executable's tests do not run.
    ///
    /// Mutation: ignore `timed_out` when listing; this test fails.
    #[test]
    fn a_listing_past_its_limit_is_refused() {
        let fake = Fake {
            slow_lists: vec![PathBuf::from("C:/p/a.exe")],
            ..Fake::default()
        };
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 1, false, None);
        assert!(
            out.contains("did not list its tests within 60 seconds and was stopped"),
            "{out}"
        );
        assert!(
            out.contains(
                "help: raise `timeout` in [test] of Cuno.toml, or pass --timeout <seconds>"
            ),
            "{out}"
        );
        assert_eq!(summary.unlisted, 1);
    }

    /// A test stopped by its time limit fails with the limit and how to
    /// raise it, as an `error` in JUnit, even when it had declared a crash.
    /// The next test still runs. Every launch, listing included, is given
    /// the run's limit (`testing.md`, "Execution").
    ///
    /// Mutation: ignore `timed_out`; judge a declared crash before it; give
    /// a launch no limit; this test fails.
    #[test]
    fn a_test_past_its_limit_fails_and_says_so() {
        // A limit of one second is written in the singular.
        let mut fake = Fake {
            timeout: Some(Duration::from_secs(1)),
            ..Fake::default()
        };
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&["slow"])));
        fake.tests.insert(
            "slow".into(),
            Script {
                timed_out: true,
                ..Script::default()
            },
        );
        let (_, out) = run_with(&fake, &[exe("C:/p/a.exe")], 1, false, None);
        assert!(
            out.contains("the test did not finish within 1 second and was stopped\n"),
            "{out}"
        );
        let mut fake = Fake::default();
        fake.lists
            .insert(PathBuf::from("C:/p/a.exe"), Ok(listing(&["slow", "fast"])));
        fake.tests.insert(
            "slow".into(),
            Script {
                records: Some("crash\tx\n"),
                code: Some(1),
                timed_out: true,
                ..Script::default()
            },
        );
        fake.tests.insert("fast".into(), passing());
        let (summary, out) = run_with(&fake, &[exe("C:/p/a.exe")], 1, false, None);
        assert!(out.contains("test slow ... FAILED\n"), "{out}");
        assert!(out.contains("test fast ... ok\n"), "{out}");
        assert!(
            out.contains(
                "---- slow ----\nthe test did not finish within 60 seconds and was stopped\n\
                 help: raise `timeout` in [test] of Cuno.toml, or pass --timeout <seconds>\n"
            ),
            "{out}"
        );
        assert_eq!((summary.passed, summary.failed), (1, 1));
        let slow = summary.suites[0]
            .cases
            .iter()
            .find(|c| c.name == "slow")
            .unwrap();
        assert_eq!(
            slow.result,
            junit::CaseResult::Errored {
                kind: "timed out after 60s".into(),
                message: "the test did not finish within 60 seconds and was stopped".into(),
            }
        );
        assert!((fake.limits.lock().unwrap().iter()).all(|l| *l == Some(Duration::from_secs(60))));
        assert_eq!(fake.limits.lock().unwrap().len(), 3);
    }

    /// A test that declared a crash (`crash` record) passes on an abnormal
    /// end with its text in standard error, with CRLF there read as LF, and
    /// the report shows how it ended. A test that stopped before declaring
    /// is an ordinary test that crashed, and fails; so does one that never
    /// started (no result file), however it ended.
    ///
    /// Mutation: search standard error as written, take a stop with no
    /// declaration for the expected one, or report the crash it expected as
    /// anything but a pass in the JUnit report; this test fails.
    #[test]
    fn a_crash_test_needs_its_declaration_and_text() {
        let mut fake = Fake::default();
        fake.lists.insert(
            PathBuf::from("C:/p/app.exe"),
            Ok(listing(&["two lines", "too early", "never ran"])),
        );
        fake.tests.insert(
            "two lines".into(),
            Script {
                records: Some("crash\tone\\ntwo\n"),
                code: Some(3),
                stderr: "one\r\ntwo\r\n",
                ..Script::default()
            },
        );
        fake.tests.insert(
            "too early".into(),
            Script {
                records: Some(""),
                code: Some(3),
                stderr: "anything\n",
                ..Script::default()
            },
        );
        fake.tests.insert(
            "never ran".into(),
            Script {
                records: None,
                code: Some(2),
                ..Script::default()
            },
        );
        let (summary, text) = run_with(&fake, &[exe("C:/p/app.exe")], 1, false, None);
        assert!(
            text.contains("test two lines ... ok (exit code 3)\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "---- too early ----\nthe test ended without reporting a result (exit code 3)\n"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "---- never ran ----\nthe test ended without reporting a result (exit code 2)\n"
            ),
            "{text}"
        );
        assert_eq!((summary.passed, summary.failed), (1, 2), "{text}");
        // In the JUnit report, the crash it expected is a pass.
        let cases = &summary.suites[0].cases;
        let two = cases.iter().find(|c| c.name == "two lines").unwrap();
        assert_eq!(two.result, junit::CaseResult::Passed);
    }

    /// With color, each verdict word gets its color, in the test lines and
    /// the result line, and nothing else is colored: not a test's name, not
    /// a skip's reason. Without color, no escape sequence is written at
    /// all.
    ///
    /// Mutations:
    /// - color a name, a reason or the `failures:` header
    /// - drop the color from `FAILED`, or from either result line
    /// - give a skip with no reason another color
    /// - write color when color is off
    ///
    /// Each makes this test fail.
    #[test]
    fn only_the_verdicts_are_colored() {
        let mut fake = Fake::default();
        fake.lists.insert(
            PathBuf::from("C:/p/target/app.exe"),
            Ok(listing(&["adds", "fails", "skips", "skips bare"])),
        );
        fake.tests.insert("adds".into(), passing());
        fake.tests.insert(
            "skips bare".into(),
            Script {
                records: Some("skip\t\n"),
                code: Some(0),
                ..Script::default()
            },
        );
        fake.tests.insert(
            "fails".into(),
            Script {
                records: Some("done\n"),
                code: Some(1),
                ..Script::default()
            },
        );
        fake.tests.insert(
            "skips".into(),
            Script {
                records: Some("skip\tslow\n"),
                code: Some(0),
                ..Script::default()
            },
        );
        let exes = [exe("C:/p/target/app.exe")];
        let scratch = tempfile::tempdir().unwrap();
        let (_, colored) = run_in(
            &fake,
            &exes,
            1,
            false,
            None,
            scratch.path(),
            Some(cuno_core::ColorChoice::Always),
        );
        for line in [
            "test adds ... \x1b[1;32mok\x1b[0m",
            "test fails ... \x1b[1;31mFAILED\x1b[0m",
            "test skips ... \x1b[1;33mskipped\x1b[0m (slow)",
            "test skips bare ... \x1b[1;33mskipped\x1b[0m",
            "test result: \x1b[1;31mFAILED\x1b[0m. 1 passed; 1 failed; 2 skipped; finished in T",
        ] {
            assert!(
                colored.lines().any(|l| l == line),
                "{line:?} in {colored:?}"
            );
        }
        // Nothing else is colored except the `Running` status: six words,
        // each opened and reset.
        assert_eq!(colored.matches('\x1b').count(), 12, "{colored:?}");
        let (_, plain) = run_with(&fake, &exes, 1, false, None);
        assert!(!plain.contains('\x1b'), "{plain:?}");
        // A run where all tests passed: its result line is green.
        let mut passed = Fake::default();
        passed
            .lists
            .insert(PathBuf::from("C:/p/target/app.exe"), Ok(listing(&["adds"])));
        passed.tests.insert("adds".into(), passing());
        let scratch = tempfile::tempdir().unwrap();
        let (_, green) = run_in(
            &passed,
            &exes,
            1,
            false,
            None,
            scratch.path(),
            Some(cuno_core::ColorChoice::Always),
        );
        let line = "test result: \x1b[1;32mok\x1b[0m. 1 passed; 0 failed; 0 skipped; finished in T";
        assert!(green.lines().any(|l| l == line), "{green:?}");
    }

    /// The report matches what `testing.md`, "Output", shows: the `Running`
    /// line, the count, a line per test, the failures with their places
    /// relative to the root, their `info` and output, and the result line.
    /// A passing test's output is not shown.
    ///
    /// Mutations:
    /// - change any line's wording
    /// - show a passing test's output
    /// - leave a failure's output out
    /// - show places as spelled
    ///
    /// Each makes this test fail.
    #[test]
    fn the_report_reads_as_the_spec_shows() {
        let mut fake = Fake::default();
        fake.lists.insert(
            PathBuf::from("C:/p/target/app.exe"),
            Ok(listing(&["add works", "parse rejects empty", "slow path"])),
        );
        fake.tests.insert(
            "add works".into(),
            Script {
                stdout: "quiet\n",
                ..passing()
            },
        );
        fake.tests.insert(
            "parse rejects empty".into(),
            Script {
                records: Some(
                    "info\tinput = \"\"\nfail\tC:/p/src/parser.cpp\t42\teq(result, 0) failed\\n  left:  -1\\n  right: 0\ndone\n",
                ),
                code: Some(1),
                signal: None,
                stdout: "parsing\n",
                stderr: "",
                cannot_start: false,
                timed_out: false,
            },
        );
        fake.tests.insert(
            "slow path".into(),
            Script {
                records: Some("skip\ttoo slow\n"),
                code: Some(0),
                ..Script::default()
            },
        );
        let (summary, text) = run_with(&fake, &[exe("C:/p/target/app.exe")], 1, false, None);
        assert_eq!(
            text,
            "     Running `target/app.exe`\n\
             \n\
             running 3 tests\n\
             test add works ... ok\n\
             test parse rejects empty ... FAILED\n\
             test slow path ... skipped (too slow)\n\
             \n\
             failures:\n\
             ---- parse rejects empty ----\n\
             src/parser.cpp:42: eq(result, 0) failed\n  left:  -1\n  right: 0\n\
             info: input = \"\"\n\
             parsing\n\
             \n\
             test result: FAILED. 1 passed; 1 failed; 1 skipped; finished in T"
                .replace(
                    "target/app.exe",
                    &Path::new("target/app.exe").display().to_string()
                )
        );
        assert_eq!(
            (
                summary.passed,
                summary.failed,
                summary.skipped,
                summary.unlisted
            ),
            (1, 1, 1, 0)
        );
        assert!(!summary.succeeded());
    }

    /// A test that ends without a result (a crash) fails on its own, with
    /// its exit code shown. A test that reports no failure but whose
    /// process then fails also fails, and so does one that skips after a
    /// failure.
    ///
    /// Mutation: trust the exit code over a missing result, a passing
    /// result over a failing exit code, or a skip over a failure; this test
    /// fails.
    #[test]
    fn a_test_that_did_not_finish_fails_alone() {
        let mut fake = Fake::default();
        fake.lists.insert(
            PathBuf::from("C:/p/app.exe"),
            Ok(listing(&["crash", "after", "skip after", "fine"])),
        );
        fake.tests.insert(
            "crash".into(),
            Script {
                records: None,
                code: Some(0),
                stderr: "boom\n",
                ..Script::default()
            },
        );
        fake.tests.insert(
            "after".into(),
            Script {
                records: Some("done\n"),
                code: Some(3),
                ..Script::default()
            },
        );
        fake.tests.insert(
            "skip after".into(),
            Script {
                records: Some("fail\ta.c\t1\tx failed\nskip\tlater\n"),
                code: Some(1),
                ..Script::default()
            },
        );
        fake.tests.insert("fine".into(), passing());
        let (summary, text) = run_with(&fake, &[exe("C:/p/app.exe")], 1, false, None);
        assert_eq!((summary.passed, summary.failed), (1, 3), "{text}");
        assert!(
            text.contains(
                "---- crash ----\nthe test ended without reporting a result (exit code 0)\nboom\n"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "---- after ----\nthe test reported no failure, yet ended with exit code 3\n"
            ),
            "{text}"
        );
        assert!(text.contains("test skip after ... FAILED\n"), "{text}");
    }

    /// What a worker adds reaches every test it runs, each worker with its
    /// own number, and the listing gets worker 0's, as it runs before any
    /// worker starts (`testing.md`, "Coverage").
    ///
    /// Mutations:
    /// - give every worker the number 0;
    /// - leave the workers' variables out of the tests' environment;
    /// - list without worker 0's variables.
    ///
    /// Each makes this test fail.
    #[test]
    fn each_worker_s_variables_reach_its_tests_and_the_listing() {
        let mut fake = Fake {
            workers: true,
            hold: Duration::from_millis(60),
            ..Fake::default()
        };
        let names = ["a", "b", "c", "d"];
        fake.lists
            .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&names)));
        for name in names {
            fake.tests.insert(name.into(), passing());
        }
        let (summary, _) = run_with(&fake, &[exe("C:/p/app.exe")], 2, false, None);
        assert_eq!(summary.passed, 4);
        let seen = fake.seen.lock().unwrap().clone();
        assert!(
            seen.iter()
                .filter(|(listed, _)| *listed)
                .all(|(_, w)| w.as_deref() == Some("0")),
            "{seen:?}"
        );
        let ran: std::collections::BTreeSet<_> = seen
            .iter()
            .filter(|(listed, _)| !listed)
            .map(|(_, w)| w.clone())
            .collect();
        assert_eq!(
            ran,
            [Some("0".to_owned()), Some("1".to_owned())].into(),
            "{seen:?}"
        );
    }

    /// Tests run up to `jobs` at once, never more, and with one job one at
    /// a time.
    ///
    /// Mutation: ignore `jobs`, or start a worker per test; this test
    /// fails.
    #[test]
    fn as_many_tests_run_at_once_as_jobs_says() {
        for (jobs, most) in [(3, 3), (1, 1)] {
            let mut fake = Fake {
                hold: Duration::from_millis(60),
                ..Fake::default()
            };
            let names = ["a", "b", "c", "d", "e", "f"];
            fake.lists
                .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&names)));
            for name in names {
                fake.tests.insert(name.into(), passing());
            }
            let (summary, _) = run_with(&fake, &[exe("C:/p/app.exe")], jobs, false, None);
            assert_eq!(summary.passed, 6);
            assert_eq!(fake.most.load(Ordering::SeqCst), most, "jobs {jobs}");
        }
    }

    /// Each test writes its result to the file the run names for its
    /// executable and its place, in a directory named after the run's
    /// command. Both names are used as given, since the build measured
    /// them.
    ///
    /// Mutation: name the file or the directory otherwise, or swap the
    /// executable and the place; this test fails.
    #[test]
    fn results_are_written_where_the_run_names_them() {
        let mut fake = Fake::default();
        for app in ["C:/p/a.exe", "C:/p/b.exe"] {
            fake.lists
                .insert(PathBuf::from(app), Ok(listing(&["x", "y"])));
        }
        fake.tests.insert("x".into(), passing());
        fake.tests.insert("y".into(), passing());
        let scratch = tempfile::tempdir().unwrap();
        let env = Env::from_pairs([], NameCase::Insensitive);
        let mut shell = Shell::new(Box::new(Captured::default()), None, &env, false);
        run(
            &TestRun {
                package: "app",
                executables: &[exe("C:/p/a.exe"), exe("C:/p/b.exe")],
                filter: None,
                nocapture: false,
                jobs: 1,
                timeout: None,
                fail_fast: false,
                batch: false,
                root: Path::new(ROOT),
                cwd: Path::new(ROOT),
                env: &env,
                worker_env: None,
                scratch: scratch.path(),
                case: NameCase::Insensitive,
                tests_dir: "tests",
                scratch_command: "probe",
                result_file: |index, position| format!("r{index}p{position}"),
                launcher: &fake,
            },
            &mut shell,
        );
        let results = fake.results.lock().unwrap();
        let mut names: Vec<String> = results
            .iter()
            .map(|r| r.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["r0p0", "r0p1", "r1p0", "r1p1"]);
        for result in results.iter() {
            let dir = result
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy();
            assert!(dir.starts_with("cuno-probe-"), "{}", result.display());
        }
    }

    /// With `--nocapture`, every test's output follows its own line, in
    /// full, even when tests run in parallel.
    ///
    /// Mutation: print output as it arrives, show only failures' under
    /// `--nocapture`, or show it again under the failures; this test
    /// fails.
    #[test]
    fn nocapture_shows_each_tests_output_after_its_line() {
        let mut fake = Fake {
            hold: Duration::from_millis(20),
            ..Fake::default()
        };
        let names = ["a", "b", "c", "d"];
        fake.lists
            .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&names)));
        for name in names {
            let stdout: &'static str = Box::leak(format!("out of {name}\n").into_boxed_str());
            fake.tests.insert(
                name.into(),
                Script {
                    stdout,
                    ..passing()
                },
            );
        }
        let (_, text) = run_with(&fake, &[exe("C:/p/app.exe")], 4, true, None);
        for name in names {
            assert!(
                text.contains(&format!("test {name} ... ok\nout of {name}\n")),
                "{text}"
            );
            assert_eq!(text.matches(&format!("out of {name}")).count(), 1, "{text}");
        }
    }

    /// An executable whose test list cannot be read is an error with its
    /// output, and is counted, and the next executable still runs. One
    /// built from `tests/` runs only the tests placed there. The filter
    /// applies.
    ///
    /// Mutations:
    /// - stop at the first unlisted executable
    /// - drop its output
    /// - skip the selection
    /// - ignore the filter
    ///
    /// Each makes this test fail.
    #[test]
    fn listing_selects_what_runs() {
        let mut fake = Fake::default();
        fake.lists.insert(PathBuf::from("C:/p/broken.exe"), Err(3));
        fake.lists.insert(
            PathBuf::from("C:/p/tests-a.exe"),
            Ok("test\tin source\tC:/p/src/a.cpp\t1\tmodern\t1\n\
                test\tadds one\tC:/p/tests/a.cpp\t2\tmodern\t1\n\
                test\tadds two\tC:/p/tests/a.cpp\t3\tmodern\t1\n"
                .into()),
        );
        fake.tests.insert("adds one".into(), passing());
        fake.tests.insert("adds two".into(), passing());
        let exes = [
            exe("C:/p/broken.exe"),
            TestExecutable {
                path: PathBuf::from("C:/p/tests-a.exe"),
                tests_file: Some(PathBuf::from("C:/p/tests/a.cpp")),
                framework: Framework::Cuno,
                beside: false,
            },
        ];
        let (summary, text) = run_with(&fake, &exes, 1, false, Some("one"));
        assert_eq!(
            (
                summary.passed,
                summary.failed,
                summary.skipped,
                summary.unlisted
            ),
            (1, 0, 0, 1)
        );
        assert!(
            text.contains(
                "static init failed\nerror: broken.exe ended with exit code 3 listing its tests\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("running 1 test\ntest adds one ... ok\n"),
            "{text}"
        );
        assert!(!summary.succeeded());
    }

    /// A file under `tests/` that registers no test itself is an error with
    /// its help line, counted as unlisted, filter or not, so the run does
    /// not succeed; the next executable still runs (`testing.md`, "Output").
    ///
    /// Mutation: skip the check when a filter is given, or drop it; this
    /// test fails.
    #[test]
    fn a_tests_file_with_no_test_is_counted() {
        let mut fake = Fake::default();
        fake.lists.insert(
            PathBuf::from("C:/p/tests-empty.exe"),
            Ok("test\tin source\tC:/p/src/a.cpp\t1\tmodern\t1\n".into()),
        );
        fake.lists
            .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&["in source"])));
        fake.tests.insert("in source".into(), passing());
        let exes = [
            TestExecutable {
                path: PathBuf::from("C:/p/tests-empty.exe"),
                tests_file: Some(PathBuf::from("C:/p/tests/empty.cpp")),
                framework: Framework::Cuno,
                beside: false,
            },
            exe("C:/p/app.exe"),
        ];
        for filter in [None, Some("source")] {
            let (summary, text) = run_with(&fake, &exes, 1, false, filter);
            assert_eq!(
                (summary.unlisted, summary.passed),
                (1, 1),
                "{filter:?}: {text}"
            );
            assert!(
                text.contains(
                    "error: `tests/empty.cpp` registers no test with cuno\n\
                     help: write its tests with cuno/test.h, or set [test] framework to the one they are written with\n"
                ),
                "{filter:?}: {text}"
            );
            assert!(!summary.succeeded());
        }
    }

    /// A `tests/` file's two executables under another framework: the file
    /// is refused only when neither lists a test of it. An executable that
    /// cannot be listed is that file's only error, with no second error for
    /// having no test listed (`testing.md`, "Requirements for B").
    ///
    /// Mutations:
    /// - refuse a file one of whose executables has its tests
    /// - accept a file neither executable has tests for
    /// - add the no-test error after a listing that failed
    /// - leave that error out of the JUnit report
    ///
    /// Each makes this test fail.
    #[test]
    fn a_tests_file_of_two_executables_is_refused_only_when_both_are_empty() {
        let pair = |name: &str| {
            [
                TestExecutable {
                    path: PathBuf::from(format!("C:/p/tests-{name}.exe")),
                    tests_file: Some(PathBuf::from(format!("C:/p/tests/{name}.cpp"))),
                    framework: Framework::Cuno,
                    beside: true,
                },
                TestExecutable {
                    path: PathBuf::from(format!("C:/p/tests-{name}-cuno.exe")),
                    tests_file: Some(PathBuf::from(format!("C:/p/tests/{name}.cpp"))),
                    framework: Framework::Cuno,
                    beside: true,
                },
            ]
        };
        let mut fake = Fake::default();
        // `half`: its tests are only in the second executable.
        fake.lists
            .insert(PathBuf::from("C:/p/tests-half.exe"), Ok(String::new()));
        fake.lists.insert(
            PathBuf::from("C:/p/tests-half-cuno.exe"),
            Ok("test\tok\tC:/p/tests/half.cpp\t1\tmacro\t0\n".into()),
        );
        fake.tests.insert("ok".into(), passing());
        // `none`: neither has a test of it.
        fake.lists
            .insert(PathBuf::from("C:/p/tests-none.exe"), Ok(String::new()));
        fake.lists
            .insert(PathBuf::from("C:/p/tests-none-cuno.exe"), Ok(String::new()));
        // `broken`: the first cannot be listed.
        fake.lists
            .insert(PathBuf::from("C:/p/tests-broken.exe"), Err(7));
        fake.lists.insert(
            PathBuf::from("C:/p/tests-broken-cuno.exe"),
            Ok(String::new()),
        );
        let exes: Vec<TestExecutable> = ["half", "none", "broken"]
            .iter()
            .flat_map(|n| pair(n))
            .collect();
        let (summary, text) = run_with(&fake, &exes, 1, false, None);
        assert!(
            !text.contains("`tests/half.cpp` registers no test"),
            "{text}"
        );
        assert!(
            text.contains("`tests/none.cpp` registers no test"),
            "{text}"
        );
        assert!(
            !text.contains("`tests/broken.cpp` registers no test"),
            "{text}"
        );
        assert_eq!((summary.passed, summary.unlisted), (1, 2), "{text}");
        // The JUnit report also records this, rather than a suite that ran
        // nothing.
        let none = summary
            .suites
            .iter()
            .find(|s| s.name == "tests-none")
            .unwrap();
        assert!(
            (none.error.as_deref())
                .is_some_and(|e| e.contains("`tests/none.cpp` registers no test")),
            "{:?}",
            summary.suites
        );
    }

    /// Under `--nocapture` a failed test's output follows its line and is
    /// not shown a second time among the failures.
    ///
    /// Mutation: show the captured output among the failures under
    /// `--nocapture` too; this test fails.
    #[test]
    fn nocapture_shows_a_failures_output_once() {
        let mut fake = Fake::default();
        fake.lists
            .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&["bad"])));
        fake.tests.insert(
            "bad".into(),
            Script {
                records: Some("fail\ta.c\t1\tx failed\ndone\n"),
                code: Some(1),
                signal: None,
                stdout: "said once\n",
                stderr: "",
                cannot_start: false,
                timed_out: false,
            },
        );
        let (_, text) = run_with(&fake, &[exe("C:/p/app.exe")], 1, true, None);
        assert!(text.contains("test bad ... FAILED\nsaid once\n"), "{text}");
        assert_eq!(text.matches("said once").count(), 1, "{text}");
    }

    /// A result file cuno cannot read fails the test, with a message saying
    /// so, rather than passing it.
    ///
    /// Mutation: pass a test whose file cannot be read; this test fails.
    #[test]
    fn an_unreadable_result_fails_the_test() {
        let mut fake = Fake::default();
        fake.lists
            .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&["odd"])));
        fake.tests.insert(
            "odd".into(),
            Script {
                records: Some("pass\n"),
                code: Some(0),
                ..Script::default()
            },
        );
        let (summary, text) = run_with(&fake, &[exe("C:/p/app.exe")], 1, false, None);
        assert_eq!(summary.failed, 1, "{text}");
        assert!(
            text.contains("---- odd ----\na result record cuno cannot read: `pass`\n"),
            "{text}"
        );
    }

    /// An executable that lists with no file, or cannot be started, is an
    /// error naming it as the report shows it, and is counted. The help of
    /// a list cuno refuses is printed. The totals add up across every
    /// executable, and a run where every test passes ends with `ok`.
    ///
    /// Mutations:
    /// - treat a missing list as an empty one (zero tests, success)
    /// - drop the help
    /// - assign a count rather than add to it
    /// - print `FAILED` for a passing run
    /// - leave an unlisted executable out of the JUnit report
    ///
    /// Each makes this test fail.
    #[test]
    fn every_executable_counts() {
        let mut fake = Fake::default();
        for (exe, names) in [("C:/p/one.exe", ["a", "b"]), ("C:/p/two.exe", ["c", "d"])] {
            fake.lists.insert(PathBuf::from(exe), Ok(listing(&names)));
            for name in names {
                fake.tests.insert(name.into(), passing());
            }
        }
        fake.no_list_file.push(PathBuf::from("C:/p/silent.exe"));
        fake.unstartable.push(PathBuf::from("C:/p/gone.exe"));
        fake.lists.insert(
            PathBuf::from("C:/p/clash.exe"),
            Ok(
                "test\tx\tC:/p/src/a.cpp\t1\tmodern\t1\ntest\tx\tC:/p/src/b.cpp\t2\tmodern\t1\n"
                    .into(),
            ),
        );
        let exes = [
            exe("C:/p/one.exe"),
            exe("C:/p/silent.exe"),
            exe("C:/p/gone.exe"),
            exe("C:/p/clash.exe"),
            exe("C:/p/two.exe"),
        ];
        let (summary, text) = run_with(&fake, &exes, 2, false, None);
        assert_eq!(
            (
                summary.passed,
                summary.failed,
                summary.skipped,
                summary.unlisted
            ),
            (4, 0, 0, 3),
            "{text}"
        );
        // Each is a suite with an error in the JUnit report.
        let errors = summary.suites.iter().filter(|s| s.error.is_some()).count();
        assert_eq!(errors, 3, "{:?}", summary.suites);
        assert!(
            text.contains("error: silent.exe wrote no list of its tests that cuno can read: "),
            "{text}"
        );
        assert!(
            text.contains("error: cannot run gone.exe: not there\n"),
            "{text}"
        );
        assert!(
            text.contains("error: two tests are named `x`: src/a.cpp:1 and src/b.cpp:2\nhelp: give one of them another name\n"),
            "{text}"
        );
        assert_eq!(
            text.matches("\ntest result: ok. 2 passed; 0 failed; 0 skipped; finished in T")
                .count(),
            2,
            "{text}"
        );
    }

    /// Results go in the run's own directory, removed after the run. A run
    /// in a scratch directory another run used never reads that run's
    /// results, so a test that reports nothing fails rather than passing on
    /// a result left behind.
    ///
    /// Mutation: write results straight into the scratch directory, or
    /// leave the run's directory behind; this test fails.
    #[test]
    fn a_run_reads_only_its_own_results() {
        let scratch = tempfile::tempdir().unwrap();
        let mut fake = Fake::default();
        fake.lists
            .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&["t"])));
        fake.tests.insert("t".into(), passing());
        let (first, _) = run_in(
            &fake,
            &[exe("C:/p/app.exe")],
            1,
            false,
            None,
            scratch.path(),
            None,
        );
        assert_eq!(first.passed, 1);
        // Results left where a shared scratch directory would hold them.
        std::fs::write(scratch.path().join("result-0-0.txt"), "done\n").unwrap();
        fake.tests.insert(
            "t".into(),
            Script {
                records: None,
                code: Some(0),
                ..Script::default()
            },
        );
        let (second, text) = run_in(
            &fake,
            &[exe("C:/p/app.exe")],
            1,
            false,
            None,
            scratch.path(),
            None,
        );
        assert_eq!(second.failed, 1, "{text}");
        let left: Vec<_> = std::fs::read_dir(scratch.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from("result-0-0.txt")]);
    }

    /// A test killed by a signal before it reported fails, with the signal
    /// and, on Linux, its name. One killed after reporting success fails
    /// too. An executable killed while listing is named with the signal
    /// (`testing.md`, "Output").
    ///
    /// Mutation: count a test with no exit code as passed, drop the signal
    /// from the note, or write "ended with" for it; this test fails.
    #[test]
    fn a_test_killed_by_a_signal_fails_naming_it() {
        // Named on Linux and macOS, each by its own numbers.
        let abort = if cfg!(any(target_os = "linux", target_os = "macos")) {
            "killed by signal 6, SIGABRT"
        } else {
            "killed by signal 6"
        };
        let mut fake = Fake::default();
        fake.lists.insert(
            PathBuf::from("C:/p/app.exe"),
            Ok(listing(&["early", "late"])),
        );
        fake.tests.insert(
            "early".into(),
            Script {
                signal: Some(6),
                ..Script::default()
            },
        );
        fake.tests.insert(
            "late".into(),
            Script {
                records: Some("done\n"),
                signal: Some(34),
                ..Script::default()
            },
        );
        let (summary, text) = run_with(&fake, &[exe("C:/p/app.exe")], 0, false, None);
        assert_eq!(summary.failed, 2, "{text}");
        assert!(
            text.contains(&format!(
                "the test ended without reporting a result ({abort})"
            )),
            "{text}"
        );
        assert!(
            text.contains("the test reported no failure, yet was killed by signal 34\n"),
            "{text}"
        );
        let out = ProcessOutput {
            signal: Some(11),
            ..ProcessOutput::default()
        };
        assert_eq!(
            format!("app {} listing its tests", ended_with(&out)),
            if cfg!(any(target_os = "linux", target_os = "macos")) {
                "app was killed by signal 11, SIGSEGV listing its tests"
            } else {
                "app was killed by signal 11 listing its tests"
            }
        );
    }

    /// Output that does not end with a line break gets one, so the report's
    /// next line starts on its own line. A Windows crash code is shown in
    /// hexadecimal, with its name when cuno knows it. A test that cannot be
    /// started fails with a message saying so. A skip with no reason reads
    /// `skipped`. Zero jobs runs one test at a time.
    ///
    /// Mutations:
    /// - print output as it came
    /// - show a crash code in decimal
    /// - drop a crash code's name, or name one cuno does not know
    /// - drop the note of a test that cannot start, or write its path raw
    /// - print `skipped ()`
    /// - start no worker for zero jobs
    ///
    /// Each makes this test fail.
    #[test]
    fn the_report_stays_readable() {
        let mut fake = Fake::default();
        fake.lists.insert(
            PathBuf::from("C:/p/app.exe"),
            Ok(listing(&["mid line", "crash", "quiet skip"])),
        );
        fake.tests.insert(
            "mid line".into(),
            Script {
                records: Some("fail\ta.c\t1\tx failed\ndone\n"),
                code: Some(1),
                signal: None,
                stdout: "no newline",
                stderr: "",
                cannot_start: false,
                timed_out: false,
            },
        );
        fake.tests.insert(
            "crash".into(),
            Script {
                records: None,
                code: Some(-1_073_741_819),
                ..Script::default()
            },
        );
        fake.tests.insert(
            "quiet skip".into(),
            Script {
                records: Some("skip\t\n"),
                code: Some(0),
                ..Script::default()
            },
        );
        let (summary, text) = run_with(&fake, &[exe("C:/p/app.exe")], 0, false, None);
        assert_eq!((summary.failed, summary.skipped), (2, 1), "{text}");
        assert!(text.contains("no newline\n---- crash ----\n"), "{text}");
        assert!(
            text.contains(
                "the test ended without reporting a result (exit code 0xC0000005, access violation)"
            ),
            "{text}"
        );
        // A crash code cuno has no name for is shown as the code alone.
        assert_eq!(how_ended(Some(-2), None), "exit code 0xFFFFFFFE");
        assert!(text.contains("test quiet skip ... skipped\n"), "{text}");

        let mut fake = Fake::default();
        fake.lists
            .insert(PathBuf::from("C:/p/app.exe"), Ok(listing(&["t"])));
        fake.tests.insert(
            "t".into(),
            Script {
                cannot_start: true,
                ..passing()
            },
        );
        let (summary, text) = run_with(&fake, &[exe("C:/p/app.exe")], 1, false, None);
        assert_eq!(summary.failed, 1, "{text}");
        assert!(
            text.contains("---- t ----\ncannot run app.exe: gone\n"),
            "{text}"
        );
        // The path in that note is a value cuno did not write, so it is
        // escaped, as the `Running` line shows it (`commands.md`,
        // "Format").
        fake.lists
            .insert(PathBuf::from("C:/p/a\u{202e}b.exe"), Ok(listing(&["t"])));
        let (_, text) = run_with(&fake, &[exe("C:/p/a\u{202e}b.exe")], 1, false, None);
        assert!(
            text.contains("cannot run a\\u{202e}b.exe: gone\n"),
            "{text}"
        );
        assert!(!text.contains('\u{202e}'), "{text:?}");
    }

    /// The system launcher gives a process exactly the environment and the
    /// directory it is given, and reports its exit code and both streams.
    ///
    /// Mutation: let the process inherit cuno's environment, run it
    /// elsewhere, or drop its exit code or stderr; this test fails.
    #[cfg(windows)]
    #[test]
    fn the_system_launcher_runs_as_told() {
        let dir = tempfile::tempdir().unwrap();
        let comspec =
            std::env::var_os("ComSpec").unwrap_or_else(|| "C:\\Windows\\System32\\cmd.exe".into());
        let mut pairs = vec![(OsString::from("CUNO_PROBE"), OsString::from("given"))];
        if let Some(root) = std::env::var_os("SystemRoot") {
            pairs.push((OsString::from("SystemRoot"), root));
        }
        let env = Env::from_pairs(pairs, NameCase::Insensitive);
        let args: Vec<OsString> = [
            "/D",
            "/C",
            "echo %CUNO_PROBE% %PATH%& cd& echo to stderr 1>&2& exit 3",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        let out = SystemLauncher
            .launch(Path::new(&comspec), &args, &env, dir.path(), None)
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let mut lines = stdout.lines();
        assert_eq!(lines.next(), Some("given %PATH%"), "{stdout}");
        let cwd = PathBuf::from(lines.next().unwrap());
        assert!(
            cuno_core::paths::same(&cwd, dir.path(), NameCase::Insensitive),
            "{stdout}"
        );
        assert!(String::from_utf8_lossy(&out.stderr).contains("to stderr"));
        assert_eq!(out.code, Some(3));
    }
}
